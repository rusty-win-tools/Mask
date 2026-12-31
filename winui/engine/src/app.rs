use anyhow::{Context, Result, anyhow, bail, ensure};
use arboard::{Clipboard, SetExtWindows};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{
    ImageEncoder, RgbaImage,
    codecs::png::{CompressionType, FilterType, PngEncoder},
    imageops,
};
use rusty_mask_engine::{
    capture, detect, local,
    ocr::{self, PixelRect},
    redact::{Editor, Flattened, Mark},
    source,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    Open {
        path: PathBuf,
    },
    Import {
        paths: Vec<PathBuf>,
    },
    AcceptInput {
        ticket: u64,
    },
    DiscardInput {
        ticket: u64,
    },
    Region {
        hwnd: isize,
    },
    Paste,
    Clear,
    Draw {
        rect: [f64; 4],
        index: Option<usize>,
    },
    Move {
        index: usize,
        dx: i32,
        dy: i32,
    },
    Adjust {
        index: usize,
        grow: bool,
    },
    Toggle {
        index: usize,
    },
    Remove {
        index: usize,
    },
    Undo,
    Redo,
    Proof,
    Detail {
        rect: [u32; 4],
        proof: bool,
        token: Option<u64>,
    },
    Save {
        token: u64,
        reviewed: bool,
        folder: PathBuf,
        name: Option<String>,
    },
    Copy {
        token: u64,
        reviewed: bool,
    },
}

fn bounds([x1, y1, x2, y2]: [f64; 4], (width, height): (u32, u32)) -> Result<PixelRect> {
    ensure!(
        x1 != x2
            && y1 != y2
            && x1.min(x2) >= 0.
            && y1.min(y2) >= 0.
            && x1.max(x2) <= f64::from(width)
            && y1.max(y2) <= f64::from(height),
        "Drag a rectangle inside the image."
    );
    Ok(PixelRect {
        left: x1.min(x2).floor() as u32,
        top: y1.min(y2).floor() as u32,
        right: x1.max(x2).ceil() as u32,
        bottom: y1.max(y2).ceil() as u32,
    })
}

fn paste() -> Result<RgbaImage> {
    let data = Clipboard::new()?
        .get_image()
        .context("Copy a snip or bitmap to the clipboard first.")?;
    let (w, h) = (data.width.try_into()?, data.height.try_into()?);
    source::check_size(w, h)?;
    ensure!(
        data.bytes.len() == data.width * data.height * 4,
        "Invalid clipboard image."
    );
    let mut image =
        RgbaImage::from_raw(w, h, data.bytes.into_owned()).context("Invalid bitmap.")?;
    source::make_opaque(&mut image);
    Ok(image)
}

fn thumbnail(image: &RgbaImage) -> Result<String> {
    let reduced;
    let long = image.width().max(image.height());
    let pixels = if long > 2400 {
        let scale = |n: u32| ((n * 2400 + long / 2) / long).max(1);
        reduced = imageops::thumbnail(image, scale(image.width()), scale(image.height()));
        &reduced
    } else {
        image
    };
    let mut bytes = Vec::new();
    PngEncoder::new_with_quality(&mut bytes, CompressionType::Fast, FilterType::Adaptive)
        .write_image(
            pixels,
            pixels.width(),
            pixels.height(),
            image::ExtendedColorType::Rgba8,
        )?;
    Ok(STANDARD.encode(bytes))
}

fn publish(folder: &Path, name: &str, flattened: &Flattened) -> Result<PathBuf> {
    local::folder(folder)?;
    let name = local::base_name(name, "png")?;
    let mut staged = tempfile::NamedTempFile::new_in(folder)?;
    staged.write_all(&flattened.png()?)?;
    staged.as_file().sync_all()?;
    for n in 1..=10_000 {
        let path = folder.join(if n == 1 {
            format!("{name}.png")
        } else {
            format!("{name} ({n}).png")
        });
        match staged.persist_noclobber(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => staged = e.file,
            Err(e) => {
                return Err(e.error).context("Could not save a new PNG. No file was replaced.");
            }
        }
    }
    bail!("Choose a folder with fewer existing redacted copies.")
}

