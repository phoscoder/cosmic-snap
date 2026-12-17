//! The editor application: region selection phase and in-place annotation phase.
#![allow(unused_imports)]
use crate::notify;
use crate::raster::{blur, contrast, render};
use crate::shapes::{arrow_segments, ellipse_points, Shape, Tool, HIGHLIGHT_ALPHA};
use crate::system::{default_file_name, png_bytes, save_dir, wl_copy};
use crate::ui::{dark_frame, icon_btn, sep, Icon, ACCENT, PALETTE, PANEL};
use ab_glyph::FontArc;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use image::RgbaImage;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{Receiver, TryRecvError};

pub(crate) enum Phase {
    Select { start: Option<Pos2>, cur: Option<Pos2> },
    Edit,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Handle {
    NW, N, NE, W, E, SW, S, SE, Move,
}

impl Handle {
    fn has_w(self) -> bool { matches!(self, Handle::NW | Handle::W | Handle::SW) }
    fn has_e(self) -> bool { matches!(self, Handle::NE | Handle::E | Handle::SE) }
    fn has_n(self) -> bool { matches!(self, Handle::NW | Handle::N | Handle::NE) }
    fn has_s(self) -> bool { matches!(self, Handle::SW | Handle::S | Handle::SE) }
    fn cursor(self) -> egui::CursorIcon {
        match self {
            Handle::NW | Handle::SE => egui::CursorIcon::ResizeNwSe,
            Handle::NE | Handle::SW => egui::CursorIcon::ResizeNeSw,
            Handle::N | Handle::S => egui::CursorIcon::ResizeVertical,
            Handle::E | Handle::W => egui::CursorIcon::ResizeHorizontal,
            Handle::Move => egui::CursorIcon::Grabbing,
        }
    }
}

/// Clamp that never panics when the range is inverted.
fn cl(v: f32, lo: f32, hi: f32) -> f32 {
    v.max(lo).min(hi.max(lo))
}

/// New selection after dragging `h` by `d` image pixels, kept inside the frame and at least 8px big.
fn resized(h: Handle, start: Rect, d: Vec2, iw: f32, ih: f32) -> Rect {
    const MIN: f32 = 8.0;
    let (mut l, mut t, mut r, mut b) = (start.min.x, start.min.y, start.max.x, start.max.y);
    if h == Handle::Move {
        let (w, hh) = (r - l, b - t);
        l = cl(l + d.x, 0.0, iw - w);
        t = cl(t + d.y, 0.0, ih - hh);
        r = l + w;
        b = t + hh;
    } else {
        if h.has_w() { l = cl(l + d.x, 0.0, r - MIN); }
        if h.has_e() { r = cl(r + d.x, l + MIN, iw); }
        if h.has_n() { t = cl(t + d.y, 0.0, b - MIN); }
        if h.has_s() { b = cl(b + d.y, t + MIN, ih); }
    }
    Rect::from_min_max(Pos2::new(l.round(), t.round()), Pos2::new(r.round(), b.round()))
}

/// An in-progress move/resize of a shape with the pointer tool.
struct ObjDrag {
    handle: Handle,
    start_bounds: Rect, // shape bounds at drag start (crop px)
    start_ptr: Pos2,    // pointer at drag start (crop px)
    original: Shape,
    before: Vec<Shape>, // undo snapshot, committed only if the drag changed something
}

/// Selection rect after dragging handle `h` of `r` by `d`; edges may cross over (the rect is normalised).
fn drag_rect(h: Handle, r: Rect, d: Vec2) -> Rect {
    if h == Handle::Move {
        return r.translate(d);
    }
    let (mut l, mut t, mut rr, mut b) = (r.min.x, r.min.y, r.max.x, r.max.y);
    if h.has_w() { l += d.x; }
    if h.has_e() { rr += d.x; }
    if h.has_n() { t += d.y; }
    if h.has_s() { b += d.y; }
    Rect::from_two_pos(Pos2::new(l, t), Pos2::new(rr, b))
}

/// The 8 resize handles of a screen-space rect.
fn handle_points(r: Rect) -> [(Handle, Pos2); 8] {
    [
        (Handle::NW, r.left_top()), (Handle::N, r.center_top()), (Handle::NE, r.right_top()),
        (Handle::W, r.left_center()), (Handle::E, r.right_center()),
        (Handle::SW, r.left_bottom()), (Handle::S, r.center_bottom()), (Handle::SE, r.right_bottom()),
    ]
}

pub(crate) struct App {
    resize_drag: Option<(Handle, Rect, Pos2)>, // handle, selection at drag start, pointer at drag start (image px)
    full: RgbaImage,
    tex: egui::TextureHandle,
    blur_tex: Option<egui::TextureHandle>, // blurred copy of `full`, built on first redact
    base: RgbaImage,
    sel: Rect, // selection, in full-image pixels
    shapes: Vec<Shape>,
    history: Vec<Vec<Shape>>, // undo snapshots of `shapes`
    future: Vec<Vec<Shape>>,  // redo snapshots
    selected: Option<usize>,  // shape picked with the pointer tool
    obj_drag: Option<ObjDrag>,
    draft: Option<Shape>,
    tool: Tool,
    color: Color32,
    width: f32,
    text_edit: Option<(Pos2, String, bool)>,
    backdrop: bool,
    font: Option<FontArc>,
    status: String,
    phase: Phase,
    color_open: bool,
    fill: Option<Color32>, // fill for new rectangles and ellipses
    fill_pick: Color32,    // last fill colour, restored when fill is toggled back on
    fill_open: bool,
    help: bool,
    /// Open save dialog: its answer, and the image as it was when Save was clicked.
    saving: Option<(Receiver<Option<PathBuf>>, RgbaImage)>,
}

impl App {
    pub(crate) fn new(cc: &eframe::CreationContext<'_>, full: RgbaImage, font_bytes: Option<Vec<u8>>, select: bool) -> Self {
        let mut font = None;
        if let Some(bytes) = font_bytes {
            if let Ok(f) = FontArc::try_from_vec(bytes.clone()) {
                font = Some(f);
                let mut defs = egui::FontDefinitions::default();
                defs.font_data.insert("snap".into(), egui::FontData::from_owned(bytes));
                defs.families.get_mut(&egui::FontFamily::Proportional).unwrap().insert(0, "snap".into());
                cc.egui_ctx.set_fonts(defs);
            }
        }
        let (w, h) = (full.width(), full.height());
        let ci = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], full.as_raw());
        let tex = cc.egui_ctx.load_texture("shot", ci, egui::TextureOptions::LINEAR);
        Self {
            base: full.clone(),
            full,
            tex,
            blur_tex: None,
            sel: Rect::from_min_size(Pos2::ZERO, Vec2::new(w as f32, h as f32)),
            shapes: vec![],
            history: vec![],
            future: vec![],
            selected: None,
            obj_drag: None,
            draft: None,
            tool: Tool::Arrow,
            color: PALETTE[0],
            width: 4.0,
            text_edit: None,
            backdrop: false,
            font,
            status: if select { "Drag to select an area · click for full screen".into() } else { "Area selected · pick a tool".into() },
            phase: if select { Phase::Select { start: None, cur: None } } else { Phase::Edit },
            color_open: false,
            fill: None,
            fill_pick: PALETTE[0],
            fill_open: false,
            resize_drag: None,
            help: true,
            saving: None,
        }
    }

    /// Where the full frame sits on screen, and its screen-pixels-per-image-pixel scale.
    fn geometry(&self, ctx: &egui::Context) -> (Rect, f32) {
        let avail = ctx.screen_rect();
        let (iw, ih) = (self.full.width() as f32, self.full.height() as f32);
        let s = (avail.width() / iw).min(avail.height() / ih);
        (Rect::from_center_size(avail.center(), Vec2::new(iw * s, ih * s)), s)
    }

    fn select_ui(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            std::process::exit(0);
        }
        let (fit, s) = self.geometry(ctx);
        let (iw, ih) = (self.full.width() as f32, self.full.height() as f32);
        let mut finish: Option<Rect> = None;
        if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
            finish = Some(Rect::from_min_max(Pos2::ZERO, Pos2::new(iw, ih)));
        }
        egui::CentralPanel::default().frame(egui::Frame::none().fill(Color32::BLACK)).show(ctx, |ui| {
            let resp = ui.allocate_rect(fit, Sense::click_and_drag());
            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
            let painter = ui.painter_at(fit);
            painter.image(self.tex.id(), fit, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            let to_img = |p: Pos2| Pos2::new(((p.x - fit.min.x) / s).clamp(0.0, iw), ((p.y - fit.min.y) / s).clamp(0.0, ih));
            let dim = Color32::from_black_alpha(150);
            let hover = ctx.input(|i| i.pointer.hover_pos());

            let Phase::Select { start, cur } = &mut self.phase else { return };
            if resp.drag_started() {
                *start = ctx.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos());
            }
            if resp.dragged() {
                *cur = resp.interact_pointer_pos();
            }
            let sel = match (*start, *cur) {
                (Some(a), Some(b)) => Some(Rect::from_two_pos(a, b).intersect(fit)),
                _ => None,
            };
            if resp.drag_stopped() {
                if let Some(r) = sel {
                    let (a, b) = (to_img(r.min), to_img(r.max));
                    if (b.x - a.x) > 4.0 && (b.y - a.y) > 4.0 {
                        finish = Some(Rect::from_min_max(a, b));
                    }
                }
                *start = None;
                *cur = None;
                if finish.is_none() {
                    finish = Some(Rect::from_min_max(Pos2::ZERO, Pos2::new(iw, ih)));
                }
            } else if resp.clicked() {
                finish = Some(Rect::from_min_max(Pos2::ZERO, Pos2::new(iw, ih)));
            }

            let pill = |painter: &egui::Painter, at: Pos2, text: String| {
                let g = painter.layout_no_wrap(text, FontId::proportional(13.0), Color32::from_gray(235));
                let bg = Rect::from_min_size(at, g.size() + Vec2::new(16.0, 8.0));
                painter.rect_filled(bg, 7.0, Color32::from_black_alpha(215));
                painter.galley(bg.min + Vec2::new(8.0, 4.0), g, Color32::WHITE);
            };
            match sel {
                Some(r) => {
                    painter.rect_filled(Rect::from_min_max(fit.min, Pos2::new(fit.max.x, r.min.y)), 0.0, dim);
                    painter.rect_filled(Rect::from_min_max(Pos2::new(fit.min.x, r.max.y), fit.max), 0.0, dim);
                    painter.rect_filled(Rect::from_min_max(Pos2::new(fit.min.x, r.min.y), Pos2::new(r.min.x, r.max.y)), 0.0, dim);
                    painter.rect_filled(Rect::from_min_max(Pos2::new(r.max.x, r.min.y), Pos2::new(fit.max.x, r.max.y)), 0.0, dim);
                    painter.rect_stroke(r, 0.0, Stroke::new(1.5_f32, Color32::WHITE));
                    let (a, b) = (to_img(r.min), to_img(r.max));
                    let label = format!("{} × {}", (b.x - a.x).round() as i32, (b.y - a.y).round() as i32);
                    pill(&painter, Pos2::new(r.min.x, (r.min.y - 30.0).max(fit.min.y + 4.0)), label);
                }
                None => {
                    painter.rect_filled(fit, 0.0, dim);
                    if let Some(h) = hover {
                        let guide = Stroke::new(1.0_f32, Color32::from_white_alpha(110));
                        painter.line_segment([Pos2::new(fit.min.x, h.y), Pos2::new(fit.max.x, h.y)], guide);
                        painter.line_segment([Pos2::new(h.x, fit.min.y), Pos2::new(h.x, fit.max.y)], guide);
                        let p = to_img(h);
                        pill(&painter, h + Vec2::new(14.0, 14.0), format!("{}, {}", p.x as i32, p.y as i32));
                    }
                    let msg = "Drag to select an area · Click for full screen · Esc to cancel";
                    let g = painter.layout_no_wrap(msg.into(), FontId::proportional(14.0), Color32::from_gray(235));
                    let at = Pos2::new(fit.center().x - g.size().x / 2.0 - 10.0, fit.max.y - 46.0);
                    pill(&painter, at, msg.into());
                }
            }
        });
        if let Some(r) = finish {
            self.finish_select(r);
        }
    }

    fn set_tool(&mut self, t: Tool) {
        self.tool = t;
        if t != Tool::Pointer {
            self.selected = None;
        } else {
            self.status = "Click a shape to select it · drag to move · drag handles to resize · Del to delete".into();
        }
        if t == Tool::Resize {
            self.status = "Drag a handle to resize the region · drag inside to move it".into();
        }
    }

    /// Change the selected region. Annotations stay put on screen, so shift them into the new crop space.
    fn set_sel(&mut self, new: Rect) {
        let shift = self.sel.min - new.min;
        let snapshots = self.history.iter_mut().chain(self.future.iter_mut()).flatten();
        for s in self.shapes.iter_mut().chain(snapshots) {
            s.translate(shift);
        }
        if let Some(d) = self.draft.as_mut() {
            d.translate(shift);
        }
        let (x, y) = (new.min.x as u32, new.min.y as u32);
        let (w, h) = (new.width() as u32, new.height() as u32);
        self.base = image::imageops::crop_imm(&self.full, x, y, w, h).to_image();
        self.sel = new;
    }

    fn finish_select(&mut self, r: Rect) {
        let (fw, fh) = (self.full.width(), self.full.height());
        let x = (r.min.x.round() as u32).min(fw - 1);
        let y = (r.min.y.round() as u32).min(fh - 1);
        let w = (r.width().round() as u32).clamp(1, fw - x);
        let h = (r.height().round() as u32).clamp(1, fh - y);
        self.base = image::imageops::crop_imm(&self.full, x, y, w, h).to_image();
        self.sel = Rect::from_min_size(Pos2::new(x as f32, y as f32), Vec2::new(w as f32, h as f32));
        self.phase = Phase::Edit;
        self.status = "Area selected · pick a tool and draw".into();
    }

    fn output(&self) -> RgbaImage {
        render(&self.base, &self.shapes, self.font.as_ref(), self.backdrop)
    }

    fn do_copy(&mut self) -> bool {
        let out = self.output();
        let (w, h) = out.dimensions();
        match wl_copy(&png_bytes(&out), "image/png") {
            Ok(_) => {
                self.status = "Copied to clipboard".into();
                notify::info("Copied to clipboard", &format!("{w} × {h} screenshot, ready to paste"));
                true
            }
            Err(e) => {
                self.status = format!("Copy failed: {e}");
                notify::error("Copy failed", &e);
                false
            }
        }
    }

    /// Open the save dialog on a worker thread so the editor keeps drawing while it is up.
    fn do_save(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if self.saving.is_some() {
            return;
        }
        let dialog = rfd::FileDialog::new()
            .set_title("Save screenshot")
            .add_filter("PNG image", &["png"])
            .set_directory(save_dir())
            .set_file_name(default_file_name())
            .set_parent(frame);
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(dialog.save_file());
            ctx.request_repaint();
        });
        self.saving = Some((rx, self.output()));
        self.status = "Choose where to save…".into();
    }

    /// Write the image once the save dialog has answered.
    fn poll_save(&mut self) {
        let Some((rx, _)) = &self.saving else { return };
        let answer = match rx.try_recv() {
            Ok(a) => a,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => None,
        };
        let (_, img) = self.saving.take().unwrap();
        let Some(mut p) = answer else {
            self.status = "Save cancelled".into();
            return;
        };
        if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")) {
            p.as_mut_os_string().push(".png");
        }
        self.status = match img.save(&p) {
            Ok(_) => {
                notify::saved(&p);
                format!("Saved {}", p.display())
            }
            Err(e) => {
                notify::error("Save failed", &e.to_string());
                format!("Save failed: {e}")
            }
        };
    }

    fn do_ocr(&mut self) {
        let tmp = std::env::temp_dir().join("cosmic-snap-ocr.png");
        if self.base.save(&tmp).is_err() {
            self.status = "OCR: could not write temp file".into();
            notify::error("Text recognition failed", "Could not write a temporary image");
            return;
        }
        match Command::new("tesseract").arg(&tmp).arg("stdout").output() {
            Ok(o) if o.status.success() => {
                let text = String::from_utf8_lossy(&o.stdout).trim().to_string();
                if text.is_empty() {
                    self.status = "OCR: no text found".into();
                    notify::info("No text found", "Nothing was recognised in the selection");
                } else {
                    let _ = wl_copy(text.as_bytes(), "text/plain");
                    let n = text.chars().count();
                    self.status = format!("OCR: copied {n} characters");
                    notify::info("Text copied", &format!("{n} characters from the selection"));
                }
            }
            Ok(o) => {
                let err = String::from_utf8_lossy(&o.stderr);
                let line = err.lines().find(|l| !l.trim().is_empty()).unwrap_or("unknown error");
                self.status = format!("OCR failed: {line}");
                notify::error("Text recognition failed", line);
            }
            Err(_) => {
                self.status = "OCR failed: tesseract not found".into();
                notify::error("Text recognition failed", "tesseract is not installed");
            }
        }
    }

    fn undo(&mut self) {
        if let Some(prev) = self.history.pop() {
            self.future.push(std::mem::replace(&mut self.shapes, prev));
            self.selected = None;
        }
    }

    fn redo(&mut self) {
        if let Some(next) = self.future.pop() {
            self.history.push(std::mem::replace(&mut self.shapes, next));
            self.selected = None;
        }
    }

    /// Record `before` as an undo step (call after changing `shapes`).
    fn commit(&mut self, before: Vec<Shape>) {
        self.history.push(before);
        self.future.clear();
    }

    fn push(&mut self, s: Shape) {
        let before = self.shapes.clone();
        self.shapes.push(s);
        self.commit(before);
    }

    /// Set the fill for new shapes, and for the selected rectangle/ellipse if there is one.
    fn set_fill(&mut self, fill: Option<Color32>) {
        self.fill = fill;
        if let Some(c) = fill {
            self.fill_pick = c;
        }
        self.status = if fill.is_some() { "Fill on · rectangles and ellipses are filled".into() } else { "Fill off".into() };
        let Some(i) = self.selected else { return };
        let before = self.shapes.clone();
        if let Some(Shape::Rect { f, .. } | Shape::Ellipse { f, .. }) = self.shapes.get_mut(i) {
            if *f != fill {
                *f = fill;
                self.commit(before);
            }
        }
    }

    fn delete_selected(&mut self) {
        if let Some(i) = self.selected.take() {
            if i < self.shapes.len() {
                let before = self.shapes.clone();
                self.shapes.remove(i);
                self.commit(before);
            }
        }
    }

    /// Next number for the marker tool: one past the highest marker on the canvas.
    fn next_marker(&self) -> u32 {
        self.shapes.iter().filter_map(|s| if let Shape::Marker { n, .. } = s { Some(*n) } else { None }).max().unwrap_or(0) + 1
    }

    fn text_w(&self) -> impl Fn(&str, f32) -> f32 + '_ {
        move |s: &str, size: f32| match &self.font {
            Some(f) => crate::raster::text_width(f, size, s),
            None => s.chars().count() as f32 * size * 0.55,
        }
    }

    /// Topmost shape under `p` (crop px); `slack` is the pick tolerance in crop px.
    fn pick(&self, p: Pos2, slack: f32) -> Option<usize> {
        let tw = self.text_w();
        self.shapes.iter().rposition(|s| s.hit(p, slack, &tw))
    }

    fn make_draft(&self, p: Pos2) -> Option<Shape> {
        let (c, w) = (self.color, self.width);
        Some(match self.tool {
            Tool::Arrow => Shape::Arrow { a: p, b: p, c, w },
            Tool::Line => Shape::Line { a: p, b: p, c, w },
            Tool::Rect => Shape::Rect { a: p, b: p, c, w, f: self.fill },
            Tool::Ellipse => Shape::Ellipse { a: p, b: p, c, w, f: self.fill },
            Tool::Free => Shape::Free { pts: vec![p], c, w },
            Tool::Highlight => Shape::Highlight { pts: vec![p], c, w: w * 4.0 + 8.0 },
            Tool::Redact => Shape::Redact { a: p, b: p },
            Tool::Marker | Tool::Text | Tool::Resize | Tool::Pointer => return None,
        })
    }

    fn paint_shape(&self, painter: &egui::Painter, s: &Shape, origin: Pos2, k: f32) {
        let tp = |p: Pos2| origin + p.to_vec2() * k;
        match s {
            Shape::Arrow { a, b, c, w } => {
                for (p, q) in arrow_segments(*a, *b, *w) {
                    painter.line_segment([tp(p), tp(q)], Stroke::new(w * k, *c));
                }
            }
            Shape::Line { a, b, c, w } => {
                painter.line_segment([tp(*a), tp(*b)], Stroke::new(w * k, *c));
                painter.circle_filled(tp(*a), w * k / 2.0, *c);
                painter.circle_filled(tp(*b), w * k / 2.0, *c);
            }
            Shape::Rect { a, b, c, w, f } => {
                if let Some(f) = f {
                    painter.rect_filled(Rect::from_two_pos(tp(*a), tp(*b)), 0.0, *f);
                }
                painter.rect_stroke(Rect::from_two_pos(tp(*a), tp(*b)), 0.0, Stroke::new(w * k, *c));
            }
            Shape::Ellipse { a, b, c, w, f } => {
                let pts: Vec<_> = ellipse_points(*a, *b).into_iter().map(tp).collect();
                if let Some(f) = f {
                    painter.add(egui::Shape::convex_polygon(pts[..pts.len() - 1].to_vec(), *f, Stroke::NONE));
                }
                painter.add(egui::Shape::line(pts, Stroke::new(w * k, *c)));
            }
            Shape::Free { pts, c, w } => {
                let pts: Vec<_> = pts.iter().map(|p| tp(*p)).collect();
                if pts.len() > 1 {
                    painter.add(egui::Shape::line(pts, Stroke::new(w * k, *c)));
                }
            }
            Shape::Highlight { pts, c, w } => {
                let col = Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (HIGHLIGHT_ALPHA * 255.0) as u8);
                let pts: Vec<_> = pts.iter().map(|p| tp(*p)).collect();
                if pts.len() > 1 {
                    painter.add(egui::Shape::line(pts, Stroke::new(w * k, col)));
                }
            }
            Shape::Redact { a, b } => {
                let r = Rect::from_two_pos(*a, *b);
                let screen = Rect::from_two_pos(tp(r.min), tp(r.max));
                match &self.blur_tex {
                    Some(t) => {
                        // the blurred texture covers the full frame; map the crop-space rect into it
                        let size = Vec2::new(self.full.width() as f32, self.full.height() as f32);
                        let o = self.sel.min.to_vec2();
                        let uv = Rect::from_min_max(((r.min + o).to_vec2() / size).to_pos2(), ((r.max + o).to_vec2() / size).to_pos2());
                        painter.image(t.id(), screen, uv, Color32::WHITE);
                    }
                    None => {
                        painter.rect_filled(screen, 0.0, Color32::from_gray(128));
                    }
                }
            }
            Shape::Marker { p, n, c, r } => {
                painter.circle_filled(tp(*p), r * k, *c);
                painter.text(tp(*p), Align2::CENTER_CENTER, n.to_string(), FontId::proportional(r * 1.35 * k), contrast(*c));
            }
            Shape::Text { p, s, c, size } => {
                painter.text(tp(*p), Align2::LEFT_TOP, s, FontId::proportional(*size * k), *c);
            }
        }
    }

    fn edit_ui(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let (fit, s) = self.geometry(ctx);
        let sel_s = Rect::from_min_size(fit.min + self.sel.min.to_vec2() * s, self.sel.size() * s);
        let (cw, ch) = (self.base.width() as f32, self.base.height() as f32);
        let editing = self.text_edit.is_some();
        let screen = ctx.screen_rect();

        // ── keyboard ──
        let (mut copy, mut save, mut undo, mut redo, mut ocr, mut delete) = (false, false, false, false, false, false);
        let mut toggle_fill = false;
        if !editing {
            ctx.input(|i| {
                let cmd = i.modifiers.command;
                if i.events.iter().any(|e| matches!(e, egui::Event::Copy)) { copy = true; }
                if cmd && i.key_pressed(egui::Key::Z) { if i.modifiers.shift { redo = true } else { undo = true } }
                if cmd && i.key_pressed(egui::Key::Y) { redo = true; }
                if cmd && i.key_pressed(egui::Key::S) { save = true; }
                if i.key_pressed(egui::Key::Escape) {
                    if self.selected.is_some() { self.selected = None; } else { std::process::exit(0); }
                }
                if i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace) { delete = true; }
                if !cmd {
                    for (k, t) in [
                        (egui::Key::P, Tool::Pointer), (egui::Key::A, Tool::Arrow), (egui::Key::L, Tool::Line), (egui::Key::R, Tool::Rect), (egui::Key::E, Tool::Ellipse),
                        (egui::Key::F, Tool::Free), (egui::Key::H, Tool::Highlight), (egui::Key::D, Tool::Redact),
                        (egui::Key::C, Tool::Marker), (egui::Key::T, Tool::Text), (egui::Key::V, Tool::Resize),
                    ] {
                        if i.key_pressed(k) { self.set_tool(t); }
                    }
                    for (n, k) in [
                        egui::Key::Num1, egui::Key::Num2, egui::Key::Num3, egui::Key::Num4,
                        egui::Key::Num5, egui::Key::Num6, egui::Key::Num7, egui::Key::Num8,
                    ].iter().enumerate() {
                        if i.key_pressed(*k) { self.color = PALETTE[n]; }
                    }
                    if i.key_pressed(egui::Key::O) { ocr = true; }
                    if i.key_pressed(egui::Key::G) { toggle_fill = true; }
                    if i.key_pressed(egui::Key::B) { self.backdrop = !self.backdrop; }
                    if i.key_pressed(egui::Key::F1) { self.help = !self.help; }
                }
            });
        }

        if self.blur_tex.is_none() && (self.tool == Tool::Redact || self.shapes.iter().any(|s| matches!(s, Shape::Redact { .. }))) {
            let b = blur(&self.full);
            let ci = egui::ColorImage::from_rgba_unmultiplied([b.width() as usize, b.height() as usize], b.as_raw());
            self.blur_tex = Some(ctx.load_texture("blur", ci, egui::TextureOptions::LINEAR));
        }

        // ── canvas ──
        let mut pending_sel: Option<Rect> = None;
        egui::CentralPanel::default().frame(egui::Frame::none().fill(Color32::BLACK)).show(ctx, |ui| {
            let full_painter = ui.painter_at(fit);
            full_painter.image(self.tex.id(), fit, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            let dim = Color32::from_black_alpha(150);
            full_painter.rect_filled(Rect::from_min_max(fit.min, Pos2::new(fit.max.x, sel_s.min.y)), 0.0, dim);
            full_painter.rect_filled(Rect::from_min_max(Pos2::new(fit.min.x, sel_s.max.y), fit.max), 0.0, dim);
            full_painter.rect_filled(Rect::from_min_max(Pos2::new(fit.min.x, sel_s.min.y), Pos2::new(sel_s.min.x, sel_s.max.y)), 0.0, dim);
            full_painter.rect_filled(Rect::from_min_max(Pos2::new(sel_s.max.x, sel_s.min.y), Pos2::new(fit.max.x, sel_s.max.y)), 0.0, dim);

            let resp = ui.allocate_rect(sel_s, Sense::click_and_drag());
            ctx.set_cursor_icon(if resp.hovered() {
                if self.tool == Tool::Text { egui::CursorIcon::Text } else { egui::CursorIcon::Crosshair }
            } else {
                egui::CursorIcon::Default
            });
            if resp.hovered() {
                let d = ctx.input(|i| i.raw_scroll_delta.y);
                if d != 0.0 {
                    self.width = (self.width + d.signum()).clamp(1.0, 24.0);
                    self.status = format!("Size {}", self.width as i32);
                }
            }
            let to_crop = |p: Pos2| Pos2::new(((p.x - sel_s.min.x) / s).clamp(0.0, cw), ((p.y - sel_s.min.y) / s).clamp(0.0, ch));

            // egui reports a drag only after the pointer has moved a few px, so start shapes where the button went down
            let press = ctx.input(|i| i.pointer.press_origin());

            if !editing && self.tool == Tool::Pointer {
                let tw = self.text_w();
                let sel_bounds = self.selected.and_then(|i| self.shapes.get(i)).map(|sh| sh.bounds(&tw));
                drop(tw);
                let to_screen = |r: Rect| Rect::from_min_max(sel_s.min + r.min.to_vec2() * s, sel_s.min + r.max.to_vec2() * s);
                // handle under a screen point, for the selected shape
                let handle_at = |pt: Pos2| -> Option<Handle> {
                    let b = to_screen(sel_bounds?.expand(4.0 / s));
                    handle_points(b).into_iter().find(|(_, hp)| (*hp - pt).length() <= 9.0).map(|(h, _)| h)
                };
                let hover = ctx.input(|i| i.pointer.hover_pos());
                if resp.drag_started() {
                    if let Some(p0) = press.or(resp.interact_pointer_pos()) {
                        let c0 = to_crop(p0);
                        let handle = handle_at(p0).or_else(|| {
                            // dragging inside the current selection moves it; otherwise pick what's under the pointer
                            if sel_bounds.is_some_and(|b| b.expand(4.0 / s).contains(c0)) {
                                return Some(Handle::Move);
                            }
                            self.selected = self.pick(c0, 6.0 / s);
                            self.selected.map(|_| Handle::Move)
                        });
                        if let (Some(h), Some(i)) = (handle, self.selected) {
                            let tw = self.text_w();
                            let start_bounds = self.shapes[i].bounds(&tw);
                            drop(tw);
                            self.obj_drag = Some(ObjDrag { handle: h, start_bounds, start_ptr: c0, original: self.shapes[i].clone(), before: self.shapes.clone() });
                        }
                    }
                }
                if let (Some(d), Some(i), Some(p)) = (&self.obj_drag, self.selected, resp.interact_pointer_pos()) {
                    if resp.dragged() && i < self.shapes.len() {
                        let p = Pos2::new((p.x - sel_s.min.x) / s, (p.y - sel_s.min.y) / s); // unclamped
                        let to = drag_rect(d.handle, d.start_bounds, p - d.start_ptr);
                        let mut sh = d.original.clone();
                        if d.handle == Handle::Move {
                            sh.translate(p - d.start_ptr);
                        } else {
                            sh.transform(d.start_bounds, to);
                        }
                        self.shapes[i] = sh;
                        ctx.set_cursor_icon(d.handle.cursor());
                    }
                }
                if resp.drag_stopped() {
                    if let Some(d) = self.obj_drag.take() {
                        if d.before.len() == self.shapes.len() && self.selected.is_some_and(|i| !same_shape(&d.before[i], &self.shapes[i])) {
                            self.commit(d.before);
                        }
                    }
                }
                if resp.clicked() {
                    self.color_open = false;
                    self.fill_open = false;
                    self.selected = resp.interact_pointer_pos().and_then(|p| self.pick(to_crop(p), 6.0 / s));
                }
                if self.obj_drag.is_none() {
                    if let Some(h) = hover.and_then(handle_at) {
                        ctx.set_cursor_icon(h.cursor());
                    } else if hover.is_some_and(|hp| sel_s.contains(hp) && self.pick(to_crop(hp), 6.0 / s).is_some()) {
                        ctx.set_cursor_icon(egui::CursorIcon::Grab);
                    } else if resp.hovered() {
                        ctx.set_cursor_icon(egui::CursorIcon::Default);
                    }
                }
            }

            if !editing && self.tool != Tool::Resize && self.tool != Tool::Pointer {
                if resp.drag_started() {
                    if let Some(p) = press.or(resp.interact_pointer_pos()) {
                        self.draft = self.make_draft(to_crop(p));
                    }
                }
                if resp.dragged() {
                    if let (Some(p), Some(d)) = (resp.interact_pointer_pos(), self.draft.as_mut()) {
                        let p = to_crop(p);
                        match d {
                            Shape::Line { a, b, .. } if ctx.input(|i| i.modifiers.shift) => {
                                // snap to the nearest 45° direction
                                let d = p - *a;
                                let ang = (d.y.atan2(d.x) / std::f32::consts::FRAC_PI_4).round() * std::f32::consts::FRAC_PI_4;
                                *b = *a + Vec2::angled(ang) * d.length();
                            }
                            Shape::Arrow { b, .. } | Shape::Line { b, .. } | Shape::Rect { b, .. } | Shape::Ellipse { b, .. } | Shape::Redact { b, .. } => *b = p,
                            Shape::Free { pts, .. } | Shape::Highlight { pts, .. } => {
                                if pts.last().map_or(true, |l| (*l - p).length() > 1.0) {
                                    pts.push(p);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                if resp.drag_stopped() {
                    if let Some(d) = self.draft.take() {
                        self.push(d);
                    }
                }
                if resp.clicked() {
                    self.color_open = false;
                    self.fill_open = false;
                    if let Some(p) = resp.interact_pointer_pos() {
                        let p = to_crop(p);
                        match self.tool {
                            Tool::Marker => {
                                let (c, r, n) = (self.color, 12.0 + self.width * 1.5, self.next_marker());
                                self.push(Shape::Marker { p, n, c, r });
                            }
                            Tool::Text => self.text_edit = Some((p, String::new(), true)),
                            _ => {}
                        }
                    }
                }
            }

            // ── resize tool: 8 handles on the edges/corners, drag inside to move ──
            if self.tool == Tool::Resize && !editing {
                let (iw, ih) = (self.full.width() as f32, self.full.height() as f32);
                let to_full = |p: Pos2| Pos2::new((p.x - fit.min.x) / s, (p.y - fit.min.y) / s);
                let pts = [
                    (Handle::NW, sel_s.left_top()), (Handle::N, sel_s.center_top()), (Handle::NE, sel_s.right_top()),
                    (Handle::W, sel_s.left_center()), (Handle::E, sel_s.right_center()),
                    (Handle::SW, sel_s.left_bottom()), (Handle::S, sel_s.center_bottom()), (Handle::SE, sel_s.right_bottom()),
                ];
                let mut started: Option<Handle> = None;
                let mut hovered: Option<Handle> = None;
                for (h, pt) in pts {
                    let r = ui.interact(Rect::from_center_size(pt, Vec2::splat(20.0)), egui::Id::new(("resize-handle", h as u8)), Sense::drag());
                    if r.hovered() { hovered = Some(h); }
                    if r.drag_started() { started = Some(h); }
                    ui.painter().rect_filled(Rect::from_center_size(pt, Vec2::splat(11.0)), 2.5, Color32::WHITE);
                    ui.painter().rect_stroke(Rect::from_center_size(pt, Vec2::splat(11.0)), 2.5, Stroke::new(1.5_f32, ACCENT));
                }
                if started.is_none() && resp.drag_started() {
                    started = Some(Handle::Move);
                }
                if let Some(h) = started {
                    if let Some(p) = press.or(ctx.input(|i| i.pointer.interact_pos())) {
                        self.resize_drag = Some((h, self.sel, to_full(p)));
                    }
                }
                if let Some((h, start_sel, start_ptr)) = self.resize_drag {
                    if ctx.input(|i| i.pointer.primary_down()) {
                        if let Some(p) = ctx.input(|i| i.pointer.interact_pos()) {
                            let new = resized(h, start_sel, to_full(p) - start_ptr, iw, ih);
                            if new != self.sel {
                                pending_sel = Some(new);
                            }
                        }
                        ctx.set_cursor_icon(h.cursor());
                        let label = format!("{} × {}", self.sel.width() as i32, self.sel.height() as i32);
                        let g = ui.painter().layout_no_wrap(label, FontId::proportional(13.0), Color32::from_gray(235));
                        let bg = Rect::from_min_size(Pos2::new(sel_s.min.x, (sel_s.min.y - 30.0).max(fit.min.y + 4.0)), g.size() + Vec2::new(16.0, 8.0));
                        ui.painter().rect_filled(bg, 7.0, Color32::from_black_alpha(215));
                        ui.painter().galley(bg.min + Vec2::new(8.0, 4.0), g, Color32::WHITE);
                    } else {
                        self.resize_drag = None;
                    }
                } else if let Some(h) = hovered {
                    ctx.set_cursor_icon(match h {
                        Handle::NW | Handle::SE => egui::CursorIcon::ResizeNwSe,
                        Handle::NE | Handle::SW => egui::CursorIcon::ResizeNeSw,
                        Handle::N | Handle::S => egui::CursorIcon::ResizeVertical,
                        _ => egui::CursorIcon::ResizeHorizontal,
                    });
                } else if resp.hovered() {
                    ctx.set_cursor_icon(egui::CursorIcon::Grab);
                }
            }

            let cp = ui.painter_at(sel_s);
            for sh in &self.shapes {
                self.paint_shape(&cp, sh, sel_s.min, s);
            }
            if let Some(d) = &self.draft {
                self.paint_shape(&cp, d, sel_s.min, s);
            }
            if self.tool == Tool::Pointer {
                if let Some(sh) = self.selected.and_then(|i| self.shapes.get(i)) {
                    let b = sh.bounds(&self.text_w()).expand(4.0 / s);
                    let b = Rect::from_min_max(sel_s.min + b.min.to_vec2() * s, sel_s.min + b.max.to_vec2() * s);
                    ui.painter().rect_stroke(b, 0.0, Stroke::new(1.5_f32, ACCENT));
                    for (_, pt) in handle_points(b) {
                        let hr = Rect::from_center_size(pt, Vec2::splat(9.0));
                        ui.painter().rect_filled(hr, 2.0, Color32::WHITE);
                        ui.painter().rect_stroke(hr, 2.0, Stroke::new(1.5_f32, ACCENT));
                    }
                }
            }
            ui.painter().rect_stroke(sel_s, 0.0, Stroke::new(1.0_f32, Color32::from_white_alpha(70)));
        });

        if let Some(new) = pending_sel {
            self.set_sel(new);
            ctx.request_repaint();
        }

        // ── floating toolbar ──
        let below = sel_s.max.y + 70.0 < screen.max.y;
        let above = sel_s.min.y - 70.0 > screen.min.y;
        let cx = sel_s.center().x.clamp(screen.min.x + 340.0, (screen.max.x - 340.0).max(screen.min.x + 340.0));
        let (pos, pivot) = if below {
            (Pos2::new(cx, sel_s.max.y + 10.0), Align2::CENTER_TOP)
        } else if above {
            (Pos2::new(cx, sel_s.min.y - 10.0), Align2::CENTER_BOTTOM)
        } else {
            (Pos2::new(cx, sel_s.max.y - 56.0), Align2::CENTER_TOP)
        };
        let cur_color = self.color;
        let tb = egui::Area::new(egui::Id::new("toolbar"))
            .order(egui::Order::Foreground)
            .pivot(pivot)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                dark_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::splat(3.0);
                        for (t, icon, tip) in [
                            (Tool::Pointer, Icon::Pointer, "Select, move and resize shapes (P)"),
                            (Tool::Resize, Icon::Resize, "Resize region (V)"),
                            (Tool::Arrow, Icon::Arrow, "Arrow (A)"),
                            (Tool::Line, Icon::Line, "Line (L, Shift to snap)"),
                            (Tool::Rect, Icon::Rect, "Rectangle (R)"),
                            (Tool::Ellipse, Icon::Ellipse, "Ellipse (E)"),
                            (Tool::Free, Icon::Pen, "Freehand (F)"),
                            (Tool::Highlight, Icon::Highlight, "Highlighter (H)"),
                            (Tool::Redact, Icon::Redact, "Redact (D)"),
                            (Tool::Marker, Icon::Marker, "Numbered marker (C)"),
                            (Tool::Text, Icon::Text, "Text (T)"),
                        ] {
                            if icon_btn(ui, icon, self.tool == t, tip, cur_color).clicked() {
                                self.set_tool(t);
                            }
                        }
                        sep(ui);
                        if icon_btn(ui, Icon::Color, self.color_open, "Color (1–8)", cur_color).clicked() {
                            self.color_open = !self.color_open;
                            self.fill_open = false;
                        }
                        let fill_col = self.fill.unwrap_or(Color32::TRANSPARENT);
                        if icon_btn(ui, Icon::Fill, self.fill_open, "Fill for rectangles and ellipses (G toggles)", fill_col).clicked() {
                            self.fill_open = !self.fill_open;
                            self.color_open = false;
                        }
                        sep(ui);
                        if icon_btn(ui, Icon::Ocr, false, "Copy text from image (O)", cur_color).clicked() { ocr = true; }
                        if icon_btn(ui, Icon::Backdrop, self.backdrop, "Backdrop (B)", cur_color).clicked() { self.backdrop = !self.backdrop; }
                        if icon_btn(ui, Icon::Undo, false, "Undo (Ctrl+Z)", cur_color).clicked() { undo = true; }
                        if icon_btn(ui, Icon::Redo, false, "Redo (Ctrl+Shift+Z)", cur_color).clicked() { redo = true; }
                        sep(ui);
                        if icon_btn(ui, Icon::Copy, false, "Copy (Ctrl+C)", cur_color).clicked() { copy = true; }
                        if icon_btn(ui, Icon::Save, false, "Save (Ctrl+S)", cur_color).clicked() { save = true; }
                        if icon_btn(ui, Icon::Close, false, "Close (Esc)", cur_color).clicked() { std::process::exit(0); }
                    });
                });
            });
        let tbr = tb.response.rect;

        if self.color_open {
            let (cpos, cpivot) = if below || !above {
                (Pos2::new(tbr.center().x, tbr.max.y + 8.0), Align2::CENTER_TOP)
            } else {
                (Pos2::new(tbr.center().x, tbr.min.y - 8.0), Align2::CENTER_BOTTOM)
            };
            egui::Area::new(egui::Id::new("colors")).order(egui::Order::Foreground).pivot(cpivot).fixed_pos(cpos).show(ctx, |ui| {
                dark_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::splat(7.0);
                        for c in PALETTE {
                            let (r, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
                            ui.painter().circle_filled(r.center(), 10.0, c);
                            ui.painter().circle_stroke(r.center(), 10.0, Stroke::new(1.0_f32, Color32::from_gray(90)));
                            if self.color == c {
                                ui.painter().circle_stroke(r.center(), 12.5, Stroke::new(2.0_f32, Color32::WHITE));
                            }
                            if resp.clicked() {
                                self.color = c;
                                self.color_open = false;
                                self.fill_open = false;
                            }
                        }
                        egui::color_picker::color_edit_button_srgba(ui, &mut self.color, egui::color_picker::Alpha::Opaque);
                    });
                });
            });
        }

        if self.fill_open {
            let (cpos, cpivot) = if below || !above {
                (Pos2::new(tbr.center().x, tbr.max.y + 8.0), Align2::CENTER_TOP)
            } else {
                (Pos2::new(tbr.center().x, tbr.min.y - 8.0), Align2::CENTER_BOTTOM)
            };
            let mut chosen: Option<Option<Color32>> = None;
            egui::Area::new(egui::Id::new("fills")).order(egui::Order::Foreground).pivot(cpivot).fixed_pos(cpos).show(ctx, |ui| {
                dark_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::splat(7.0);
                        // "no fill" swatch
                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
                        let red = Color32::from_rgb(255, 69, 58);
                        ui.painter().circle_stroke(r.center(), 10.0, Stroke::new(1.0_f32, Color32::from_gray(150)));
                        ui.painter().line_segment([r.center() + Vec2::new(-7.0, 7.0), r.center() + Vec2::new(7.0, -7.0)], Stroke::new(1.8_f32, red));
                        if self.fill.is_none() {
                            ui.painter().circle_stroke(r.center(), 12.5, Stroke::new(2.0_f32, Color32::WHITE));
                        }
                        if resp.on_hover_text("No fill").clicked() {
                            chosen = Some(None);
                        }
                        for c in PALETTE {
                            let (r, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
                            ui.painter().circle_filled(r.center(), 10.0, c);
                            ui.painter().circle_stroke(r.center(), 10.0, Stroke::new(1.0_f32, Color32::from_gray(90)));
                            if self.fill == Some(c) {
                                ui.painter().circle_stroke(r.center(), 12.5, Stroke::new(2.0_f32, Color32::WHITE));
                            }
                            if resp.clicked() {
                                chosen = Some(Some(c));
                            }
                        }
                        // custom colour, with opacity for see-through fills
                        let mut pick = self.fill.unwrap_or(self.fill_pick);
                        if egui::color_picker::color_edit_button_srgba(ui, &mut pick, egui::color_picker::Alpha::OnlyBlend).changed() {
                            chosen = Some(Some(pick));
                        }
                    });
                });
            });
            if let Some(f) = chosen {
                let from_swatch = f.map_or(true, |c| c.a() == 255 && PALETTE.contains(&c));
                self.set_fill(f);
                if from_swatch {
                    self.fill_open = false;
                }
            }
        }
        if toggle_fill {
            self.set_fill(if self.fill.is_some() { None } else { Some(self.fill_pick) });
        }

        // ── status pill ──
        egui::Area::new(egui::Id::new("status")).order(egui::Order::Foreground).anchor(Align2::CENTER_BOTTOM, [0.0, -16.0]).show(ctx, |ui| {
            egui::Frame::none().fill(PANEL).rounding(8.0).inner_margin(egui::Margin::symmetric(12.0, 6.0)).show(ui, |ui| {
                ui.label(egui::RichText::new(&self.status).size(13.0).color(Color32::from_gray(225)));
            });
        });

        // ── cheat sheet ──
        if self.help {
            egui::Area::new(egui::Id::new("help")).order(egui::Order::Foreground).anchor(Align2::RIGHT_TOP, [-16.0, 16.0]).show(ctx, |ui| {
                egui::Frame::none().fill(Color32::from_rgba_unmultiplied(28, 28, 32, 215)).rounding(8.0).inner_margin(egui::Margin::same(10.0)).show(ui, |ui| {
                    egui::Grid::new("helpgrid").num_columns(4).spacing([14.0, 3.0]).show(ui, |ui| {
                        let rows = [
                            ("A", "Arrow", "Wheel", "Tool size"),
                            ("L", "Line", "Shift", "Snap line 45°"),
                            ("R", "Rectangle", "O", "Copy text (OCR)"),
                            ("E", "Ellipse", "B", "Backdrop"),
                            ("F", "Freehand", "Ctrl+Z", "Undo"),
                            ("H", "Highlighter", "Ctrl+C", "Copy + close"),
                            ("D", "Redact", "Ctrl+S", "Save"),
                            ("C", "Marker", "Esc", "Close"),
                            ("T", "Text", "F1", "Hide this"),
                            ("V", "Resize region", "1–8", "Color"),
                            ("P", "Select / move", "Del", "Delete selected"),
                            ("", "", "G", "Fill on / off"),
                        ];
                        for (a, b, c, d) in rows {
                            for (i, t) in [a, b, c, d].iter().enumerate() {
                                let col = if i % 2 == 0 { Color32::from_gray(140) } else { Color32::from_gray(225) };
                                ui.label(egui::RichText::new(*t).size(12.0).color(col));
                            }
                            ui.end_row();
                        }
                    });
                });
            });
        }

        // ── inline text editor ──
        if let Some((p, mut text, first)) = self.text_edit.take() {
            let size = 14.0 + self.width * 4.0;
            let pos = sel_s.min + p.to_vec2() * s;
            let (mut keep, mut commit) = (true, false);
            egui::Area::new(egui::Id::new("text_edit")).fixed_pos(pos).order(egui::Order::Tooltip).show(ctx, |ui| {
                let te = egui::TextEdit::singleline(&mut text)
                    .font(FontId::proportional(size * s))
                    .text_color(self.color)
                    .desired_width(280.0);
                let r = ui.add(te);
                if first {
                    r.request_focus();
                }
                let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
                if r.lost_focus() {
                    keep = false;
                    commit = !esc;
                }
            });
            if keep {
                self.text_edit = Some((p, text, false));
            } else if commit && !text.trim().is_empty() {
                let (c, size) = (self.color, size);
                self.push(Shape::Text { p, s: text, c, size });
            }
        }

        if delete { self.delete_selected(); }
        if undo { self.undo(); }
        if redo { self.redo(); }
        if copy && self.do_copy() {
            // copy hands off to wl-copy, which keeps serving the clipboard after we exit
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if save { self.do_save(ctx, frame); }
        if ocr { self.do_ocr(); }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.poll_save();
        if matches!(self.phase, Phase::Select { .. }) {
            self.select_ui(ctx);
        } else {
            self.edit_ui(ctx, frame);
        }
    }
}


/// Cheap equality check for shapes (Shape has no PartialEq because of f32 fields in Vecs).
fn same_shape(a: &Shape, b: &Shape) -> bool {
    use crate::shapes::Shape::*;
    match (a, b) {
        (Arrow { a: a1, b: b1, .. }, Arrow { a: a2, b: b2, .. })
        | (Line { a: a1, b: b1, .. }, Line { a: a2, b: b2, .. })
        | (Rect { a: a1, b: b1, .. }, Rect { a: a2, b: b2, .. })
        | (Ellipse { a: a1, b: b1, .. }, Ellipse { a: a2, b: b2, .. })
        | (Redact { a: a1, b: b1 }, Redact { a: a2, b: b2 }) => a1 == a2 && b1 == b2,
        (Free { pts: p1, .. }, Free { pts: p2, .. }) | (Highlight { pts: p1, .. }, Highlight { pts: p2, .. }) => p1 == p2,
        (Marker { p: p1, r: r1, .. }, Marker { p: p2, r: r2, .. }) => p1 == p2 && r1 == r2,
        (Text { p: p1, size: s1, .. }, Text { p: p2, size: s2, .. }) => p1 == p2 && s1 == s2,
        _ => false,
    }
}
