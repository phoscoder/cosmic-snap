//! Software rasteriser used to bake annotations into the exported image.
#![allow(unused_imports)]
use crate::shapes::{arrow_segments, ellipse_points, norm_rect, Shape, HIGHLIGHT_ALPHA};
use ab_glyph::{point, Font, FontArc, PxScale, ScaleFont};
use eframe::egui::{Color32, Pos2};
use image::{Rgba, RgbaImage};

// ───────────────────────── rasteriser (export) ─────────────────────────

pub(crate) fn blend(img: &mut RgbaImage, x: i32, y: i32, c: Color32, a: f32) {
    if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 || a <= 0.0 {
        return;
    }
    let a = a.min(1.0);
    let p = img.get_pixel_mut(x as u32, y as u32);
    let src = [c.r(), c.g(), c.b()];
    for i in 0..3 {
        p[i] = (p[i] as f32 * (1.0 - a) + src[i] as f32 * a).round() as u8;
    }
    p[3] = 255;
}

pub(crate) fn dist_seg(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let l2 = ab.length_sq();
    if l2 < 1e-6 {
        return (p - a).length();
    }
    let t = (((p - a).x * ab.x + (p - a).y * ab.y) / l2).clamp(0.0, 1.0);
    (p - (a + ab * t)).length()
}

/// Draw round-capped thick segments as one union mask, blended once (so alpha doesn't stack).
pub(crate) fn stroke_segments(img: &mut RgbaImage, segs: &[(Pos2, Pos2)], w: f32, c: Color32, alpha: f32) {
    if segs.is_empty() {
        return;
    }
    let pad = w / 2.0 + 2.0;
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (a, b) in segs {
        for p in [a, b] {
            x0 = x0.min(p.x);
            y0 = y0.min(p.y);
            x1 = x1.max(p.x);
            y1 = y1.max(p.y);
        }
    }
    let bx0 = ((x0 - pad).floor() as i32).max(0);
    let by0 = ((y0 - pad).floor() as i32).max(0);
    let bx1 = ((x1 + pad).ceil() as i32).min(img.width() as i32 - 1);
    let by1 = ((y1 + pad).ceil() as i32).min(img.height() as i32 - 1);
    if bx1 < bx0 || by1 < by0 {
        return;
    }
    let mw = (bx1 - bx0 + 1) as usize;
    let mh = (by1 - by0 + 1) as usize;
    let mut mask = vec![0f32; mw * mh];
    for (a, b) in segs {
        let sx0 = ((a.x.min(b.x) - pad).floor() as i32).max(bx0);
        let sy0 = ((a.y.min(b.y) - pad).floor() as i32).max(by0);
        let sx1 = ((a.x.max(b.x) + pad).ceil() as i32).min(bx1);
        let sy1 = ((a.y.max(b.y) + pad).ceil() as i32).min(by1);
        for y in sy0..=sy1 {
            for x in sx0..=sx1 {
                let d = dist_seg(Pos2::new(x as f32 + 0.5, y as f32 + 0.5), *a, *b);
                let cov = (w / 2.0 + 0.5 - d).clamp(0.0, 1.0);
                let i = (y - by0) as usize * mw + (x - bx0) as usize;
                if cov > mask[i] {
                    mask[i] = cov;
                }
            }
        }
    }
    for y in 0..mh {
        for x in 0..mw {
            let cov = mask[y * mw + x];
            if cov > 0.0 {
                blend(img, bx0 + x as i32, by0 + y as i32, c, cov * alpha);
            }
        }
    }
}

/// Box radius (image px) of the redact blur. Three passes approximate a Gaussian with sigma ≈ 16px,
/// which is enough to make screen text unreadable.
pub(crate) const BLUR_RADIUS: u32 = 14;
const BLUR_PASSES: u32 = 3;

