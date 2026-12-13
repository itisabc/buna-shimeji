use super::imageset::{valid_frame_dimensions, Frame};
use crate::mascot::motion::Shape;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Warp {
    shape: Shape,
    pivot: (f32, f32),
    pub size: (u32, u32),
    pub anchor: (i32, i32),
}

impl Warp {
    pub fn new(src: &Frame, anchor: (i32, i32), shape: Shape) -> Option<Self> {
        let (w, h) = (src.width as f32, src.height as f32);
        let cx = anchor.0 as f32;
        let cy = anchor.1 as f32 - shape.pivot_height;
        let dx = cx.abs().max((w - cx).abs());
        let dy = cy.abs().max((h - cy).abs());
        // 角度ごとに窓をリサイズしない。回転は外接円、他は最大伸縮率と傾きで余白を取る。
        let (pad_x, pad_y) = if shape.pivot_height > 0.0 {
            let radius = dx.hypot(dy);
            (radius + dx - w, radius + dy - h)
        } else {
            (0.28 * dx + 0.08 * dy, 0.33 * dy + 0.08 * dx)
        };
        let px = (pad_x.ceil() as u32).checked_add(1)?;
        let py = (pad_y.ceil() as u32).checked_add(1)?;
        let width = src.width.checked_add(px.checked_mul(2)?)?;
        let height = src.height.checked_add(py.checked_mul(2)?)?;
        if !valid_frame_dimensions(width, height) || src.argb.is_empty() {
            return None;
        }
        Some(Self {
            shape,
            pivot: (cx, cy),
            size: (width, height),
            anchor: (anchor.0 + px as i32, anchor.1 + py as i32),
        })
    }

    pub fn draw(self, src: &Frame, dst: &mut Frame, glow: bool) {
        let (width, height) = self.size;
        let len = (width * height) as usize;
        dst.width = width;
        dst.height = height;
        dst.argb.resize(len, 0);
        dst.glow.resize(if glow { len } else { 0 }, 0);
        let (cx, cy) = self.pivot;
        let (sin, cos) = self.shape.angle.sin_cos();
        let pivot_height = self.shape.pivot_height;
        for row in 0..height {
            let y = (row as f32 + 0.5 - self.anchor.1 as f32) / self.shape.sy + pivot_height;
            for col in 0..width {
                let x = (col as f32 + 0.5 - self.anchor.0 as f32) / self.shape.sx;
                let u = cx + cos * x + sin * y - 0.5;
                let v = cy - sin * x + cos * y - 0.5;
                let index = (row * width + col) as usize;
                let (pixel, blur) = sample(src, u, v, glow);
                dst.argb[index] = pixel;
                if glow {
                    dst.glow[index] = blur;
                }
            }
        }
    }
}

fn sample(src: &Frame, x: f32, y: f32, glow: bool) -> (u32, u8) {
    if x <= -1.0 || y <= -1.0 || x >= src.width as f32 || y >= src.height as f32 {
        return (0, 0);
    }
    let (left, top) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - left as f32, y - top as f32);
    let mut rgba = [0.0; 4];
    let mut blur = 0.0;
    for (row, wy) in [(top, 1.0 - fy), (top + 1, fy)] {
        for (col, wx) in [(left, 1.0 - fx), (left + 1, fx)] {
            if row as u32 >= src.height || col as u32 >= src.width {
                continue;
            }
            let i = row as usize * src.width as usize + col as usize;
            let weight = wx * wy;
            for (sum, value) in rgba.iter_mut().zip(src.argb[i].to_le_bytes()) {
                *sum += weight * f32::from(value);
            }
            if glow {
                blur += weight * f32::from(src.glow[i]);
            }
        }
    }
    (
        u32::from_le_bytes(rgba.map(|v| (v + 0.5) as u8)),
        (blur + 0.5) as u8,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mascot::motion::Motion;

    #[test]
    fn stretch_keeps_feet_planted_and_moves_premultiplied_color_with_glow() {
        let mut src = Frame::from_rgba(32, 32, [255, 0, 0, 128].repeat(32 * 32));
        src.glow.fill(128);
        let mut dst = src.clone();
        let shape = Motion::Stretch.sample(36, 1.0).shape.unwrap();
        let warp = Warp::new(&src, (16, 32), shape).unwrap();
        warp.draw(&src, &mut dst, true);
        let (x, y) = warp.anchor;
        let at = |row: i32| dst.argb[(row * dst.width as i32 + x) as usize];
        assert_ne!(at(y - 35), 0);
        assert_ne!(at(y - 1), 0);
        assert_eq!(at(y + 1), 0);
        for (&pixel, &glow) in dst.argb.iter().zip(&dst.glow) {
            assert_eq!(pixel, u32::from(glow) * 0x01010000);
        }
    }

    #[test]
    fn roll_turns_the_top_to_the_bottom_without_clipping_corners() {
        let mut src = Frame::from_rgba(128, 128, vec![0; 128 * 128 * 4]);
        for i in [0, 127, 127 * 128, 128 * 128 - 1] {
            src.argb[i] = 0xffffffff;
        }
        let mut dst = src.clone();
        for tick in 0..90 {
            let shape = Motion::Roll.sample(tick, 1.0).shape.unwrap();
            let warp = Warp::new(&src, (64, 112), shape).unwrap();
            warp.draw(&src, &mut dst, false);
            let (x, y) = warp.anchor;
            let mut quadrants = [false; 4];
            for (i, pixel) in dst.argb.iter().enumerate() {
                if *pixel != 0 {
                    let col = i as i32 % dst.width as i32;
                    let row = i as i32 / dst.width as i32;
                    quadrants[usize::from(col >= x) + 2 * usize::from(row >= y - 35)] = true;
                }
            }
            assert!(dst.argb.iter().filter(|&&p| p != 0).count() >= 4);
            if tick == 15 {
                assert_eq!(quadrants, [true; 4]);
                assert!(dst
                    .argb
                    .chunks(dst.width as usize)
                    .skip(y as usize + 35)
                    .flatten()
                    .any(|&p| p != 0));
            }
        }
    }
}
