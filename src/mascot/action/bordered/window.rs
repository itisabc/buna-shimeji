use crate::config::{Animation, VarMap};
use crate::mascot::behavior::{Action, ActionError};
use crate::mascot::env;
use crate::mascot::{EnvironmentView, Mascot, Rng};
use crate::render::imageset::java_round;

use super::super::base::Base;
use super::super::fall::{fall_tick, FallAction};
use super::movement::MoveAction;
use super::Bordered;

/// アンカーがある作業領域を基準に、操作対象のウィンドウを解決する。
fn gated_active_ie(env: &dyn EnvironmentView, anchor: (i32, i32)) -> env::AreaState {
    let slot = env::resolve_work_area(env, anchor);
    let work_area = env.work_area_state(slot);
    env::active_ie_effective(env, &work_area)
}

struct HeldWindow {
    area: env::AreaState,
    offset_x: i32,
    offset_y: i32,
}

impl HeldWindow {
    fn check(
        base: &mut Base,
        mascot: &Mascot,
        env: &dyn EnvironmentView,
    ) -> Result<Self, ActionError> {
        let area = gated_active_ie(env, mascot.anchor());
        if !area.visible {
            return Err(ActionError::LostGround);
        }
        // 窓を掴む位置のオフセットは資産互換のためスケールしない。
        let offset_x = base.num_attr(mascot, env, "IeOffsetX", 0)?;
        let offset_y = base.num_attr(mascot, env, "IeOffsetY", 0)?;
        let (x, y) = mascot.anchor();
        let on_edge = if mascot.look_right() {
            x - offset_x == area.left
        } else {
            x + offset_x == area.right
        };
        if !on_edge || y + offset_y != area.bottom {
            return Err(ActionError::LostGround);
        }
        Ok(Self {
            area,
            offset_x,
            offset_y,
        })
    }

    fn follow(self, mascot: &Mascot, env: &dyn EnvironmentView) {
        let (x, y) = mascot.anchor();
        let left = if mascot.look_right() {
            x - self.offset_x
        } else {
            x + self.offset_x - self.area.width()
        };
        env.move_active_window(left, y + self.offset_y - self.area.height());
    }
}

const DEFAULT_INITIAL_VX: i32 = 32;
const DEFAULT_INITIAL_VY: i32 = -10;
const DEFAULT_GRAVITY: f64 = 0.5;

pub(in crate::mascot::action) struct ThrowIEAction {
    pub bordered: Bordered,
    scaling: f64,
    active_window_id: i64,
}

impl ThrowIEAction {
    pub(in crate::mascot::action) fn new(
        attrs: VarMap,
        animations: Vec<Animation>,
    ) -> ThrowIEAction {
        ThrowIEAction {
            bordered: Bordered::new(attrs, animations),
            scaling: 1.0,
            active_window_id: 0,
        }
    }
}

impl Action for ThrowIEAction {
    fn init(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.bordered.init_common(mascot, env)?;
        self.scaling = mascot.scale();
        self.active_window_id = env.active_window_id();
        Ok(())
    }

    fn has_next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        Ok(env.throwing_allowed()
            && self.bordered.base.base_has_next(mascot, env)?
            && gated_active_ie(env, mascot.anchor()).visible
            && self.active_window_id == env.active_window_id())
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
        self.bordered.base.apply_effective_animation(mascot, env)?;

        let active_ie = gated_active_ie(env, mascot.anchor());
        if active_ie.visible {
            let scaling = self.scaling;
            let ivx = self
                .bordered
                .base
                .num_attr(mascot, env, "InitialVX", DEFAULT_INITIAL_VX)?;
            let ivy = self
                .bordered
                .base
                .num_attr(mascot, env, "InitialVY", DEFAULT_INITIAL_VY)?;
            let gravity = self
                .bordered
                .base
                .f64_attr(mascot, env, "Gravity", DEFAULT_GRAVITY)?;
            let dx = java_round(f64::from(ivx) * scaling);
            let dy = java_round(
                f64::from(ivy) * scaling
                    + f64::from(self.bordered.base.get_time(mascot)) * gravity * scaling,
            );
            if mascot.look_right() {
                env.move_active_window(active_ie.left + dx, active_ie.top + dy);
            } else {
                env.move_active_window(active_ie.left - dx, active_ie.top + dy);
            }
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

pub(in crate::mascot::action) struct WalkWithIEAction {
    pub move_action: MoveAction,
}

impl WalkWithIEAction {
    pub(in crate::mascot::action) fn new(
        attrs: VarMap,
        animations: Vec<Animation>,
    ) -> WalkWithIEAction {
        WalkWithIEAction {
            move_action: MoveAction::new(attrs, animations),
        }
    }
}

impl Action for WalkWithIEAction {
    fn init(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.move_action.init(mascot, env, _rng)
    }

    fn has_next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        Ok(env.throwing_allowed() && self.move_action.has_next(mascot, env, rng)?)
    }

    fn next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        let base = &mut self.move_action.bordered.base;
        let window = HeldWindow::check(base, mascot, env)?;
        base.next_pre(mascot, env)?;
        self.move_action.move_tick(mascot, env)?;
        window.follow(mascot, env);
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

pub(in crate::mascot::action) struct FallWithIEAction {
    pub fall_action: FallAction,
}

impl FallWithIEAction {
    pub(in crate::mascot::action) fn new(
        attrs: VarMap,
        animations: Vec<Animation>,
    ) -> FallWithIEAction {
        FallWithIEAction {
            fall_action: FallAction::new(attrs, animations),
        }
    }
}

impl Action for FallWithIEAction {
    fn init(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.fall_action.init(mascot, env, _rng)
    }

    fn has_next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        Ok(env.throwing_allowed() && self.fall_action.has_next(mascot, env, rng)?)
    }

    fn next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        let base = &mut self.fall_action.base;
        let window = HeldWindow::check(base, mascot, env)?;
        base.next_pre(mascot, env)?;
        fall_tick(&mut self.fall_action, mascot, env)?;
        window.follow(mascot, env);
        Ok(())
    }

    fn is_draggable(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        self.fall_action.base.draggable(mascot, env)
    }
}
