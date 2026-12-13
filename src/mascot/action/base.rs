use crate::config::script::{EvalError, EvalValue, Variable};
use crate::config::{Animation, VarMap};
use crate::mascot::behavior::ActionError;
use crate::mascot::motion::Motion;
use crate::mascot::{EnvironmentView, Mascot, MascotContext};

/// アクションの共通状態。
pub(super) struct Base {
    pub attrs: VarMap,
    /// 構築時に scale 適用済みのアニメ。
    pub animations: Vec<Animation>,
    /// 注入変数と式評価キャッシュ。
    pub vars: crate::config::script::Variables,
    start_time: i32,
    motion: Option<Motion>,
}

impl Base {
    pub(super) fn new(attrs: VarMap, animations: Vec<Animation>) -> Base {
        let mut vars = crate::config::script::Variables::new();
        // 参照側が上書きした属性も式から参照できるよう、マージ済みの属性を登録する。
        vars.set_attrs(attrs.clone());
        Base {
            attrs,
            animations,
            vars,
            start_time: 0,
            motion: None,
        }
    }

    pub(super) fn read_motion(&mut self) {
        self.motion = self.text_attr("Motion").as_deref().and_then(Motion::parse);
    }

    /// アクションの相対時刻。
    pub(super) fn get_time(&self, mascot: &Mascot) -> i32 {
        mascot.time() - self.start_time
    }

    pub(super) fn set_time(&mut self, mascot: &Mascot, time: i32) {
        self.start_time = mascot.time() - time;
    }

    /// 相対時刻をリセットし、アニメ条件も共有する式キャッシュをクリアする。
    pub(super) fn init(&mut self, mascot: &Mascot) {
        self.set_time(mascot, 0);
        self.vars.init();
    }

    /// 文字列定数だけを読み取る。式や他型の値なら警告して既定値に委ねる。
    pub(super) fn text_attr(&mut self, key: &str) -> Option<String> {
        use crate::config::script::ConstantValue;
        match self.attrs.get(key) {
            Some(Variable::Constant(ConstantValue::Text(text))) => Some(text.clone()),
            Some(_) => {
                log::warn!(
                    target: "shimeji::mascot::action",
                    "attribute `{key}` cannot be evaluated as a string (using the default)"
                );
                None
            }
            None => None,
        }
    }

    /// 数値属性を Java の `intValue()` と同じ規則で整数化する。
    pub(super) fn num_attr(
        &mut self,
        mascot: &Mascot,
        env: &dyn EnvironmentView,
        key: &str,
        default: i32,
    ) -> Result<i32, ActionError> {
        if !self.attrs.contains_key(key) {
            return Ok(default);
        }
        let var = self.attrs.get(key).cloned().expect("checked above");
        self.eval_number(var, mascot, env, key)
            .map(crate::config::script::to_java_int)
    }

    pub(super) fn f64_attr(
        &mut self,
        mascot: &Mascot,
        env: &dyn EnvironmentView,
        key: &str,
        default: f64,
    ) -> Result<f64, ActionError> {
        if !self.attrs.contains_key(key) {
            return Ok(default);
        }
        let var = self.attrs.get(key).cloned().expect("checked above");
        self.eval_number(var, mascot, env, key)
    }

    fn eval_number(
        &mut self,
        var: Variable,
        mascot: &Mascot,
        env: &dyn EnvironmentView,
        key: &str,
    ) -> Result<f64, ActionError> {
        let snapshot = mascot.eval_snapshot();
        let ctx = MascotContext {
            snapshot: &snapshot,
            env,
        };
        match self.vars.eval(&var, &ctx)? {
            EvalValue::Number(n) => Ok(n),
            EvalValue::Bool(_) => Err(ActionError::Eval(EvalError {
                expr: key.to_string(),
                message: format!("attribute `{key}` cannot be evaluated as a number"),
            })),
        }
    }

    pub(super) fn bool_attr(
        &mut self,
        mascot: &Mascot,
        env: &dyn EnvironmentView,
        key: &str,
        default: bool,
    ) -> Result<bool, ActionError> {
        if !self.attrs.contains_key(key) {
            return Ok(default);
        }
        let var = self.attrs.get(key).cloned().expect("checked above");
        let snapshot = mascot.eval_snapshot();
        let ctx = MascotContext {
            snapshot: &snapshot,
            env,
        };
        match self.vars.eval(&var, &ctx)? {
            EvalValue::Bool(b) => Ok(b),
            EvalValue::Number(_) => Err(ActionError::Eval(EvalError {
                expr: key.to_string(),
                message: format!("attribute `{key}` cannot be evaluated as a boolean"),
            })),
        }
    }

    fn get_duration(
        &mut self,
        mascot: &Mascot,
        env: &dyn EnvironmentView,
    ) -> Result<i32, ActionError> {
        self.num_attr(mascot, env, "Duration", i32::MAX)
    }

    fn is_effective(
        &mut self,
        mascot: &Mascot,
        env: &dyn EnvironmentView,
    ) -> Result<bool, ActionError> {
        self.bool_attr(mascot, env, "Condition", true)
    }

