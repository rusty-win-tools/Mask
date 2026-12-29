use crate::{
    canvas::{self, Canvas, Mode},
    detect, ocr,
    redact::{Editor, Flattened, Mark},
    source::{self, Source, Task},
};
use arboard::{Clipboard, SetExtWindows};
use image::RgbaImage;
use pulse_ui::{
    self as kit, Palette, Shell, eframe,
    egui::{self, *},
    native,
};
use std::sync::Arc;

const PAGES: [(&str, &str); 3] = [
    ("\u{e8a7}", "Review"),
    ("\u{e7b3}", "Output preview"),
    ("\u{e897}", "Guide"),
];
const REVIEW: usize = 0;
const OUTPUT: usize = 1;
const GUIDE: usize = 2;

struct Scan {
    image: Arc<RgbaImage>,
    preview: ColorImage,
    marks: Vec<Mark>,
    summary: String,
    warning: Option<String>,
}

impl Scan {
    fn read(image: RgbaImage, max_texture: usize) -> Self {
        let mut summary = format!("{} × {} px", image.width(), image.height());
        let (marks, warning) = match ocr::recognize(&image) {
            Ok(result) => {
                let marks = detect::find(&result.words, image.dimensions());
                summary.push_str(&format!(
                    "   /   OCR {}   /   {} detected",
                    result.language,
                    marks.len()
                ));
                let warning = if result.text.trim().is_empty() || result.words.is_empty() {
                    Some("No text located. Inspect the image and draw masks manually.".to_owned())
                } else if marks.is_empty() {
                    Some("No patterns matched. This does not mean the image is safe. Drag to mask manually.".to_owned())
                } else {
                    None
                };
                (marks, warning)
            }
            Err(e) => (
                Vec::new(),
                Some(format!("Manual mode: {e}. Drag to draw masks.")),
            ),
        };
        let preview = source::preview(&image, max_texture.min(8192));
        if preview.size != [image.width() as usize, image.height() as usize] {
            summary.push_str("   /   Reduced preview");
        }
        Self {
            image: Arc::new(image),
            preview,
            marks,
            summary,
            warning,
        }
    }
}

struct Document {
    image: Arc<RgbaImage>,
    preview: TextureHandle,
    editor: Editor,
    canvas: Canvas,
    summary: String,
    warning: Option<String>,
    saved: Option<Vec<Mark>>,
}

impl Document {
    fn new(ctx: &Context, scan: Scan) -> Self {
        Self {
            image: scan.image,
            preview: ctx.load_texture("Current image", scan.preview, TextureOptions::LINEAR),
            editor: Editor::new(scan.marks),
            canvas: Canvas::default(),
            summary: scan.summary,
            warning: scan.warning,
            saved: None,
        }
    }

    fn edited(&self) -> bool {
        self.saved.as_ref().map_or_else(
            || self.editor.can_undo(),
            |saved| *saved != self.editor.marks(),
        )
    }

    fn keys(&mut self, ctx: &Context) {
        if self.canvas.dragging() {
            return;
        }
        ctx.input_mut(|i| {
            if i.consume_key(Modifiers::CTRL, Key::Z) {
                self.editor.undo();
            } else if i.consume_key(Modifiers::CTRL, Key::Y) {
                self.editor.redo();
            } else if i.consume_key(Modifiers::NONE, Key::Delete) {
                self.editor.remove();
            } else if let Some(index) = self.editor.selected() {
                let step = if i.modifiers.shift { 10 } else { 1 };
                let mods = if i.modifiers.shift {
                    Modifiers::SHIFT
                } else {
                    Modifiers::NONE
                };
                for (key, dx, dy) in [
                    (Key::ArrowLeft, -step, 0),
                    (Key::ArrowRight, step, 0),
                    (Key::ArrowUp, 0, -step),
                    (Key::ArrowDown, 0, step),
                ] {
                    if i.consume_key(mods, key) {
                        let mut mark = self.editor.marks()[index];
                        mark.rect = canvas::moved(mark.rect, dx, dy, self.image.dimensions());
                        self.editor.update(index, mark);
                        self.canvas.center_selected = true;
                    }
                }
            }
        });
    }

