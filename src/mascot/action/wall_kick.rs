use std::collections::VecDeque;

use super::base::Base;
use crate::config::{Animation, VarMap};
use crate::mascot::animation::{animation_pose_at, apply_pose_with_motion};
use crate::mascot::behavior::{Action, ActionError};
use crate::mascot::env::AreaState;
use crate::mascot::motion::Motion;
use crate::mascot::{EnvironmentView, Mascot, Rng};

type Point = (i32, i32);

#[derive(PartialEq)]
pub(in crate::mascot) struct Route {
    start: Point,
    area: AreaState,
    window: AreaState,
    id: i64,
    wall: i32,
    edge: i32,
}

pub(in crate::mascot) fn route(env: &dyn EnvironmentView, start: Point) -> Option<Route> {
    let mut area = env.work_area_state(env.work_area_at(start.0, start.1));
    if !area.visible || start.1 != area.bottom || !area.contains(start.0, start.1) {
        return None;
    }
    let mut window = env.active_window();
    let id = env.active_window_id();
    if id == 0
        || !window.visible
        || window.left < area.left
        || window.right > area.right
        || window.width() < 128
        || window.top - area.top < 96
        || window.bottom.min(area.bottom) - window.top < 240
        || area.bottom - window.bottom > 320
    {
        return None;
    }
    let (wall, edge) = [(area.left, window.left), (area.right, window.right)]
        .into_iter()
        .filter(|(wall, edge)| (96..=480).contains(&wall.abs_diff(*edge)))
        .filter(|&(wall, edge)| {
            window.bottom <= area.bottom || (wall.min(edge)..=wall.max(edge)).contains(&start.0)
        })
        .min_by_key(|(wall, _)| wall.abs_diff(start.0))?;
    area.reset_deltas();
    window.reset_deltas();
    Some(Route {
        start,
        area,
        window,
        id,
        wall,
        edge,
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Run = 0,
    Jump = 1,
    Grip = 2,
    Sit = 3,
}

struct Leg {
    phase: Phase,
    from: Point,
    to: Point,
    ticks: i32,
}

impl Route {
    fn legs(&self) -> VecDeque<Leg> {
        let mut legs = VecDeque::new();
        let mut from = self.start;
        let mut push = |phase, to, ticks| {
            legs.push_back(Leg {
                phase,
                from,
                to,
                ticks,
            });
            from = to;
        };
        let floor = self.area.bottom;
        let takeoff = self.wall + (self.edge - self.wall) / 2;
        let run = (self.start.0 - takeoff).abs();
        if run > 0 {
            push(Phase::Run, (takeoff, floor), (run + 15) / 16);
        }
        let first = (floor - 144).min(self.window.bottom - 24);
        let top = self.window.top;
        let flight = 6 + (self.edge - self.wall).abs() / 36;
        let mut grip = |point| {
            push(Phase::Jump, point, flight);
            push(Phase::Grip, point, 5);
        };
        grip((self.wall, floor - (floor - first) / 2));
        // 窓側から往復単位で刻み、最後の踏切は必ず画面の壁にする。
        let hops = 2 * ((first - top + 239) / 240);
        for i in 0..hops {
            let x = if i % 2 == 0 { self.edge } else { self.wall };
            grip((x, first - (first - top) * i / hops));
        }
        let landing = (self.edge + 48 * (self.edge - self.wall).signum(), top);
        push(Phase::Jump, landing, flight + 2);
        push(Phase::Sit, landing, 50);
        legs
    }
}

pub(super) struct WallKickClimb {
    base: Base,
    route: Option<Route>,
    legs: VecDeque<Leg>,
    tick: i32,
}

impl WallKickClimb {
    pub(super) fn new(attrs: VarMap, animations: Vec<Animation>) -> Self {
        Self {
            base: Base::new(attrs, animations),
            route: None,
            legs: VecDeque::new(),
            tick: 0,
        }
    }
}

impl Action for WallKickClimb {
    fn init(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.base.init(mascot);
        self.route = route(env, mascot.anchor())
            .filter(|r| mascot.pinned_window().is_none_or(|id| id == r.id));
        self.legs = self.route.as_ref().map(Route::legs).unwrap_or_default();
        self.tick = 0;
        Ok(())
    }

    fn has_next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        Ok(!self.legs.is_empty() && self.base.base_has_next(mascot, env)?)
    }

    fn next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        let (Some(plan), Some(leg)) = (&self.route, self.legs.front()) else {
            return Ok(());
        };
        if route(env, plan.start).as_ref() != Some(plan) {
            return Err(ActionError::LostGround);
        }
        self.base.vars.inject("ClimbPhase", leg.phase as u8 as f64);
        self.base.next_pre(mascot, env)?;
        if leg.from.0 != leg.to.0 {
            mascot.set_look_right(leg.from.0 < leg.to.0);
        }
        let pose = self
            .base
            .get_animation(mascot, env)?
            .and_then(|anim| animation_pose_at(anim, self.tick))
            .ok_or(ActionError::LostGround)?;
        self.tick += 1;
        let t = f64::from(self.tick) / f64::from(leg.ticks);
        let lerp = |a: i32, b: i32| a + (f64::from(b - a) * t).round() as i32;
        let mut y = lerp(leg.from.1, leg.to.1);
        if leg.phase == Phase::Jump {
            // 最後のジャンプは上辺を越えてから窓の内側へ降りる。
            let lift = if leg.to.1 == plan.window.top {
                64.0
            } else {
                32.0
            };
            y -= (4.0 * t * (1.0 - t) * lift).round() as i32;
        }
        let motion = match leg.phase {
            Phase::Grip => Motion::Jump.sample(8 + 2 * self.tick, mascot.scale()),
            Phase::Sit if self.tick <= 8 => Motion::Jump.sample(45 + self.tick, mascot.scale()),
            _ => Default::default(),
        };
        apply_pose_with_motion(pose, mascot, motion);
        mascot.set_anchor((lerp(leg.from.0, leg.to.0), y));
        if self.tick == leg.ticks {
            self.tick = 0;
            self.legs.pop_front();
        }
        Ok(())
    }

    fn is_draggable(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        self.base.draggable(mascot, env)
    }
}
