use crate::config::{Animation, VarMap};
use crate::mascot::animation::{
    animation_duration, animation_is_effective, animation_pose_at, apply_pose,
};
use crate::mascot::behavior::{Action, ActionError};
use crate::mascot::{AffordanceArrival, EnvironmentView, Mascot, MascotContext, Rng};

use super::super::affordance::{
    affordance_target_anchor, find_affordance_target, CHARACTERISTIC_BREED, CHARACTERISTIC_SCAN,
    PARAM_BEHAVIOR, PARAM_TARGET_BEHAVIOR, PARAM_TARGET_LOOK,
};
use super::breed::BreedDelegate;
use super::Bordered;

const DEFAULT_TARGET_X: i32 = i32::MAX;
const DEFAULT_TARGET_Y: i32 = i32::MAX;

pub(in crate::mascot::action) struct MoveAction {
    pub bordered: Bordered,
    has_turning: Option<bool>,
    pub turning: bool,
}

impl MoveAction {
    pub(in crate::mascot::action) fn new(attrs: VarMap, animations: Vec<Animation>) -> MoveAction {
        MoveAction {
            bordered: Bordered::new(attrs, animations),
            has_turning: None,
            turning: false,
        }
    }

    pub(super) fn move_tick(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
    ) -> Result<(), ActionError> {
        self.move_tick_with(mascot, env, TurnAnimMode::Automatic)
    }

    fn move_tick_with(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        turn_mode: TurnAnimMode,
    ) -> Result<(), ActionError> {
        let target_x = self
            .bordered
            .base
            .num_attr(mascot, env, "TargetX", DEFAULT_TARGET_X)?;
        let target_y = self
            .bordered
            .base
            .num_attr(mascot, env, "TargetY", DEFAULT_TARGET_Y)?;
        move_tick_to(
            &mut self.bordered,
            &mut self.turning,
            &mut self.has_turning,
            mascot,
            env,
            MoveTarget {
                position: (target_x, target_y),
                aim_x: target_x != DEFAULT_TARGET_X,
                aim_y: target_y != DEFAULT_TARGET_Y,
            },
            turn_mode,
        )
    }
}

/// 転回アニメの有無は呼び出し側が遅延キャッシュする。
pub(super) fn has_turning_animation(has_turning: &mut Option<bool>, bordered: &Bordered) -> bool {
    if has_turning.is_none() {
        *has_turning = Some(bordered.base.animations.iter().any(|a| a.is_turn));
    }
    has_turning.expect("just set")
}

/// 転回状態に合い、条件を満たす最初のアニメを選ぶ。
fn get_turning_animation(
    bordered: &mut Bordered,
    turning: bool,
    mascot: &Mascot,
    env: &dyn EnvironmentView,
) -> Result<Option<usize>, ActionError> {
    for (index, animation) in bordered.base.animations.iter().enumerate() {
        if turning == animation.is_turn {
            let snapshot = mascot.eval_snapshot();
            let ctx = MascotContext {
                snapshot: &snapshot,
                env,
            };
            if animation_is_effective(animation, &mut bordered.base.vars, &ctx)? {
                return Ok(Some(index));
            }
        }
    }
    Ok(None)
}

/// 転回アニメの選択方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TurnAnimMode {
    /// `is_turn` が転回状態と一致するアニメから選ぶ。
    Automatic,
    /// `is_turn` を参照せず、転回中は最後のアニメ、それ以外は残りから選ぶ。
    WithTurnLast,
}

pub(super) fn select_turn_animation(
    mode: TurnAnimMode,
    bordered: &mut Bordered,
    turning: bool,
    mascot: &Mascot,
    env: &dyn EnvironmentView,
) -> Result<Option<usize>, ActionError> {
    match mode {
        TurnAnimMode::Automatic => get_turning_animation(bordered, turning, mascot, env),
        TurnAnimMode::WithTurnLast => {
            if turning {
                return Ok(bordered.base.animations.len().checked_sub(1));
            }
            let last = bordered.base.animations.len().saturating_sub(1);
            for index in 0..last {
                let snapshot = mascot.eval_snapshot();
                let ctx = MascotContext {
                    snapshot: &snapshot,
                    env,
                };
                if animation_is_effective(
                    &bordered.base.animations[index],
                    &mut bordered.base.vars,
                    &ctx,
                )? {
                    return Ok(Some(index));
                }
            }
            Ok(None)
        }
    }
}