    fn inspector(&mut self, ui: &mut Ui, t: Palette) {
        ui.spacing_mut().button_padding.x = 7.;
        ui.spacing_mut().item_spacing = vec2(5., 6.);
        ui.horizontal(|ui| {
            ui.label(kit::section("Masks"));
            kit::badge(
                ui,
                t,
                &format!(
                    "{} / {} on",
                    self.editor.active(),
                    self.editor.marks().len()
                ),
            );
        });
        ui.label(kit::small(t, "Unchecked items stay visible."));
        if let Some(index) = self.editor.selected() {
            let mut mark = self.editor.marks()[index];
            let rect = mark.rect;
            ui.label(
                RichText::new(format!("#{}  {}", index + 1, mark.kind.label())).color(t.accent),
            );
            ui.label(kit::small(
                t,
                format!(
                    "{} × {} px   at {}, {}",
                    rect.width(),
                    rect.height(),
                    rect.left,
                    rect.top
                ),
            ));
            ui.horizontal(|ui| {
                for (label, delta) in [("Grow", 2), ("Shrink", -2)] {
                    if ui
                        .button(label)
                        .on_hover_text("Adjust by 2 source pixels per side")
                        .clicked()
                    {
                        mark.rect = canvas::resized(rect, delta, self.image.dimensions());
                        self.editor.update(index, mark);
                    }
                }
                if ui
                    .button("Remove")
                    .on_hover_text("Delete  ·  Undo with Ctrl+Z")
                    .clicked()
                {
                    self.editor.remove();
                }
            });
        }
        ui.separator();
        if self.editor.marks().is_empty() {
            ui.label(kit::small(
                t,
                "Drag over the image to add a solid black mask.",
            ));
        } else {
            ScrollArea::vertical().id_salt("masks").show_rows(
                ui,
                kit::CONTROL,
                self.editor.marks().len(),
                |ui, range| {
                    for i in range {
                        let mark = self.editor.marks()[i];
                        ui.horizontal(|ui| {
                            let mut enabled = mark.enabled;
                            if ui
                                .checkbox(&mut enabled, "")
                                .on_hover_text("Cover this area in exports")
                                .changed()
                            {
                                self.editor.toggle(i);
                            }
                            let label = format!("{}   {}", i + 1, mark.kind.label());
                            if ui
                                .selectable_label(self.editor.selected() == Some(i), label)
                                .clicked()
                            {
                                self.editor.select(Some(i));
                                self.canvas.center_selected = true;
                            }
                        });
                    }
                },
            );
        }
    }

    fn draw(&mut self, ui: &mut Ui, t: Palette, page: usize, action: &mut Option<Action>) {
        let output = page == OUTPUT;
        ui.horizontal_wrapped(|ui| {
            ui.label(kit::small(t, &self.summary));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(self.editor.active() != 0 && !self.canvas.dragging(), |ui| {
                    if kit::primary(ui, t, "Save PNG")
                        .on_hover_text("Ctrl+S   ·   New flattened file")
                        .clicked()
                    {
                        *action = Some(Action::Save);
                    }
                    if ui
                        .button("Copy image")
                        .on_hover_text("Ctrl+Shift+C   ·   Flattened image only")
                        .clicked()
                    {
                        *action = Some(Action::Copy);
                    }
                });
            });
        });
        if let Some(warning) = &self.warning {
            ui.colored_label(t.warning, warning);
        } else {
            ui.colored_label(
                t.warning,
                "Detection can miss sensitive details. Review the whole image before exporting.",
            );
        }
        kit::panel(ui, t, |ui| {
            let mut mode = if output { Mode::Output } else { Mode::Edit };
            ui.horizontal_wrapped(|ui| {
                if !output {
                    if ui
                        .add_enabled(self.editor.can_undo(), Button::new("Undo"))
                        .on_hover_text("Ctrl+Z")
                        .clicked()
                    {
                        self.editor.undo();
                    }
                    if ui
                        .add_enabled(self.editor.can_redo(), Button::new("Redo"))
                        .on_hover_text("Ctrl+Y")
                        .clicked()
                    {
                        self.editor.redo();
                    }
                    if ui
                        .button("Hold to reveal")
                        .on_hover_text("Temporarily show the source")
                        .is_pointer_button_down_on()
                        && ui.input(|i| i.focused)
                    {
                        mode = Mode::Reveal;
                    }
                } else {
                    kit::badge(ui, t, &format!("{} solid masks", self.editor.active()));
                }
                if ui.button("Fit").clicked() {
                    self.canvas.zoom = 1.;
                }
                for (text, factor) in [("−", 1. / 1.5), ("+", 1.5)] {
                    if ui.button(text).clicked() {
                        self.canvas.zoom = (self.canvas.zoom * factor).clamp(1., 32.);
                        self.canvas.center_selected = true;
                    }
                }
                ui.label(kit::small(t, format!("{:.1}×", self.canvas.zoom)));
            });
            let hint = match mode {
                Mode::Output => {
                    "Only black areas will be covered. Return to Review to make changes."
                }
                Mode::Reveal => {
                    "Original visible while held. Release to restore the masked preview."
                }
                Mode::Edit => {
                    "Drag to add or move. Pull a corner to resize. Shift+drag adds over another mask."
                }
            };
            ui.label(kit::small(t, hint));
            let size = ui.available_size();
            let inspector = if output {
                0.
            } else {
                (size.x * 0.29).clamp(220., 270.)
            };
            let height = (size.y - 6.).max(120.);
            ui.horizontal_top(|ui| {
                let width = (size.x - inspector - if output { 0. } else { 12. }).max(120.);
                ui.allocate_ui_with_layout(
                    vec2(width, height),
                    Layout::top_down(Align::Min),
                    |ui| {
                        self.canvas.show(
                            ui,
                            t,
                            &self.preview,
                            self.image.dimensions(),
                            &mut self.editor,
                            mode,
                        );
                    },
                );
                if !output {
                    ui.allocate_ui_with_layout(
                        vec2(inspector, height),
                        Layout::top_down(Align::Min),
                        |ui| {
                            self.inspector(ui, t);
                        },
                    );
                }
            });
        });
    }
}

