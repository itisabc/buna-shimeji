use crate::config::{Animation, VarMap};
use crate::mascot::behavior::{Action, ActionError};
use crate::mascot::{AffordanceArrival, EnvironmentView, Mascot, Rng};
use crate::render::imageset::java_round;

use super::affordance::{
    affordance_target_anchor, find_affordance_target, CHARACTERISTIC_BREED, CHARACTERISTIC_SCAN,
    PARAM_BEHAVIOR, PARAM_TARGET_BEHAVIOR, PARAM_TARGET_LOOK,
};
use super::base::Base;
use super::bordered::breed::BreedDelegate;

pub(super) struct JumpAction {
    base: Base,
    scaling: f64,
}

impl JumpAction {
    pub(super) fn new(attrs: VarMap, animations: Vec<Animation>) -> JumpAction {
        JumpAction {
            base: Base::new(attrs, animations),
            scaling: 1.0,
        }
    }
}

impl Action for JumpAction {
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
        if !self.base.base_has_next(mascot, env)? {
            return Ok(false);
        }
        let target_x = self.base.num_attr(mascot, env, "TargetX", 0)?;
        let target_y = self.base.num_attr(mascot, env, "TargetY", 0)?;
        let (ax, ay) = mascot.anchor();
        let distance_x = f64::from(target_x - ax);
        let distance_y = f64::from(target_y - ay) - distance_x.abs() / 2.0;
        let distance = (distance_x * distance_x + distance_y * distance_y).sqrt();
        Ok(distance != 0.0)
    }

    fn next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.base.next_pre(mascot, env)?;

        let target_x = self.base.num_attr(mascot, env, "TargetX", 0)?;
        let target_y = self.base.num_attr(mascot, env, "TargetY", 0)?;
        let velocity = self.base.f64_attr(mascot, env, "VelocityParam", 20.0)? * self.scaling;
        if mascot.anchor().0 != target_x {
            mascot.set_look_right(mascot.anchor().0 < target_x);
        }

        let (ax, ay) = mascot.anchor();
        let distance_x = f64::from(target_x - ax);
        let distance_y = f64::from(target_y - ay) - distance_x.abs() / 2.0;
        let distance = (distance_x * distance_x + distance_y * distance_y).sqrt();

        if distance != 0.0 {
            let velocity_x = velocity * distance_x / distance;
            let velocity_y = velocity * distance_y / distance;
            self.base.vars.inject("VelocityX", velocity_x);
            self.base.vars.inject("VelocityY", velocity_y);
            let (ax, ay) = mascot.anchor();
            mascot.set_anchor((ax + java_round(velocity_x), ay + java_round(velocity_y)));
            self.base.apply_effective_animation(mascot, env)?;
        }

        if distance <= velocity {
            mascot.set_anchor((target_x, target_y));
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

/// 放物線ジャンプに加え、`BornInterval` ごとに増殖する。
pub(super) struct BreedJumpAction {
    jump: JumpAction,
    delegate: BreedDelegate,
}

impl BreedJumpAction {
    pub(super) fn new(attrs: VarMap, animations: Vec<Animation>) -> BreedJumpAction {
        BreedJumpAction {
            jump: JumpAction::new(attrs, animations),
            delegate: BreedDelegate::new(),
        }
    }
}

impl Action for BreedJumpAction {
    fn init(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.jump.init(mascot, env, rng)?;
        self.delegate.init_scaling(mascot);
        self.delegate
            .validate_born_count(&mut self.jump.base, mascot, env)?;
        self.delegate
            .validate_born_interval(&mut self.jump.base, mascot, env)?;
        Ok(())
    }

    fn has_next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        self.jump.has_next(mascot, env, rng)
    }

    fn next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.jump.next(mascot, env, rng)?;

        if self
            .delegate
            .is_interval_frame(&mut self.jump.base, mascot, env)?
            && self.delegate.is_enabled(&mut self.jump.base, mascot, env)?
        {
            self.delegate.breed(&mut self.jump.base, mascot, env)?;
        }
        Ok(())
    }

    fn is_draggable(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        self.jump.is_draggable(mascot, env, rng)
    }
}

const DEFAULT_VELOCITY: f64 = 20.0;

/// アフォーダンス保持者へ跳び、自分と相手の Behavior を到達時に切り替える。
pub(super) struct ScanJumpAction {
    base: Base,
    scaling: f64,
    affordance: String,
    target_index: Option<usize>,
}