/// Move は目標を省略した軸をクランプしない。ScanMove の目標は常に両軸を使う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::mascot::action) struct MoveTarget {
    pub position: (i32, i32),
    pub aim_x: bool,
    pub aim_y: bool,
}

/// 境界への追従、アニメによる移動、目標座標でのクランプを順に適用する。
fn move_tick_to(
    bordered: &mut Bordered,
    turning: &mut bool,
    has_turning: &mut Option<bool>,
    mascot: &mut Mascot,
    env: &dyn EnvironmentView,
    target: MoveTarget,
    turn_mode: TurnAnimMode,
) -> Result<(), ActionError> {
    bordered.border_tick(mascot, env);
    bordered.check_on_border(mascot, env)?;

    // 転回アニメの条件評価より先に目標座標を注入する。
    bordered
        .base
        .vars
        .inject("TargetX", f64::from(target.position.0));
    bordered
        .base
        .vars
        .inject("TargetY", f64::from(target.position.1));

    let mut down = false;

    if target.aim_x && mascot.anchor().0 != target.position.0 {
        let look_right = mascot.look_right();
        let direction_changed = *turning || (mascot.anchor().0 < target.position.0) != look_right;
        *turning = match turn_mode {
            TurnAnimMode::Automatic => has_turning_animation(has_turning, bordered),
            TurnAnimMode::WithTurnLast => true,
        } && direction_changed;
        mascot.set_look_right(mascot.anchor().0 < target.position.0);
    }
    if target.aim_y {
        down = mascot.anchor().1 < target.position.1;
    }

    let mut anim_index = select_turn_animation(turn_mode, bordered, *turning, mascot, env)?;
    if *turning {
        let dur = anim_index
            .map(|i| animation_duration(&bordered.base.animations[i]))
            .unwrap_or(0);
        if bordered.base.get_time(mascot) >= dur {
            *turning = false;
            anim_index = select_turn_animation(turn_mode, bordered, *turning, mascot, env)?;
        }
    }

    if let Some(index) = anim_index {
        let rel = bordered.base.get_time(mascot);
        if let Some(pose) = animation_pose_at(&bordered.base.animations[index], rel) {
            apply_pose(pose, mascot);
        }
    }

    if target.aim_x {
        let (ax, ay) = mascot.anchor();
        let look_right = mascot.look_right();
        if (look_right && ax >= target.position.0) || (!look_right && ax <= target.position.0) {
            mascot.set_anchor((target.position.0, ay));
        }
    }
    if target.aim_y {
        let (ax, ay) = mascot.anchor();
        if (down && ay >= target.position.1) || (!down && ay <= target.position.1) {
            mascot.set_anchor((ax, target.position.1));
        }
    }
    Ok(())
}

impl Action for MoveAction {
    fn init(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.has_turning = None;
        self.turning = false;
        self.bordered.init_common(mascot, env)?;
        // 初回のホットスポット更新でも目標座標を参照できるようにする。
        let target_x = self
            .bordered
            .base
            .num_attr(mascot, env, "TargetX", DEFAULT_TARGET_X)?;
        let target_y = self
            .bordered
            .base
            .num_attr(mascot, env, "TargetY", DEFAULT_TARGET_Y)?;
        self.bordered
            .base
            .vars
            .inject("TargetX", f64::from(target_x));
        self.bordered
            .base
            .vars
            .inject("TargetY", f64::from(target_y));
        Ok(())
    }

    fn has_next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        if !self.bordered.base.base_has_next(mascot, env)? {
            return Ok(false);
        }
        if self.turning {
            return Ok(true);
        }
        let target_x = self
            .bordered
            .base
            .num_attr(mascot, env, "TargetX", DEFAULT_TARGET_X)?;
        let target_y = self
            .bordered
            .base
            .num_attr(mascot, env, "TargetY", DEFAULT_TARGET_Y)?;
        let aim_x = target_x != DEFAULT_TARGET_X;
        let aim_y = target_y != DEFAULT_TARGET_Y;
        if !aim_x && !aim_y {
            // 目標なしでも `Duration` を明示した資産は、その場でアニメを再生する。
            return Ok(self.bordered.base.attrs.contains_key("Duration"));
        }
        let anchor = mascot.anchor();
        Ok((aim_x && anchor.0 != target_x) || (aim_y && anchor.1 != target_y))
    }

    fn next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.bordered.base.next_pre(mascot, env)?;
        self.move_tick(mascot, env)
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

