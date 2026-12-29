use crate::{ocr::PixelRect, redact::Editor};
use pulse_ui::{
    Palette,
    egui::{self, *},
};

type Size = (u32, u32);

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Edit,
    Reveal,
    Output,
}

#[derive(Clone, Copy)]
struct View {
    rect: Rect,
    size: Size,
}

impl View {
    fn source(self, point: Pos2) -> Pos2 {
        let axis = |delta: f32, span: f32, pixels: u32| {
            let px = f64::from(pixels);
            (f64::from(delta) * px / f64::from(span)).clamp(0., px) as f32
        };
        let local = point - self.rect.min;
        pos2(
            axis(local.x, self.rect.width(), self.size.0),
            axis(local.y, self.rect.height(), self.size.1),
        )
    }

    fn screen(self, r: PixelRect) -> Rect {
        let scale = self.rect.size() / vec2(self.size.0 as f32, self.size.1 as f32);
        Rect::from_min_max(
            self.rect.min + vec2(r.left as f32, r.top as f32) * scale,
            self.rect.min + vec2(r.right as f32, r.bottom as f32) * scale,
        )
    }

    fn hit(self, p: Pos2, editor: &Editor) -> Option<usize> {
        editor
            .marks()
            .iter()
            .rposition(|mark| self.screen(mark.rect).contains(p))
    }
}

fn bounds(a: Pos2, b: Pos2, (width, height): Size) -> Option<PixelRect> {
    let r = Rect::from_two_pos(a, b).intersect(Rect::from_min_max(
        Pos2::ZERO,
        pos2(width as f32, height as f32),
    ));
    r.is_positive().then(|| PixelRect {
        left: r.left().floor() as u32,
        top: r.top().floor() as u32,
        right: r.right().ceil() as u32,
        bottom: r.bottom().ceil() as u32,
    })
}

pub fn moved(r: PixelRect, dx: i32, dy: i32, size: Size) -> PixelRect {
    let left = r.left.saturating_add_signed(dx).min(size.0 - r.width());
    let top = r.top.saturating_add_signed(dy).min(size.1 - r.height());
    PixelRect {
        left,
        top,
        right: left + r.width(),
        bottom: top + r.height(),
    }
}

pub fn resized(r: PixelRect, padding: i32, size: Size) -> PixelRect {
    let rect = PixelRect {
        left: r.left.saturating_add_signed(-padding),
        top: r.top.saturating_add_signed(-padding),
        right: r.right.saturating_add_signed(padding).min(size.0),
        bottom: r.bottom.saturating_add_signed(padding).min(size.1),
    };
    if rect.left < rect.right && rect.top < rect.bottom {
        rect
    } else {
        r
    }
}

fn corners(rect: Rect) -> [Pos2; 4] {
    [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ]
}

#[derive(Clone, Copy)]
enum Drag {
    Add {
        start: Pos2,
    },
    Move {
        index: usize,
        start: Pos2,
        original: PixelRect,
    },
    Resize {
        index: usize,
        start: Pos2,
        corner: Pos2,
        anchor: Pos2,
    },
}

impl Drag {
    fn begin(view: View, editor: &Editor, p: Pos2, force_draw: bool) -> Self {
        let start = view.source(p);
        if !force_draw {
            if let Some(index) = editor.selected() {
                let r = view.screen(editor.marks()[index].rect);
                let points = corners(r);
                if let Some(i) = points.iter().position(|corner| corner.distance(p) <= 7.) {
                    return Self::Resize {
                        index,
                        start,
                        corner: view.source(points[i]).round(),
                        anchor: view.source(points[(i + 2) % 4]).round(),
                    };
                }
            }
            if let Some(index) = view.hit(p, editor) {
                return Self::Move {
                    index,
                    start,
                    original: editor.marks()[index].rect,
                };
            }
        }
        Self::Add { start }
    }

    fn index(self) -> Option<usize> {
        match self {
            Self::Add { .. } => None,
            Self::Move { index, .. } | Self::Resize { index, .. } => Some(index),
        }
    }

    fn at(self, point: Pos2, size: Size) -> Option<PixelRect> {
        match self {
            Self::Add { start } => bounds(start, point, size),
            Self::Move {
                start, original, ..
            } => {
                let delta = (point - start).round();
                Some(moved(original, delta.x as i32, delta.y as i32, size))
            }
            Self::Resize {
                start,
                corner,
                anchor,
                ..
            } => bounds(anchor, corner + (point - start), size),
        }
    }
}