impl ScanJumpAction {
    pub(super) fn new(attrs: VarMap, animations: Vec<Animation>) -> ScanJumpAction {
        ScanJumpAction {
            base: Base::new(attrs, animations),
            scaling: 1.0,
            affordance: String::new(),
            target_index: None,
        }
    }

    fn behavior(&mut self) -> String {
        self.base.text_attr(PARAM_BEHAVIOR).unwrap_or_default()
    }

    fn target_behavior(&mut self) -> String {
        self.base
            .text_attr(PARAM_TARGET_BEHAVIOR)
            .unwrap_or_default()
    }

    /// 跳び上がるため、垂直距離を水平距離に応じて補正する。
    fn parabolic_distance(anchor: (i32, i32), target: (i32, i32)) -> (f64, f64) {
        let distance_x = f64::from(target.0 - anchor.0);
        let distance_y = f64::from(target.1 - anchor.1) - distance_x.abs() / 2.0;
        (distance_x, distance_y)
    }
}

impl Action for ScanJumpAction {
    fn init(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.base.init(mascot);
        self.scaling = mascot.scale();
        // 探索中は自分のアフォーダンスを放送しない。
        mascot.clear_affordances();
        // 相手がいなければ継続できないため、目標座標を注入しない。
        self.affordance = self.base.text_attr("Affordance").unwrap_or_default();
        self.target_index = find_affordance_target(env, &self.affordance);
        if let Some(anchor) = affordance_target_anchor(env, self.target_index, &self.affordance) {
            self.base.vars.inject("TargetX", f64::from(anchor.0));
            self.base.vars.inject("TargetY", f64::from(anchor.1));
        }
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
        Ok(affordance_target_anchor(env, self.target_index, &self.affordance).is_some())
    }

    fn next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.base.next_pre(mascot, env)?;

        mascot.clear_affordances();

        let Some(target) = affordance_target_anchor(env, self.target_index, &self.affordance)
        else {
            return Ok(());
        };

        self.base.vars.inject("TargetX", f64::from(target.0));
        self.base.vars.inject("TargetY", f64::from(target.1));

        if mascot.anchor().0 != target.0 {
            mascot.set_look_right(mascot.anchor().0 < target.0);
        }

        let (distance_x, distance_y) = Self::parabolic_distance(mascot.anchor(), target);
        let distance = (distance_x * distance_x + distance_y * distance_y).sqrt();
        let velocity = self
            .base
            .f64_attr(mascot, env, "VelocityParam", DEFAULT_VELOCITY)?
            * self.scaling;

        if distance != 0.0 {
            let velocity_x = velocity * distance_x / distance;
            let velocity_y = velocity * distance_y / distance;
            self.base.vars.inject("VelocityX", velocity_x);
            self.base.vars.inject("VelocityY", velocity_y);
            let (ax, ay) = mascot.anchor();
            mascot.set_anchor((ax + java_round(velocity_x), ay + java_round(velocity_y)));
            self.base.apply_effective_animation(mascot, env)?;
        }

