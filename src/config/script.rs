//! 資産 XML の `${...}` / `#{...}` 式を評価する。
//!
//! Nashorn JS のサブセットを自前の再帰下降パーサで評価する（任意コード実行なし）。
//!
//! 評価に成功した値は、式ソースと再評価設定が同じなら共有する。フレーム開始で
//! `#{}` のみ、アクション開始で全式を再評価状態へ戻す。

use std::collections::hash_map::RandomState;
use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher};

use thiserror::Error;

use crate::config::VarMap;

mod eval;
mod parse;

use eval::evaluate;

/// 式または定数。
#[derive(Debug, Clone, PartialEq)]
pub enum Variable {
    /// `${...}` / `#{...}` 式。`allow_value_reset` は `#{}`（フレーム毎に再評価）か。
    Script {
        source: String,
        allow_value_reset: bool,
    },
    Constant(ConstantValue),
}

/// 定数値。
#[derive(Debug, Clone, PartialEq)]
pub enum ConstantValue {
    Bool(bool),
    Number(f64),
    Text(String),
}

/// 評価結果。文字列式は扱わない。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EvalValue {
    Number(f64),
    Bool(bool),
}

impl EvalValue {
    pub fn as_number(self) -> Option<f64> {
        match self {
            EvalValue::Number(n) => Some(n),
            EvalValue::Bool(_) => None,
        }
    }

    pub fn as_bool(self) -> Option<bool> {
        match self {
            EvalValue::Bool(b) => Some(b),
            EvalValue::Number(_) => None,
        }
    }
}

/// Java 準拠の double→int 変換（JLS 5.1.3）。
/// NaN→0・0 への切り詰め（trunc toward zero）・範囲外は i32 に飽和。
/// Rust の `as i32` と同値であるためそのまま委譲する。
#[inline]
pub fn to_java_int(v: f64) -> i32 {
    v as i32
}

/// 式が参照する mascot 状態・境界判定の抽象。
pub trait EvalContext {
    /// `mascot.xxx.yyy` 形式の数値変数。不明パスは None。
    fn number(&self, path: &str) -> Option<f64>;
    /// `mascot.lookRight` 等のブール変数。不明パスは None。
    fn boolean(&self, path: &str) -> Option<bool>;
    /// `xxx.isOn(mascot.anchor)` の境界接触判定
    /// （例: `is_on("mascot.environment.floor", anchor_x, anchor_y)`）。
    fn is_on(&self, target: &str, x: f64, y: f64) -> bool;

    /// `Math.random()` 相当の [0,1) 一様乱数。
    ///
    /// 本番経路（[`MascotContext`](crate::mascot::MascotContext)）は注入済みの
    /// [`Rng`](crate::mascot::Rng) を使うため、式評価の乱数も固定できる。
    /// 既定実装はテストダブル等のフォールバック。
    fn random_unit(&self) -> f64 {
        random_unit_fallback()
    }
}

/// 式評価エラー。panic せず Result で伝播する。エラー後も Variables は再利用可能。
/// ※ thiserror が `source` という名のフィールドをエラー連鎖用と特別扱いするため、
/// 式ソースのフィールド名は `expr` にしている。
#[derive(Debug, Clone, PartialEq, Error)]
#[error("expression evaluation error: {message} (expression: `{expr}`)")]
pub struct EvalError {
    pub expr: String,
    pub message: String,
}

/// 属性式の自己参照・相互参照によるスタックオーバーフローを防ぐ。
const MAX_EVAL_DEPTH: u32 = 64;

/// アクション単位の評価状態。注入変数とスクリプトの評価値を保持する。
pub struct Variables {
    injected: HashMap<String, f64>,
    /// ActionReference 由来の属性。式の識別子として解決される。
    attrs: VarMap,
    // キー = (式ソース, allow_value_reset)。値は直近の評価結果。
    cache: HashMap<(String, bool), EvalValue>,
    /// `eval_quiet` の現在の再帰深さ。エラー経路を含む全経路で復元する。
    eval_depth: u32,
}

impl Default for Variables {
    fn default() -> Self {
        Self::new()
    }
}

impl Variables {
    pub fn new() -> Self {
        Variables {
            injected: HashMap::new(),
            attrs: VarMap::new(),
            cache: HashMap::new(),
            eval_depth: 0,
        }
    }

    /// 属性を式の識別子として扱えるようにする。同名の注入変数があればそちらを優先する。
    pub fn set_attrs(&mut self, attrs: VarMap) {
        self.attrs = attrs;
    }

    /// 注入変数を設定する（FootX / TargetY / Gap 等。同名なら上書き）。
    pub fn inject(&mut self, name: impl Into<String>, value: f64) {
        self.injected.insert(name.into(), value);
    }

