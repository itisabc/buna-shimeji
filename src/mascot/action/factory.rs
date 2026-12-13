//! 画像セットごとの XML 定義を使う [`BehaviorFactory`]。
//! 欠落参照のあるアニメは定義から一度だけ除去し、子アクションも同じ定義を使う。

use std::collections::HashMap;
use std::sync::Arc;

use crate::config::{ActionsConfig, SequenceChild};
use crate::mascot::behavior::{Action, BehaviorError, BehaviorFactory};

use super::build::build_child;

/// XML 資産駆動の BehaviorFactory。
/// 構築時に disabled 該当アニメを除去済みの定義集合（set 名 → 集合）を保持し、
/// 以後の構築は [`BehaviorFactory::set_image_set`] で選ばれた集合を経由する。
pub struct XmlBehaviorFactory {
    /// set 名 → disabled 除去済み定義集合（`new` / `from_sets` 以後は不変・
    /// 構築時の clone を避けるため `Arc` 共有）。
    sets: HashMap<String, Arc<ActionsConfig>>,
    /// スコープ未設定 / 未知 set 用の既定集合（[`XmlBehaviorFactory::new`] は
    /// 単一集合、[`XmlBehaviorFactory::from_sets`] は先頭 set の集合）。
    default: Arc<ActionsConfig>,
    /// 現在の構築スコープ（[`BehaviorFactory::set_image_set`] が更新する）。
    current: Option<String>,
    /// [`BehaviorFactory::set_scale`] で更新し、構築時に全ポーズへ適用する。
    scale: f64,
}

impl XmlBehaviorFactory {
    /// `disabled` の (action 名, animation_index) に該当するアニメを
    /// `actions` から除去済みのファクトリを構築する（単一集合版 = 全 set が
    /// 同じ定義集合を使う既存互換のコンストラクタ）。フィルタはここで 1 回だけ
    /// 行い、`build_action` 呼び出し毎には行わない。
    /// scale は [`BehaviorFactory::set_scale`] で構築前に注入される（初期値 1.0）。
    pub fn new(actions: ActionsConfig, disabled: &[(String, usize)]) -> XmlBehaviorFactory {
        let mut actions = actions;
        actions.strip_animations(disabled);
        XmlBehaviorFactory {
            sets: HashMap::new(),
            default: Arc::new(actions),
            current: None,
            scale: 1.0,
        }
    }

    /// set 名 → disabled 除去済み定義集合から per-set ファクトリを構築する。
    /// 先頭要素が既定集合（= Reload 素材の先頭 set = 辞書順先頭 set）になる。
    pub fn from_sets(
        sets: impl IntoIterator<Item = (String, Arc<ActionsConfig>)>,
    ) -> XmlBehaviorFactory {
        let mut map = HashMap::new();
        let mut default: Option<Arc<ActionsConfig>> = None;
        for (name, actions) in sets {
            if default.is_none() {
                default = Some(Arc::clone(&actions));
            }
            map.insert(name, actions);
        }
        XmlBehaviorFactory {
            sets: map,
            default: default.unwrap_or_else(|| Arc::new(ActionsConfig::default())),
            current: None,
            scale: 1.0,
        }
    }

    /// 現在のスコープの定義集合（未設定 / 未知 set は既定集合）。
    fn scoped_actions(&self) -> &ActionsConfig {
        self.current
            .as_ref()
            .and_then(|name| self.sets.get(name))
            .unwrap_or(&self.default)
    }
}

impl BehaviorFactory for XmlBehaviorFactory {
    fn set_scale(&mut self, scale: f64) {
        self.scale = scale;
    }

    fn set_image_set(&mut self, image_set: &str) {
        // set 名は構築の都度マスコットから注入される（未知 set は既定集合へ落ちる）。
        // 同一 set の連続構築では String を作り直さない。
        if self.current.as_deref() != Some(image_set) {
            self.current = Some(image_set.to_string());
        }
    }

    fn build_action(&mut self, child: &SequenceChild) -> Result<Box<dyn Action>, BehaviorError> {
        build_child(self.scoped_actions(), child, self.scale)
    }
}