        if distance <= velocity {
            mascot.set_anchor(target);
            let behavior = self.behavior();
            let target_behavior = self.target_behavior();
            let flip_look = self.base.bool_attr(mascot, env, PARAM_TARGET_LOOK, false)?;
            mascot.request_affordance_arrival(AffordanceArrival {
                behavior,
                target_index: self.target_index,
                target_behavior: Some(target_behavior),
                flip_look,
            });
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

/// `Characteristics` で探索・増殖を有効にするジャンプ。
/// 探索しない場合は `TargetX` / `TargetY` へ跳ぶだけで Behavior は切り替えない。
pub(super) struct ComplexJumpAction {
    base: Base,
    delegate: BreedDelegate,
    scaling: f64,
    affordance: String,
    target_index: Option<usize>,
    breed_enabled: bool,
    scan_enabled: bool,
}

impl ComplexJumpAction {
    pub(super) fn new(attrs: VarMap, animations: Vec<Animation>) -> ComplexJumpAction {
        ComplexJumpAction {
            base: Base::new(attrs, animations),
            delegate: BreedDelegate::new(),
            scaling: 1.0,
            affordance: String::new(),
            target_index: None,
            breed_enabled: false,
            scan_enabled: false,
        }
    }

    fn behavior(&mut self) -> String {
        self.base.text_attr(PARAM_BEHAVIOR).unwrap_or_default()
    }

    fn target_behavior(&mut self) -> String {
        self.base
            .text_attr(PARAM_TARGET_BEHAVIOR)
            .unwrap_or_default()
    }

    fn parse_characteristics(
        &mut self,
        mascot: &Mascot,
        env: &dyn EnvironmentView,
    ) -> Result<(), ActionError> {
        self.breed_enabled = false;
        self.scan_enabled = false;
        let characteristics = self.base.text_attr("Characteristics").unwrap_or_default();
        if characteristics.is_empty() {
            return Ok(());
        }
        for characteristic in characteristics.split(',') {
            if characteristic == CHARACTERISTIC_BREED {
                self.breed_enabled = true;
            } else if characteristic == CHARACTERISTIC_SCAN {
                self.scan_enabled = true;
            }
        }
        if self.breed_enabled {
            self.delegate.init_scaling(mascot);
            self.delegate
                .validate_born_count(&mut self.base, mascot, env)?;
            self.delegate
                .validate_born_interval(&mut self.base, mascot, env)?;
        }
        Ok(())
    }
}

impl Action for ComplexJumpAction {
    fn init(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.base.init(mascot);
        self.scaling = mascot.scale();
        self.parse_characteristics(mascot, env)?;
        if self.scan_enabled {
            mascot.clear_affordances();
            self.affordance = self.base.text_attr("Affordance").unwrap_or_default();
            self.target_index = find_affordance_target(env, &self.affordance);
            if let Some(anchor) = affordance_target_anchor(env, self.target_index, &self.affordance)
            {
                self.base.vars.inject("TargetX", f64::from(anchor.0));
                self.base.vars.inject("TargetY", f64::from(anchor.1));
            }
        }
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
        if self.scan_enabled {
            return Ok(
                affordance_target_anchor(env, self.target_index, &self.affordance).is_some(),
            );
        }
        let target_x = self.base.num_attr(mascot, env, "TargetX", 0)?;
        let target_y = self.base.num_attr(mascot, env, "TargetY", 0)?;
        let (distance_x, distance_y) =
            ScanJumpAction::parabolic_distance(mascot.anchor(), (target_x, target_y));
        Ok((distance_x * distance_x + distance_y * distance_y).sqrt() != 0.0)
    }

    fn next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.base.next_pre(mascot, env)?;

        let target = if self.scan_enabled {
            // 探索中は自分のアフォーダンスを放送しない。
            mascot.clear_affordances();
            let Some(anchor) = affordance_target_anchor(env, self.target_index, &self.affordance)
            else {
                return Ok(());
            };
            self.base.vars.inject("TargetX", f64::from(anchor.0));
            self.base.vars.inject("TargetY", f64::from(anchor.1));
            anchor
        } else {
            let target_x = self.base.num_attr(mascot, env, "TargetX", 0)?;
            let target_y = self.base.num_attr(mascot, env, "TargetY", 0)?;
            (target_x, target_y)
        };

        if mascot.anchor().0 != target.0 {
            mascot.set_look_right(mascot.anchor().0 < target.0);
        }

        let (distance_x, distance_y) = ScanJumpAction::parabolic_distance(mascot.anchor(), target);
        let distance = (distance_x * distance_x + distance_y * distance_y).sqrt();
        let velocity = self
            .base
            .f64_attr(mascot, env, "VelocityParam", DEFAULT_VELOCITY)?
            * self.scaling;

        if distance != 0.0 {
            let velocity_x = velocity * distance_x / distance;
            let velocity_y = velocity * distance_y / distance;
            self.base.vars.inject("VelocityX", velocity_x);
            self.base.vars.inject("VelocityY", velocity_y);
            let (ax, ay) = mascot.anchor();
            mascot.set_anchor((ax + java_round(velocity_x), ay + java_round(velocity_y)));
            self.base.apply_effective_animation(mascot, env)?;
        }

        if distance <= velocity {
            mascot.set_anchor(target);
            if self.scan_enabled {
                let behavior = self.behavior();
                let target_behavior = self.target_behavior();
                let flip_look = self.base.bool_attr(mascot, env, PARAM_TARGET_LOOK, false)?;
                mascot.request_affordance_arrival(AffordanceArrival {
                    behavior,
                    target_index: self.target_index,
                    target_behavior: Some(target_behavior),
                    flip_look,
                });
            }
        }

        if self.breed_enabled
            && self
                .delegate
                .is_interval_frame(&mut self.base, mascot, env)?
            && self.delegate.is_enabled(&mut self.base, mascot, env)?
        {
            self.delegate.breed(&mut self.base, mascot, env)?;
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
