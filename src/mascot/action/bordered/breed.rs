use crate::config::script::EvalError;
use crate::config::{Animation, VarMap};
use crate::mascot::behavior::{Action, ActionError};
use crate::mascot::{EnvironmentView, Mascot, Rng};
use crate::render::imageset::java_round;

use super::super::base::Base;
use super::movement::MoveAction;
use super::{animate_tick, Bordered};

const BREED_DEFAULT_BORN_X: i32 = 0;
const BREED_DEFAULT_BORN_Y: i32 = 0;
const BREED_DEFAULT_BORN_BEHAVIOR: &str = "";
const BREED_DEFAULT_BORN_MASCOT: &str = "";
const BREED_DEFAULT_BORN_TRANSIENT: bool = false;
const BREED_DEFAULT_BORN_INTERVAL: i32 = 1;
const BREED_DEFAULT_BORN_COUNT: i32 = 1;

/// 増殖を行うアクションが共有する属性評価と出生処理。
#[derive(Debug, Clone, Copy)]
pub(in crate::mascot::action) struct BreedDelegate {
    scaling: f64,
}

impl BreedDelegate {
    pub(in crate::mascot::action) fn new() -> BreedDelegate {
        BreedDelegate { scaling: 1.0 }
    }

    pub(in crate::mascot::action) fn init_scaling(&mut self, mascot: &Mascot) {
        self.scaling = mascot.scale();
    }

    /// `BornTransient` に応じ、Transients または増殖の許可設定を使う。
    pub(in crate::mascot::action) fn is_enabled(
        &self,
        base: &mut Base,
        mascot: &Mascot,
        env: &dyn EnvironmentView,
    ) -> Result<bool, ActionError> {
        let born_transient =
            base.bool_attr(mascot, env, "BornTransient", BREED_DEFAULT_BORN_TRANSIENT)?;
        Ok(if born_transient {
            env.transients_enabled()
        } else {
            env.breeding_allowed()
        })
    }

    /// 0 除算でイベントループを止めないよう、間隔を評価するたびに検証する。
    pub(in crate::mascot::action) fn is_interval_frame(
        &self,
        base: &mut Base,
        mascot: &Mascot,
        env: &dyn EnvironmentView,
    ) -> Result<bool, ActionError> {
        let interval = self.born_interval(base, mascot, env)?;
        Ok(base.get_time(mascot) % interval == 0)
    }

    /// 初期化と tick で同じ正値制約を使う。
    fn born_interval(
        &self,
        base: &mut Base,
        mascot: &Mascot,
        env: &dyn EnvironmentView,
    ) -> Result<i32, ActionError> {
        let interval = base.num_attr(mascot, env, "BornInterval", BREED_DEFAULT_BORN_INTERVAL)?;
        if interval < 1 {
            return Err(ActionError::Eval(EvalError {
                expr: "BornInterval".to_string(),
                message: "BornInterval must be positive".to_string(),
            }));
        }
        Ok(interval)
    }

    pub(in crate::mascot::action) fn validate_born_count(
        &self,
        base: &mut Base,
        mascot: &Mascot,
        env: &dyn EnvironmentView,
    ) -> Result<(), ActionError> {
        let born_count = base.num_attr(mascot, env, "BornCount", BREED_DEFAULT_BORN_COUNT)?;
        if born_count < 1 {
            return Err(ActionError::Eval(EvalError {
                expr: "BornCount".to_string(),
                message: "BornCount must be positive".to_string(),
            }));
        }
        Ok(())
    }

    pub(in crate::mascot::action) fn validate_born_interval(
        &self,
        base: &mut Base,
        mascot: &Mascot,
        env: &dyn EnvironmentView,
    ) -> Result<(), ActionError> {
        self.born_interval(base, mascot, env).map(|_| ())
    }

