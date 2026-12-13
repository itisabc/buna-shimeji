//! 個体の所有と tick の進行。生成・削除は次の tick で反映する。

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::app::environment::Environment;
use crate::mascot::behavior::{BehaviorError, BehaviorFactory, BehaviorTable};
use crate::mascot::{EnvironmentView, Mascot, Rng};
use crate::render::imageset::ImageSet;
use crate::tint::{Palette, TintStyle};

mod behavior_resolver;
mod menu;
mod pin;
mod post_tick;
mod reload;
mod spawn;

use behavior_resolver::table_for;
pub use menu::BehaviorMenu;

type ImageSetResolver = dyn FnMut(&str) -> Option<Arc<ImageSet>>;
const LOG_TARGET: &str = module_path!();

pub struct Manager {
    mascots: Vec<Mascot>,
    added: Vec<Mascot>,
    environment: Environment,
    table: BehaviorTable,
    set_tables: HashMap<String, BehaviorTable>,
    factory: Box<dyn BehaviorFactory>,
    rng: Box<dyn Rng>,
    resolver: Option<Box<ImageSetResolver>>,
    exit_on_last_removed: bool,
    enabled: bool,
    exit_flag: bool,
    /// 削除前の添字を保持し、画面側でも対応する窓を取り除く。
    removed_indices: Vec<usize>,
    pin_dropped_window_allowed: bool,
    pin_pull_off: bool,
    pin_has_clung: bool,
    set_tints: HashMap<String, TintStyle>,
    set_palettes: HashMap<String, Palette>,
}

impl Manager {
    pub const TICK_INTERVAL_MS: u64 = 40;

    pub fn tick_due(elapsed: Duration) -> bool {
        elapsed >= Duration::from_millis(Self::TICK_INTERVAL_MS)
    }

    /// 復帰時に遅れた分をまとめて進めず、次の一回だけを予約する。
    pub fn next_delay(elapsed: Duration) -> Duration {
        let interval = Duration::from_millis(Self::TICK_INTERVAL_MS);
        if elapsed < interval {
            interval - elapsed
        } else {
            interval
        }
    }

    pub fn new(
        environment: Environment,
        table: BehaviorTable,
        factory: Box<dyn BehaviorFactory>,
        rng: Box<dyn Rng>,
    ) -> Manager {
        Manager {
            mascots: Vec::new(),
            added: Vec::new(),
            environment,
            table,
            set_tables: HashMap::new(),
            factory,
            rng,
            resolver: None,
            exit_on_last_removed: true,
            enabled: true,
            exit_flag: false,
            removed_indices: Vec::new(),
            pin_dropped_window_allowed: false,
            pin_pull_off: false,
            pin_has_clung: false,
            set_tints: HashMap::new(),
            set_palettes: HashMap::new(),
        }
    }

    pub fn set_image_set_resolver(
        &mut self,
        resolver: impl FnMut(&str) -> Option<Arc<ImageSet>> + 'static,
    ) {
        self.resolver = Some(Box::new(resolver));
    }

    pub fn set_behavior_table(&mut self, image_set_name: &str, table: BehaviorTable) {
        self.set_tables.insert(image_set_name.to_string(), table);
    }

    pub fn add(&mut self, mascot: Mascot) {
        self.added.push(mascot);
    }

    pub fn tick(&mut self, _now: Instant) {
        if !self.enabled {
            return;
        }
        self.environment.tick();
        self.update_population();
        self.reconcile_pin();
        self.tick_mascots();
        self.apply_pending_actions();
        if self.exit_on_last_removed && self.mascots.is_empty() {
            self.exit_flag = true;
        }
    }

    fn update_population(&mut self) {
        self.mascots.append(&mut self.added);
        let mut index = 0;
        self.mascots.retain(|mascot| {
            let remove = mascot.remove_pending();
            if remove {
                self.removed_indices.push(index);
            }
            index += 1;
            !remove
        });

        // 生成時の行動初期化も既存個体を参照する。削除後の添字で先に確定する。
        self.refresh_overlaps();
        self.environment
            .set_affordance_scan(Self::scan_snapshot(&self.mascots));
        let previous_count = self.mascots.len();
        for request in self.environment.drain_spawns() {
            self.spawn(request);
        }
        let count = self.mascots.len();
        for mascot in &mut self.mascots {
            mascot.set_total_count(count as i32);
        }
        if count != previous_count {
            self.refresh_overlaps();
        }
    }

