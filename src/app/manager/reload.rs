use super::{table_for, Manager, LOG_TARGET};
use crate::app::reload::ReloadMaterial;
use crate::mascot::behavior::{BehaviorFactory, BehaviorTable};
use crate::tint::TintMode;
use std::collections::HashMap;
use std::sync::Arc;

impl Manager {
    /// 新しい行動定義は reload で個体を再構築する前に登録する。
    pub fn set_factory(&mut self, factory: Box<dyn BehaviorFactory>) {
        self.factory = factory;
    }

    /// 既存の個体は残し、消えたセットだけ先頭のセットへ付け替える。
    pub fn reload(&mut self, materials: Vec<ReloadMaterial>) {
        self.unpin_pinned_window();
        self.set_tables.clear();
        self.set_tints.clear();
        self.set_palettes.clear();
        let Some(first) = materials.first() else {
            self.dispose_all();
            return;
        };
        let default_name = first.name.clone();
        let default_images = Arc::clone(&first.image_set);
        self.table = first.table.clone();
        let mut images = HashMap::new();
        for material in materials {
            let name = material.name;
            let tint = material.tint;
            if tint.style.mode != TintMode::Off && tint.palette.is_empty() {
                log::warn!(target: LOG_TARGET, "`{name}` declares colouring but has no <Color>: colours are disabled");
            }
            images.insert(name.clone(), material.image_set);
            self.set_tints.insert(name.clone(), tint.style);
            self.set_palettes.insert(name.clone(), tint.palette);
            self.set_tables.insert(name, material.table);
        }

        for index in 0..self.mascots.len() {
            let mascot = &mut self.mascots[index];
            let (name, set) = images
                .get_key_value(mascot.image_set_name())
                .unwrap_or((&default_name, &default_images));
            mascot.rebind_image_set(name, Arc::clone(set));
            self.reset_tint(index);
            self.restart_behavior(index);
        }
    }

    fn restart_behavior(&mut self, index: usize) {
        let mascot = &mut self.mascots[index];
        let env = &self.environment;
        let set = mascot.image_set_name();
        let table = table_for(&self.set_tables, &self.table, set);
        let current = mascot.behavior_name().filter(|name| {
            table
                .find(name)
                .is_some_and(|row| BehaviorTable::is_behavior_enabled(row, set, env))
        });
        let built = match current {
            Some(name) => table.build_behavior_direct(name, self.factory.as_mut(), mascot),
            None => table.build_next_behavior(
                None,
                mascot,
                env,
                self.factory.as_mut(),
                self.rng.as_mut(),
            ),
        };
        match built {
            Ok(runner) => {
                let runner_name = runner.name.clone();
                if let Err(err) = mascot.set_behavior(
                    Some(runner),
                    env,
                    table,
                    self.factory.as_mut(),
                    self.rng.as_mut(),
                ) {
                    log::error!(target: LOG_TARGET, r#"failed to set behavior "{runner_name}" after reload: {err}"#);
                    mascot.dispose();
                }
            }
            Err(err) => {
                log::error!(target: LOG_TARGET, "failed to build behavior after reload: {err}");
                mascot.dispose();
            }
        }
    }
}
