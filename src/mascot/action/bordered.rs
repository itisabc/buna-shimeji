//! 境界付きアクションと共通の境界処理。

use crate::config::{Animation, VarMap};
use crate::mascot::animation::animation_duration;
use crate::mascot::behavior::{Action, ActionError};
use crate::mascot::env::{self, BorderRef};
use crate::mascot::{EnvironmentView, Mascot, Rng, TransformRequest};

use super::base::Base;

pub(super) mod breed;
pub(super) mod interaction;
pub(super) mod movement;
pub(super) mod window;

pub(super) struct Bordered {
    pub base: Base,
    /// `None` は境界制約なし。`Some(None)` は制約ありだがアンカー上に境界がなく、
    /// 境界検査で `LostGround` になる。解決済みトークンはその都度評価する。
    border: Option<Option<BorderRef>>,
}

impl Bordered {
    pub(super) fn new(attrs: VarMap, animations: Vec<Animation>) -> Bordered {
        Bordered {
            base: Base::new(attrs, animations),
            border: None,
        }
    }

    fn pose(attrs: VarMap, animations: Vec<Animation>) -> Bordered {
        let mut bordered = Self::new(attrs, animations);
        bordered.base.read_motion();
        bordered
    }

    pub(super) fn init_common(
        &mut self,
        mascot: &Mascot,
        env: &dyn EnvironmentView,
    ) -> Result<(), ActionError> {
        self.base.init(mascot);
        self.border = match self.base.text_attr("BorderType").as_deref() {
            Some("Ceiling") => Some(env::resolve_border(
                env,
                env::BorderKind::Ceiling,
                mascot.anchor(),
                mascot.look_right(),
                false,
            )),
            Some("Wall") => Some(env::resolve_border(
                env,
                env::BorderKind::Wall,
                mascot.anchor(),
                mascot.look_right(),
                false,
            )),
            Some("Floor") => Some(env::resolve_border(
                env,
                env::BorderKind::Floor,
                mascot.anchor(),
                mascot.look_right(),
                false,
            )),
            _ => None,
        };
        Ok(())
    }

    pub(super) fn border_tick(&mut self, mascot: &mut Mascot, env: &dyn EnvironmentView) {
        if let Some(border) = self.border {
            let (x, y) = mascot.anchor();
            mascot.set_anchor(env::border_move(env, border, (x, y)));
        }
    }

    pub(super) fn check_on_border(
        &self,
        mascot: &Mascot,
        env: &dyn EnvironmentView,
    ) -> Result<(), ActionError> {
        if let Some(border) = self.border {
            if !env::border_is_on(env, border, mascot.anchor()) {
                return Err(ActionError::LostGround);
            }
        }
        Ok(())
    }
}

pub(super) struct AnimateAction {
    pub bordered: Bordered,
}

impl AnimateAction {
    pub(super) fn new(attrs: VarMap, animations: Vec<Animation>) -> AnimateAction {
        AnimateAction {
            bordered: Bordered::pose(attrs, animations),
        }
    }
}

/// Animate と Breed の共通処理。境界に追従してから接地を検査し、アニメを適用する。
fn animate_tick(
    bordered: &mut Bordered,
    mascot: &mut Mascot,
    env: &dyn EnvironmentView,
) -> Result<(), ActionError> {
    bordered.border_tick(mascot, env);
    bordered.check_on_border(mascot, env)?;
    bordered.base.apply_effective_animation(mascot, env)
}

impl Action for AnimateAction {
    fn init(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.bordered.init_common(mascot, env)
    }

    fn has_next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        Ok(self.bordered.base.base_has_next(mascot, env)?
            && self.bordered.base.get_time(mascot)
                < self.bordered.base.tolerant_anim_duration(mascot, env)?)
    }

    fn next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.bordered.base.next_pre(mascot, env)?;
        animate_tick(&mut self.bordered, mascot, env)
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

/// 実資産が使う `TransformBehavior` を優先し、なければ UK 綴りも読む。
const PARAM_TRANSFORM_BEHAVIOR: &str = "TransformBehavior";
const PARAM_TRANSFORM_BEHAVIOUR: &str = "TransformBehaviour";
const PARAM_TRANSFORM_MASCOT: &str = "TransformMascot";

/// アニメ最終フレームで画像セットと Behavior の差し替えを予約する。
/// 差し替えは Manager が個体更新後に適用する。
pub(super) struct TransformAction {
    animate: AnimateAction,
}

impl TransformAction {
    pub(super) fn new(attrs: VarMap, animations: Vec<Animation>) -> TransformAction {
        TransformAction {
            animate: AnimateAction::new(attrs, animations),
        }
    }

    fn maybe_transform(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
    ) -> Result<(), ActionError> {
        if !env.transformation_allowed() {
            return Ok(());
        }
        let time = self.animate.bordered.base.get_time(mascot);
        let duration = self
            .animate
            .bordered
            .base
            .get_animation(mascot, env)?
            .map(animation_duration);
        // アニメが選べなければ差し替えない。
        let Some(duration) = duration else {
            return Ok(());
        };
        if time != duration - 1 && duration != 1 {
            return Ok(());
        }
        let image_set = self
            .animate
            .bordered
            .base
            .text_attr(PARAM_TRANSFORM_MASCOT)
            .unwrap_or_default();
        let behavior = self
            .animate
            .bordered
            .base
            .text_attr(PARAM_TRANSFORM_BEHAVIOR)
            .or_else(|| {
                self.animate
                    .bordered
                    .base
                    .text_attr(PARAM_TRANSFORM_BEHAVIOUR)
            })
            .unwrap_or_default();
        mascot.request_transform(TransformRequest {
            image_set,
            behavior,
        });
        Ok(())
    }
}

impl Action for TransformAction {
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
        self.animate.has_next(mascot, env, rng)
    }

    fn next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.animate.next(mascot, env, rng)?;
        self.maybe_transform(mascot, env)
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

pub(super) struct StayAction {
    pub bordered: Bordered,
}

impl StayAction {
    pub(super) fn new(attrs: VarMap, animations: Vec<Animation>) -> StayAction {
        StayAction {
            bordered: Bordered::pose(attrs, animations),
        }
    }
}

impl Action for StayAction {
    fn init(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.bordered.init_common(mascot, env)
    }

    fn has_next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        self.bordered.base.base_has_next(mascot, env)
    }

    fn next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.bordered.base.next_pre(mascot, env)?;
        self.bordered.border_tick(mascot, env);
        self.bordered.check_on_border(mascot, env)?;
        self.bordered.base.apply_effective_animation(mascot, env)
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

/// アニメ最終フレームで自分を消す。
pub(super) struct SelfDestructAction {
    animate: AnimateAction,
}

impl SelfDestructAction {
    pub(super) fn new(attrs: VarMap, animations: Vec<Animation>) -> SelfDestructAction {
        SelfDestructAction {
            animate: AnimateAction::new(attrs, animations),
        }
    }
}

impl Action for SelfDestructAction {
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
        self.animate.has_next(mascot, env, rng)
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
        if time == duration - 1 || duration == 1 {
            mascot.dispose();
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