enum Event {
    Scanned(Scan),
    Copied,
    Saved,
}

enum Action {
    Load(Source),
    Save,
    Copy,
    Clear,
    Close,
}

pub struct Mask {
    shell: Shell,
    hwnd: isize,
    hotkey: Option<native::Hotkey>,
    page: usize,
    doc: Option<Document>,
    task: Option<Task<Event>>,
    pending: Option<Action>,
    reviewed: bool,
    exiting: bool,
}

impl Mask {
    pub fn new(cc: &eframe::CreationContext<'_>, shell: Shell) -> Self {
        let hwnd = native::window(cc);
        let hotkey = native::Hotkey::register(
            &cc.egui_ctx,
            hwnd,
            native::MOD_CONTROL | native::MOD_ALT,
            'R' as u32,
        )
        .ok();
        Self {
            shell,
            hwnd,
            hotkey,
            page: REVIEW,
            doc: None,
            task: None,
            pending: None,
            reviewed: false,
            exiting: false,
        }
    }

    fn receive(&mut self, ctx: &Context) {
        let Some(result) = self.task.as_ref().and_then(Task::take) else {
            return;
        };
        self.task = None;
        match result {
            Ok(Some(Event::Scanned(scan))) => {
                self.doc = Some(Document::new(ctx, scan));
                self.page = REVIEW;
            }
            Ok(Some(Event::Copied)) => self.shell.notice("Copied the flattened image."),
            Ok(Some(Event::Saved)) => {
                if let Some(doc) = self.doc.as_mut() {
                    doc.saved = Some(doc.editor.marks().to_vec());
                }
                self.shell.notice("Saved a new flattened PNG.");
            }
            Ok(None) => {}
            Err(e) => self.shell.notice(format!("{e:#}")),
        }
    }