/// One sliding-window box blur pass along rows (`horizontal`) or columns, edges clamped.
fn box_pass(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize, horizontal: bool) {
    let (lines, len) = if horizontal { (h, w) } else { (w, h) };
    let idx = |line: usize, i: usize| if horizontal { (line * w + i) * 4 } else { (i * w + line) * 4 };
    let n = (2 * r + 1) as u32;
    for line in 0..lines {
        let mut sum = [0u32; 3];
        for k in 0..=2 * r {
            let i = idx(line, k.saturating_sub(r).min(len - 1));
            for ch in 0..3 {
                sum[ch] += src[i + ch] as u32;
            }
        }
        for i in 0..len {
            let o = idx(line, i);
            for ch in 0..3 {
                dst[o + ch] = ((sum[ch] + n / 2) / n) as u8;
            }
            dst[o + 3] = 255;
            let add = idx(line, (i + r + 1).min(len - 1));
            let sub = idx(line, i.saturating_sub(r));
            for ch in 0..3 {
                sum[ch] = sum[ch] + src[add + ch] as u32 - src[sub + ch] as u32;
            }
        }
    }
}

/// Approximate Gaussian blur of the whole image.
pub(crate) fn blur(img: &RgbaImage) -> RgbaImage {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let mut a = img.as_raw().clone();
    let mut b = vec![0u8; a.len()];
    for _ in 0..BLUR_PASSES {
        box_pass(&a, &mut b, w, h, BLUR_RADIUS as usize, true);
        box_pass(&b, &mut a, w, h, BLUR_RADIUS as usize, false);
    }
    RgbaImage::from_raw(w as u32, h as u32, a).expect("same size buffer")
}

/// Blur the pixels inside `a`–`b`, sampling a margin around it so the edges blend with their surroundings.
pub(crate) fn blur_rect(img: &mut RgbaImage, a: Pos2, b: Pos2) {
    let r = norm_rect(a, b);
    let (iw, ih) = (img.width() as i32, img.height() as i32);
    let (x0, y0) = ((r.min.x.floor() as i32).max(0), (r.min.y.floor() as i32).max(0));
    let (x1, y1) = ((r.max.x.ceil() as i32).min(iw), (r.max.y.ceil() as i32).min(ih));
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let pad = (BLUR_RADIUS * BLUR_PASSES) as i32;
    let (px0, py0) = ((x0 - pad).max(0), (y0 - pad).max(0));
    let (px1, py1) = ((x1 + pad).min(iw), (y1 + pad).min(ih));
    let sub = image::imageops::crop_imm(img, px0 as u32, py0 as u32, (px1 - px0) as u32, (py1 - py0) as u32).to_image();
    let blurred = blur(&sub);
    for y in y0..y1 {
        for x in x0..x1 {
            img.put_pixel(x as u32, y as u32, *blurred.get_pixel((x - px0) as u32, (y - py0) as u32));
        }
    }
}

/// egui colours are premultiplied; split one into an opaque colour and its opacity for `blend`.
fn unpremultiply(c: Color32) -> (Color32, f32) {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    (Color32::from_rgb(r, g, b), a as f32 / 255.0)
}

pub(crate) fn fill_rect(img: &mut RgbaImage, a: Pos2, b: Pos2, c: Color32) {
    let (c, alpha) = unpremultiply(c);
    let r = norm_rect(a, b);
    for y in (r.min.y.round() as i32)..(r.max.y.round() as i32) {
        for x in (r.min.x.round() as i32)..(r.max.x.round() as i32) {
            blend(img, x, y, c, alpha);
        }
    }
}

/// Anti-aliased filled ellipse inscribed in the rect `a`–`b`.
pub(crate) fn fill_ellipse(img: &mut RgbaImage, a: Pos2, b: Pos2, c: Color32) {
    let (c, alpha) = unpremultiply(c);
    let r = norm_rect(a, b);
    let (cx, cy) = (r.center().x, r.center().y);
    let (rx, ry) = ((r.width() / 2.0).max(0.5), (r.height() / 2.0).max(0.5));
    for y in (r.min.y.floor() as i32 - 1)..=(r.max.y.ceil() as i32) {
        for x in (r.min.x.floor() as i32 - 1)..=(r.max.x.ceil() as i32) {
            let (dx, dy) = ((x as f32 + 0.5 - cx) / rx, (y as f32 + 0.5 - cy) / ry);
            // signed distance to the edge, approximately in pixels
            let d = (1.0 - (dx * dx + dy * dy).sqrt()) * rx.min(ry);
            blend(img, x, y, c, (d + 0.5).clamp(0.0, 1.0) * alpha);
        }
    }
}