    fn refresh_overlaps(&self) {
        self.environment
            .set_overlap_anchors(self.mascots.iter().map(Mascot::anchor));
    }

    fn tick_mascots(&mut self) {
        let pin = self.environment.pinned_window();
        let mut release = false;
        for index in 0..self.mascots.len() {
            let mascot = &mut self.mascots[index];
            let before = mascot.anchor();
            let held = pin.filter(|pin| mascot.pinned_window() == Some(pin.id));
            self.environment
                .set_holder_scope(held.map(|pin| pin.holder));
            if let Some(pin) = held {
                if Self::follow_pinned_window_bottom(mascot, &pin) {
                    self.environment.clear_pinned_delta();
                }
            }
            let table = table_for(&self.set_tables, &self.table, mascot.image_set_name());
            mascot.tick(
                &self.environment,
                table,
                self.factory.as_mut(),
                self.rng.as_mut(),
            );
            if let Some(pin) = held {
                release |= Self::update_holder(
                    mascot,
                    pin,
                    &mut self.pin_has_clung,
                    table,
                    &self.environment,
                    self.factory.as_mut(),
                    self.rng.as_mut(),
                );
            }
            self.environment.set_holder_scope(None);
            // 後続の個体からは、同じ tick で先に動いた個体の新しい位置が見える。
            let after = mascot.anchor();
            self.environment
                .set_affordance_scan(Self::scan_snapshot(&self.mascots));
            self.environment.move_overlap_anchor(before, after);
        }
        if release {
            self.unpin_pinned_window();
        }
    }

    pub fn apply_all(&mut self, apply: impl FnMut(&mut Mascot)) {
        self.mascots.iter_mut().for_each(apply);
    }

    /// 描画が再描画フラグをクリアする前に呼ぶ。
    pub fn play_pending_sounds(&self) {
        for mascot in &self.mascots {
            if !mascot.is_animating() && !mascot.needs_repaint() {
                continue;
            }
            let Some(sound) = mascot.sound() else {
                continue;
            };
            self.environment
                .play_sound(mascot.image_set_name(), sound, mascot.sound_volume());
        }
    }

    /// 前回の呼び出し以降に除去した個体の添字。各 tick の削除前の昇順で返す。
    pub fn take_removed(&mut self) -> Vec<usize> {
        std::mem::take(&mut self.removed_indices)
    }

    pub fn environment_view(&self) -> &dyn EnvironmentView {
        &self.environment
    }

    pub fn count(&self) -> usize {
        self.mascots.len()
    }

    pub fn count_of(&self, image_set_name: &str) -> usize {
        self.mascots
            .iter()
            .filter(|mascot| mascot.image_set_name() == image_set_name)
            .count()
    }

    pub fn is_empty(&self) -> bool {
        self.mascots.is_empty()
    }

    pub fn remain_one(&mut self) {
        for mascot in self.mascots.iter_mut().skip(1).rev() {
            mascot.dispose();
        }
    }

    /// 全体版と異なり、同一セット内では最後に追加した個体を残す。
    pub fn remain_one_of_set(&mut self, image_set_name: &str) {
        for mascot in self
            .mascots
            .iter_mut()
            .rev()
            .filter(|m| m.image_set_name() == image_set_name)
            .skip(1)
        {
            mascot.dispose();
        }
    }

    pub fn remain_none_of_set(&mut self, image_set_name: &str) {
        for mascot in self
            .mascots
            .iter_mut()
            .rev()
            .filter(|m| m.image_set_name() == image_set_name)
        {
            mascot.dispose();
        }
    }

    pub fn dispose_all(&mut self) {
        self.added.clear();
        self.environment.drain_spawns();
        self.mascots.iter_mut().rev().for_each(Mascot::dispose);
    }

    pub fn toggle_pause_at(&mut self, index: usize) {
        let Some(mascot) = self.mascots.get_mut(index) else {
            log::warn!("toggle_pause_at: ignoring out-of-range index {index}");
            return;
        };
        mascot.set_paused(!mascot.is_paused());
    }

    pub fn is_paused_at(&self, index: usize) -> Option<bool> {
        self.mascots.get(index).map(Mascot::is_paused)
    }

    pub fn image_set_name_at(&self, index: usize) -> Option<String> {
        self.mascots
            .get(index)
            .map(|mascot| mascot.image_set_name().to_string())
    }

