//! Annotation shapes, tools and shared geometry helpers.
#![allow(unused_imports)]
use eframe::egui::{Color32, Pos2, Rect, Vec2};

// ───────────────────────── shapes ─────────────────────────

#[derive(Clone)]
pub(crate) enum Shape {
    Arrow { a: Pos2, b: Pos2, c: Color32, w: f32 },
    Line { a: Pos2, b: Pos2, c: Color32, w: f32 },
    Rect { a: Pos2, b: Pos2, c: Color32, w: f32, f: Option<Color32> },    // f: optional fill
    Ellipse { a: Pos2, b: Pos2, c: Color32, w: f32, f: Option<Color32> },
    Free { pts: Vec<Pos2>, c: Color32, w: f32 },
    Highlight { pts: Vec<Pos2>, c: Color32, w: f32 },
    Redact { a: Pos2, b: Pos2 },
    Marker { p: Pos2, n: u32, c: Color32, r: f32 },
    Text { p: Pos2, s: String, c: Color32, size: f32 },
}

impl Shape {
    /// Move the whole shape by `d` (used to keep annotations anchored when the region changes).
    pub(crate) fn translate(&mut self, d: Vec2) {
        match self {
            Shape::Arrow { a, b, .. } | Shape::Line { a, b, .. } | Shape::Rect { a, b, .. } | Shape::Ellipse { a, b, .. } | Shape::Redact { a, b } => {
                *a += d;
                *b += d;
            }
            Shape::Free { pts, .. } | Shape::Highlight { pts, .. } => pts.iter_mut().for_each(|p| *p += d),
            Shape::Marker { p, .. } | Shape::Text { p, .. } => *p += d,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Tool {
    Pointer,
    Arrow,
    Line,
    Rect,
    Ellipse,
    Free,
    Highlight,
    Redact,
    Marker,
    Text,
    Resize,
}


pub(crate) fn norm_rect(a: Pos2, b: Pos2) -> Rect {
    Rect::from_two_pos(a, b)
}

pub(crate) fn rot(v: Vec2, ang: f32) -> Vec2 {
    let (s, c) = ang.sin_cos();
    Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c)
}

pub(crate) fn arrow_segments(a: Pos2, b: Pos2, w: f32) -> Vec<(Pos2, Pos2)> {
    let d = b - a;
    if d.length() < 1.0 {
        return vec![(a, b)];
    }
    let dir = d.normalized();
    let len = (w * 4.0).max(16.0).min(d.length() * 0.6);
    let h1 = b - rot(dir, 0.45) * len;
    let h2 = b - rot(dir, -0.45) * len;
    vec![(a, b), (b, h1), (b, h2)]
}

pub(crate) fn ellipse_points(a: Pos2, b: Pos2) -> Vec<Pos2> {
    let r = norm_rect(a, b);
    let c = r.center();
    let (rx, ry) = (r.width() / 2.0, r.height() / 2.0);
    let n = 96;
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32 * std::f32::consts::TAU;
            Pos2::new(c.x + rx * t.cos(), c.y + ry * t.sin())
        })
        .collect()
}


/// Opacity of the highlighter, shared by the editor preview and the export.
pub(crate) const HIGHLIGHT_ALPHA: f32 = 0.28;

/// Map `p` from rect `from` into rect `to`. A zero-size axis (e.g. a horizontal line) is shifted, not scaled.
fn map_point(p: Pos2, from: Rect, to: Rect) -> Pos2 {
    let axis = |v: f32, f0: f32, fw: f32, t0: f32, tw: f32, fc: f32, tc: f32| {
        if fw > 0.5 { t0 + (v - f0) * tw / fw } else { v + (tc - fc) }
    };
    Pos2::new(
        axis(p.x, from.min.x, from.width(), to.min.x, to.width(), from.center().x, to.center().x),
        axis(p.y, from.min.y, from.height(), to.min.y, to.height(), from.center().y, to.center().y),
    )
}

/// Distance from `p` to the segment `a`–`b`.
fn dist_seg(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let l2 = ab.length_sq();
    if l2 < 1e-6 {
        return (p - a).length();
    }
    let t = ((p - a).dot(ab) / l2).clamp(0.0, 1.0);
    (p - (a + ab * t)).length()
}

fn near_polyline(p: Pos2, pts: &[Pos2], tol: f32) -> bool {
    match pts {
        [] => false,
        [a] => (p - *a).length() <= tol,
        _ => pts.windows(2).any(|s| dist_seg(p, s[0], s[1]) <= tol),
    }
}

impl Shape {
    /// Axis-aligned bounding box of the shape's geometry (not counting stroke width).
    /// `text_w(text, size)` measures a text run.
    pub(crate) fn bounds(&self, text_w: &dyn Fn(&str, f32) -> f32) -> Rect {
        match self {
            Shape::Arrow { a, b, .. } | Shape::Line { a, b, .. } | Shape::Rect { a, b, .. } | Shape::Ellipse { a, b, .. } | Shape::Redact { a, b } => {
                norm_rect(*a, *b)
            }
            Shape::Free { pts, .. } | Shape::Highlight { pts, .. } => {
                let mut r = Rect::from_min_max(pts[0], pts[0]);
                pts.iter().for_each(|p| r.extend_with(*p));
                r
            }
            Shape::Marker { p, r, .. } => Rect::from_center_size(*p, Vec2::splat(r * 2.0)),
            Shape::Text { p, s, size, .. } => Rect::from_min_size(*p, Vec2::new(text_w(s, *size), size * 1.2)),
        }
    }