struct Document {
    image: RgbaImage,
    editor: Editor,
    saved: Option<Vec<Mark>>,
    proof: Option<u64>,
}

impl Document {
    fn detail(&self, [x, y, w, h]: [u32; 4], proof: bool, token: Option<u64>) -> Result<Value> {
        ensure!(
            (1..=2048).contains(&w)
                && (1..=2048).contains(&h)
                && x.saturating_add(w) <= self.image.width()
                && y.saturating_add(h) <= self.image.height(),
            "Choose a detail within the image, up to 2,048 pixels per side."
        );
        ensure!(
            !proof || token.is_some() && token == self.proof,
            "Refresh the output preview."
        );
        let tile = imageops::crop_imm(&self.image, x, y, w, h).to_image();
        if proof {
            // Intersect in source pixels first: a mask crossing any tile edge must still redact it.
            let marks: Vec<_> = self
                .editor
                .marks()
                .iter()
                .filter(|m| m.enabled)
                .filter_map(|mark| {
                    let r = mark.rect;
                    let rect = PixelRect {
                        left: r.left.saturating_sub(x),
                        top: r.top.saturating_sub(y),
                        right: r.right.saturating_sub(x).min(w),
                        bottom: r.bottom.saturating_sub(y).min(h),
                    };
                    (rect.left < rect.right && rect.top < rect.bottom)
                        .then_some(Mark { rect, ..*mark })
                })
                .collect();
            if !marks.is_empty() {
                return Ok(
                    json!({"image":STANDARD.encode(Flattened::render(&tile,&marks)?.png()?)}),
                );
            }
        }
        Ok(json!({"image":thumbnail(&tile)?}))
    }

    fn state(&self) -> Value {
        let marks: Vec<_> = self
            .editor
            .marks()
            .iter()
            .map(|mark| {
                let r = mark.rect;
                json!({"left":r.left, "top":r.top, "right":r.right, "bottom":r.bottom,
                "kind":mark.kind.label(), "enabled":mark.enabled})
            })
            .collect();
        let dirty = self.saved.as_ref().map_or_else(
            || self.editor.can_undo(),
            |saved| saved != self.editor.marks(),
        );
        json!({
            "width":self.image.width(),"height":self.image.height(),"marks":marks,
            "active":self.editor.active(),"selected":self.editor.selected(),
            "undo":self.editor.can_undo(),"redo":self.editor.can_redo(),"dirty":dirty
        })
    }

    fn mark(&self, index: usize) -> Result<Mark> {
        self.editor
            .marks()
            .get(index)
            .copied()
            .context("Select a mask first.")
    }

    fn flattened(&self, token: u64, reviewed: bool) -> Result<Flattened> {
        ensure!(
            reviewed && self.proof == Some(token),
            "Review the current output preview before exporting."
        );
        Flattened::render(&self.image, self.editor.marks())
    }
}

#[derive(Default)]
pub struct Engine {
    doc: Option<Document>,
    pending: Option<(u64, Document)>,
    next_token: u64,
}

impl Engine {
    fn open(&mut self, image: RgbaImage, stage: bool) -> Result<Value> {
        let (marks, status) = match ocr::recognize(&image) {
            Ok(read) => {
                let marks = detect::find(&read.words, image.dimensions());
                let summary = if read.words.is_empty() {
                    "No text located. Draw masks manually.".into()
                } else {
                    format!(
                        "Windows OCR · {} · {} possible matches",
                        read.language,
                        marks.len()
                    )
                };
                (marks, summary)
            }
            Err(error) => (vec![], format!("Manual mode · {error}")),
        };
        let doc = Document {
            image,
            editor: Editor::new(marks),
            saved: None,
            proof: None,
        };
        let mut data = doc.state();
        data["image"] = json!(thumbnail(&doc.image)?);
        data["status"] = json!(status);
        if stage {
            self.next_token += 1;
            data["ticket"] = json!(self.next_token);
            self.pending = Some((self.next_token, doc));
        } else {
            self.doc = Some(doc);
            self.pending = None;
        }
        Ok(data)
    }