pub struct Canvas {
    pub zoom: f32,
    pub center_selected: bool,
    drag: Option<Drag>,
}

impl Default for Canvas {
    fn default() -> Self {
        Self {
            zoom: 1.,
            center_selected: false,
            drag: None,
        }
    }
}

impl Canvas {
    pub fn cancel(&mut self) {
        self.drag = None;
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        t: Palette,
        preview: &TextureHandle,
        size: Size,
        editor: &mut Editor,
        mode: Mode,
    ) {
        let space = ui.available_size().max(vec2(50., 50.));
        let pixels = vec2(size.0 as f32, size.1 as f32);
        let fit = ((space - vec2(24., 24.)) / pixels).min_elem();
        let display = pixels * fit * self.zoom;
        ScrollArea::both()
            .auto_shrink([false; 2])
            .scroll_source(egui::scroll_area::ScrollSource {
                drag: false,
                ..Default::default()
            })
            .show(ui, |ui| {
                let (area, response) = ui.allocate_exact_size(
                    space.max(display + vec2(24., 24.)),
                    Sense::click_and_drag(),
                );
                let view = View {
                    rect: Rect::from_center_size(area.center(), display),
                    size,
                };
                let p = ui.painter_at(area);
                p.rect_filled(area, 8, t.base);
                p.image(
                    preview.id(),
                    view.rect,
                    Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                    Color32::WHITE,
                );
                if self.center_selected {
                    if let Some(i) = editor.selected() {
                        ui.scroll_to_rect(
                            view.screen(editor.marks()[i].rect).expand(12.),
                            Some(Align::Center),
                        );
                    }
                    self.center_selected = false;
                }
                let gesture = if mode == Mode::Edit {
                    self.interact(ui, &response, view, editor)
                } else {
                    self.cancel();
                    None
                };
                for (index, mark) in editor.marks().iter().enumerate() {
                    let selected = editor.selected() == Some(index);
                    let rect = if selected {
                        gesture.unwrap_or(mark.rect)
                    } else {
                        mark.rect
                    };
                    let screen = view.screen(rect);
                    if mark.enabled && mode != Mode::Reveal {
                        p.rect_filled(screen, 0, Color32::BLACK);
                    }
                    if mode == Mode::Output {
                        continue;
                    }
                    let color = if mark.enabled { t.accent } else { t.warning };
                    if selected || mode == Mode::Reveal || !mark.enabled {
                        p.rect_stroke(screen, 0, Stroke::new(1.5_f32, color), StrokeKind::Outside);
                    }
                    if selected {
                        for point in corners(screen) {
                            p.rect_filled(Rect::from_center_size(point, vec2(8., 8.)), 2, color);
                        }
                    }
                }
                if let Some(rect) = gesture
                    && editor.selected().is_none()
                {
                    p.rect_filled(view.screen(rect), 0, Color32::BLACK);
                    p.rect_stroke(
                        view.screen(rect),
                        0,
                        Stroke::new(1.5_f32, t.accent),
                        StrokeKind::Outside,
                    );
                }
            });
    }

