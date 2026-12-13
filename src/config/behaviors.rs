use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use roxmltree::Node;

use super::actions::{parse_action_ref, parse_inline_action};
use super::script::Variable;
use super::xml::{bool_attr, elements, parse_bool, parse_document, read_file, variable_attrs, Cx};
use super::{
    BehaviorDef, BehaviorEntry, BehaviorRef, BehaviorsConfig, ConfigError, NextBehaviorList,
    SequenceChild,
};

const REQUIRED_BEHAVIORS: [&str; 4] = ["ChaseMouse", "Fall", "Dragged", "Thrown"];

/// behaviors.xml をパースする。
pub fn parse_behaviors(path: &Path) -> Result<BehaviorsConfig, ConfigError> {
    let text = read_file(path)?;
    let doc = parse_document(&text, path)?;
    let cx = Cx::new(&doc, path);
    let root = cx.mascot_root()?;

    let mut entries = Vec::new();
    let mut seen_names = HashSet::new();
    let mut constants = BTreeMap::new();
    for node in elements(root).filter(|n| matches!(n.tag_name().name(), "Constant" | "定数")) {
        let name = cx.required_attr(node, "Name", "Constant")?;
        let value = node
            .attribute("Value")
            .or_else(|| node.attribute("値"))
            .ok_or_else(|| cx.error_value(node, "Constant is missing the Value attribute"))?;
        constants.insert(name.to_string(), value.to_string());
    }
    for list in
        elements(root).filter(|n| matches!(n.tag_name().name(), "BehaviorList" | "BehaviourList"))
    {
        parse_behavior_list(&cx, list, &[], &mut entries, &mut seen_names, 0)?;
    }
    Ok(BehaviorsConfig { entries, constants })
}

/// 必須 4 種の Behavior（ChaseMouse / Fall / Dragged / Thrown）が揃っているか検証する。
pub fn validate_required_behaviors(config: &BehaviorsConfig) -> Result<(), ConfigError> {
    let names: HashSet<&str> = config
        .entries
        .iter()
        .flat_map(|entry| match entry {
            BehaviorEntry::Group { behaviors, .. } => behaviors.as_slice(),
            BehaviorEntry::Single(b) => std::slice::from_ref(b),
        })
        .map(|b| b.name.as_str())
        .collect();
    let missing: Vec<&str> = REQUIRED_BEHAVIORS
        .iter()
        .copied()
        .filter(|name| !names.contains(name))
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(ConfigError {
            file: "(behaviors)".to_string(),
            line: 0,
            reason: format!("missing required behaviors: {}", missing.join(", ")),
        })
    }
}

fn parse_behavior_list(
    cx: &Cx,
    list: Node,
    inherited: &[Variable],
    entries: &mut Vec<BehaviorEntry>,
    seen_names: &mut HashSet<String>,
    depth: usize,
) -> Result<(), ConfigError> {
    cx.check_nesting(list, depth)?;
    for node in elements(list) {
        let tag = node.tag_name().name();
        if !matches!(tag, "Condition" | "Behavior" | "Behaviour") {
            continue;
        }
        let mut conditions = inherited.to_vec();
        conditions.extend(node.attribute("Condition").map(parse_group_condition));
        if tag == "Condition" {
            parse_behavior_list(cx, node, &conditions, entries, seen_names, depth + 1)?;
            continue;
        }
        let def = parse_behavior_def(cx, node, seen_names)?;
        if conditions.is_empty() {
            entries.push(BehaviorEntry::Single(def));
        } else {
            entries.push(BehaviorEntry::Group {
                conditions,
                behaviors: vec![def],
            });
        }
    }
    Ok(())
}

/// 行動を選ぶたびに評価し直すため、グループ条件は `${}` でも `#{}` と同じ扱い。
fn parse_group_condition(source: &str) -> Variable {
    match Variable::parse(source) {
        Variable::Script { source, .. } => Variable::Script {
            source,
            allow_value_reset: true,
        },
        other => other,
    }
}