    pub(super) fn draggable(
        &mut self,
        mascot: &Mascot,
        env: &dyn EnvironmentView,
    ) -> Result<bool, ActionError> {
        self.bool_attr(mascot, env, "Draggable", true)
    }

    pub(super) fn base_has_next(
        &mut self,
        mascot: &Mascot,
        env: &dyn EnvironmentView,
    ) -> Result<bool, ActionError> {
        if self.motion.is_some() && self.animations.is_empty() {
            return Ok(false);
        }
        let within = self.get_time(mascot) < self.get_duration(mascot, env)?;
        Ok(within && self.is_effective(mascot, env)?)
    }

    /// 条件を満たす最初のアニメを返す。条件の評価エラーは伝播させる。
    pub(super) fn get_animation(
        &mut self,
        mascot: &Mascot,
        env: &dyn EnvironmentView,
    ) -> Result<Option<&Animation>, ActionError> {
        for animation in &self.animations {
            let snapshot = mascot.eval_snapshot();
            let ctx = MascotContext {
                snapshot: &snapshot,
                env,
            };
            if crate::mascot::animation::animation_is_effective(animation, &mut self.vars, &ctx)? {
                return Ok(Some(animation));
            }
        }
        Ok(None)
    }

    /// 有効なアニメを選べなければ、最初のアニメの長さを使う。
    /// 条件の評価エラーはここでは止めず、ホットスポットのクリアと tick 側の伝播に委ねる。
    pub(super) fn tolerant_anim_duration(
        &mut self,
        mascot: &Mascot,
        env: &dyn EnvironmentView,
    ) -> Result<i32, ActionError> {
        let effective = match self.get_animation(mascot, env) {
            Ok(Some(anim)) => Some(crate::mascot::animation::animation_duration(anim)),
            Ok(None) | Err(_) => None,
        };
        if let Some(d) = effective {
            return Ok(d);
        }
        if let Some(first) = self.animations.first() {
            return Ok(crate::mascot::animation::animation_duration(first));
        }
        Err(ActionError::Eval(EvalError {
            expr: "(Animation)".to_string(),
            message: "no effective animation exists (Java stops as if by a null reference)"
                .to_string(),
        }))
    }

    /// tick の前に `#{}` キャッシュ、アフォーダンス、ホットスポットを順に更新する。
    pub(super) fn next_pre(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
    ) -> Result<(), ActionError> {
        self.next_pre_common(mascot);
        self.refresh_hotspots(mascot, env);
        Ok(())
    }

    /// Dragged と Regist 用。アニメ条件を評価せずにホットスポットを消す。
    pub(super) fn next_pre_clear_hotspots(
        &mut self,
        mascot: &mut Mascot,
    ) -> Result<(), ActionError> {
        self.next_pre_common(mascot);
        mascot.set_hotspots(Vec::new());
        Ok(())
    }

    fn next_pre_common(&mut self, mascot: &mut Mascot) {
        self.vars.reset_values();

        if !mascot.affordances().is_empty() {
            mascot.clear_affordances();
        }
        let affordance = self.text_attr("Affordance").unwrap_or_default();
        if !affordance.trim().is_empty() {
            mascot.add_affordance(affordance);
        }
    }

    /// ホットスポット用の条件評価はログを出さない。tick 内のアニメ選択では警告を残す。
    fn refresh_hotspots(&mut self, mascot: &mut Mascot, env: &dyn EnvironmentView) {
        let snapshot = mascot.eval_snapshot();
        let ctx = MascotContext {
            snapshot: &snapshot,
            env,
        };
        let outcome = (|| -> Result<bool, EvalError> {
            for animation in &self.animations {
                match &animation.condition {
                    Some(cond) => match self.vars.eval_quiet(cond, &ctx)? {
                        EvalValue::Bool(true) => return Ok(true),
                        EvalValue::Bool(false) => continue,
                        EvalValue::Number(_) => {
                            return Err(EvalError {
                                expr: "Animation".to_string(),
                                message: "animation condition must be a boolean".to_string(),
                            })
                        }
                    },
                    None => return Ok(true),
                }
            }
            Ok(false)
        })();
        match outcome {
            // 有効アニメがあれば更新する。現在の資産にはホットスポットがないため空。
            Ok(true) => mascot.set_hotspots(Vec::new()),
            Err(_) => mascot.set_hotspots(Vec::new()),
            // 条件不成立だけなら現在のホットスポットを保つ。
            Ok(false) => {}
        }
    }

    pub(super) fn apply_effective_animation(
        &mut self,
        mascot: &mut Mascot,
        env: &dyn EnvironmentView,
    ) -> Result<(), ActionError> {
        let rel = self.get_time(mascot);
        let motion = self
            .motion
            .map(|m| m.sample(rel, mascot.scale()))
            .unwrap_or_default();
        let anim = self.get_animation(mascot, env)?.ok_or_else(|| {
            ActionError::Eval(EvalError {
                expr: "(Animation)".to_string(),
                message: "no applicable animation exists (Java's equivalent of a null reference)"
                    .to_string(),
            })
        })?;
        if let Some(pose) = crate::mascot::animation::animation_pose_at(anim, rel) {
            crate::mascot::animation::apply_pose_with_motion(pose, mascot, motion);
        }
        Ok(())
    }
}
