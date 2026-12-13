use crate::config::{Animation, VarMap};
use crate::mascot::behavior::{Action, ActionError};
use crate::mascot::env::{self, BorderKind};
use crate::mascot::{EnvironmentView, Mascot, Rng};
use crate::render::imageset::java_round;

use super::base::Base;

/// 重力で落下し、移動経路を刻んで床・壁と衝突する位置を探す。
pub(super) struct FallAction {
    pub base: Base,
    velocity_x: f64,
    velocity_y: f64,
    mod_x: f64,
    mod_y: f64,
    scaling: f64,
}

impl FallAction {
    pub(super) fn new(attrs: VarMap, animations: Vec<Animation>) -> FallAction {
        FallAction {
            base: Base::new(attrs, animations),
            velocity_x: 0.0,
            velocity_y: 0.0,
            mod_x: 0.0,
            mod_y: 0.0,
            scaling: 1.0,
        }
    }
}

fn border_on(
    env: &dyn EnvironmentView,
    kind: BorderKind,
    look_right: bool,
    anchor: (i32, i32),
) -> bool {
    env::resolve_border(env, kind, anchor, look_right, env.multiscreen()).is_some()
}

/// Fall と FallWithIE が共有する落下処理。
pub(super) fn fall_tick(
    a: &mut FallAction,
    mascot: &mut Mascot,
    env: &dyn EnvironmentView,
) -> Result<(), ActionError> {
    if a.velocity_x != 0.0 {
        mascot.set_look_right(a.velocity_x > 0.0);
    }

    // 速度は初期化時にスケール済みなので、ここでスケールするのは重力だけ。
    let rx = a.base.f64_attr(mascot, env, "RegistanceX", 0.05)?;
    let ry = a.base.f64_attr(mascot, env, "RegistanceY", 0.1)?;
    let gravity = a.base.f64_attr(mascot, env, "Gravity", 2.0)?;
    a.velocity_x -= a.velocity_x * rx;
    a.velocity_y = a.velocity_y - a.velocity_y * ry + gravity * a.scaling;
    let vx = a.velocity_x;
    let vy = a.velocity_y;

    a.base.vars.inject("VelocityX", vx);
    a.base.vars.inject("VelocityY", vy);

    // 丸めで失われる小数部分は次の tick に持ち越す。
    a.mod_x += vx % 1.0;
    a.mod_y += vy % 1.0;
    let dx = java_round(vx + a.mod_x);
    let dy = java_round(vy + a.mod_y);
    a.mod_x %= 1.0;
    a.mod_y %= 1.0;

    let dev = 1.max(dx.abs()).max(dy.abs());

    let (anchor_x, anchor_y) = mascot.anchor();
    let look_right = mascot.look_right();
    // 上向きの補助走査で、上のモニターの床に引き戻さない。
    let origin = (!env.multiscreen()).then(|| env::resolve_work_area(env, mascot.anchor()));
    'outer: for i in 0..=dev {
        let x = anchor_x + dx * i / dev;
        let y = anchor_y + dy * i / dev;

        if dy > 0 {
            // 窓が移動しても床をすり抜けないよう、落下中はアンカーより上も走査する。
            for j in -80..=0 {
                let point = (x, y + j);
                mascot.set_anchor(point);
                let on_floor = match origin {
                    Some(slot) if point.1 < anchor_y => env::resolve_border_in(
                        env,
                        BorderKind::Floor,
                        point,
                        look_right,
                        false,
                        slot,
                    )
                    .is_some(),
                    _ => border_on(env, BorderKind::Floor, look_right, point),
                };
                if on_floor {
                    break 'outer;
                }
            }
        } else {
            mascot.set_anchor((x, y));
        }
        let current = mascot.anchor();
        if border_on(env, BorderKind::Wall, look_right, current) {
            break;
        }
    }

    a.base.apply_effective_animation(mascot, env)
}

impl Action for FallAction {
    fn init(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.base.init(mascot);
        self.scaling = mascot.scale();
        // 資産互換のため、初速は整数に切り捨ててから倍率を掛ける。
        self.velocity_x = f64::from(crate::config::script::to_java_int(self.base.f64_attr(
            mascot,
            env,
            "InitialVX",
            0.0,
        )?)) * self.scaling;
        self.velocity_y = f64::from(crate::config::script::to_java_int(self.base.f64_attr(
            mascot,
            env,
            "InitialVY",
            0.0,
        )?)) * self.scaling;
        Ok(())
    }

    fn has_next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        if !self.base.base_has_next(mascot, env)? {
            return Ok(false);
        }
        let anchor = mascot.anchor();
        let look_right = mascot.look_right();
        // 上昇中は床に接していても継続する。
        let up_or_not_floor =
            self.velocity_y < 0.0 || !border_on(env, BorderKind::Floor, look_right, anchor);
        Ok(up_or_not_floor && !border_on(env, BorderKind::Wall, look_right, anchor))
    }

    fn next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.base.next_pre(mascot, env)?;
        fall_tick(self, mascot, env)
    }

    fn is_draggable(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        self.base.draggable(mascot, env)
    }
}

pub(super) struct DraggedAction {
    base: Base,
    foot_x: f64,
    foot_dx: f64,
    time_to_resist: i32,
    scaling: f64,
}

