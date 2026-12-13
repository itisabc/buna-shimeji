//! Sequence / Select は初期化時に実行可能な子を探す。
//! Sequence は継続判定のたびに次の実行可能な子を探すが、Select は初回に選んだ子だけを実行する。

use super::super::behavior::ActionError;
use super::super::{EnvironmentView, Mascot, Rng};
use super::base::Base;
use crate::mascot::behavior::Action;

pub(super) struct Complex {
    base: Base,
    actions: Vec<Box<dyn Action>>,
    current_action: i32,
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

    fn set_current_action(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        value: i32,
        rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        let len = self.actions.len();
        self.current_action = if self.is_loop {
            value % len as i32
        } else {
            value
        };
        if self.base.base_has_next(mascot, env)? && (self.current_action as usize) < len {
            let index = self.current_action as usize;
            self.actions[index].init(mascot, env, rng)?;
        }
        Ok(())
    }

    fn seek(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        if self.base.base_has_next(mascot, env)? {
            while self.current_action < self.actions.len() as i32 {
                let index = self.current_action as usize;
                if self.actions[index].has_next(mascot, env, rng)? {
                    break;
                }
                self.set_current_action(mascot, env, self.current_action + 1, rng)?;
            }
        }
        Ok(())
    }

    fn complex_init(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.base.init(mascot);
        if self.base.base_has_next(mascot, env)? {
            self.set_current_action(mascot, env, 0, rng)?;
            self.seek(mascot, env, rng)?;
        }
        Ok(())
    }

    fn sequence_has_next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        if self.is_sequence {
            self.seek(mascot, env, rng)?;
        }
        self.complex_has_next(mascot, env, rng)
    }

    fn complex_has_next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        if !self.base.base_has_next(mascot, env)? {
            return Ok(false);
        }
        if self.current_action < 0 || self.current_action >= self.actions.len() as i32 {
            return Ok(false);
        }
        let index = self.current_action as usize;
        self.actions[index].has_next(mascot, env, rng)
    }

    fn complex_tick(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        let index = self.current_action as usize;
        let action = &mut self.actions[index];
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
        if self.current_action < self.actions.len() as i32 && self.current_action >= 0 {
            let index = self.current_action as usize;
            self.actions[index].is_draggable(mascot, env, rng)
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
        self.complex_init(mascot, env, rng)
    }

    fn has_next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        self.sequence_has_next(mascot, env, rng)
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
