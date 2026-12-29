use crate::ocr::PixelRect;
use anyhow::{Result, ensure};
use arboard::ImageData;
use image::{ExtendedColorType, ImageEncoder, RgbaImage, codecs::png::PngEncoder};
use std::{borrow::Cow, collections::VecDeque};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Email,
    Phone,
    Card,
    TaxId,
    Account,
    Identifier,
    Address,
    Number,
    Manual,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Email => "Email",
            Self::Phone => "Phone",
            Self::Card => "Payment card",
            Self::TaxId => "SSN / tax ID",
            Self::Account => "Bank account",
            Self::Identifier => "Identifier",
            Self::Address => "IP address",
            Self::Number => "Long number",
            Self::Manual => "Manual",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mark {
    pub kind: Kind,
    pub rect: PixelRect,
    pub enabled: bool,
}

impl Mark {
    pub fn new(kind: Kind, rect: PixelRect) -> Self {
        Self {
            kind,
            rect,
            enabled: true,
        }
    }
}

#[derive(Clone, Default)]
struct Snapshot {
    marks: Vec<Mark>,
    selected: Option<usize>,
}

pub struct Editor {
    state: Snapshot,
    undo: VecDeque<Snapshot>,
    redo: Vec<Snapshot>,
}

impl Editor {
    pub fn new(marks: Vec<Mark>) -> Self {
        let selected = (!marks.is_empty()).then_some(0);
        Self {
            state: Snapshot { marks, selected },
            undo: VecDeque::new(),
            redo: Vec::new(),
        }
    }

    pub fn marks(&self) -> &[Mark] {
        &self.state.marks
    }

    pub fn active(&self) -> usize {
        self.marks().iter().filter(|m| m.enabled).count()
    }

    pub fn selected(&self) -> Option<usize> {
        self.state.selected
    }

    pub fn select(&mut self, index: Option<usize>) {
        self.state.selected = index.filter(|&i| i < self.marks().len());
    }

    fn checkpoint(&mut self) {
        // Only small rectangles are retained, never past image buffers.
        if self.undo.len() >= 64 {
            self.undo.pop_front();
        }
        self.undo.push_back(self.state.clone());
        self.redo.clear();
    }

    pub fn add(&mut self, rect: PixelRect) {
        self.checkpoint();
        self.state.selected = Some(self.marks().len());
        self.state.marks.push(Mark::new(Kind::Manual, rect));
    }

    pub fn update(&mut self, index: usize, mark: Mark) {
        if self.marks().get(index).is_some_and(|&old| old != mark) {
            self.checkpoint();
            self.state.marks[index] = mark;
            self.state.selected = Some(index);
        }
    }

    pub fn toggle(&mut self, index: usize) {
        let mut mark = self.marks()[index];
        mark.enabled = !mark.enabled;
        self.update(index, mark);
    }

    pub fn remove(&mut self) {
        if let Some(index) = self.selected() {
            self.checkpoint();
            self.state.marks.remove(index);
            self.state.selected = None;
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) {
        if let Some(old) = self.undo.pop_back() {
            self.redo.push(std::mem::replace(&mut self.state, old));
        }
    }

    pub fn redo(&mut self) {
        if let Some(next) = self.redo.pop() {
            self.undo
                .push_back(std::mem::replace(&mut self.state, next));
        }
    }
}

// Both output paths only accept this type. It contains no source layers or metadata.
pub struct Flattened(RgbaImage);

impl Flattened {
    pub fn render(source: &RgbaImage, marks: &[Mark]) -> Result<Self> {
        ensure!(
            marks.iter().any(|m| m.enabled),
            "Add or enable at least one mask."
        );
        let mut pixels = source.clone();
        crate::source::make_opaque(&mut pixels);
        let stride = pixels.width() as usize * 4;
        for mark in marks.iter().filter(|m| m.enabled) {
            let r = mark.rect;
            ensure!(
                r.left < r.right
                    && r.top < r.bottom
                    && r.right <= pixels.width()
                    && r.bottom <= pixels.height(),
                "A mask is outside the image. Adjust it before exporting."
            );
            for y in r.top..r.bottom {
                let start = y as usize * stride + r.left as usize * 4;
                let line = &mut pixels.as_mut()[start..start + r.width() as usize * 4];
                for pixel in line.as_chunks_mut::<4>().0 {
                    pixel.copy_from_slice(&[0, 0, 0, 255]);
                }
            }
        }
        Ok(Self(pixels))
    }

    pub fn png(&self) -> Result<Vec<u8>> {
        let mut data = Vec::new();
        PngEncoder::new(&mut data).write_image(
            self.0.as_raw(),
            self.0.width(),
            self.0.height(),
            ExtendedColorType::Rgba8,
        )?;
        Ok(data)
    }

    pub fn clipboard_data(self) -> ImageData<'static> {
        ImageData {
            width: self.0.width() as usize,
            height: self.0.height() as usize,
            bytes: Cow::Owned(self.0.into_raw()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn rect(left: u32, top: u32, right: u32, bottom: u32) -> PixelRect {
        PixelRect {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn png_and_clipboard_only_contain_the_same_flattened_opaque_pixels() {
        let mut image = RgbaImage::from_pixel(6, 4, Rgba([60, 90, 120, 255]));
        image.put_pixel(0, 0, Rgba([75, 10, 85, 0]));
        let original = image.clone();
        let mut editor = Editor::new(vec![Mark::new(Kind::Email, rect(1, 0, 4, 2))]);
        editor.add(rect(2, 1, 6, 4));
        editor.add(rect(0, 1, 1, 2));
        editor.toggle(2);
        let redacted = Flattened::render(&image, editor.marks()).unwrap();
        let decoded = image::load_from_memory(&redacted.png().unwrap())
            .unwrap()
            .into_rgba8();
        let clipboard = redacted.clipboard_data();
        assert_eq!(clipboard.bytes.as_ref(), decoded.as_raw());
        assert_eq!(image, original);
        for (x, y, p) in decoded.enumerate_pixels() {
            let expected = if ((1..4).contains(&x) && y < 2) || (x >= 2 && y >= 1) {
                [0, 0, 0, 255]
            } else if x == 0 && y == 0 {
                [255; 4]
            } else {
                [60, 90, 120, 255]
            };
            assert_eq!(p.0, expected, "pixel ({x}, {y})");
        }
    }

    #[test]
    fn refuses_unprotected_or_invalid_export() {
        let image = RgbaImage::new(10, 10);
        let mut editor = Editor::new(Vec::new());
        assert!(Flattened::render(&image, editor.marks()).is_err());
        editor.add(rect(1, 1, 11, 5));
        assert!(Flattened::render(&image, editor.marks()).is_err());
        editor.toggle(0);
        assert!(Flattened::render(&image, editor.marks()).is_err());
    }

    #[test]
    fn undo_restores_geometry_visibility_and_removal_then_new_edit_clears_redo() {
        let first = Mark::new(Kind::Phone, rect(1, 1, 8, 5));
        let mut editor = Editor::new(vec![first]);
        editor.update(0, Mark::new(Kind::Phone, rect(0, 0, 9, 6)));
        editor.toggle(0);
        editor.remove();
        editor.undo();
        assert_eq!(editor.marks().len(), 1);
        assert_eq!(editor.active(), 0);
        editor.undo();
        editor.undo();
        assert_eq!(editor.marks(), &[first]);
        editor.redo();
        assert_eq!(editor.marks()[0].rect, rect(0, 0, 9, 6));
        editor.add(rect(1, 3, 5, 7));
        assert!(!editor.can_redo());
    }
}
