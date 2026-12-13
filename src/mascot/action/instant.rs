use crate::config::VarMap;
use crate::mascot::behavior::{Action, ActionError};
use crate::mascot::{EnvironmentView, Mascot, Rng};

use super::base::Base;

/// `Sound` 属性に指定された効果音を止める。属性がなければすべて止める。
pub(super) struct MuteAction {
    base: Base,
}

impl MuteAction {
    pub(super) fn new(attrs: VarMap) -> MuteAction {
        MuteAction {
            base: Base::new(attrs, Vec::new()),
        }
    }

    /// 同名の効果音を区別するため、画像セット名も渡す。
    fn apply(&mut self, mascot: &Mascot, env: &dyn EnvironmentView) -> Result<(), ActionError> {
        let sound = self.base.text_attr("Sound");
        env.stop_sound(mascot.image_set_name(), sound.as_deref());
        Ok(())
    }
}

impl Action for MuteAction {
    fn init(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.base.init(mascot);
        if self.base.base_has_next(mascot, env)? {
            self.apply(mascot, env)?;
        }
        Ok(())
    }

    fn has_next(
        &mut self,
        _: &mut Mascot,
        _: &dyn EnvironmentView,
        _: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        Ok(false)
    }

    fn next(
        &mut self,
        _: &mut Mascot,
        _: &dyn EnvironmentView,
        _: &mut dyn Rng,
    ) -> Result<(), ActionError> {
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

pub(super) struct LookAction {
    base: Base,
}

impl LookAction {
    pub(super) fn new(attrs: VarMap) -> LookAction {
        LookAction {
            base: Base::new(attrs, Vec::new()),
        }
    }
}

impl Action for LookAction {
    fn init(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.base.init(mascot);
        if self.base.base_has_next(mascot, env)? {
            // `LookRight` 属性がなければ現在の向きを反転する。
            let look_right = self
                .base
                .bool_attr(mascot, env, "LookRight", !mascot.look_right())?;
            mascot.set_look_right(look_right);
        }
        Ok(())
    }

    fn has_next(
        &mut self,
        _: &mut Mascot,
        _: &dyn EnvironmentView,
        _: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        Ok(false)
    }

    fn next(
        &mut self,
        _: &mut Mascot,
        _: &dyn EnvironmentView,
        _: &mut dyn Rng,
    ) -> Result<(), ActionError> {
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

pub(super) struct OffsetAction {
    base: Base,
}

impl OffsetAction {
    pub(super) fn new(attrs: VarMap) -> OffsetAction {
        OffsetAction {
            base: Base::new(attrs, Vec::new()),
        }
    }
}

impl Action for OffsetAction {
    fn init(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.base.init(mascot);
        if self.base.base_has_next(mascot, env)? {
            let x = self.base.num_attr(mascot, env, "X", 0)?;
            let y = self.base.num_attr(mascot, env, "Y", 0)?;
            let (ax, ay) = mascot.anchor();
            // 資産互換のため、オフセットはスケールしない。
            mascot.set_anchor((ax + x, ay + y));
        }
        Ok(())
    }

    fn has_next(
        &mut self,
        _: &mut Mascot,
        _: &dyn EnvironmentView,
        _: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        Ok(false)
    }

    fn next(
        &mut self,
        _: &mut Mascot,
        _: &dyn EnvironmentView,
        _: &mut dyn Rng,
    ) -> Result<(), ActionError> {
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