    /// 全スクリプトを再評価状態へ戻す（アクション開始時）。
    pub fn init(&mut self) {
        self.cache.clear();
    }

    /// `#{}` のみ再評価状態へ戻す（フレーム開始時）。`${}` はキャッシュを維持する。
    pub fn reset_values(&mut self) {
        self.cache.retain(|key, _| !key.1);
    }

    /// 評価値のキャッシュがなければ評価する。式の評価に失敗すると警告して Err を返す。
    pub fn eval(&mut self, var: &Variable, ctx: &dyn EvalContext) -> Result<EvalValue, EvalError> {
        self.eval_quiet(var, ctx).map_err(|err| {
            if let Variable::Script { source, .. } = var {
                log::warn!(
                    "failed to evaluate script expression: {{{}}} ({})",
                    source,
                    err
                );
            }
            err
        })
    }

    /// [`Variables::eval`] の warn 無し変種（評価ロジック・キャッシュは同一）。
    /// hotspot 更新時はアニメ条件の評価失敗を警告せず、tick 内のアニメ選択時は警告する。
    pub fn eval_quiet(
        &mut self,
        var: &Variable,
        ctx: &dyn EvalContext,
    ) -> Result<EvalValue, EvalError> {
        if self.eval_depth >= MAX_EVAL_DEPTH {
            return Err(EvalError {
                expr: match var {
                    Variable::Script { source, .. } => source.clone(),
                    Variable::Constant(ConstantValue::Text(t)) => t.clone(),
                    Variable::Constant(_) => String::new(),
                },
                message: format!(
                    "expression evaluation recursion too deep (limit {MAX_EVAL_DEPTH})"
                ),
            });
        }
        self.eval_depth += 1;
        let result = match var {
            Variable::Constant(value) => const_eval(value),
            Variable::Script {
                source,
                allow_value_reset,
            } => {
                let key = (source.clone(), *allow_value_reset);
                if let Some(cached) = self.cache.get(&key) {
                    Ok(*cached)
                } else {
                    match evaluate(self, source, ctx) {
                        Ok(value) => {
                            self.cache.insert(key, value);
                            Ok(value)
                        }
                        Err(err) => Err(err),
                    }
                }
            }
        };
        // 早期 return はせず全経路で復元する（Err 直後の正常評価を保証）。
        self.eval_depth -= 1;
        result
    }
}

/// 文字列定数は評価値（数値 / ブール）として扱えないため Err。
fn const_eval(value: &ConstantValue) -> Result<EvalValue, EvalError> {
    match value {
        ConstantValue::Bool(b) => Ok(EvalValue::Bool(*b)),
        ConstantValue::Number(n) => Ok(EvalValue::Number(*n)),
        ConstantValue::Text(t) => Err(EvalError {
            expr: t.clone(),
            message: "a string constant cannot be used as an evaluated value".to_string(),
        }),
    }
}

impl Variable {
    /// `${...}` / `#{...}` で全体を囲んだ値は式、それ以外は定数。
    pub fn parse(source: &str) -> Variable {
        if source.starts_with("${") && source.ends_with('}') {
            Variable::Script {
                source: source[2..source.len() - 1].to_string(),
                allow_value_reset: false,
            }
        } else if source.starts_with("#{") && source.ends_with('}') {
            Variable::Script {
                source: source[2..source.len() - 1].to_string(),
                allow_value_reset: true,
            }
        } else {
            Variable::Constant(Self::parse_constant(source))
        }
    }

    /// "true" / "false" はブール、double としてパース可なら数値、それ以外は文字列。
    fn parse_constant(source: &str) -> ConstantValue {
        if source == "true" {
            ConstantValue::Bool(true)
        } else if source == "false" {
            ConstantValue::Bool(false)
        } else {
            match source.parse::<f64>() {
                Ok(n) => ConstantValue::Number(n),
                Err(_) => ConstantValue::Text(source.to_string()),
            }
        }
    }
}

/// [`EvalContext::random_unit`] の既定実装（非本番コンテキスト用フォールバック）。
/// グローバル可変状態を避けるため、std の HashMap 用シード機構（RandomState）から
/// 64bit 値を導出する。`RandomState::new()` は呼び出しごとに異なるシードを返す
/// （OS エントロピー + スレッドローカルなカウンタ）ため、Mutex も不要。
fn random_unit_fallback() -> f64 {
    let hasher = RandomState::new().build_hasher();
    let bits = hasher.finish();
    // 上位 53bit を [0,1) の double へ（JS の Math.random と同じ分解能）
    ((bits >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
}