/// アフォーダンスを放送する個体へ近づき、到達時に自分と相手の Behavior を切り替える。
pub(in crate::mascot::action) struct ScanMoveAction {
    pub bordered: Bordered,
    has_turning: Option<bool>,
    turning: bool,
    affordance: String,
    /// 毎 tick スナップショットから同じ個体を引き、放送が続いているか確認する。
    target_index: Option<usize>,
}

impl ScanMoveAction {
    pub(in crate::mascot::action) fn new(
        attrs: VarMap,
        animations: Vec<Animation>,
    ) -> ScanMoveAction {
        ScanMoveAction {
            bordered: Bordered::new(attrs, animations),
            has_turning: None,
            turning: false,
            affordance: String::new(),
            target_index: None,
        }
    }

    fn behavior(&mut self) -> String {
        self.bordered
            .base
            .text_attr(PARAM_BEHAVIOR)
            .unwrap_or_default()
    }

    fn target_behavior(&mut self) -> String {
        self.bordered
            .base
            .text_attr(PARAM_TARGET_BEHAVIOR)
            .unwrap_or_default()
    }

    fn target_anchor(&self, env: &dyn EnvironmentView) -> Option<(i32, i32)> {
        affordance_target_anchor(env, self.target_index, &self.affordance)
    }

    fn scan_tick(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
    ) -> Result<(), ActionError> {
        // 探索中は next_pre で設定したアフォーダンスを取り消す。
        mascot.clear_affordances();

        let Some(target) = self.target_anchor(env) else {
            // 相手を見失っても境界を離れていれば落下に戻る。
            self.bordered.border_tick(mascot, env);
            self.bordered.check_on_border(mascot, env)?;
            return Ok(());
        };

        move_tick_to(
            &mut self.bordered,
            &mut self.turning,
            &mut self.has_turning,
            mascot,
            env,
            MoveTarget {
                position: target,
                // 探索対象の座標は既定値と一致しても両軸を目標にする。
                aim_x: true,
                aim_y: true,
            },
            TurnAnimMode::Automatic,
        )?;

        if self.turning || mascot.anchor() != target {
            return Ok(());
        }
        let behavior = self.behavior();
        let target_behavior = self.target_behavior();
        let flip_look = self
            .bordered
            .base
            .bool_attr(mascot, env, PARAM_TARGET_LOOK, false)?;
        // 自分と相手の Behavior の切り替えは Manager が個体更新後に適用する。
        mascot.request_affordance_arrival(AffordanceArrival {
            behavior,
            target_index: self.target_index,
            target_behavior: Some(target_behavior),
            flip_look,
        });
        Ok(())
    }
}

impl Action for ScanMoveAction {
    fn init(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.has_turning = None;
        self.turning = false;
        self.bordered.init_common(mascot, env)?;

        mascot.clear_affordances();

        // 相手を見つけた場合に限り座標を注入する。不在時は既存の注入値を保持する。
        self.affordance = self
            .bordered
            .base
            .text_attr("Affordance")
            .unwrap_or_default();
        self.target_index = find_affordance_target(env, &self.affordance);
        if let Some(anchor) = self.target_anchor(env) {
            self.bordered
                .base
                .vars
                .inject("TargetX", f64::from(anchor.0));
            self.bordered
                .base
                .vars
                .inject("TargetY", f64::from(anchor.1));
        }
        Ok(())
    }

    fn has_next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        if !self.bordered.base.base_has_next(mascot, env)? {
            return Ok(false);
        }
        if self.turning {
            return Ok(true);
        }
        Ok(self.target_anchor(env).is_some())
    }

    fn next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        // 放送の取り消しは next_pre のアフォーダンス更新より後に行う。
        self.bordered.base.next_pre(mascot, env)?;
        self.scan_tick(mascot, env)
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

/// 向きが `LookRight` 属性と食い違ったとき、向き直るアニメを再生する。
pub(in crate::mascot::action) struct TurnAction {
    pub bordered: Bordered,
    /// 一度向きが食い違ったら、転回アニメが終わるまで保持する。
    turning: bool,
}

impl TurnAction {
    pub(in crate::mascot::action) fn new(attrs: VarMap, animations: Vec<Animation>) -> TurnAction {
        TurnAction {
            bordered: Bordered::new(attrs, animations),
            turning: false,
        }
    }

    fn is_look_right(
        &mut self,
        mascot: &Mascot,
        env: &dyn EnvironmentView,
    ) -> Result<bool, ActionError> {
        let default = !mascot.look_right();
        self.bordered
            .base
            .bool_attr(mascot, env, "LookRight", default)
    }
}