    fn execute(&mut self, ctx: &Context, action: Action) {
        match action {
            Action::Load(source) => {
                let hwnd = self.hwnd;
                let limit = ctx.input(|i| i.max_texture_side);
                self.task = Some(Task::start(
                    ctx,
                    "Reading text and locating sensitive patterns…",
                    move || {
                        Ok(source
                            .read(hwnd)?
                            .map(|img| Event::Scanned(Scan::read(img, limit))))
                    },
                ));
            }
            Action::Copy | Action::Save => {
                let Some(doc) = self.doc.as_ref() else { return };
                let image = doc.image.clone();
                let marks = doc.editor.marks().to_vec();
                let copy = matches!(action, Action::Copy);
                self.task = Some(Task::start(
                    ctx,
                    "Flattening enabled masks into the pixels…",
                    move || {
                        let flattened = Flattened::render(&image, &marks)?;
                        if copy {
                            Clipboard::new()?
                                .set()
                                .exclude_from_monitoring()
                                .image(flattened.clipboard_data())?;
                            Ok(Some(Event::Copied))
                        } else {
                            Ok(source::save_new("Redacted.png", "png", &flattened.png()?)?
                                .then_some(Event::Saved))
                        }
                    },
                ));
            }
            Action::Clear => self.doc = None,
            Action::Close => {
                self.exiting = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }

    fn request(&mut self, ctx: &Context, action: Action) {
        if matches!(action, Action::Copy | Action::Save) {
            if !self.doc.as_ref().is_some_and(|doc| doc.editor.active() > 0) {
                self.shell
                    .notice("Draw or enable at least one mask before exporting.");
                return;
            }
            self.reviewed = false;
            self.pending = Some(action);
        } else if matches!(action, Action::Clear) || self.doc.as_ref().is_some_and(Document::edited)
        {
            self.pending = Some(action);
        } else {
            self.execute(ctx, action);
        }
    }

    fn confirm(&mut self, ctx: &Context) {
        let Some(pending) = self.pending.as_ref() else {
            return;
        };
        let export = matches!(pending, Action::Save | Action::Copy);
        let title = if export {
            "Ready to export?"
        } else {
            "Discard this review?"
        };
        let mut proceed = false;
        let done = kit::dialog(ctx, self.shell.t, title, |ui| {
            if export {
                if let Some(doc) = &self.doc {
                    let count = doc.editor.active();
                    let excluded = doc.editor.marks().len() - count;
                    ui.label(format!("{count} masks will be burned into the image. Every other pixel remains visible."));
                    if excluded > 0 {
                        ui.colored_label(
                            self.shell.t.danger,
                            format!("{excluded} unchecked masks will NOT cover their areas."),
                        );
                    }
                }
                ui.label("Automatic detection can miss details. Check text, faces, barcodes and fine print.");
                ui.checkbox(&mut self.reviewed, "I have reviewed the whole image.");
            } else {
                ui.label("The in-memory image, all mask positions and undo history will be removed. Saved files are unchanged.");
            }
            let label = match pending {
                Action::Save => "Save flattened PNG",
                Action::Copy => "Copy flattened image",
                _ => "Discard",
            };
            ui.horizontal(|ui| {
                proceed = ui
                    .add_enabled(!export || self.reviewed, Button::new(label))
                    .clicked();
                ui.button("Cancel").clicked() || proceed
            })
            .inner
        });
        if done
            && let Some(action) = self.pending.take()
            && proceed
        {
            self.execute(ctx, action);
        }
    }

    fn shortcuts(&mut self, ctx: &Context) -> Option<Action> {
        let capture = self
            .hotkey
            .as_ref()
            .and_then(native::Hotkey::take)
            .is_some();
        if self.pending.is_some()
            || self.task.is_some()
            || self.doc.as_ref().is_some_and(|doc| doc.canvas.dragging())
        {
            return None;
        }
        if capture {
            return Some(Action::Load(Source::Region));
        }
        if let Some(path) = kit::dropped(ctx).into_iter().next() {
            return Some(Action::Load(Source::File(path)));
        }
        if self.page == REVIEW
            && let Some(doc) = &mut self.doc
        {
            doc.keys(ctx);
        }
        ctx.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::F8) {
                Some(Action::Load(Source::Region))
            } else if i.consume_key(Modifiers::CTRL, Key::O) {
                Some(Action::Load(Source::Browse))
            } else if i.consume_key(Modifiers::CTRL, Key::S) {
                Some(Action::Save)
            } else if i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::C) {
                Some(Action::Copy)
            } else {
                None
            }
        })
    }

    fn workspace(&mut self, ui: &mut Ui, action: &mut Option<Action>) {
        let t = self.shell.t;
        kit::header(ui, PAGES[self.page].1, |ui| {
            if kit::primary(ui, t, "Capture region")
                .on_hover_text("F8   ·   Drag to select, Esc to cancel")
                .clicked()
            {
                *action = Some(Action::Load(Source::Region));
            }
            if ui.button("Open image").on_hover_text("Ctrl+O").clicked() {
                *action = Some(Action::Load(Source::Browse));
            }
            if self.doc.is_some() && ui.button("Clear").clicked() {
                *action = Some(Action::Clear);
            }
        });
        if self.hotkey.is_none() {
            ui.colored_label(
                t.warning,
                "Ctrl+Alt+R is in use. Press F8 here or use Capture region.",
            );
        }
        if let Some(task) = &self.task {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(task.label);
            });
        }
        if self.page == GUIDE {
            guide(ui, t);
        } else if let Some(doc) = &mut self.doc {
            doc.draw(ui, t, self.page, action);
        } else {
            start(ui, t, self.hotkey.is_some());
        }
    }
}

impl eframe::App for Mask {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.receive(ctx);
        let mut action = self.shortcuts(ctx);
        if !self.exiting
            && ctx.input(|i| i.viewport().close_requested())
            && (self.doc.as_ref().is_some_and(Document::edited) || self.task.is_some())
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            if self.task.is_some() {
                self.shell
                    .notice("Finish the current operation before closing.");
            } else {
                self.pending = Some(Action::Close);
            }
        }
        let hint = if self.hotkey.is_some() {
            "Ctrl+Alt+R   Capture"
        } else {
            "F8   Capture"
        };
        self.shell.nav(ctx, &mut self.page, &PAGES, hint);
        if self.page != REVIEW
            && let Some(doc) = &mut self.doc
        {
            doc.canvas.cancel();
        }
        kit::body(self.shell.t).show(ctx, |ui| {
            ui.add_enabled_ui(self.task.is_none() && self.pending.is_none(), |ui| {
                self.workspace(ui, &mut action)
            });
        });
        if let Some(action) = action
            && self.pending.is_none()
            && self.task.is_none()
        {
            self.request(ctx, action);
        }
        self.confirm(ctx);
        self.shell.finish(ctx);
    }
}