    /// Whether a click at `p` lands on the shape; `slack` is the extra pick tolerance in image px.
    pub(crate) fn hit(&self, p: Pos2, slack: f32, text_w: &dyn Fn(&str, f32) -> f32) -> bool {
        match self {
            Shape::Arrow { a, b, w, .. } => arrow_segments(*a, *b, *w).iter().any(|(s, e)| dist_seg(p, *s, *e) <= w / 2.0 + slack),
            Shape::Line { a, b, w, .. } => dist_seg(p, *a, *b) <= w / 2.0 + slack,
            Shape::Rect { a, b, f: Some(_), .. } => norm_rect(*a, *b).expand(slack).contains(p),
            Shape::Ellipse { a, b, f: Some(_), .. } => {
                let r = norm_rect(*a, *b).expand(slack);
                let d = (p - r.center()) / (r.size() / 2.0).max(Vec2::splat(0.5));
                d.length_sq() <= 1.0
            }
            Shape::Rect { a, b, w, .. } => {
                let r = norm_rect(*a, *b);
                near_polyline(p, &[r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()], w / 2.0 + slack)
            }
            Shape::Ellipse { a, b, w, .. } => near_polyline(p, &ellipse_points(*a, *b), w / 2.0 + slack),
            Shape::Free { pts, w, .. } | Shape::Highlight { pts, w, .. } => near_polyline(p, pts, w / 2.0 + slack),
            Shape::Redact { .. } | Shape::Marker { .. } | Shape::Text { .. } => self.bounds(text_w).expand(slack).contains(p),
        }
    }

    /// Stretch the shape so that its old bounds `from` become `to`. Stroke widths stay the same;
    /// markers and text scale their size with the height change.
    pub(crate) fn transform(&mut self, from: Rect, to: Rect) {
        let m = |p: &mut Pos2| *p = map_point(*p, from, to);
        let ky = if from.height() > 0.5 { to.height() / from.height() } else { 1.0 };
        match self {
            Shape::Arrow { a, b, .. } | Shape::Line { a, b, .. } | Shape::Rect { a, b, .. } | Shape::Ellipse { a, b, .. } | Shape::Redact { a, b } => {
                m(a);
                m(b);
            }
            Shape::Free { pts, .. } | Shape::Highlight { pts, .. } => pts.iter_mut().for_each(m),
            Shape::Marker { p, r, .. } => {
                *p = to.center();
                *r = (*r * ky).clamp(6.0, 400.0);
            }
            Shape::Text { p, size, .. } => {
                *p = to.min;
                *size = (*size * ky).clamp(6.0, 600.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const TW: &dyn Fn(&str, f32) -> f32 = &|s, size| s.len() as f32 * size * 0.5;

    #[test]
    fn hit_lines_and_outlines() {
        let line = Shape::Line { a: Pos2::new(0.0, 0.0), b: Pos2::new(100.0, 0.0), c: Color32::RED, w: 4.0 };
        assert!(line.hit(Pos2::new(50.0, 5.0), 4.0, TW));
        assert!(!line.hit(Pos2::new(50.0, 20.0), 4.0, TW));
        // rect is picked on its outline, not in its empty middle
        let rect = Shape::Rect { a: Pos2::new(0.0, 0.0), b: Pos2::new(100.0, 100.0), c: Color32::RED, w: 4.0, f: None };
        assert!(rect.hit(Pos2::new(1.0, 50.0), 4.0, TW));
        assert!(!rect.hit(Pos2::new(50.0, 50.0), 4.0, TW));
        // ...unless it is filled
        let filled = Shape::Rect { a: Pos2::new(0.0, 0.0), b: Pos2::new(100.0, 100.0), c: Color32::RED, w: 4.0, f: Some(Color32::BLUE) };
        assert!(filled.hit(Pos2::new(50.0, 50.0), 4.0, TW));
        let oval = Shape::Ellipse { a: Pos2::new(0.0, 0.0), b: Pos2::new(100.0, 50.0), c: Color32::RED, w: 4.0, f: Some(Color32::BLUE) };
        assert!(oval.hit(Pos2::new(50.0, 25.0), 0.0, TW));
        assert!(!oval.hit(Pos2::new(3.0, 3.0), 0.0, TW)); // outside the curve, inside the bounds
        let redact = Shape::Redact { a: Pos2::new(0.0, 0.0), b: Pos2::new(10.0, 10.0) };
        assert!(redact.hit(Pos2::new(5.0, 5.0), 0.0, TW));
    }

    #[test]
    fn transform_scales_into_new_bounds() {
        let mut r = Shape::Rect { a: Pos2::new(10.0, 10.0), b: Pos2::new(30.0, 20.0), c: Color32::RED, w: 4.0, f: None };
        let from = r.bounds(TW);
        let to = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(40.0, 40.0));
        r.transform(from, to);
        assert_eq!(r.bounds(TW), to);

        // a horizontal line has zero height: it shifts vertically instead of dividing by zero
        let mut l = Shape::Line { a: Pos2::new(0.0, 5.0), b: Pos2::new(10.0, 5.0), c: Color32::RED, w: 2.0 };
        let from = l.bounds(TW);
        l.transform(from, Rect::from_min_max(Pos2::new(0.0, 15.0), Pos2::new(20.0, 15.0)));
        assert_eq!(l.bounds(TW), Rect::from_min_max(Pos2::new(0.0, 15.0), Pos2::new(20.0, 15.0)));

        let mut t = Shape::Text { p: Pos2::new(0.0, 0.0), s: "hi".into(), c: Color32::RED, size: 20.0 };
        let from = t.bounds(TW);
        t.transform(from, Rect::from_min_size(Pos2::new(5.0, 5.0), from.size() * 2.0));
        assert!(matches!(t, Shape::Text { size, p, .. } if size == 40.0 && p == Pos2::new(5.0, 5.0)));
    }
}