    pub fn handle(&mut self, request: &Value) -> Result<Value> {
        use Request::*;
        let command = serde_json::from_value(request.clone())?;
        let stage = request["stage"].as_bool().unwrap_or(false);
        let edit = match command {
            Open { path } => {
                return self.open(
                    source::load(&path).context("Could not open that image")?,
                    stage,
                );
            }
            Import { paths } => {
                let [path] = paths.as_slice() else {
                    bail!("Choose exactly one local PNG, JPEG, BMP or WebP.")
                };
                return self.open(
                    source::load(path).context("Could not open that image")?,
                    stage,
                );
            }
            AcceptInput { ticket } | DiscardInput { ticket } => {
                ensure!(
                    self.pending.as_ref().is_some_and(|(id, _)| *id == ticket),
                    "This selection has expired."
                );
                let (_, doc) = self
                    .pending
                    .take()
                    .context("No image is waiting for review.")?;
                if matches!(command, AcceptInput { .. }) {
                    self.doc = Some(doc);
                }
                return Ok(json!(true));
            }
            Paste => return self.open(paste()?, stage),
            Region { hwnd } => {
                let picked = std::thread::Builder::new()
                    .name("Mask region".into())
                    .spawn(move || capture::select(hwnd))?
                    .join()
                    .map_err(|_| anyhow!("Region selection stopped unexpectedly."))??;
                return match picked {
                    Some(image) => self.open(image, stage),
                    None => Ok(Value::Null),
                };
            }
            Clear => {
                self.doc = None;
                self.pending = None;
                return Ok(Value::Null);
            }
            edit => edit,
        };
        let doc = self.doc.as_mut().context("Open an image first.")?;
        let size = doc.image.dimensions();
        match edit {
            Draw { rect, index } => {
                let rect = bounds(rect, size)?;
                if let Some(index) = index {
                    let mark = doc.mark(index)?;
                    doc.editor.select(Some(index));
                    doc.editor.update(index, Mark { rect, ..mark });
                } else {
                    doc.editor.add(rect);
                }
            }
            Move { index, dx, dy } => {
                let mut mark = doc.mark(index)?;
                doc.editor.select(Some(index));
                let r = mark.rect;
                let left = r.left.saturating_add_signed(dx).min(size.0 - r.width());
                let top = r.top.saturating_add_signed(dy).min(size.1 - r.height());
                mark.rect = PixelRect {
                    left,
                    top,
                    right: left + r.width(),
                    bottom: top + r.height(),
                };
                doc.editor.update(index, mark);
            }
            Adjust { index, grow } => {
                let mut mark = doc.mark(index)?;
                let r = mark.rect;
                let delta = if grow { 2 } else { -2 };
                let rect = PixelRect {
                    left: r.left.saturating_add_signed(-delta),
                    top: r.top.saturating_add_signed(-delta),
                    right: r.right.saturating_add_signed(delta).min(size.0),
                    bottom: r.bottom.saturating_add_signed(delta).min(size.1),
                };
                ensure!(
                    rect.left < rect.right && rect.top < rect.bottom,
                    "This mask is too small to shrink further."
                );
                mark.rect = rect;
                doc.editor.select(Some(index));
                doc.editor.update(index, mark);
            }
            Toggle { index } => {
                doc.mark(index)?;
                doc.editor.select(Some(index));
                doc.editor.toggle(index);
            }
            Remove { index } => {
                doc.mark(index)?;
                doc.editor.select(Some(index));
                doc.editor.remove();
            }
            Undo => doc.editor.undo(),
            Redo => doc.editor.redo(),
            Detail { rect, proof, token } => return doc.detail(rect, proof, token),
            Proof => {
                // Flatten before scaling so the review cannot leak private pixels at mask edges.
                let data = Flattened::render(&doc.image, doc.editor.marks())?.clipboard_data();
                let image = RgbaImage::from_raw(size.0, size.1, data.bytes.into_owned())
                    .context("Invalid masked image")?;
                let preview = thumbnail(&image)?;
                self.next_token += 1;
                doc.proof = Some(self.next_token);
                return Ok(json!({"image":preview,"token":self.next_token}));
            }
            Save {
                token,
                reviewed,
                folder,
                name,
            } => {
                let path = publish(
                    &folder,
                    name.as_deref().unwrap_or("Redacted"),
                    &doc.flattened(token, reviewed)?,
                )?;
                doc.saved = Some(doc.editor.marks().to_vec());
                doc.proof = None;
                return Ok(json!({"path":path}));
            }
            Copy { token, reviewed } => {
                let data = doc.flattened(token, reviewed)?.clipboard_data();
                Clipboard::new()?
                    .set()
                    .exclude_from_monitoring()
                    .image(data)?;
                doc.proof = None;
                return Ok(json!(true));
            }
            Open { .. }
            | Import { .. }
            | AcceptInput { .. }
            | DiscardInput { .. }
            | Region { .. }
            | Paste
            | Clear => unreachable!(),
        }
        doc.proof = None;
        Ok(doc.state())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;
    use std::fs;

    fn fixture() -> Engine {
        let image = RgbaImage::from_pixel(24, 12, Rgba([216, 148, 55, 255]));
        Engine {
            doc: Some(Document {
                image,
                editor: Editor::new(vec![]),
                saved: None,
                proof: None,
            }),
            pending: None,
            next_token: 0,
        }
    }

    #[test]
    fn export_requires_current_review_and_matches_preview() -> Result<()> {
        let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
        let existing = dir.path().join("Redacted.png");
        fs::write(&existing, b"existing")?;
        let mut engine = fixture();
        assert!(engine.handle(&json!({"op":"proof"})).is_err());
        engine.handle(&json!({"op":"draw","rect":[14.1,8.3,3.1,1.9]}))?;
        let proof = engine.handle(&json!({"op":"proof"}))?;
        let mut save =
            json!({"op":"save","token":proof["token"],"reviewed":false,"folder":dir.path()});
        assert!(engine.handle(&save).is_err());
        save["reviewed"] = json!(true);
        let result = engine.handle(&save)?;
        let data = fs::read(result["path"].as_str().unwrap())?;
        let pixels = image::load_from_memory(&data)?.into_rgba8();
        assert_eq!(
            pixels,
            image::load_from_memory(&STANDARD.decode(proof["image"].as_str().unwrap())?)?
                .into_rgba8()
        );
        assert_eq!(pixels[(3, 1)].0, [0, 0, 0, 255]);
        assert_eq!(pixels[(14, 8)].0, [0, 0, 0, 255]);
        assert_eq!(pixels[(15, 8)].0, [216, 148, 55, 255]);
        assert_eq!(fs::read(existing)?, b"existing");
        assert!(engine.handle(&save).is_err());
        Ok(())
    }

    #[test]
    fn proof_tiles_cover_partial_intersections_and_reject_stale_or_missing_tokens() -> Result<()> {
        let mut engine = fixture();
        engine.handle(&json!({"op":"draw","rect":[2,1,10,5]}))?;
        let proof = engine.handle(&json!({"op":"proof"}))?;
        let mut tile = json!({"op":"detail","rect":[8,3,5,4],"proof":true});
        assert!(engine.handle(&tile).is_err());
        tile["token"] = proof["token"].clone();
        let data = engine.handle(&tile)?;
        let pixels = image::load_from_memory(&STANDARD.decode(data["image"].as_str().unwrap())?)?
            .into_rgba8();
        assert_eq!(pixels[(0, 0)].0, [0, 0, 0, 255]);
        assert_eq!(pixels[(1, 1)].0, [0, 0, 0, 255]);
        assert_eq!(pixels[(2, 1)].0, [216, 148, 55, 255]);
        engine.handle(&json!({"op":"move","index":0,"dx":4,"dy":2}))?;
        assert!(engine.handle(&tile).is_err());
        Ok(())
    }

    #[test]
    fn invalid_replacement_and_bad_name_leave_proof_usable() -> Result<()> {
        let mut engine = fixture();
        let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
        let invalid = dir.path().join("wrong.jpg");
        RgbaImage::new(10, 10).save_with_format(&invalid, image::ImageFormat::Png)?;
        engine.handle(&json!({"op":"draw","rect":[2,1,10,5]}))?;
        let proof = engine.handle(&json!({"op":"proof"}))?;
        for paths in [
            json!([]),
            json!([dir.path()]),
            json!([invalid]),
            json!([invalid, invalid]),
        ] {
            assert!(
                engine
                    .handle(&json!({"op":"import","paths":paths,"stage":true}))
                    .is_err()
            );
        }
        let mut save = json!({"op":"save","name":r"..\bad","folder":dir.path(),"token":proof["token"],"reviewed":true});
        assert!(engine.handle(&save).is_err());
        save["name"] = json!("Edited.PNG");
        assert_eq!(
            engine.handle(&save)?["path"],
            json!(dir.path().join("Edited.png"))
        );
        Ok(())
    }

    #[test]
    fn rejected_or_canceled_ticket_preserves_existing_edits_and_proof() -> Result<()> {
        let mut engine = fixture();
        engine.handle(&json!({"op":"draw","rect":[2,2,9,9]}))?;
        let proof = engine.handle(&json!({"op":"proof"}))?;
        let mut candidate = fixture();
        engine.pending = Some((2, candidate.doc.take().unwrap()));
        assert!(
            engine
                .handle(&json!({"op":"accept_input","ticket":1}))
                .is_err()
        );
        engine.handle(&json!({"op":"discard_input","ticket":2}))?;
        assert!(
            engine
                .handle(&json!({"op":"accept_input","ticket":2}))
                .is_err()
        );
        let doc = engine.doc.as_ref().unwrap();
        assert_eq!(doc.state()["active"], 1);
        assert_eq!(doc.state()["dirty"], true);
        doc.flattened(proof["token"].as_u64().unwrap(), true)?;
        Ok(())
    }

    #[test]
    fn editing_invalidates_proof_and_clamps_moves() -> Result<()> {
        let mut engine = fixture();
        engine.handle(&json!({"op":"draw","rect":[2,1,6,7]}))?;
        let proof = engine.handle(&json!({"op":"proof"}))?;
        let moved = engine.handle(&json!({"op":"move","index":0,"dx":-100,"dy":200}))?;
        assert_eq!(moved["marks"][0]["left"], 0);
        assert_eq!(moved["marks"][0]["bottom"], 12);
        let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
        assert!(
            engine
                .handle(
                    &json!({"op":"save","reviewed":true,"token":proof["token"],"folder":dir.path()})
                )
                .is_err()
        );
        assert_eq!(
            engine.handle(&json!({"op":"toggle","index":0}))?["active"],
            0
        );
        assert!(engine.handle(&json!({"op":"proof"})).is_err());
        assert_eq!(engine.handle(&json!({"op":"undo"}))?["active"], 1);
        assert!(engine.handle(&json!({"op":"toggle","index":99})).is_err());
        engine.handle(&json!({"op":"clear"}))?;
        assert!(engine.handle(&json!({"op":"proof"})).is_err());
        Ok(())
    }
}