    pub fn mouse_pressed_at(
        &mut self,
        index: usize,
        point: (i32, i32),
    ) -> Result<(), BehaviorError> {
        if self.mascots.get(index).is_none() {
            log::warn!("mouse_pressed_at: ignoring out-of-range index {index}");
            return Ok(());
        }

        let on_holder = self
            .environment
            .pinned_window()
            .is_some_and(|pin| self.mascots[index].pinned_window() == Some(pin.id));
        if on_holder {
            self.unpin_pinned_window();
        }
        self.pin_pull_off = on_holder;

        let mascot = &mut self.mascots[index];
        let env: &dyn EnvironmentView = &self.environment;
        let table = table_for(&self.set_tables, &self.table, mascot.image_set_name());
        mascot.mouse_pressed(point, env, table, self.factory.as_mut(), self.rng.as_mut())
    }

    pub fn mouse_released_at(
        &mut self,
        index: usize,
        point: (i32, i32),
    ) -> Result<(), BehaviorError> {
        if self.mascots.get(index).is_none() {
            log::warn!("mouse_released_at: ignoring out-of-range index {index}");
            return Ok(());
        }

        if self.pin_pull_off {
            self.pin_pull_off = false;
        } else {
            self.pin_dropped_window_at(index, point);
        }

        let mascot = &mut self.mascots[index];
        let env: &dyn EnvironmentView = &self.environment;
        let table = table_for(&self.set_tables, &self.table, mascot.image_set_name());
        mascot.mouse_released(env, table, self.factory.as_mut(), self.rng.as_mut())
    }

    pub fn set_cursor_position_at(&mut self, index: usize, point: Option<(i32, i32)>) {
        let Some(mascot) = self.mascots.get_mut(index) else {
            log::warn!("set_cursor_position_at: ignoring out-of-range index {index}");
            return;
        };
        mascot.set_cursor_position(point);
    }

    pub fn dismiss_at(&mut self, index: usize) {
        let Some(mascot) = self.mascots.get_mut(index) else {
            log::warn!("dismiss_at: ignoring out-of-range index {index}");
            return;
        };
        mascot.dispose();
    }

    pub fn set_exit_on_last_removed(&mut self, exit_on_last_removed: bool) {
        self.exit_on_last_removed = exit_on_last_removed;
    }

    pub fn set_behavior_enabled(&mut self, image_set: &str, name: &str, enabled: bool) {
        self.environment
            .set_behavior_enabled(image_set, name, enabled);
    }

    pub fn set_breeding_allowed(&mut self, allowed: bool) {
        self.environment.set_breeding_allowed(allowed);
    }

    pub fn set_transients_enabled(&mut self, enabled: bool) {
        self.environment.set_transients_enabled(enabled);
    }

    pub fn set_transformation_allowed(&mut self, allowed: bool) {
        self.environment.set_transformation_allowed(allowed);
    }

    pub fn set_throwing_allowed(&mut self, allowed: bool) {
        self.environment.set_throwing_allowed(allowed);
    }

    pub fn set_multiscreen(&mut self, multiscreen: bool) {
        self.environment.set_multiscreen(multiscreen);
    }

    pub fn set_sounds_enabled(&mut self, enabled: bool) {
        self.environment.set_sounds_enabled(enabled);
    }

    pub fn set_sound_player(&mut self, player: Box<dyn crate::app::environment::SoundPlayer>) {
        self.environment.set_sound_player(player);
    }

    pub fn set_disabled_behaviors(&mut self, disabled: BTreeMap<String, Vec<String>>) {
        self.environment.set_disabled_behaviors(disabled);
    }

    pub fn restore_windows(&mut self) {
        self.environment.restore_windows();
    }

    pub fn should_exit(&self) -> bool {
        self.exit_flag
    }

    pub fn is_paused(&self) -> bool {
        !self.is_empty() && self.mascots.iter().all(Mascot::is_paused)
    }

    pub fn toggle_pause_all(&mut self) {
        let paused = !self.is_paused();
        for mascot in &mut self.mascots {
            mascot.set_paused(paused);
        }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn get_mascot_with_affordance(&mut self, affordance: &str) -> Option<&mut Mascot> {
        self.mascots
            .iter_mut()
            .find(|mascot| mascot.affordances().iter().any(|value| value == affordance))
    }

    pub fn has_overlapping_mascots_at(&self, anchor: (i32, i32)) -> bool {
        self.mascots
            .iter()
            .filter(|m| m.anchor() == anchor)
            .nth(1)
            .is_some()
    }
}