impl Action for TurnAction {
    fn init(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.turning = false;
        self.bordered.init_common(mascot, env)
    }

    fn has_next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        let look_right = self.is_look_right(mascot, env)?;
        self.turning = self.turning || look_right != mascot.look_right();
        Ok(self.bordered.base.base_has_next(mascot, env)?
            && self.turning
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
        let look_right = self.is_look_right(mascot, env)?;
        mascot.set_look_right(look_right);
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

/// 転回中は最後のアニメ、それ以外は残りから選ぶ旧形式。
/// アニメ 2 本以上が前提だが、設定不足でも警告して続行する。
pub(in crate::mascot::action) struct MoveWithTurnAction {
    pub move_action: MoveAction,
}

impl MoveWithTurnAction {
    pub(in crate::mascot::action) fn new(
        attrs: VarMap,
        animations: Vec<Animation>,
    ) -> MoveWithTurnAction {
        if animations.len() < 2 {
            log::warn!(target: "shimeji::mascot::action::bordered",
                "MoveWithTurn requires at least 2 animations; turning will not animate (got {})",
                animations.len()
            );
        }
        MoveWithTurnAction {
            move_action: MoveAction::new(attrs, animations),
        }
    }
}

impl Action for MoveWithTurnAction {
    fn init(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.move_action.init(mascot, env, rng)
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
        self.move_action
            .move_tick_with(mascot, env, TurnAnimMode::WithTurnLast)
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

/// `Characteristics` で探索・増殖を有効にする移動。非探索時は相手を持たず、指定座標へ進む。
pub(in crate::mascot::action) struct ComplexMoveAction {
    pub bordered: Bordered,
    delegate: BreedDelegate,
    has_turning: Option<bool>,
    turning: bool,
    affordance: String,
    target_index: Option<usize>,
    breed_enabled: bool,
    scan_enabled: bool,
}

impl ComplexMoveAction {
    pub(in crate::mascot::action) fn new(
        attrs: VarMap,
        animations: Vec<Animation>,
    ) -> ComplexMoveAction {
        ComplexMoveAction {
            bordered: Bordered::new(attrs, animations),
            delegate: BreedDelegate::new(),
            has_turning: None,
            turning: false,
            affordance: String::new(),
            target_index: None,
            breed_enabled: false,
            scan_enabled: false,
        }
    }

    fn behavior(&mut self) -> String {
        self.bordered
            .base
            .text_attr(PARAM_BEHAVIOR)
            .unwrap_or_default()
    }

    fn target_behavior(&mut self) -> String {
        self.bordered
            .base
            .text_attr(PARAM_TARGET_BEHAVIOR)
            .unwrap_or_default()
    }

    fn parse_characteristics(
        &mut self,
        mascot: &Mascot,
        env: &dyn EnvironmentView,
    ) -> Result<(), ActionError> {
        self.breed_enabled = false;
        self.scan_enabled = false;
        let characteristics = self
            .bordered
            .base
            .text_attr("Characteristics")
            .unwrap_or_default();
        if !characteristics.is_empty() {
            for characteristic in characteristics.split(',') {
                if characteristic == CHARACTERISTIC_BREED {
                    self.breed_enabled = true;
                } else if characteristic == CHARACTERISTIC_SCAN {
                    self.scan_enabled = true;
                }
            }
        }
        if self.breed_enabled {
            self.delegate.init_scaling(mascot);
            self.delegate
                .validate_born_count(&mut self.bordered.base, mascot, env)?;
            self.delegate
                .validate_born_interval(&mut self.bordered.base, mascot, env)?;
        }
        Ok(())
    }
}

impl Action for ComplexMoveAction {
    fn init(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.has_turning = None;
        self.turning = false;
        self.bordered.init_common(mascot, env)?;
        self.parse_characteristics(mascot, env)?;
        if self.scan_enabled {
            mascot.clear_affordances();
            self.affordance = self
                .bordered
                .base
                .text_attr("Affordance")
                .unwrap_or_default();
            self.target_index = find_affordance_target(env, &self.affordance);
            if let Some(anchor) = affordance_target_anchor(env, self.target_index, &self.affordance)
            {
                self.bordered
                    .base
                    .vars
                    .inject("TargetX", f64::from(anchor.0));
                self.bordered
                    .base
                    .vars
                    .inject("TargetY", f64::from(anchor.1));
            }
        }
        Ok(())
    }

    fn has_next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<bool, ActionError> {
        if !self.bordered.base.base_has_next(mascot, env)? {
            return Ok(false);
        }
        if self.turning {
            return Ok(true);
        }
        if self.scan_enabled {
            return Ok(
                affordance_target_anchor(env, self.target_index, &self.affordance).is_some(),
            );
        }
        let target_x = self
            .bordered
            .base
            .num_attr(mascot, env, "TargetX", DEFAULT_TARGET_X)?;
        let target_y = self
            .bordered
            .base
            .num_attr(mascot, env, "TargetY", DEFAULT_TARGET_Y)?;
        let anchor = mascot.anchor();
        Ok((target_x != DEFAULT_TARGET_X && anchor.0 != target_x)
            || (target_y != DEFAULT_TARGET_Y && anchor.1 != target_y))
    }

    fn next(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
        _rng: &mut dyn Rng,
    ) -> Result<(), ActionError> {
        self.bordered.base.next_pre(mascot, env)?;
        self.bordered.border_tick(mascot, env);
        if self.scan_enabled {
            mascot.clear_affordances();
        }
        self.bordered.check_on_border(mascot, env)?;

        let target = if self.scan_enabled {
            let Some(anchor) = affordance_target_anchor(env, self.target_index, &self.affordance)
            else {
                return Ok(());
            };
            self.bordered
                .base
                .vars
                .inject("TargetX", f64::from(anchor.0));
            self.bordered
                .base
                .vars
                .inject("TargetY", f64::from(anchor.1));
            anchor
        } else {
            let target_x = self
                .bordered
                .base
                .num_attr(mascot, env, "TargetX", DEFAULT_TARGET_X)?;
            let target_y = self
                .bordered
                .base
                .num_attr(mascot, env, "TargetY", DEFAULT_TARGET_Y)?;
            (target_x, target_y)
        };

        let down = mascot.anchor().1 < target.1;
        if mascot.anchor().0 != target.0 {
            let look_right = mascot.look_right();
            self.turning = has_turning_animation(&mut self.has_turning, &self.bordered)
                && (self.turning || (mascot.anchor().0 < target.0) != look_right);
            mascot.set_look_right(mascot.anchor().0 < target.0);
        }

        let mut anim_index = select_turn_animation(
            TurnAnimMode::Automatic,
            &mut self.bordered,
            self.turning,
            mascot,
            env,
        )?;
        if self.turning {
            let duration = anim_index
                .map(|i| animation_duration(&self.bordered.base.animations[i]))
                .unwrap_or(0);
            if self.bordered.base.get_time(mascot) >= duration {
                self.turning = false;
                anim_index = select_turn_animation(
                    TurnAnimMode::Automatic,
                    &mut self.bordered,
                    self.turning,
                    mascot,
                    env,
                )?;
            }
        }

        if let Some(index) = anim_index {
            let rel = self.bordered.base.get_time(mascot);
            if let Some(pose) = animation_pose_at(&self.bordered.base.animations[index], rel) {
                apply_pose(pose, mascot);
            }
        }

        // 探索時の座標は既定値と一致してもクランプする。
        if target.0 != DEFAULT_TARGET_X || self.scan_enabled {
            let (ax, ay) = mascot.anchor();
            let look_right = mascot.look_right();
            if (look_right && ax >= target.0) || (!look_right && ax <= target.0) {
                mascot.set_anchor((target.0, ay));
            }
        }
        if target.1 != DEFAULT_TARGET_Y || self.scan_enabled {
            let (ax, ay) = mascot.anchor();
            if (down && ay >= target.1) || (!down && ay <= target.1) {
                mascot.set_anchor((ax, target.1));
            }
        }

        if self.breed_enabled
            && self
                .delegate
                .is_interval_frame(&mut self.bordered.base, mascot, env)?
            && !self.turning
            && self
                .delegate
                .is_enabled(&mut self.bordered.base, mascot, env)?
        {
            self.delegate.breed(&mut self.bordered.base, mascot, env)?;
        }

        if !self.turning && mascot.anchor() == target {
            let behavior = self.behavior();
            let target_behavior = self.target_behavior();
            let flip_look = self
                .bordered
                .base
                .bool_attr(mascot, env, PARAM_TARGET_LOOK, false)?;
            mascot.request_affordance_arrival(AffordanceArrival {
                behavior,
                // 探索しない場合は相手を切り替えない。
                target_index: self.target_index.filter(|_| self.scan_enabled),
                target_behavior: Some(target_behavior),
                flip_look,
            });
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
