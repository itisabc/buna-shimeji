use std::collections::HashMap;
use std::path::PathBuf;

use crate::app::manager::Manager;
use crate::app::reload::load_materials;

use super::{AllowedKind, Settings, LOG_TARGET};

/// トレイ / ポップアップのメニュー項目に対応するコマンド。
/// MenuEvent → コマンド変換は [`command_of`](super::TrayMenuModel::command_of)・適用は
/// [`apply_tray_command`]。
#[derive(Clone)]
pub enum TrayCommand {
    /// 呼ぶ。`None` = set ランダム選択（「（ランダム）」）/ `Some(set)` = set 指定。
    Spawn(Option<String>),
    /// 色を指定して呼ぶ（R19）。`(set 名, 色 id)`。id は set の `tint.xml` が定義する。
    /// 指定色の個体は**その色の確定色**になる（[`crate::tint::TintStyle::with_color`]）。
    SpawnColored(String, String),
    /// Follow Cursor（全員に ChaseMouse 指示）。
    FollowCursor,
    /// Reduce to One（先頭 1 体を残す）。
    ReduceToOne,
    /// Restore Windows（画面外の窓を作業領域へ戻す）。
    RestoreWindows,
    /// Allowed Behaviours トグル。bool は**適用値** = MenuEvent 受信時の
    /// チェック状態。muda は MenuEvent 発行**前**にチェック状態をトグルする。
    SetAllowed(AllowedKind, bool),
    /// 一時停止 / 再開（全員）。
    TogglePauseAll,
    /// Dismiss All（全員消去・exit は次 tick の [`Manager::should_exit`] 経由）。
    DismissAll,
    /// Reload（素材再ロード + 参照付け替え）。
    Reload,
    /// 個別行動指定（popup・`index` はメニュー構築時の mascot index）。
    SetBehaviorFor(usize, String),
    /// 個別一時停止 / 再開（popup）。
    TogglePauseFor(usize),
    /// 個別消す（popup）。
    DismissFor(usize),
}

/// [`apply_tray_command`] への文脈（パスと set 一覧）。
pub struct TrayContext {
    /// conf ディレクトリ（settings.toml の保存先・Reload の XML 読み出し元）。
    pub conf_dir: PathBuf,
    /// img ディレクトリ（Reload の画像読み出し元）。
    pub img_dir: PathBuf,
    /// 有効画像 set 一覧（「（ランダム）」spawn の選択元）。
    pub image_sets: Vec<String>,
}

/// トレイ / ポップアップ コマンドを適用する。
///
/// - Spawn: [`Manager::request_spawn`]（`None` は [`Manager::request_spawn_random`]）/
///   SpawnColored: [`Manager::request_spawn_colored`]（R19）
/// - FollowCursor: 全員 ChaseMouse / ReduceToOne: [`Manager::remain_one`] /
///   RestoreWindows: [`Manager::restore_windows`]
/// - SetAllowed: settings 更新 → `conf_dir/settings.toml` への**即時保存**
///   （Err → log で続行・panic しない）→ Environment passthrough（`Sounds` は #36 で
///   `Manager::set_sounds_enabled` へ実配線）
/// - TogglePauseAll / DismissAll: 全員操作・exit は次 tick の
///   [`Manager::should_exit`] 経由（apply 内では exit 操作しない）
/// - Reload: [`load_materials`]（scales は [`Settings::scales`] 注入）→
///   [`Manager::reload`]・Err → log + 現状維持（manager 不変）
/// - 個別 3 種: [`Manager::set_behavior_at`] / [`Manager::toggle_pause_at`] /
///   [`Manager::dismiss_at`]
pub fn apply_tray_command(
    manager: &mut Manager,
    settings: &mut Settings,
    command: TrayCommand,
    context: &TrayContext,
) {
    match command {
        TrayCommand::Spawn(Some(image_set)) => manager.request_spawn(&image_set),
        TrayCommand::Spawn(None) => manager.request_spawn_random(&context.image_sets),
        TrayCommand::SpawnColored(image_set, colour_id) => {
            manager.request_spawn_colored(&image_set, &colour_id)
        }
        TrayCommand::FollowCursor => manager.set_behavior_all("ChaseMouse"),
        TrayCommand::ReduceToOne => manager.remain_one(),
        TrayCommand::RestoreWindows => {
            manager.restore_windows();
            // #30 item 5: 復元時に pin を解除する（我々が付けた TOPMOST を剥がす）。
            manager.unpin_pinned_window();
        }
        TrayCommand::SetAllowed(kind, value) => {
            settings.allowed.set(kind, value);
            // design §3-11: トグル状態は conf/settings.toml に即時永続化。
            // 保存失敗でもトグル適用は続行する（panic しない）
            if let Err(err) = Settings::save(&context.conf_dir.join("settings.toml"), settings) {
                log::error!(target: LOG_TARGET, "failed to save settings.toml: {err}");
            }
            match kind {
                AllowedKind::Breeding => manager.set_breeding_allowed(value),
                AllowedKind::Transients => manager.set_transients_enabled(value),
                AllowedKind::Transformation => manager.set_transformation_allowed(value),
                AllowedKind::Throwing => manager.set_throwing_allowed(value),
                AllowedKind::Multiscreen => manager.set_multiscreen(value),
                // 効果音（#36: settings 永続化 + Environment の再生バックエンドへ反映）
                AllowedKind::Sounds => manager.set_sounds_enabled(value),
                // ドロップ窓固定（機能 #30 item 1/5）: OFF 時は Manager が即 unpin する。
                AllowedKind::PinDroppedWindow => manager.set_pin_dropped_window_allowed(value),
            }
        }
        TrayCommand::TogglePauseAll => manager.toggle_pause_all(),
        TrayCommand::DismissAll => {
            manager.dispose_all();
            // #30 item 5: 終了時に pin を解除する（mascot 削除は次 tick でも解除は即座）。
            manager.unpin_pinned_window();
        }
        TrayCommand::Reload => {
            // scales は BTreeMap（Settings 契約）→ load_materials は HashMap 入力のため変換
            let scales: HashMap<String, f64> = settings
                .scales()
                .iter()
                .map(|(set, scale)| (set.clone(), *scale))
                .collect();
            match load_materials(&context.conf_dir, &context.img_dir, &scales) {
                Ok(materials) => manager.reload(materials),
                Err(err) => {
                    log::error!(target: LOG_TARGET, "reload failed; keeping current state: {err}")
                }
            }
        }
        TrayCommand::SetBehaviorFor(index, name) => manager.set_behavior_at(index, &name),
        TrayCommand::TogglePauseFor(index) => manager.toggle_pause_at(index),
        TrayCommand::DismissFor(index) => manager.dismiss_at(index),
    }
}
