use super::Manager;
use crate::mascot::behavior::{BehaviorError, BehaviorTable};
use std::collections::HashMap;

pub(super) fn table_for<'a>(
    set_tables: &'a HashMap<String, BehaviorTable>,
    base: &'a BehaviorTable,
    image_set_name: &str,
) -> &'a BehaviorTable {
    set_tables.get(image_set_name).unwrap_or(base)
}

pub(super) enum ChangeError {
    Build(BehaviorError),
    Set(BehaviorError),
}

impl Manager {
    pub(super) fn change_behavior(&mut self, index: usize, name: &str) -> Result<(), ChangeError> {
        let mascot = &mut self.mascots[index];
        let table = table_for(&self.set_tables, &self.table, mascot.image_set_name());
        let env = &self.environment;
        let factory = self.factory.as_mut();
        let rng = self.rng.as_mut();
        let runner = table
            .build_behavior(name, mascot, env, factory, rng)
            .map_err(ChangeError::Build)?;
        mascot
            .set_behavior(Some(runner), env, table, factory, rng)
            .map_err(ChangeError::Set)
    }

    pub fn set_behavior_all(&mut self, name: &str) {
        for index in 0..self.mascots.len() {
            self.set_behavior_at(index, name);
        }
    }

    pub fn set_behavior_all_of_set(&mut self, image_set_name: &str, name: &str) {
        for index in 0..self.mascots.len() {
            if self.mascots[index].image_set_name() == image_set_name {
                self.set_behavior_at(index, name);
            }
        }
    }

    /// メニューからの行動指定に失敗した個体は次の tick で取り除く。
    pub fn set_behavior_at(&mut self, index: usize, name: &str) {
        if index >= self.mascots.len() {
            log::warn!("set_behavior_at: ignoring out-of-range index {index}");
            return;
        }
        match self.change_behavior(index, name) {
            Ok(()) => return,
            Err(ChangeError::Build(err)) => {
                log::error!(r#"failed to build behavior "{name}": {err}"#)
            }
            Err(ChangeError::Set(err)) => log::error!(r#"failed to set behavior "{name}": {err}"#),
        }
        self.mascots[index].dispose();
    }
}
