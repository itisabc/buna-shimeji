//! conf XML（actions.xml / behaviors.xml / tint.xml）の強型パース。
//!
//! 読み込みエラーはファイル名・行番号付きの [`ConfigError`] で伝播する。
//!
//! 資産 XML は UTF-8 BOM あり + CRLF。roxmltree が BOM を自動処理し、
//! 属性値内の改行は XML 仕様に従って空白へ正規化されるため、複数行の式も
//! 空白を許容する式評価器（[`script`]）でそのまま評価できる。

use std::collections::BTreeMap;

use thiserror::Error;

use crate::tint::{Palette, TintStyle};

mod actions;
mod behaviors;
pub mod script;
mod tint_xml;
mod xml;

pub use actions::parse_actions;
pub use behaviors::{parse_behaviors, validate_required_behaviors};
pub use tint_xml::parse_tint;

use script::Variable;

const LOG_TARGET: &str = module_path!();

/// XML 属性値のマップ（属性名 → [`Variable`]）。
pub type VarMap = BTreeMap<String, Variable>;

/// 設定読み込みエラー。
#[derive(Debug, Error)]
#[error("{file}:{line}: {reason}")]
pub struct ConfigError {
    pub file: String,
    /// 行番号（1 始まり）。特定できない場合は 0。
    pub line: u32,
    pub reason: String,
}

/// actions.xml のパース結果。
#[derive(Debug, Clone, Default)]
pub struct ActionsConfig {
    pub actions: BTreeMap<String, ActionDef>,
}

/// tint.xml のパース結果（set の色の宣言）。
///
/// [`parse_tint`] は読めない場合に**既定（無色）**を返す。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TintConfig {
    /// モードと既定値（`Mode` / `Speed` / `Start` / `Sat` / `Lum` / `Glow`）。
    pub style: TintStyle,
    /// 宣言順の色（`<Color>`）。空 = 色なし。
    pub palette: Palette,
}

impl ActionsConfig {
    /// `(action 名, animation index)` の組に該当するアニメを定義から除去する
    /// （欠落参照のあるアニメを無効化するため）。
    /// index は除去前の animations 内位置を指すため、組ごとに重複除去のうえ
    /// 降順で除去し、先に除去した index が後続 index をずらさないようにする。
    pub fn strip_animations(&mut self, disabled: &[(String, usize)]) {
        for (name, def) in self.actions.iter_mut() {
            let animations = match def {
                ActionDef::Embedded { animations, .. }
                | ActionDef::Stay { animations, .. }
                | ActionDef::Move { animations, .. }
                | ActionDef::Animate { animations, .. }
                | ActionDef::Sequence { animations, .. }
                | ActionDef::Select { animations, .. } => animations,
            };
            let mut indices: Vec<usize> = disabled
                .iter()
                .filter(|(action, _)| action == name)
                .map(|(_, index)| *index)
                .collect();
            if indices.is_empty() {
                continue;
            }
            indices.sort_unstable();
            indices.dedup();
            for index in indices.into_iter().rev() {
                if index < animations.len() {
                    animations.remove(index);
                }
            }
        }
    }
}

/// 境界種別（Action の BorderType 属性）。
/// 属性省略は境界判定なし、未知値はパースエラー。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BorderType {
    Floor,
    Wall,
    Ceiling,
}

/// アクション定義。全バリアントでアニメーションと `BorderType` 属性の有無を保持する。
#[derive(Debug, Clone)]
pub enum ActionDef {
    Embedded {
        class: String,
        border: Option<BorderType>,
        attrs: VarMap,
        animations: Vec<Animation>,
    },
    Stay {
        border: Option<BorderType>,
        attrs: VarMap,
        animations: Vec<Animation>,
    },
    Move {
        border: Option<BorderType>,
        attrs: VarMap,
        animations: Vec<Animation>,
    },
    Animate {
        border: Option<BorderType>,
        attrs: VarMap,
        animations: Vec<Animation>,
    },
    /// `is_loop` は Loop 属性（既定 false）。
    Sequence {
        border: Option<BorderType>,
        attrs: VarMap,
        is_loop: bool,
        animations: Vec<Animation>,
        children: Vec<SequenceChild>,
    },
    Select {
        border: Option<BorderType>,
        attrs: VarMap,
        is_loop: bool,
        animations: Vec<Animation>,
        children: Vec<SequenceChild>,
    },
}

/// Sequence / Select の子。ActionReference 参照 or 匿名 Action のインライン定義。
#[derive(Debug, Clone)]
pub enum SequenceChild {
    Ref { name: String, attrs: VarMap },
    Inline(Box<ActionDef>),
}

/// アニメーション。`is_turn` は IsTurn 属性（既定 false、方向転換アニメ）。
#[derive(Debug, Clone)]
pub struct Animation {
    pub condition: Option<Variable>,
    pub poses: Vec<Pose>,
    pub is_turn: bool,
}

/// ポーズ。アンカーと速度はアクション構築時にスケールを適用するため、生値を保持する。
#[derive(Debug, Clone)]
pub struct Pose {
    pub image: String,
    pub anchor: (i32, i32),
    pub velocity: (i32, i32),
    pub duration: i32,
    /// XML `Sound` 属性（任意）。ファイル名のみ（パス解決は再生側）。
    pub sound: Option<String>,
    /// XML `Volume` 属性（任意・既定 0.0）。
    pub volume: f32,
}

/// behaviors.xml のパース結果。
#[derive(Debug, Clone, Default)]
pub struct BehaviorsConfig {
    pub entries: Vec<BehaviorEntry>,
    /// Mascot 直下の `<Constant>` / `<定数>` の Name → Value。生文字列のまま保持し、行動条件の評価文脈へ
    /// 注入する（[`BehaviorTable::new`](crate::mascot::behavior::BehaviorTable::new)
    /// が [`Variable::parse`] する）。
    pub constants: BTreeMap<String, String>,
}

/// Behavior エントリ。Condition ノードで束ねられたグループ（AND 積み上げ）or 単体。
#[derive(Debug, Clone)]
pub enum BehaviorEntry {
    Group {
        conditions: Vec<Variable>,
        behaviors: Vec<BehaviorDef>,
    },
    Single(BehaviorDef),
}

/// Behavior 定義。
#[derive(Debug, Clone)]
pub struct BehaviorDef {
    pub name: String,
    pub frequency: i32,
    pub hidden: bool,
    /// Allowed Behaviours トグル対象。属性省略時と必須 4 種は false。
    pub toggleable: bool,
    /// 対応アクション。既定は「Behavior 名（または Action 属性）と同名の参照」。
    /// attrs（残りの属性）は Gap 等の注入変数候補になる。
    pub action: SequenceChild,
    /// 子 `<NextBehaviorList>`。
    pub next: Option<NextBehaviorList>,
}

/// `<NextBehaviorList>`（Add 属性 + BehaviorReference 群）。
#[derive(Debug, Clone)]
pub struct NextBehaviorList {
    pub add: bool,
    pub references: Vec<BehaviorRef>,
}

/// `<BehaviorReference>`（次 Behavior 候補）。
#[derive(Debug, Clone)]
pub struct BehaviorRef {
    pub name: String,
    pub frequency: i32,
    pub condition: Option<Variable>,
}
