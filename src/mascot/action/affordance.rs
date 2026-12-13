use crate::mascot::EnvironmentView;

/// Java の定数名と異なり、実資産の XML は US 綴りを使う。
pub(super) const PARAM_BEHAVIOR: &str = "Behavior";
pub(super) const PARAM_TARGET_BEHAVIOR: &str = "TargetBehavior";
pub(super) const PARAM_TARGET_LOOK: &str = "TargetLook";

/// `Characteristics` の値は XML にある英語表記と直接比較する。
pub(super) const CHARACTERISTIC_BREED: &str = "Breed";
pub(super) const CHARACTERISTIC_SCAN: &str = "Scan";

/// スナップショット順で、指定したアフォーダンスを最初に放送する個体を探す。
pub(super) fn find_affordance_target(env: &dyn EnvironmentView, affordance: &str) -> Option<usize> {
    if affordance.is_empty() {
        return None;
    }
    env.affordance_scan()
        .into_iter()
        .find(|entry| entry.affordances.iter().any(|a| a == affordance))
        .map(|entry| entry.index)
}

/// 同じ個体が指定のアフォーダンスをまだ放送していれば、現在位置を返す。
pub(super) fn affordance_target_anchor(
    env: &dyn EnvironmentView,
    index: Option<usize>,
    affordance: &str,
) -> Option<(i32, i32)> {
    let index = index?;
    env.affordance_scan()
        .into_iter()
        .find(|entry| entry.index == index && entry.affordances.iter().any(|a| a == affordance))
        .map(|entry| entry.anchor)
}
