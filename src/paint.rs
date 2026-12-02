// Everything the panel looks like, as a plain function.
//
// No Wayland in here on purpose: `render` hands back a straight-alpha RGBA
// image, which means the whole appearance can be checked by writing it to a
// file instead of putting a window on his screen.

use cosmic_text::{Attrs, Buffer, Color, FontSystem, Metrics, Shaping, SwashCache};

use crate::theme::{Rgba, Theme};

pub const WIDTH: u32 = 460;
pub const PAD: u32 = 16;
pub const GAP: u32 = 6;
/// Room above the body for the little language chip to overhang.
pub const CHIP_SLOT: u32 = 9;

const BODY_SIZE: f32 = 16.0;
const BODY_LH: f32 = 21.0;
const SRC_SIZE: f32 = 13.0;
const SRC_LH: f32 = 18.0;
const CHIP_SIZE: f32 = 9.0;
const CHIP_LH: f32 = 11.0;
const CHIP_H: f32 = 18.0;
const CHIP_PAD: f32 = 8.0;
const RADIUS: f32 = 9.0;

pub struct Panel<'a> {
    /// The translation, shown large.
    pub translated: &'a str,
    /// What was selected, shown small and dim underneath.
    pub source: &'a str,
    /// Short code for the target language: "EN", "ES".
    pub chip: &'a str,
    pub theme: Theme,
}

struct Shaped {
    buffer: Buffer,
    height: f32,
    width: f32,
}

fn shape(fonts: &mut FontSystem, text: &str, size: f32, line_height: f32, max_w: f32) -> Shaped {
    let mut buffer = Buffer::new_empty(Metrics::new(size, line_height));
    {
        let mut b = buffer.borrow_with(fonts);
        b.set_size(Some(max_w), None);
        b.set_text(text, Attrs::new(), Shaping::Advanced);
        b.shape_until_scroll(true);
    }
    let mut height = 0.0f32;
    let mut width = 0.0f32;
    for run in buffer.layout_runs() {
        height = height.max(run.line_top + run.line_height);
        width = width.max(run.line_w);
    }
    Shaped { buffer, height, width }
}

fn over(dst: &mut [u8], stride: usize, w: u32, h: u32, x: i32, y: i32, src: [f32; 4]) {
    if x < 0 || y < 0 || x as u32 >= w || y as u32 >= h {
        return;
    }
    let sa = src[3];
    if sa <= 0.0 {
        return;
    }
    let i = y as usize * stride + x as usize * 4;
    let da = dst[i + 3] as f32 / 255.0;
    let oa = sa + da * (1.0 - sa);
    if oa <= 0.0 {
        return;
    }
    for c in 0..3 {
        let d = dst[i + c] as f32 / 255.0;
        dst[i + c] = (((src[c] * sa + d * da * (1.0 - sa)) / oa) * 255.0).round() as u8;
    }
    dst[i + 3] = (oa * 255.0).round() as u8;
}

/// Signed distance to a rounded rectangle: negative inside, positive outside.
fn round_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let cx = w / 2.0;
    let cy = h / 2.0;
    let dx = (x - cx).abs() - (cx - r);
    let dy = (y - cy).abs() - (cy - r);
    let ox = dx.max(0.0);
    let oy = dy.max(0.0);
    (ox * ox + oy * oy).sqrt() + dx.max(dy).min(0.0) - r
}

/// Coverage of a shape at a pixel centre, one pixel of feathering.
fn coverage(sd: f32) -> f32 {
    (0.5 - sd).clamp(0.0, 1.0)
}

fn blend(dst: &mut [u8], stride: usize, w: u32, h: u32, x: u32, y: u32, c: Rgba, a: f32) {
    if a <= 0.0 {
        return;
    }
    over(dst, stride, w, h, x as i32, y as i32, [c.0[0], c.0[1], c.0[2], a * c.0[3]]);
}