impl DraggedAction {
    pub(super) fn new(attrs: VarMap, animations: Vec<Animation>) -> DraggedAction {
        DraggedAction {
            base: Base::new(attrs, animations),
            foot_x: 0.0,
            foot_dx: 0.0,
            time_to_resist: 250,
            scaling: 1.0,
        }
    }
}

impl Action for DraggedAction {
    fn init(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.base.init(mascot);
        self.scaling = mascot.scale();
        let offset_x = self.base.num_attr(mascot, env, "OffsetX", 0)?;
        self.foot_x = f64::from(env.cursor().x + java_round(f64::from(offset_x) * self.scaling));
        self.time_to_resist = 250;
        Ok(())
    }

    fn has_next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        Ok(self.base.base_has_next(mascot, env)? && self.get_time(mascot) < self.time_to_resist)
    }

    fn next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.base.next_pre_clear_hotspots(mascot)?;

        mascot.set_look_right(false);
        mascot.set_dragging(true);

        let cursor = env.cursor();

        let mut offset_x =
            java_round(f64::from(self.num_attr(mascot, env, "OffsetX", 0)?) * self.scaling);
        let mut offset_y =
            java_round(f64::from(self.num_attr(mascot, env, "OffsetY", 120)?) * self.scaling);
        if self
            .base
            .text_attr("OffsetType")
            .unwrap_or_else(|| "ImageAnchor".to_string())
            == "Origin"
        {
            // 現 tick のアニメ適用前なので、前 tick の画像中心が基準。
            // 画像がなければ倍率を掛けたオフセットをそのまま使う。
            if let Some(img) = mascot.image() {
                let center = img.center;
                offset_x = center.0 - offset_x;
                offset_y = center.1 - offset_y;
            }
        }

        // カーソルと離れている間は抵抗までの時間をリセットする。
        if (cursor.x + offset_x - mascot.anchor().0).abs() >= 5 {
            self.base.set_time(mascot, 0);
        }

        // 足の座標と速度をアニメの選択前に注入する。
        let new_x = cursor.x;
        self.foot_dx = (self.foot_dx + (f64::from(new_x) - self.foot_x) * 0.1) * 0.8;
        self.foot_x += self.foot_dx;
        self.base.vars.inject("FootDX", self.foot_dx);
        self.base.vars.inject("FootX", self.foot_x);

        self.base.apply_effective_animation(mascot, env)?;

        mascot.set_anchor((cursor.x + offset_x, cursor.y + offset_y));

        // 抵抗まで残り 1 tick のときだけ乱数を消費する。
        if self.get_time(mascot) == self.time_to_resist - 1 && rng.unit() >= 0.1 {
            self.time_to_resist += 1;
        }
        Ok(())
    }

    fn is_draggable(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        self.base.draggable(mascot, env)
    }
}

impl DraggedAction {
    fn get_time(&self, mascot: &Mascot) -> i32 {
        self.base.get_time(mascot)
    }

    fn num_attr(
        &mut self,
        mascot: &Mascot,
        env: &dyn EnvironmentView,
        key: &str,
        default: i32,
    ) -> Result<i32, ActionError> {
        self.base.num_attr(mascot, env, key, default)
    }
}

pub(super) struct RegistAction {
    base: Base,
    scaling: f64,
}

impl RegistAction {
    pub(super) fn new(attrs: VarMap, animations: Vec<Animation>) -> RegistAction {
        RegistAction {
            base: Base::new(attrs, animations),
            scaling: 1.0,
        }
    }

    /// Origin の場合、画像があればその中心を基準に補正する。
    fn offset_x(&mut self, mascot: &Mascot, env: &dyn EnvironmentView) -> Result<i32, ActionError> {
        let offset_x = self.base.num_attr(mascot, env, "OffsetX", 0)?;
        let scaled = java_round(f64::from(offset_x) * self.scaling);
        if self
            .base
            .text_attr("OffsetType")
            .unwrap_or_else(|| "ImageAnchor".to_string())
            == "Origin"
        {
            if let Some(img) = mascot.image() {
                return Ok(img.center.0 - scaled);
            }
        }
        Ok(scaled)
    }
}

impl Action for RegistAction {
    fn init(
        &mut self,
        mascot: &mut Mascot,
        _env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.base.init(mascot);
        self.scaling = mascot.scale();
        Ok(())
    }

    fn has_next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        // カーソルとの距離は X 軸だけで判定する。
        if !self.base.base_has_next(mascot, env)? {
            return Ok(false);
        }
        let offset_x = self.offset_x(mascot, env)?;
        let cursor_x = env.cursor().x;
        Ok((cursor_x - mascot.anchor().0 + offset_x).abs() < 5)
    }

    fn next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.base.next_pre_clear_hotspots(mascot)?;

        mascot.set_dragging(true);

        self.base.apply_effective_animation(mascot, env)?;

        // アニメ終了時だけ乱数で向きを選び、落下に移る。
        let rel = self.base.get_time(mascot);
        let dur = self.base.tolerant_anim_duration(mascot, env)?;
        if rel + 1 >= dur {
            let look_right = rng.unit() < 0.5;
            mascot.set_look_right(look_right);
            return Err(ActionError::LostGround);
        }
        Ok(())
    }

    fn is_draggable(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        self.base.draggable(mascot, env)
    }
}