pub(crate) fn fill_circle(img: &mut RgbaImage, c: Pos2, r: f32, col: Color32) {
    for y in ((c.y - r - 1.0).floor() as i32)..=((c.y + r + 1.0).ceil() as i32) {
        for x in ((c.x - r - 1.0).floor() as i32)..=((c.x + r + 1.0).ceil() as i32) {
            let d = (Pos2::new(x as f32 + 0.5, y as f32 + 0.5) - c).length();
            blend(img, x, y, col, (r + 0.5 - d).clamp(0.0, 1.0));
        }
    }
}

pub(crate) fn text_width(font: &FontArc, size: f32, s: &str) -> f32 {
    let sf = font.as_scaled(PxScale::from(size));
    s.chars().map(|ch| sf.h_advance(sf.glyph_id(ch))).sum()
}

pub(crate) fn draw_text(img: &mut RgbaImage, font: &FontArc, p: Pos2, size: f32, s: &str, c: Color32) {
    let scale = PxScale::from(size);
    let sf = font.as_scaled(scale);
    let base = p.y + sf.ascent();
    let mut caret = p.x;
    for ch in s.chars() {
        let id = sf.glyph_id(ch);
        let g = id.with_scale_and_position(scale, point(caret, base));
        caret += sf.h_advance(id);
        if let Some(og) = font.outline_glyph(g) {
            let b = og.px_bounds();
            og.draw(|x, y, cov| {
                blend(img, b.min.x as i32 + x as i32, b.min.y as i32 + y as i32, c, cov);
            });
        }
    }
}

pub(crate) fn raster_shape(img: &mut RgbaImage, s: &Shape, font: Option<&FontArc>) {
    match s {
        Shape::Arrow { a, b, c, w } => stroke_segments(img, &arrow_segments(*a, *b, *w), *w, *c, 1.0),
        Shape::Line { a, b, c, w } => stroke_segments(img, &[(*a, *b)], *w, *c, 1.0),
        Shape::Rect { a, b, c, w, f } => {
            if let Some(f) = f {
                fill_rect(img, *a, *b, *f);
            }
            let r = norm_rect(*a, *b);
            let (p1, p2, p3, p4) = (r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom());
            stroke_segments(img, &[(p1, p2), (p2, p3), (p3, p4), (p4, p1)], *w, *c, 1.0)
        }
        Shape::Ellipse { a, b, c, w, f } => {
            if let Some(f) = f {
                fill_ellipse(img, *a, *b, *f);
            }
            let pts = ellipse_points(*a, *b);
            let segs: Vec<_> = pts.windows(2).map(|p| (p[0], p[1])).collect();
            stroke_segments(img, &segs, *w, *c, 1.0)
        }
        Shape::Free { pts, c, w } => {
            let segs = poly_segs(pts);
            stroke_segments(img, &segs, *w, *c, 1.0)
        }
        Shape::Highlight { pts, c, w } => {
            let segs = poly_segs(pts);
            stroke_segments(img, &segs, *w, *c, HIGHLIGHT_ALPHA)
        }
        Shape::Redact { a, b } => blur_rect(img, *a, *b),
        Shape::Marker { p, n, c, r } => {
            fill_circle(img, *p, *r, *c);
            if let Some(f) = font {
                let s = n.to_string();
                let size = r * 1.35;
                let w = text_width(f, size, &s);
                let sf = f.as_scaled(PxScale::from(size));
                let h = sf.ascent() - sf.descent();
                draw_text(img, f, Pos2::new(p.x - w / 2.0, p.y - h / 2.0), size, &s, contrast(*c));
            }
        }
        Shape::Text { p, s, c, size } => {
            if let Some(f) = font {
                draw_text(img, f, *p, *size, s, *c);
            }
        }
    }
}

pub(crate) fn poly_segs(pts: &[Pos2]) -> Vec<(Pos2, Pos2)> {
    if pts.len() == 1 {
        return vec![(pts[0], pts[0])];
    }
    pts.windows(2).map(|p| (p[0], p[1])).collect()
}

