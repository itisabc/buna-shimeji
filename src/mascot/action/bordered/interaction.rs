use crate::config::{Animation, VarMap};
use crate::mascot::animation::{animation_duration, animation_pose_at, apply_pose};
use crate::mascot::behavior::{Action, ActionError};
use crate::mascot::{AffordanceArrival, EnvironmentView, Mascot, Rng};

use super::super::affordance::{
    affordance_target_anchor, find_affordance_target, PARAM_BEHAVIOR, PARAM_TARGET_BEHAVIOR,
    PARAM_TARGET_LOOK,
};
use super::movement::{has_turning_animation, select_turn_animation, TurnAnimMode};
use super::{AnimateAction, Bordered};

/// アンカーが他個体と重なる間だけ続け、最終フレームで自分の Behavior を切り替える。
pub(in crate::mascot::action) struct InteractAction {
    animate: AnimateAction,
}

impl InteractAction {
    pub(in crate::mascot::action) fn new(
        attrs: VarMap,
        animations: Vec<Animation>,
    ) -> InteractAction {
        InteractAction {
            animate: AnimateAction::new(attrs, animations),
        }
    }

    fn behavior(&mut self) -> String {
        self.animate
            .bordered
            .base
            .text_attr(PARAM_BEHAVIOR)
            .unwrap_or_default()
    }
}

impl Action for InteractAction {
    fn init(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.animate.init(mascot, env, rng)
    }

    fn has_next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        Ok(self.animate.has_next(mascot, env, rng)? && env.overlapping_mascots_at(mascot.anchor()))
    }

    fn next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.animate.next(mascot, env, rng)?;

        let time = self.animate.bordered.base.get_time(mascot);
        let duration = self
            .animate
            .bordered
            .base
            .tolerant_anim_duration(mascot, env)?;
        if (time == duration - 1 || duration == 1) && !self.behavior().trim().is_empty() {
            let behavior = self.behavior();
            mascot.request_affordance_arrival(AffordanceArrival {
                behavior,
                target_index: None,
                target_behavior: None,
                flip_look: false,
            });
        }
        Ok(())
    }

    fn is_draggable(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        self.animate.is_draggable(mascot, env, rng)
    }
}

/// その場でアフォーダンス保持者を追跡し、最終フレームで自分と相手の Behavior を切り替える。
/// `TargetBehavior` が空なら相手は変更しない。
pub(in crate::mascot::action) struct ScanInteractAction {
    pub bordered: Bordered,
    has_turning: Option<bool>,
    turning: bool,
    affordance: String,
    target_index: Option<usize>,
}

impl ScanInteractAction {
    pub(in crate::mascot::action) fn new(
        attrs: VarMap,
        animations: Vec<Animation>,
    ) -> ScanInteractAction {
        ScanInteractAction {
            bordered: Bordered::new(attrs, animations),
            has_turning: None,
            turning: false,
            affordance: String::new(),
            target_index: None,
        }
    }

    fn behavior(&mut self) -> String {
        self.bordered
            .base
            .text_attr(PARAM_BEHAVIOR)
            .unwrap_or_default()
    }

    fn target_behavior(&mut self) -> String {
        self.bordered
            .base
            .text_attr(PARAM_TARGET_BEHAVIOR)
            .unwrap_or_default()
    }

    /// 転回状態に合うアニメの長さを使い、見つからなければ共通の判定に戻る。
    fn selected_anim_duration(
        &mut self,
        mascot: &Mascot,
        env: &dyn EnvironmentView,
    ) -> Result<i32, ActionError> {
        match select_turn_animation(
            TurnAnimMode::Automatic,
            &mut self.bordered,
            self.turning,
            mascot,
            env,
        )? {
            Some(index) => Ok(animation_duration(&self.bordered.base.animations[index])),
            None => self.bordered.base.tolerant_anim_duration(mascot, env),
        }
    }
}

impl Action for ScanInteractAction {
    fn init(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.has_turning = None;
        self.turning = false;
        self.bordered.init_common(mascot, env)?;
        // 探索中は放送せず、相手が見つかるまで座標を注入しない。
        mascot.clear_affordances();
        self.affordance = self
            .bordered
            .base
            .text_attr("Affordance")
            .unwrap_or_default();
        self.target_index = None;
        Ok(())
    }

    fn has_next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        if !self.bordered.base.base_has_next(mascot, env)? {
            return Ok(false);
        }
        Ok(self.turning
            || self.bordered.base.get_time(mascot) < self.selected_anim_duration(mascot, env)?)
    }

    fn next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.bordered.base.next_pre(mascot, env)?;
        self.bordered.border_tick(mascot, env);
        mascot.clear_affordances();
        self.bordered.check_on_border(mascot, env)?;

        if affordance_target_anchor(env, self.target_index, &self.affordance).is_none() {
            self.target_index = find_affordance_target(env, &self.affordance);
        }
        let Some(target) = affordance_target_anchor(env, self.target_index, &self.affordance)
        else {
            return Ok(());
        };
        self.bordered
            .base
            .vars
            .inject("TargetX", f64::from(target.0));
        self.bordered
            .base
            .vars
            .inject("TargetY", f64::from(target.1));

        if mascot.anchor().0 != target.0 {
            let look_right = mascot.look_right();
            self.turning = has_turning_animation(&mut self.has_turning, &self.bordered)
                && (self.turning || (mascot.anchor().0 < target.0) != look_right);
            mascot.set_look_right(mascot.anchor().0 < target.0);
        }

        // 転回中に経過した分を引き、転回後のアニメを先頭から進める。
        let mut anim_index = select_turn_animation(
            TurnAnimMode::Automatic,
            &mut self.bordered,
            self.turning,
            mascot,
            env,
        )?;
        if self.turning {
            let duration = anim_index
                .map(|i| animation_duration(&self.bordered.base.animations[i]))
                .unwrap_or(0);
            if self.bordered.base.get_time(mascot) >= duration {
                let rewound = self.bordered.base.get_time(mascot) - duration;
                self.bordered.base.set_time(mascot, rewound);
                self.turning = false;
                anim_index = select_turn_animation(
                    TurnAnimMode::Automatic,
                    &mut self.bordered,
                    self.turning,
                    mascot,
                    env,
                )?;
            }
        }

        if let Some(index) = anim_index {
            let rel = self.bordered.base.get_time(mascot);
            if let Some(pose) = animation_pose_at(&self.bordered.base.animations[index], rel) {
                apply_pose(pose, mascot);
            }
        }

        let duration = self.selected_anim_duration(mascot, env)?;
        let time = self.bordered.base.get_time(mascot);
        let behavior = self.behavior();
        if !self.turning && (time == duration - 1 || duration == 1) && !behavior.trim().is_empty() {
            let target_behavior = self.target_behavior();
            let target_behavior = (!target_behavior.trim().is_empty()).then_some(target_behavior);
            let flip_look = self
                .bordered
                .base
                .bool_attr(mascot, env, PARAM_TARGET_LOOK, false)?;
            mascot.request_affordance_arrival(AffordanceArrival {
                behavior,
                target_index: self.target_index,
                target_behavior,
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
        self.bordered.base.draggable(mascot, env)
    }
}
