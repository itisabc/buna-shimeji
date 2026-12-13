use std::f32::consts::{PI, TAU};

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct MotionFrame {
    pub(crate) offset: (i32, i32),
    pub(crate) shape: Option<Shape>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Shape {
    pub sx: f32,
    pub sy: f32,
    pub angle: f32,
    pub pivot_height: f32,
}

#[derive(Clone, Copy)]
pub(crate) enum Motion {
    Breathe,
    Land,
    Stretch,
    Shiver,
    Roll,
    Jump,
}

fn ease(t: f32) -> f32 {
    (1.0 - (PI * t.clamp(0.0, 1.0)).cos()) * 0.5
}

fn arc(t: f32) -> f32 {
    (4.0 * t * (1.0 - t)).max(0.0)
}

impl Motion {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "Breathe" => Self::Breathe,
            "Land" => Self::Land,
            "Stretch" => Self::Stretch,
            "Shiver" => Self::Shiver,
            "Roll" => Self::Roll,
            "Jump" => Self::Jump,
            _ => {
                log::warn!("unknown sprite motion `{name}`; using the original pose");
                return None;
            }
        })
    }

    pub fn sample(self, tick: i32, scale: f64) -> MotionFrame {
        let phase = |period: i32| (tick % period) as f32 / period as f32;
        let mut shape = Shape {
            sx: 1.0,
            sy: 1.0,
            angle: 0.0,
            pivot_height: 0.0,
        };
        let (mut x, mut lift) = (0.0, 0.0);
        match self {
            Self::Breathe => {
                let t = phase(90);
                let breath = ease(t / 0.4) - ease((t - 0.4) / 0.6);
                shape.sx -= 0.035 * breath;
                shape.sy += 0.16 * breath;
            }
            Self::Land => {
                let t = phase(60);
                let squash = 0.33 * arc((t - 0.39) / 0.12) - 0.1 * arc((t - 0.51) / 0.11)
                    + 0.04 * arc((t - 0.62) / 0.1);
                lift = 53.0 * arc(t / 0.4) + 7.0 * arc((t - 0.5) / 0.15);
                shape.sx += 0.84 * squash;
                shape.sy -= squash;
            }
            Self::Stretch => {
                let t = phase(80);
                let stretch = 0.24 * (ease(t / 0.37) - ease((t - 0.55) / 0.23))
                    - 0.04 * arc((t - 0.78) / 0.14);
                shape.sx -= 0.55 * stretch;
                shape.sy += stretch;
                shape.angle = 0.055 * (TAU * t).sin() * ease(2.0 * t.min(1.0 - t));
            }
            Self::Shiver => {
                let t = phase(70);
                let shake = arc(t / 0.27) + arc((t - 0.36) / 0.35);
                x = 3.9 * shake * (44.0 * PI * t).sin();
                shape.angle = 0.038 * shake * (38.0 * PI * t).sin();
                shape.sy -= 0.06 * shake;
            }
            Self::Roll => {
                let t = phase(45);
                let outward = phase(90) < 0.5;
                let flight = (t / 0.69).min(1.0);
                x = -108.0 * if outward { flight } else { 1.0 - flight };
                lift = 76.0 * arc(flight);
                shape.pivot_height = (32.0 * 128.0 / 116.0 * scale) as f32;
                if flight < 1.0 {
                    shape.angle = if outward { -TAU } else { TAU } * ease(flight);
                }
                shape.sy -= 0.2 * arc((t - 0.69) / 0.14);
            }
            Self::Jump => {
                let t = phase(66);
                let squash = 0.26 * (ease(t / 0.22) - ease((t - 0.22) / 0.08))
                    - 0.12 * arc((t - 0.27) / 0.13)
                    + 0.17 * arc((t - 0.69) / 0.12);
                lift = 72.0 * arc((t - 0.28) / 0.42);
                shape.sx += 0.66 * squash;
                shape.sy -= squash;
            }
        }
        let px = |v: f32| (f64::from(v) * scale).round() as i32;
        MotionFrame {
            offset: (px(x), px(-lift)),
            shape: Some(shape),
        }
    }
}