fn parse_behavior_def(
    cx: &Cx,
    node: Node,
    seen_names: &mut HashSet<String>,
) -> Result<BehaviorDef, ConfigError> {
    let name = cx.required_attr(node, "Name", "Behavior")?.to_string();
    if !seen_names.insert(name.clone()) {
        return cx.error(node, format!("duplicate Behavior `{name}`"));
    }
    let frequency = read_frequency(cx, node, "Behavior", &name)?;
    let hidden = bool_attr(node, "Hidden");
    let toggleable = bool_attr(node, "Toggleable") && !REQUIRED_BEHAVIORS.contains(&name.as_str());
    let action_attr = node.attribute("Action").map(|s| s.to_string());

    let mut next = None;
    let mut child_action: Option<SequenceChild> = None;
    for child in elements(node) {
        match child.tag_name().name() {
            "NextBehaviorList" | "NextBehaviourList" | "NextBehavior" | "NextBehaviour" => {
                // 1 行動につき 1 リスト。複数指定されたときは後勝ち。
                next = Some(parse_next_behavior_list(cx, child)?);
            }
            "ActionReference" => child_action = Some(parse_action_ref(cx, child)?),
            "Action" => child_action = Some(parse_inline_action(cx, child, 0)?),
            _ => {}
        }
    }

    // 対応アクション。子要素で指定が無ければ「Behavior 名（または Action 属性）と同名の参照」。
    let action = match child_action {
        Some(action) => action,
        None => SequenceChild::Ref {
            name: action_attr.unwrap_or_else(|| name.clone()),
            attrs: variable_attrs(node, |name| {
                matches!(
                    name,
                    "Name" | "Action" | "Frequency" | "Hidden" | "Condition" | "Toggleable"
                )
            }),
        },
    };

    Ok(BehaviorDef {
        name,
        frequency,
        hidden,
        toggleable,
        action,
        next,
    })
}

fn read_frequency(cx: &Cx, node: Node, kind: &str, name: &str) -> Result<i32, ConfigError> {
    let text = cx.required_attr(node, "Frequency", format_args!("{kind} `{name}`"))?;
    cx.integer(node, text, format_args!("{kind} `{name}` Frequency"))
}

fn parse_next_behavior_list(cx: &Cx, node: Node) -> Result<NextBehaviorList, ConfigError> {
    let add = parse_bool(cx.required_attr(node, "Add", "NextBehaviorList")?);
    let mut references = Vec::new();
    parse_next_list_children(cx, node, &[], &mut references, 0)?;
    Ok(NextBehaviorList { add, references })
}

fn parse_next_list_children<'doc, 'input>(
    cx: &Cx<'doc, 'input>,
    list: Node<'doc, 'input>,
    inherited: &[&'doc str],
    references: &mut Vec<BehaviorRef>,
    depth: usize,
) -> Result<(), ConfigError> {
    cx.check_nesting(list, depth)?;
    for node in elements(list) {
        match node.tag_name().name() {
            "Condition" => {
                let mut conditions = inherited.to_vec();
                conditions.extend(node.attribute("Condition"));
                parse_next_list_children(cx, node, &conditions, references, depth + 1)?;
            }
            "BehaviorReference" | "BehaviourReference" => {
                let name = cx
                    .required_attr(node, "Name", "BehaviorReference")?
                    .to_string();
                let frequency = read_frequency(cx, node, "BehaviorReference", &name)?;

                let mut conditions = inherited.to_vec();
                conditions.extend(node.attribute("Condition"));
                // 契約上 BehaviorRef は条件を 1 個のみ保持するため、
                // 複数なら AND 結合する。グループ条件とは異なり `${}` / `#{}` の区別を残す。
                let condition = match conditions.as_slice() {
                    [] => None,
                    [source] => Some(Variable::parse(source)),
                    sources => {
                        let mut allow_value_reset = false;
                        let mut parts = Vec::new();
                        for source in sources {
                            match Variable::parse(source) {
                                Variable::Script {
                                    source,
                                    allow_value_reset: reset,
                                } => {
                                    allow_value_reset |= reset;
                                    parts.push(format!("({source})"));
                                }
                                Variable::Constant(_) => parts.push(format!("({source})")),
                            }
                        }
                        Some(Variable::Script {
                            source: parts.join(" && "),
                            allow_value_reset,
                        })
                    }
                };
                references.push(BehaviorRef {
                    name,
                    frequency,
                    condition,
                });
            }
            _ => {}
        }
    }
    Ok(())
}
