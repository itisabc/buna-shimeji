use crate::config::script::Variable;
use crate::config::{ActionDef, ActionsConfig, Animation, BorderType, SequenceChild, VarMap};
use crate::mascot::behavior::{Action, BehaviorError};
use crate::render::imageset::scale_pose;

use super::bordered::{
    breed::{BreedAction, BreedMoveAction},
    interaction::{InteractAction, ScanInteractAction},
    movement::{ComplexMoveAction, MoveAction, MoveWithTurnAction, ScanMoveAction, TurnAction},
    window::{FallWithIEAction, ThrowIEAction, WalkWithIEAction},
    AnimateAction, SelfDestructAction, StayAction, TransformAction,
};
use super::complex::Complex;
use super::fall::{DraggedAction, FallAction, RegistAction};
use super::instant::{LookAction, MuteAction, OffsetAction};
use super::jump::{BreedJumpAction, ComplexJumpAction, JumpAction, ScanJumpAction};
use super::wall_kick::WallKickClimb;
use super::{fqn_to_kind, ActionKind};

/// アニメの Pose に scale を適用してアクションを直接構築する。
/// Sequence / Select は子アクションを持つため [`build_action`] で構築する。
pub fn create(
    kind: ActionKind,
    attrs: &VarMap,
    animations: Vec<Animation>,
    scale: f64,
) -> Result<Box<dyn Action>, BehaviorError> {
    create_owned(kind, attrs.clone(), &animations, scale)
}

fn create_owned(
    kind: ActionKind,
    attrs: VarMap,
    animations: &[Animation],
    scale: f64,
) -> Result<Box<dyn Action>, BehaviorError> {
    let scaled = animations
        .iter()
        .map(|anim| Animation {
            condition: anim.condition.clone(),
            is_turn: anim.is_turn,
            poses: anim
                .poses
                .iter()
                .map(|pose| scale_pose(pose, scale))
                .collect(),
        })
        .collect();

    let action: Box<dyn Action> = match kind {
        ActionKind::Animate => Box::new(AnimateAction::new(attrs, scaled)),
        ActionKind::Move => Box::new(MoveAction::new(attrs, scaled)),
        ActionKind::Stay => Box::new(StayAction::new(attrs, scaled)),
        ActionKind::Fall => Box::new(FallAction::new(attrs, scaled)),
        ActionKind::Jump => Box::new(JumpAction::new(attrs, scaled)),
        ActionKind::WallKickClimb => Box::new(WallKickClimb::new(attrs, scaled)),
        ActionKind::Dragged => Box::new(DraggedAction::new(attrs, scaled)),
        ActionKind::Regist => Box::new(RegistAction::new(attrs, scaled)),
        ActionKind::Look => Box::new(LookAction::new(attrs)),
        ActionKind::Offset => Box::new(OffsetAction::new(attrs)),
        ActionKind::Breed => Box::new(BreedAction::new(attrs, scaled)),
        ActionKind::WalkWithIE => Box::new(WalkWithIEAction::new(attrs, scaled)),
        ActionKind::ThrowIE => Box::new(ThrowIEAction::new(attrs, scaled)),
        ActionKind::FallWithIE => Box::new(FallWithIEAction::new(attrs, scaled)),
        ActionKind::ScanMove => Box::new(ScanMoveAction::new(attrs, scaled)),
        ActionKind::Transform => Box::new(TransformAction::new(attrs, scaled)),
        ActionKind::ScanJump => Box::new(ScanJumpAction::new(attrs, scaled)),
        ActionKind::ScanInteract => Box::new(ScanInteractAction::new(attrs, scaled)),
        ActionKind::ComplexMove => Box::new(ComplexMoveAction::new(attrs, scaled)),
        ActionKind::ComplexJump => Box::new(ComplexJumpAction::new(attrs, scaled)),
        ActionKind::BreedMove => Box::new(BreedMoveAction::new(attrs, scaled)),
        ActionKind::BreedJump => Box::new(BreedJumpAction::new(attrs, scaled)),
        ActionKind::Interact => Box::new(InteractAction::new(attrs, scaled)),
        ActionKind::SelfDestruct => Box::new(SelfDestructAction::new(attrs, scaled)),
        ActionKind::Mute => Box::new(MuteAction::new(attrs)),
        ActionKind::MoveWithTurn => Box::new(MoveWithTurnAction::new(attrs, scaled)),
        ActionKind::Turn => Box::new(TurnAction::new(attrs, scaled)),
        ActionKind::Sequence | ActionKind::Select => {
            return Err(BehaviorError::UnknownBehavior(
                "Sequence/Select have child actions; build them via build_action".to_string(),
            ));
        }
    };
    Ok(action)
}

