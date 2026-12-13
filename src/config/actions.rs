use std::collections::BTreeMap;
use std::path::Path;

use roxmltree::Node;

use super::script::Variable;
use super::tint_xml::warn_legacy_tint;
use super::xml::{
    bool_attr, element_children, elements, parse_document, read_file, variable_attrs, Cx,
};
use super::{ActionDef, ActionsConfig, Animation, BorderType, ConfigError, Pose, SequenceChild};

/// actions.xml をパースする。
/// ルート Mascot 配下の ActionList（複数可）の子 Action を順に登録する。重複 Name は Err。
pub fn parse_actions(path: &Path) -> Result<ActionsConfig, ConfigError> {
    let text = read_file(path)?;
    let doc = parse_document(&text, path)?;
    let cx = Cx::new(&doc, path);
    let root = cx.mascot_root()?;

    let mut actions = BTreeMap::new();
    for list in element_children(root, "ActionList") {
        for node in element_children(list, "Action") {
            let (name, def) = parse_action_def(&cx, node, true, 0)?;
            if actions.contains_key(&name) {
                return cx.error(node, format!("duplicate Action `{name}`"));
            }
            actions.insert(name, def);
        }
    }
    warn_legacy_tint(&cx, root);
    Ok(ActionsConfig { actions })
}

enum ActionKind {
    Embedded,
    Move,
    Stay,
    Animate,
    Sequence,
    Select,
}

/// Action / 匿名 Action ノードをパースする。
/// 戻り値は (Name 属性値, 構築した ActionDef)。匿名アクションの Name は空文字列。
fn parse_action_def(
    cx: &Cx,
    node: Node,
    top_level: bool,
    depth: usize,
) -> Result<(String, ActionDef), ConfigError> {
    cx.check_nesting(node, depth)?;
    let type_text = cx.required_attr(node, "Type", "Action")?;
    let kind = match type_text {
        "Embedded" => ActionKind::Embedded,
        "Move" => ActionKind::Move,
        "Stay" => ActionKind::Stay,
        "Animate" => ActionKind::Animate,
        "Sequence" => ActionKind::Sequence,
        "Select" => ActionKind::Select,
        _ => return cx.error(node, format!("unknown Action Type: {type_text}")),
    };

    // Name はトップレベルのみ必須（匿名アクションは名前を持たない）
    let name = if top_level {
        cx.required_attr(node, "Name", "Action")?.to_string()
    } else {
        String::new()
    };

    // Class は Embedded のみ必須。対応クラスの判定は実行用アクションの構築時に行う。
    let class = match kind {
        ActionKind::Embedded => Some(
            cx.required_attr(node, "Class", "Embedded Action")?
                .to_string(),
        ),
        _ => None,
    };

    let border = match node.attribute("BorderType") {
        None => None,
        Some("Floor") => Some(BorderType::Floor),
        Some("Wall") => Some(BorderType::Wall),
        Some("Ceiling") => Some(BorderType::Ceiling),
        Some(other) => return cx.error(node, format!("invalid BorderType value: {other}")),
    };

    let is_loop = bool_attr(node, "Loop");

    // 専用フィールドに分けた属性を除く。Loop は attrs にも残す。
    let attrs = variable_attrs(node, |name| {
        matches!(name, "Type" | "Class" | "BorderType") || (top_level && name == "Name")
    });

    let complex = matches!(kind, ActionKind::Sequence | ActionKind::Select);
    let mut animations = Vec::new();
    let mut children = Vec::new();
    for child in elements(node) {
        match child.tag_name().name() {
            "Animation" => animations.push(parse_animation(cx, child)?),
            tag @ ("ActionReference" | "Action") => {
                if !complex {
                    return cx.error(
                        child,
                        format!("{type_text} Action cannot have child actions"),
                    );
                }
                children.push(if tag == "ActionReference" {
                    parse_action_ref(cx, child)?
                } else {
                    parse_inline_action(cx, child, depth + 1)?
                });
            }
            _ => {}
        }
    }
    if complex && children.is_empty() {
        return cx.error(
            node,
            format!("{type_text} Action requires at least one child action"),
        );
    }

    let def = match kind {
        ActionKind::Embedded => ActionDef::Embedded {
            class: class.unwrap_or_default(),
            border,
            attrs,
            animations,
        },
        ActionKind::Stay => ActionDef::Stay {
            border,
            attrs,
            animations,
        },
        ActionKind::Move => ActionDef::Move {
            border,
            attrs,
            animations,
        },
        ActionKind::Animate => ActionDef::Animate {
            border,
            attrs,
            animations,
        },
        ActionKind::Sequence => ActionDef::Sequence {
            border,
            attrs,
            is_loop,
            animations,
            children,
        },
        ActionKind::Select => ActionDef::Select {
            border,
            attrs,
            is_loop,
            animations,
            children,
        },
    };
    Ok((name, def))
}

pub(super) fn parse_inline_action(
    cx: &Cx,
    node: Node,
    depth: usize,
) -> Result<SequenceChild, ConfigError> {
    let (_, inline) = parse_action_def(cx, node, false, depth)?;
    Ok(SequenceChild::Inline(Box::new(inline)))
}

/// Name 以外の全属性を attrs へ（Duration / Condition / TargetX / Gap 等の注入変数候補）。
pub(super) fn parse_action_ref(cx: &Cx, node: Node) -> Result<SequenceChild, ConfigError> {
    let name = cx
        .required_attr(node, "Name", "ActionReference")?
        .to_string();
    let attrs = variable_attrs(node, |name| name == "Name");
    Ok(SequenceChild::Ref { name, attrs })
}

fn parse_animation(cx: &Cx, node: Node) -> Result<Animation, ConfigError> {
    let condition = node.attribute("Condition").map(Variable::parse);
    let is_turn = bool_attr(node, "IsTurn");
    let mut poses = Vec::new();
    for child in element_children(node, "Pose") {
        poses.push(parse_pose(cx, child)?);
    }
    if poses.is_empty() {
        return cx.error(node, "Animation has no poses");
    }
    Ok(Animation {
        condition,
        poses,
        is_turn,
    })
}

fn parse_pose(cx: &Cx, node: Node) -> Result<Pose, ConfigError> {
    let image = cx.required_attr(node, "Image", "Pose")?.to_string();
    let anchor = parse_xy2(cx, node, "ImageAnchor")?;
    let velocity = parse_xy2(cx, node, "Velocity")?;
    let duration_text = cx.required_attr(node, "Duration", "Pose")?;
    let duration = cx.integer(node, duration_text, "Duration")?;
    let sound = node.attribute("Sound").map(str::to_string);
    let volume = match node.attribute("Volume") {
        Some(text) => text
            .parse::<f32>()
            .map_err(|_| cx.error_value(node, format!("Volume is not a valid number: {text}")))?,
        None => 0.0,
    };
    Ok(Pose {
        image,
        anchor,
        velocity,
        duration,
        sound,
        volume,
    })
}

/// "x,y" 形式の Pose 属性。3 要素目以降は無視する。
fn parse_xy2(cx: &Cx, node: Node, attr_name: &str) -> Result<(i32, i32), ConfigError> {
    let text = cx.required_attr(node, attr_name, "Pose")?;
    let mut parts = text.split(',');
    let x_text = parts.next().unwrap_or_default();
    let y_text = parts.next().unwrap_or_default();
    match (x_text.parse::<i32>(), y_text.parse::<i32>()) {
        (Ok(x), Ok(y)) => Ok((x, y)),
        _ => cx.error(
            node,
            format!("{attr_name} must be an integer pair in `x,y` format: {text}"),
        ),
    }
}