    pub(in crate::mascot::action) fn breed(
        &self,
        base: &mut Base,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
    ) -> Result<(), ActionError> {
        let born_x = base.num_attr(mascot, env, "BornX", BREED_DEFAULT_BORN_X)?;
        let born_y = base.num_attr(mascot, env, "BornY", BREED_DEFAULT_BORN_Y)?;
        let born_mascot = base
            .text_attr("BornMascot")
            .unwrap_or_else(|| BREED_DEFAULT_BORN_MASCOT.to_string());
        let born_behavior = base
            .text_attr("BornBehavior")
            .unwrap_or_else(|| BREED_DEFAULT_BORN_BEHAVIOR.to_string());
        let born_count = base.num_attr(mascot, env, "BornCount", BREED_DEFAULT_BORN_COUNT)?;

        // 画像セットはここでは解決しない。指定名を渡し、省略時だけ親のセットを継ぐ。
        let child_type: String = if !born_mascot.is_empty() {
            born_mascot
        } else {
            mascot.image_set_name().to_string()
        };

        let (ax, ay) = mascot.anchor();
        let look_right = mascot.look_right();
        let born_x_scaled = java_round(f64::from(born_x) * self.scaling);
        let born_y_scaled = java_round(f64::from(born_y) * self.scaling);
        let anchor = if look_right {
            (ax - born_x_scaled, ay + born_y_scaled)
        } else {
            (ax + born_x_scaled, ay + born_y_scaled)
        };

        for _index in 0..born_count {
            // マスコット集合は走査中に変えず、次 tick に出生を反映する。
            env.queue_spawn(&child_type, anchor, look_right, &born_behavior);
        }
        Ok(())
    }
}

pub(in crate::mascot::action) struct BreedAction {
    pub bordered: Bordered,
    delegate: BreedDelegate,
}

impl BreedAction {
    pub(in crate::mascot::action) fn new(attrs: VarMap, animations: Vec<Animation>) -> BreedAction {
        BreedAction {
            bordered: Bordered::new(attrs, animations),
            delegate: BreedDelegate::new(),
        }
    }

    fn is_penultimate_frame(
        &mut self,
        mascot: &Mascot,
        env: &dyn EnvironmentView,
    ) -> Result<bool, ActionError> {
        Ok(self.bordered.base.get_time(mascot)
            == self.bordered.base.tolerant_anim_duration(mascot, env)? - 1)
    }
}

impl Action for BreedAction {
    fn init(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.bordered.init_common(mascot, env)?;
        self.delegate.init_scaling(mascot);
        self.delegate
            .validate_born_count(&mut self.bordered.base, mascot, env)?;
        Ok(())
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
        animate_tick(&mut self.bordered, mascot, env)?;

        if self.is_penultimate_frame(mascot, env)?
            && self
                .delegate
                .is_enabled(&mut self.bordered.base, mascot, env)?
        {
            self.delegate.breed(&mut self.bordered.base, mascot, env)?;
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

/// 移動中、転回していなければ `BornInterval` ごとに増殖する。
pub(in crate::mascot::action) struct BreedMoveAction {
    pub move_action: MoveAction,
    delegate: BreedDelegate,
}

impl BreedMoveAction {
    pub(in crate::mascot::action) fn new(
        attrs: VarMap,
        animations: Vec<Animation>,
    ) -> BreedMoveAction {
        BreedMoveAction {
            move_action: MoveAction::new(attrs, animations),
            delegate: BreedDelegate::new(),
        }
    }
}

impl Action for BreedMoveAction {
    fn init(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.move_action.init(mascot, env, rng)?;
        self.delegate.init_scaling(mascot);
        self.delegate
            .validate_born_count(&mut self.move_action.bordered.base, mascot, env)?;
        self.delegate
            .validate_born_interval(&mut self.move_action.bordered.base, mascot, env)?;
        Ok(())
    }

    fn has_next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        self.move_action.has_next(mascot, env, rng)
    }

    fn next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.move_action.bordered.base.next_pre(mascot, env)?;
        self.move_action.move_tick(mascot, env)?;

        if self
            .delegate
            .is_interval_frame(&mut self.move_action.bordered.base, mascot, env)?
            && !self.move_action.turning
            && self
                .delegate
                .is_enabled(&mut self.move_action.bordered.base, mascot, env)?
        {
            self.delegate
                .breed(&mut self.move_action.bordered.base, mascot, env)?;
        }
        Ok(())
    }

    fn is_draggable(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        self.move_action.bordered.base.draggable(mascot, env)
    }
}
