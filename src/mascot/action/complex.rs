//! Sequence / Select は初期化時に実行可能な子を探す。
//! Sequence は継続判定のたびに次の実行可能な子を探すが、Select は初回に選んだ子だけを実行する。

use super::super::behavior::ActionError;
use super::super::{EnvironmentView, Mascot, Rng};
use super::base::Base;
use crate::mascot::behavior::Action;

pub(super) struct Complex {
    base: Base,
    actions: Vec<Box<dyn Action>>,
    current_action: usize,
    is_sequence: bool,
    is_loop: bool,
}

impl Complex {
    pub(super) fn new(
        attrs: crate::config::VarMap,
        actions: Vec<Box<dyn Action>>,
        is_sequence: bool,
        is_loop: bool,
    ) -> Complex {
        Complex {
            base: Base::new(attrs, Vec::new()),
            actions,
            current_action: 0,
            is_sequence,
            is_loop,
        }
    }

    fn start_child(
        &mut self,
        start: usize,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        let len = self.actions.len();
        self.current_action = len;
        if len == 0 {
            return Ok(false);
        }
        // 座標や向きが同じでも、再初期化で乱数条件の結果が変わり得る。
        let attempts = if self.is_loop {
            len.max(256)
        } else {
            len - start
        };
        for step in 0..attempts {
            if !self.base.base_has_next(mascot, env)? {
                break;
            }
            let index = (start + step) % len;
            if mascot.start_action(self.actions[index].as_mut(), env, rng)? {
                self.current_action = index;
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn complex_tick(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        let Some(action) = self.actions.get_mut(self.current_action) else {
            return Ok(());
        };
        if action.has_next(mascot, env, rng)? {
            action.next(mascot, env, rng)?;
        }
        Ok(())
    }

    fn complex_is_draggable(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        if let Some(action) = self.actions.get_mut(self.current_action) {
            action.is_draggable(mascot, env, rng)
        } else {
            Ok(true)
        }
    }
}

impl Action for Complex {
    fn init(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.base.init(mascot);
        self.start_child(0, mascot, env, rng)?;
        Ok(())
    }

    fn has_next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        if self.current_action >= self.actions.len() || !self.base.base_has_next(mascot, env)? {
            return Ok(false);
        }
        if self.actions[self.current_action].has_next(mascot, env, rng)? {
            return Ok(true);
        }
        if self.is_sequence {
            return self.start_child(self.current_action + 1, mascot, env, rng);
        }
        Ok(false)
    }

    fn next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.base.next_pre(mascot, env)?;
        self.complex_tick(mascot, env, rng)
    }

    fn is_draggable(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        self.complex_is_draggable(mascot, env, rng)
    }
}