pub(crate) fn contrast(c: Color32) -> Color32 {
    let l = 0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32;
    if l > 150.0 { Color32::BLACK } else { Color32::WHITE }
}

pub(crate) fn render(base: &RgbaImage, shapes: &[Shape], font: Option<&FontArc>, backdrop: bool) -> RgbaImage {
    let mut img = base.clone();
    for s in shapes {
        raster_shape(&mut img, s, font);
    }
    if !backdrop {
        return img;
    }
    let (w, h) = (img.width(), img.height());
    let pad = ((w.max(h) as f32) * 0.06).clamp(40.0, 120.0) as u32;
    let (cw, ch) = (w + pad * 2, h + pad * 2);
    let mut out = RgbaImage::new(cw, ch);
    let (c1, c2) = ([99.0f32, 102.0, 241.0], [236.0f32, 72.0, 153.0]);
    for y in 0..ch {
        for x in 0..cw {
            let t = (x as f32 / cw as f32 + y as f32 / ch as f32) / 2.0;
            out.put_pixel(
                x,
                y,
                Rgba([
                    (c1[0] + (c2[0] - c1[0]) * t) as u8,
                    (c1[1] + (c2[1] - c1[1]) * t) as u8,
                    (c1[2] + (c2[2] - c1[2]) * t) as u8,
                    255,
                ]),
            );
        }
    }
    let radius = 16.0f32;
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let cx = fx.clamp(radius, w as f32 - radius);
            let cy = fy.clamp(radius, h as f32 - radius);
            let d = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
            let cov = (radius + 0.5 - d).clamp(0.0, 1.0);
            let src = img.get_pixel(x, y);
            let dst = out.get_pixel_mut(x + pad, y + pad);
            for i in 0..3 {
                dst[i] = (dst[i] as f32 * (1.0 - cov) + src[i] as f32 * cov) as u8;
            }
        }
    }
    out
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blur_keeps_flat_color_and_smooths_edges() {
        let flat = RgbaImage::from_pixel(50, 40, Rgba([10, 200, 30, 255]));
        assert_eq!(blur(&flat), flat);

        // hard black/white edge: after blurring the redact area, no pixel near the edge stays pure
        let mut img = RgbaImage::from_fn(100, 60, |x, _| if x < 50 { Rgba([0, 0, 0, 255]) } else { Rgba([255, 255, 255, 255]) });
        blur_rect(&mut img, Pos2::new(30.0, 10.0), Pos2::new(70.0, 50.0));
        let v = img.get_pixel(50, 30)[0];
        assert!(v > 100 && v < 160, "edge pixel {v}");
        assert_eq!(img.get_pixel(5, 30)[0], 0); // outside the rect is untouched
        assert_eq!(img.get_pixel(95, 30)[0], 255);
    }

    #[test]
    fn filled_shapes_export_their_fill() {
        let white = Rgba([255, 255, 255, 255]);
        let blue = Color32::from_rgb(0, 0, 255);
        let mut img = RgbaImage::from_pixel(100, 60, white);
        let shapes = [
            Shape::Rect { a: Pos2::new(5.0, 5.0), b: Pos2::new(45.0, 55.0), c: Color32::RED, w: 2.0, f: Some(blue) },
            // half-transparent fill blends with what is underneath
            Shape::Ellipse { a: Pos2::new(55.0, 5.0), b: Pos2::new(95.0, 55.0), c: Color32::RED, w: 2.0, f: Some(Color32::from_rgba_unmultiplied(0, 0, 255, 128)) },
        ];
        for s in &shapes {
            raster_shape(&mut img, s, None);
        }
        assert_eq!(*img.get_pixel(25, 30), Rgba([0, 0, 255, 255]));
        let mid = img.get_pixel(75, 30);
        assert!(mid[0] > 110 && mid[0] < 145 && mid[2] == 255, "half blue {mid:?}");
        assert_eq!(*img.get_pixel(57, 7), white); // outside the ellipse, inside its box
        assert_eq!(*img.get_pixel(50, 30), white); // between the shapes
    }
}
