//! Toolbar widgets: palette, vector icons and dark panel styling.
#![allow(unused_imports)]
use crate::shapes::rot;
use eframe::egui::epaint::CubicBezierShape;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};

pub(crate) const PALETTE: [Color32; 8] = [
    Color32::from_rgb(255, 55, 95),
    Color32::from_rgb(255, 159, 10),
    Color32::from_rgb(255, 214, 10),
    Color32::from_rgb(48, 209, 88),
    Color32::from_rgb(10, 132, 255),
    Color32::from_rgb(191, 90, 242),
    Color32::from_rgb(0, 0, 0),
    Color32::from_rgb(255, 255, 255),
];
pub(crate) const ACCENT: Color32 = Color32::from_rgb(10, 132, 255);
pub(crate) const PANEL: Color32 = Color32::from_rgb(28, 28, 32);

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Icon {
    Pointer, Resize, Arrow, Line, Rect, Ellipse, Pen, Highlight, Redact, Marker, Text, Color, Fill, Undo, Redo, Copy, Save, Ocr, Backdrop, Close,
}

pub(crate) fn draw_icon(p: &egui::Painter, icon: Icon, c: Pos2, col: Color32, cur: Color32) {
    let st = Stroke::new(1.8_f32, col);
    let v = |x: f32, y: f32| c + Vec2::new(x, y);
    match icon {
        Icon::Arrow => {
            p.line_segment([v(-7.0, 7.0), v(7.0, -7.0)], st);
            p.line_segment([v(7.0, -7.0), v(0.5, -7.0)], st);
            p.line_segment([v(7.0, -7.0), v(7.0, -0.5)], st);
        }
        Icon::Pointer => {
            // classic mouse cursor arrow
            let pts = vec![v(-5.0, -9.0), v(-5.0, 6.5), v(-1.4, 3.0), v(1.3, 8.8), v(3.9, 7.6), v(1.2, 1.9), v(6.0, 1.9)];
            p.add(egui::Shape::closed_line(pts, Stroke { width: 1.6, color: col }));
        }
        Icon::Line => {
            p.line_segment([v(-7.0, 7.0), v(7.0, -7.0)], st);
            p.circle_filled(v(-7.0, 7.0), 0.9, col);
            p.circle_filled(v(7.0, -7.0), 0.9, col);
        }
        Icon::Rect => {
            p.rect_stroke(Rect::from_center_size(c, Vec2::new(17.0, 13.0)), 2.5, st);
        }
        Icon::Ellipse => {
            p.circle_stroke(c, 8.0, st);
        }
        Icon::Pen => {
            // smooth hand-drawn "~" stroke made of two mirrored cubic curves, with round end caps
            let a = [v(-8.0, 4.5), v(-7.0, -5.5), v(-1.5, -5.0), v(0.0, 0.0)];
            let b = [v(0.0, 0.0), v(1.5, 5.0), v(7.0, 5.5), v(8.0, -4.5)];
            for pts in [a, b] {
                p.add(CubicBezierShape::from_points_stroke(pts, false, Color32::TRANSPARENT, st));
            }
            p.circle_filled(a[0], 0.9, col);
            p.circle_filled(b[3], 0.9, col);
        }
        Icon::Highlight => {
            // chisel-tip highlighter pen, angled, with a translucent swipe under the tip
            let tr = |x: f32, y: f32| c + Vec2::new(1.5, -1.5) + rot(Vec2::new(x, y), 0.785);
            let body = vec![tr(-3.5, -8.0), tr(3.5, -8.0), tr(3.5, 2.5), tr(1.2, 7.5), tr(-1.2, 7.5), tr(-3.5, 2.5)];
            p.add(egui::Shape::closed_line(body, st));
            p.line_segment([tr(-3.5, 2.5), tr(3.5, 2.5)], Stroke::new(1.4_f32, col));
            p.line_segment(
                [v(-9.0, 9.0), v(-2.0, 9.0)],
                Stroke::new(3.0_f32, Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 120)),
            );
        }
        Icon::Redact => {
            // pixelated/mosaic block: outlined square with a checker fill
            let r = Rect::from_center_size(c, Vec2::splat(17.0));
            p.rect_stroke(r, 2.5, st);
            let cell = 17.0 / 4.0;
            for iy in 0..4 {
                for ix in 0..4 {
                    if (ix + iy) % 2 == 0 {
                        let min = r.min + Vec2::new(ix as f32 * cell, iy as f32 * cell);
                        p.rect_filled(Rect::from_min_size(min, Vec2::splat(cell)).shrink(0.6), 0.0, col);
                    }
                }
            }
        }
        Icon::Marker => {
            // circle with a numeral "1" drawn from strokes (font independent)
            p.circle_stroke(c, 9.0, st);
            let n = Stroke::new(1.8_f32, col);
            p.line_segment([v(0.8, -4.5), v(0.8, 4.5)], n);
            p.line_segment([v(0.8, -4.5), v(-2.2, -2.3)], n);
            p.line_segment([v(-2.0, 4.5), v(3.6, 4.5)], n);
        }
        Icon::Text => {
            p.text(c, Align2::CENTER_CENTER, "T", FontId::proportional(19.0), col);
        }
        Icon::Color => {
            p.circle_filled(c, 7.5, cur);
            p.circle_stroke(c, 9.0, Stroke::new(1.5_f32, Color32::from_white_alpha(200)));
        }
        Icon::Fill => {
            // swatch square showing the fill colour (`cur`), or struck through when there is none
            let r = Rect::from_center_size(c, Vec2::splat(16.0));
            if cur.a() > 0 {
                p.rect_filled(r, 3.0, cur);
            } else {
                p.line_segment([r.left_bottom() + Vec2::new(2.0, -2.0), r.right_top() + Vec2::new(-2.0, 2.0)], st);
            }
            p.rect_stroke(r, 3.0, st);
        }
        Icon::Undo => {
            let pts: Vec<Pos2> = (0..=10)
                .map(|i| {
                    let t = (-150.0_f32 + i as f32 * 21.0).to_radians();
                    v(0.0, 1.0) + Vec2::new(t.cos(), t.sin()) * 7.0
                })
                .collect();
            let start = pts[0];
            p.add(egui::Shape::line(pts, st));
            p.line_segment([start, start + Vec2::new(0.0, -6.0)], st);
            p.line_segment([start, start + Vec2::new(6.0, 0.0)], st);
        }
        Icon::Redo => {
            // mirror image of the undo arrow
            let pts: Vec<Pos2> = (0..=10)
                .map(|i| {
                    let t = (-150.0_f32 + i as f32 * 21.0).to_radians();
                    v(0.0, 1.0) + Vec2::new(-t.cos(), t.sin()) * 7.0
                })
                .collect();
            let start = pts[0];
            p.add(egui::Shape::line(pts, st));
            p.line_segment([start, start + Vec2::new(0.0, -6.0)], st);
            p.line_segment([start, start + Vec2::new(-6.0, 0.0)], st);
        }
        Icon::Copy => {
            // Material-style: tall front sheet top-right, L-shaped sheet behind it bottom-left.
            // Whole-pixel coordinates keep the strokes crisp.
            p.rect_stroke(Rect::from_min_max(v(-3.0, -9.0), v(8.0, 4.0)), 2.0, st);
            let mut back = vec![v(-8.0, -5.0)];
            back.extend(arc(v(-6.0, 7.0), 2.0, 180.0, 90.0));
            back.push(v(4.0, 9.0));
            p.add(egui::Shape::line(back, st));
        }
        Icon::Save => {
            p.line_segment([v(0.0, -8.0), v(0.0, 3.0)], st);
            p.line_segment([v(0.0, 3.0), v(-4.0, -1.0)], st);
            p.line_segment([v(0.0, 3.0), v(4.0, -1.0)], st);
            p.add(egui::Shape::line(vec![v(-8.0, 3.0), v(-8.0, 8.0), v(8.0, 8.0), v(8.0, 3.0)], st));
        }
        Icon::Ocr => {
            for (sx, sy) in [(-1.0_f32, -1.0_f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let corner = v(8.0 * sx, 8.0 * sy);
                p.line_segment([corner, corner + Vec2::new(-4.0 * sx, 0.0)], st);
                p.line_segment([corner, corner + Vec2::new(0.0, -4.0 * sy)], st);
            }
            p.line_segment([v(-4.0, 0.0), v(4.0, 0.0)], st);
        }
        Icon::Backdrop => {
            // tinted canvas with a solid "screenshot" card floating on it
            let outer = Rect::from_center_size(c, Vec2::new(19.0, 16.0));
            p.rect_filled(outer, 4.0, Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 45));
            p.rect_stroke(outer, 4.0, st);
            let card = Rect::from_center_size(c, Vec2::new(11.0, 8.0));
            p.rect_filled(card.translate(Vec2::new(0.0, 1.5)), 2.0, Color32::from_black_alpha(90));
            p.rect_filled(card, 2.0, col);
        }
        Icon::Resize => {
            // crop glyph: two interlocking corner brackets
            p.add(egui::Shape::line(vec![v(-4.0, -9.0), v(-4.0, 4.0), v(9.0, 4.0)], st));
            p.add(egui::Shape::line(vec![v(4.0, 9.0), v(4.0, -4.0), v(-9.0, -4.0)], st));
        }
        Icon::Close => {
            p.line_segment([v(-6.0, -6.0), v(6.0, 6.0)], st);
            p.line_segment([v(-6.0, 6.0), v(6.0, -6.0)], st);
        }
    }
}