fn start(ui: &mut Ui, t: Palette, hotkey: bool) {
    kit::panel(ui, t, |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(24.);
            let (r, _) = ui.allocate_exact_size(vec2(90., 72.), Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(r, kit::CARD, t.hover);
            for (i, width) in [54., 42., 30.].into_iter().enumerate() {
                let bar =
                    Rect::from_min_size(r.min + vec2(18., 17. + i as f32 * 14.), vec2(width, 9.));
                painter.rect_filled(bar, 2, if i == 1 { t.accent } else { t.sub });
            }
            ui.add_space(8.);
            ui.label(kit::section("Cover private details before sharing"));
            ui.label("Capture a region or drop a PNG, JPEG, BMP or WebP image.");
            kit::badge(
                ui,
                t,
                if hotkey {
                    "Ctrl+Alt+R   /   Capture from anywhere"
                } else {
                    "F8   /   Capture here"
                },
            );
            ui.label(kit::small(
                t,
                "Local Windows OCR   ·   No image history   ·   No automatic exports",
            ));
            ui.add_space(20.);
        });
    });
    kit::panel(ui, t, |ui| {
        ui.label(kit::section("Review is essential"));
        ui.label("Mask looks for email, phone and card numbers, identifiers and IPv4 addresses. It can miss details. Draw extra boxes by hand before exporting.");
    });
}

fn guide(ui: &mut Ui, t: Palette) {
    ScrollArea::vertical().show(ui, |ui| {
        kit::panel(ui, t, |ui| {
            ui.label(kit::section("Check every area"));
            ui.label("Windows OCR uses an installed profile language. Matching relies on visible words and their positions, not an understanding of the document. Small print, handwriting, rotated text, unusual formats and recognition errors can cause omissions or false positives.");
            ui.label("Names, street addresses, faces, signatures and barcodes are not generally detected. Review these manually. Hold to reveal temporarily shows the original. Unchecked areas are not protected.");
            ui.label("Use Output preview to check coverage without outlines. A new PNG or copied image contains only flattened pixels, not an editable mask layer. Clear drops the current document; clipboard and saved files are outside the app.");
        });
        kit::panel(ui, t, |ui| {
            ui.label(kit::section("Shortcuts"));
            for (keys, action) in [
                ("Ctrl+Alt+R / F8", "Capture globally / while focused"),
                ("Esc / right-click", "Cancel the screen picker"),
                ("Ctrl+O", "Open an image"),
                ("Drag / Shift+drag", "Move an existing mask / draw over it"),
                ("Drag a corner", "Resize the selected mask"),
                ("Arrow / Shift+arrow", "Nudge by 1 / 10 pixels"),
                ("Right-click / Delete", "Mask options / remove the selected mask"),
                ("Ctrl+Z / Ctrl+Y", "Undo / redo"),
                ("Ctrl+Shift+C / Ctrl+S", "Review and copy / save a flattened image"),
                ("Ctrl+B", "Toggle sidebar"),
            ] {
                kit::property(ui, t, keys, action);
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires an installed Windows OCR language using Latin digits"]
    fn real_ocr_matches_and_flattens_two_numbers_at_original_resolution() {
        let scan = Scan::read(crate::capture::tests::sample(), 250);
        assert!(scan.warning.is_none(), "{:?}", scan.warning);
        let output = Flattened::render(&scan.image, &scan.marks).unwrap();
        let png = image::load_from_memory(&output.png().unwrap())
            .unwrap()
            .into_rgba8();
        assert_eq!(png.dimensions(), scan.image.dimensions());
        for x in [200, 700] {
            assert_eq!(png.get_pixel(x, 50).0, [0, 0, 0, 255]);
        }
        for (x, y, pixel) in scan
            .image
            .enumerate_pixels()
            .filter(|(_, y, p)| *y < 100 && p[0] < 128)
        {
            assert_eq!(
                png.get_pixel(x, y).0,
                [0, 0, 0, 255],
                "missed {pixel:?} at {x}, {y}"
            );
        }
        assert_eq!(png.get_pixel(20, 20).0, [255; 4]);
    }
}
