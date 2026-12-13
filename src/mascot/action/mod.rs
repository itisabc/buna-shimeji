//! アクション種別と構築 API。

mod affordance;
mod base;
pub mod bordered;
mod build;
pub mod complex;
pub mod factory;
mod fall;
mod instant;
mod jump;
pub(super) mod wall_kick;

pub use build::{build_action, create};

/// XML の Type 属性または Embedded クラスに対応するアクション種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionKind {
    Animate,
    Move,
    Stay,
    Fall,
    Jump,
    WallKickClimb,
    Dragged,
    Regist,
    Look,
    Offset,
    Breed,
    WalkWithIE,
    ThrowIE,
    FallWithIE,
    ScanMove,
    ScanJump,
    ScanInteract,
    ComplexMove,
    ComplexJump,
    BreedMove,
    BreedJump,
    Interact,
    SelfDestruct,
    Mute,
    MoveWithTurn,
    Turn,
    Transform,
    /// 子アクションを順に実行する。構築には [`build_action`] を使う。
    Sequence,
    Select,
}

/// Embedded クラスの完全修飾名から種別を返す。未知のクラスは `None`。
pub fn fqn_to_kind(fqn: &str) -> Option<ActionKind> {
    use ActionKind::*;
    Some(match fqn {
        "com.group_finity.mascot.action.Fall" => Fall,
        "com.group_finity.mascot.action.Jump" => Jump,
        "com.group_finity.mascot.action.WallKickClimb" => WallKickClimb,
        "com.group_finity.mascot.action.Dragged" => Dragged,
        "com.group_finity.mascot.action.Regist" => Regist,
        "com.group_finity.mascot.action.Look" => Look,
        "com.group_finity.mascot.action.Offset" => Offset,
        "com.group_finity.mascot.action.Breed" => Breed,
        "com.group_finity.mascot.action.WalkWithIE" => WalkWithIE,
        "com.group_finity.mascot.action.ThrowIE" => ThrowIE,
        "com.group_finity.mascot.action.FallWithIE" => FallWithIE,
        "com.group_finity.mascot.action.ScanMove" => ScanMove,
        "com.group_finity.mascot.action.ScanJump" => ScanJump,
        "com.group_finity.mascot.action.ScanInteract" => ScanInteract,
        // Broadcast 系は Affordance 属性で放送するだけなので、基底種別に対応付ける。
        "com.group_finity.mascot.action.Broadcast" => Animate,
        "com.group_finity.mascot.action.BroadcastStay" => Stay,
        "com.group_finity.mascot.action.BroadcastMove" => Move,
        "com.group_finity.mascot.action.BroadcastJump" => Jump,
        "com.group_finity.mascot.action.ComplexMove" => ComplexMove,
        "com.group_finity.mascot.action.ComplexJump" => ComplexJump,
        "com.group_finity.mascot.action.BreedMove" => BreedMove,
        "com.group_finity.mascot.action.BreedJump" => BreedJump,
        "com.group_finity.mascot.action.Interact" => Interact,
        "com.group_finity.mascot.action.SelfDestruct" => SelfDestruct,
        "com.group_finity.mascot.action.Mute" => Mute,
        "com.group_finity.mascot.action.MoveWithTurn" => MoveWithTurn,
        "com.group_finity.mascot.action.Turn" => Turn,
        "com.group_finity.mascot.action.Transform" => Transform,
        _ => return None,
    })
}