impl Panel<'_> {
    /// How tall the panel has to be to hold everything, chip slot included.
    pub fn height(&self, fonts: &mut FontSystem) -> u32 {
        let inner = (WIDTH - PAD * 2) as f32;
        let body = shape(fonts, self.translated, BODY_SIZE, BODY_LH, inner);
        let src = shape(fonts, self.source, SRC_SIZE, SRC_LH, inner);
        CHIP_SLOT + PAD + body.height as u32 + GAP + src.height as u32 + PAD
    }

    /// Straight-alpha RGBA, `w * h * 4` bytes, top-down.
    pub fn render(&self, fonts: &mut FontSystem, cache: &mut SwashCache, w: u32, h: u32) -> Vec<u8> {
        let stride = (w * 4) as usize;
        let mut px = vec![0u8; stride * h as usize];

        let inner_w = (w - PAD * 2) as f32;
        let (mut body, body_h, _) = {
            let t = shape(fonts, self.translated, BODY_SIZE, BODY_LH, inner_w);
            (t.buffer, t.height, t.width)
        };
        let mut src = shape(fonts, self.source, SRC_SIZE, SRC_LH, inner_w).buffer;
        let Shaped {
            buffer: mut chip_buffer,
            width: chip_width,
            ..
        } = shape(fonts, self.chip, CHIP_SIZE, CHIP_LH, 80.0);
        let chip_w = (chip_width + CHIP_PAD * 2.0).max(24.0);

        let body_y = CHIP_SLOT as f32;
        let body_h_px = (h - CHIP_SLOT) as f32;

        // Soft shadow, so a light panel still reads on a white page.
        for y in 0..h {
            for x in 0..w {
                let d = round_rect(
                    x as f32 + 0.5,
                    y as f32 + 0.5 - body_y - 1.0,
                    w as f32,
                    body_h_px,
                    RADIUS,
                );
                if d <= 0.0 {
                    continue;
                }
                let fall = (1.0 - (d / 18.0)).clamp(0.0, 1.0);
                blend(&mut px, stride, w, h, x, y, self.theme.shadow, fall * fall * 0.9);
            }
        }

        // Body: fill, then the border as the ring between two rounded rects.
        for y in 0..h {
            for x in 0..w {
                let fx = x as f32 + 0.5;
                let fy = y as f32 + 0.5 - body_y;
                let sd = round_rect(fx, fy, w as f32, body_h_px, RADIUS);
                blend(&mut px, stride, w, h, x, y, self.theme.panel, coverage(sd));
                let ring = coverage(sd) - coverage(sd + 1.0);
                blend(&mut px, stride, w, h, x, y, self.theme.border, ring);
            }
        }

        // Chip, sitting on the top edge of the body.
        for y in 0..h {
            for x in 0..w {
                let fx = x as f32 + 0.5 - 10.0;
                let fy = y as f32 + 0.5;
                let sd = round_rect(fx, fy, chip_w, CHIP_H, 5.0);
                blend(&mut px, stride, w, h, x, y, self.theme.chip_bg, coverage(sd));
                let ring = coverage(sd) - coverage(sd + 1.0);
                blend(&mut px, stride, w, h, x, y, self.theme.chip_border, ring);
            }
        }

        let tx = PAD as i32;
        let ty = (CHIP_SLOT + PAD) as i32;

        let mut blit = |x: i32, y: i32, cw: u32, ch: u32, c: Color| {
            let (r, g, b, a) = c.as_rgba_tuple();
            let c = [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a as f32 / 255.0];
            for yy in y..y + ch as i32 {
                for xx in x..x + cw as i32 {
                    over(&mut px, stride, w, h, xx, yy, c);
                }
            }
        };

        {
            let mut b = body.borrow_with(fonts);
            b.draw(cache, self.theme.text, |x, y, cw, ch, c| blit(x + tx, y + ty, cw, ch, c));
        }
        {
            let y2 = ty + body_h.round() as i32 + GAP as i32;
            let mut b = src.borrow_with(fonts);
            b.draw(cache, self.theme.dim, |x, y, cw, ch, c| blit(x + tx, y2 + y, cw, ch, c));
        }
        {
            let cx = 10.0 + (chip_w - chip_width) / 2.0;
            let cy = (CHIP_H - CHIP_LH) / 2.0;
            let mut b = chip_buffer.borrow_with(fonts);
            b.draw(cache, self.theme.accent, |x, y, cw, ch, c| {
                blit(x + cx as i32, y + cy as i32, cw, ch, c)
            });
        }

        px
    }
}

/// Straight RGBA to the premultiplied BGRA that `wl_shm` wants.
pub fn to_shm(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len());
    for p in rgba.chunks_exact(4) {
        let a = p[3] as u32;
        let r = (p[0] as u32 * a / 255) as u8;
        let g = (p[1] as u32 * a / 255) as u8;
        let b = (p[2] as u32 * a / 255) as u8;
        out.extend_from_slice(&[b, g, r, p[3]]);
    }
    out
}