    fn interact(
        &mut self,
        ui: &Ui,
        response: &Response,
        view: View,
        editor: &mut Editor,
    ) -> Option<PixelRect> {
        if !ui.is_enabled() || ui.input(|i| !i.focused || i.key_pressed(Key::Escape)) {
            self.cancel();
            return None;
        }
        if (response.clicked() || response.secondary_clicked())
            && let Some(p) = response.interact_pointer_pos()
        {
            editor.select(view.hit(p, editor));
        }
        let draw = ui.input(|i| i.modifiers.shift);
        if let Some(p) = response.hover_pos()
            && view.rect.expand(7.).contains(p)
        {
            let icon = match Drag::begin(view, editor, p, draw) {
                Drag::Move { .. } => CursorIcon::Grab,
                Drag::Resize { corner, anchor, .. }
                    if (corner.x < anchor.x) != (corner.y < anchor.y) =>
                {
                    CursorIcon::ResizeNeSw
                }
                Drag::Resize { .. } => CursorIcon::ResizeNwSe,
                Drag::Add { .. } => CursorIcon::Crosshair,
            };
            ui.ctx().set_cursor_icon(icon);
        }
        if response.drag_started_by(PointerButton::Primary)
            && let Some(p) = ui.input(|i| i.pointer.press_origin())
            && view.rect.expand(7.).contains(p)
        {
            let drag = Drag::begin(view, editor, p, draw);
            editor.select(drag.index());
            self.drag = Some(drag);
        }
        if self.drag.is_none() && editor.selected().is_some() {
            response.context_menu(|ui| {
                if let Some(i) = editor.selected() {
                    let label = if editor.marks()[i].enabled {
                        "Exclude from export"
                    } else {
                        "Enable mask"
                    };
                    if ui.button(label).clicked() {
                        editor.toggle(i);
                        ui.close();
                    }
                    if ui.button("Remove mask").clicked() {
                        editor.remove();
                        ui.close();
                    }
                }
            });
        }
        let drag = self.drag?;
        let proposed = ui
            .input(|i| i.pointer.interact_pos())
            .and_then(|p| drag.at(view.source(p), view.size));
        if response.drag_stopped_by(PointerButton::Primary) {
            self.drag = None;
            if let Some(rect) = proposed {
                if let Some(i) = drag.index() {
                    let mut mark = editor.marks()[i];
                    mark.rect = rect;
                    editor.update(i, mark);
                } else {
                    editor.add(rect);
                }
            }
            return None;
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.cancel();
            return None;
        }
        proposed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redact::{Kind, Mark};

    #[test]
    fn pointer_drag_on_fitted_image_commits_one_undoable_manual_mask() {
        let ctx = Context::default();
        let texture = ctx.load_texture(
            "sample",
            ColorImage::filled([200, 100], Color32::WHITE),
            TextureOptions::LINEAR,
        );
        let mut canvas = Canvas::default();
        let mut editor = Editor::new(Vec::new());
        let mut render = |events| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(424., 224.))),
                events,
                focused: true,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    canvas.show(
                        ui,
                        Palette::new(false, "Mask"),
                        &texture,
                        (200, 100),
                        &mut editor,
                        Mode::Edit,
                    );
                });
            });
        };
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let (a, b) = (pos2(32., 42.), pos2(132., 102.));
        render(Vec::new());
        render(vec![Event::PointerMoved(a), button(a, true)]);
        render(vec![Event::PointerMoved(b)]);
        render(vec![button(b, false)]);
        assert_eq!(
            editor.marks(),
            &[Mark::new(
                Kind::Manual,
                PixelRect {
                    left: 10,
                    top: 15,
                    right: 60,
                    bottom: 45,
                }
            )]
        );
        editor.undo();
        assert!(editor.marks().is_empty());
        assert!(!editor.can_undo());
    }

    #[test]
    fn reversed_drag_over_zoomed_and_scrolled_preview_rounds_out_and_clips() {
        let view = View {
            rect: Rect::from_min_size(pos2(-130., 60.), vec2(400., 200.)),
            size: (1000, 500),
        };
        let start = view.source(pos2(239., 270.));
        let r = Drag::Add { start }
            .at(view.source(pos2(11., 80.)), view.size)
            .unwrap();
        assert_eq!(
            r,
            PixelRect {
                left: 352,
                top: 50,
                right: 923,
                bottom: 500
            }
        );
        assert!(view.screen(r).contains(pos2(11., 80.)));
        assert!(bounds(start, start, view.size).is_none());
    }

    #[test]
    fn moving_keeps_size_and_resizing_fixes_the_opposite_corner() {
        let size = (500, 300);
        let view = View {
            rect: Rect::from_min_size(pos2(50., 50.), vec2(500., 300.)),
            size,
        };
        let rect = PixelRect {
            left: 10,
            top: 10,
            right: 100,
            bottom: 60,
        };
        let editor = Editor::new(vec![Mark::new(Kind::Email, rect)]);
        let resize = Drag::begin(view, &editor, pos2(61., 62.), false);
        let result = resize.at(pos2(3., 2.), size).unwrap();
        assert_eq!(
            result,
            PixelRect {
                left: 2,
                top: 0,
                ..rect
            }
        );
        let shift = Drag::begin(view, &editor, pos2(85., 85.), false);
        let moved = shift.at(pos2(500., 300.), size).unwrap();
        assert_eq!(
            (moved.right, moved.bottom, moved.width(), moved.height()),
            (500, 300, 90, 50)
        );
        assert!(
            Drag::begin(view, &editor, pos2(85., 85.), true)
                .index()
                .is_none()
        );
    }
}