/// Points along a circular arc, angles in degrees (0 = +x, 90 = +y, screen coordinates).
fn arc(center: Pos2, r: f32, from: f32, to: f32) -> Vec<Pos2> {
    (0..=6)
        .map(|i| {
            let t = (from + (to - from) * i as f32 / 6.0).to_radians();
            center + Vec2::new(t.cos(), t.sin()) * r
        })
        .collect()
}

pub(crate) fn icon_btn(ui: &mut egui::Ui, icon: Icon, active: bool, tip: &str, cur: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
    let p = ui.painter();
    if active {
        p.rect_filled(rect, 8.0, ACCENT);
    } else if resp.hovered() {
        p.rect_filled(rect, 8.0, Color32::from_white_alpha(28));
    }
    let col = if active || resp.hovered() { Color32::WHITE } else { Color32::from_gray(205) };
    draw_icon(p, icon, rect.center(), col, cur);
    resp.on_hover_text(tip)
}

pub(crate) fn dark_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(PANEL)
        .rounding(10.0)
        .inner_margin(egui::Margin::same(6.0))
        .stroke(Stroke::new(1.0_f32, Color32::from_gray(58)))
        .shadow(egui::epaint::Shadow {
            offset: Vec2::new(0.0, 6.0),
            blur: 18.0,
            spread: 0.0,
            color: Color32::from_black_alpha(130),
        })
}

pub(crate) fn sep(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(9.0, 34.0), Sense::hover());
    ui.painter().line_segment(
        [r.center_top() + Vec2::new(0.0, 8.0), r.center_bottom() - Vec2::new(0.0, 8.0)],
        Stroke::new(1.0_f32, Color32::from_gray(70)),
    );
}