/// XML 定義からアクションを構築する。呼び出し側の `extra` は定義の属性を上書きする。
/// 子アクションに親の属性は継承されず、参照なら参照側の属性で参照先を上書きする。
pub fn build_action(
    actions: &ActionsConfig,
    name: &str,
    extra: &VarMap,
    scale: f64,
) -> Result<Box<dyn Action>, BehaviorError> {
    Builder::new(actions, scale).named(name, extra)
}

pub(super) fn build_child(
    actions: &ActionsConfig,
    child: &SequenceChild,
    scale: f64,
) -> Result<Box<dyn Action>, BehaviorError> {
    Builder::new(actions, scale).child(child)
}

struct Builder<'a> {
    actions: &'a ActionsConfig,
    scale: f64,
    path: Vec<&'a ActionDef>,
    count: usize,
}

impl<'a> Builder<'a> {
    fn new(actions: &'a ActionsConfig, scale: f64) -> Self {
        Self {
            actions,
            scale,
            path: Vec::new(),
            count: 0,
        }
    }

    fn named(&mut self, name: &str, attrs: &VarMap) -> Result<Box<dyn Action>, BehaviorError> {
        let def = self
            .actions
            .actions
            .get(name)
            .ok_or_else(|| BehaviorError::UnknownBehavior(name.into()))?;
        self.build_def(def, attrs)
    }

    fn child(&mut self, child: &'a SequenceChild) -> Result<Box<dyn Action>, BehaviorError> {
        match child {
            SequenceChild::Ref { name, attrs } => self.named(name, attrs),
            SequenceChild::Inline(def) => self.build_def(def, &VarMap::new()),
        }
    }

    fn build_def(
        &mut self,
        def: &'a ActionDef,
        extra: &VarMap,
    ) -> Result<Box<dyn Action>, BehaviorError> {
        // XML の深さ制限だけでは、名前参照を展開した後の深さや大きさを制限できない。
        if self.path.iter().any(|parent| std::ptr::eq(*parent, def)) {
            return Err(BehaviorError::UnknownBehavior(
                "cyclic action reference".into(),
            ));
        }
        self.count += 1;
        if self.path.len() >= 64 || self.count > 4096 {
            return Err(BehaviorError::UnknownBehavior(
                "action expansion limit exceeded".into(),
            ));
        }
        let (attrs, border) = match def {
            ActionDef::Embedded { attrs, border, .. }
            | ActionDef::Stay { attrs, border, .. }
            | ActionDef::Move { attrs, border, .. }
            | ActionDef::Animate { attrs, border, .. }
            | ActionDef::Sequence { attrs, border, .. }
            | ActionDef::Select { attrs, border, .. } => (attrs, border),
        };
        let mut attrs = attrs.clone();
        if let Some(border) = border {
            let text = match border {
                BorderType::Floor => "Floor",
                BorderType::Wall => "Wall",
                BorderType::Ceiling => "Ceiling",
            };
            attrs.insert("BorderType".to_string(), Variable::parse(text));
        }
        attrs.extend(
            extra
                .iter()
                .map(|(key, value)| (key.clone(), value.clone())),
        );

        let (kind, animations) = match def {
            ActionDef::Embedded {
                class, animations, ..
            } => (
                fqn_to_kind(class).ok_or_else(|| BehaviorError::UnknownBehavior(class.clone()))?,
                animations,
            ),
            ActionDef::Stay { animations, .. } => (ActionKind::Stay, animations),
            ActionDef::Move { animations, .. } => (ActionKind::Move, animations),
            ActionDef::Animate { animations, .. } => (ActionKind::Animate, animations),
            ActionDef::Sequence {
                is_loop, children, ..
            }
            | ActionDef::Select {
                is_loop, children, ..
            } => {
                self.path.push(def);
                let built_actions = children
                    .iter()
                    .map(|child| self.child(child))
                    .collect::<Result<_, _>>()?;
                self.path.pop();
                return Ok(Box::new(Complex::new(
                    attrs,
                    built_actions,
                    matches!(def, ActionDef::Sequence { .. }),
                    *is_loop,
                )));
            }
        };
        create_owned(kind, attrs, animations, self.scale)
    }
}
