use std::collections::HashMap;

use tray_icon::menu::{CheckMenuItem, Menu, MenuId, MenuItem, PredefinedMenuItem, Submenu};

use crate::app::manager::BehaviorMenu;
use crate::i18n::{Lang, UiKey};
use crate::tint::{Palette, PaletteColor};

use super::{AllowedKind, AllowedSettings, TrayCommand};

/// Allowed Behaviours サブメニューのラベル順（design §3-11・増殖 / 変身 / 投げ /
/// 画面間移動 / 効果音 / Transients / ドロップ窓固定）と [`AllowedKind`] /
/// 辞書キーの対応。
const ALLOWED_MENU_ITEMS: [(AllowedKind, UiKey); 7] = [
    (AllowedKind::Breeding, UiKey::BreedingCloning),
    (AllowedKind::Transformation, UiKey::Transformation),
    (AllowedKind::Throwing, UiKey::ThrowingWindows),
    (AllowedKind::Multiscreen, UiKey::Multiscreen),
    (AllowedKind::Sounds, UiKey::SoundEffects),
    (AllowedKind::Transients, UiKey::BreedingTransient),
    (AllowedKind::PinDroppedWindow, UiKey::PinDroppedWindow),
];

/// トレイ / ポップアップ メニューのモデル（muda `Menu` とコマンド対応表の所有者）。
/// 1 メニュー = 1 モデルで、トレイ用（[`TrayMenuModel::build_tray`]）と
/// マスコット ポップアップ用（[`TrayMenuModel::build_popup`]）を構築時に選ぶ。
pub struct TrayMenuModel {
    /// 所有するメニュー（#10 が `TrayIconBuilder::with_menu` / popup 表示へ渡す）。
    menu: Menu,
    /// MenuId → 固定コマンド対応表。SetAllowed は checked 状態依存のため
    /// `allowed_checks` から動的に算出する（ここには載せない）。
    commands: HashMap<MenuId, TrayCommand>,
    /// Allowed Behaviours の 6 CheckMenuItem（`command_of` の動的変換と
    /// [`TrayMenuModel::sync_allowed`] 用。CheckMenuItem は Rc 共有 Clone）。
    allowed_checks: Vec<(AllowedKind, CheckMenuItem)>,
}

/// トレイ / 右クリック メニューの構築に渡す set と色の情報（両構築で共用）。
pub struct MenuInputs<'a> {
    /// 「呼ぶ」に並べる set（辞書順）。
    pub image_sets: &'a [String],
    /// set 名 → パレット（Reload が登録した宣言。空のパレット = 色なし）。
    pub palettes: &'a HashMap<String, Palette>,
}

impl<'a> MenuInputs<'a> {
    /// 2 つの入力をまとめる（色づけ対応 set は [`MenuInputs::palettes`] から導出する）。
    pub fn new(image_sets: &'a [String], palettes: &'a HashMap<String, Palette>) -> Self {
        MenuInputs {
            image_sets,
            palettes,
        }
    }

    /// この set の色の一覧を出すか（**パレットが非空**のときだけ）。
    pub fn palette_of(&self, set: &str) -> Option<&'a Palette> {
        self.palettes.get(set).filter(|palette| !palette.is_empty())
    }
}

/// 「呼ぶ」サブメニュー（tray / popup 共通構成・案 1）:
/// 先頭 [`UiKey::SpawnRandom`] = [`TrayCommand::Spawn`]`(None)` + 各 set のサブメニュー。
/// **色を選べる set だけサブメニューにする**: サブメニューの中身は
/// [`UiKey::SpawnDefault`]（宣言の色のまま = [`TrayCommand::Spawn`]`(Some(set))`）に続けて、
/// **許可されている色**をパレットの宣言順に並べる（[`TrayCommand::SpawnColored`]。ラベルは宣言の `Name`）。
///
/// **色を持たない set（`tint.xml` が無い / 全色 `Allowed="false"`）は、サブメニューを作らず
/// set 名そのものを項目にする**（中身が「（既定）」1 つだけのサブメニューは階層を増やすだけなので）。
/// 動作は同じ `Spawn(Some(set))`（宣言どおりの色で出る）。
/// サブメニュー名は `label`（tray = `CallShimeji` / popup = `CallAnother`）を辞書で解決する。
fn build_spawn_submenu(
    inputs: &MenuInputs,
    commands: &mut HashMap<MenuId, TrayCommand>,
    lang: &Lang,
    label: UiKey,
) -> Submenu {
    let submenu = Submenu::new(lang.text(label), true);
    let random = MenuItem::new(lang.text(UiKey::SpawnRandom), true, None);
    commands.insert(random.id().clone(), TrayCommand::Spawn(None));
    submenu
        .append(&random)
        .expect("failed to append the (random) menu item");
    for image_set in inputs.image_sets {
        let colours: Vec<&PaletteColor> = match inputs.palette_of(image_set) {
            Some(palette) => palette.allowed_colors().collect(),
            None => Vec::new(),
        };
        if colours.is_empty() {
            // 色を選べない set はサブメニューにせず、set 名の項目そのもので呼ぶ
            let item = MenuItem::new(image_set, true, None);
            commands.insert(
                item.id().clone(),
                TrayCommand::Spawn(Some(image_set.clone())),
            );
            submenu
                .append(&item)
                .expect("failed to append a call set item");
            continue;
        }
        let set_menu = Submenu::new(image_set, true);
        let default = MenuItem::new(lang.text(UiKey::SpawnDefault), true, None);
        commands.insert(
            default.id().clone(),
            TrayCommand::Spawn(Some(image_set.clone())),
        );
        set_menu
            .append(&default)
            .expect("failed to append the (default) menu item");
        set_menu
            .append(&PredefinedMenuItem::separator())
            .expect("failed to append the colour separator");
        for color in colours {
            // 色名は作者データ（辞書を通さない・設計 §red-team 反映 10）
            let item = MenuItem::new(color.name.clone(), true, None);
            commands.insert(
                item.id().clone(),
                TrayCommand::SpawnColored(image_set.clone(), color.id.clone()),
            );
            set_menu
                .append(&item)
                .expect("failed to append a colour menu item");
        }
        submenu
            .append(&set_menu)
            .expect("failed to append a call set submenu");
    }
    submenu
}

fn behavior_group(name: &str) -> UiKey {
    match name {
        "SitDown"
        | "SitWhileDanglingLegs"
        | "SitAndFaceMouse"
        | "SitAndSpinHead"
        | "LieDown"
        | "DozeOff"
        | "SleepBreathing"
        | "Sunbathe" => UiKey::GroupRest,
        "BigStretch" | "Shiver" | "PushUps" | "SideSteps" => UiKey::GroupExercise,
        "Stroll" | "ChangeOfMind" | "SprintAndTrip" | "CrawlAlongWorkAreaFloor" => UiKey::GroupWalk,
        "HopInPlace" | "ChargeJump" | "SoftLanding" | "AirRoll" => UiKey::GroupJump,
        "ClimbAlongWall"
        | "ClimbAlongCeiling"
        | "SlipDownWall"
        | "KickOffWall"
        | "WallKickClimb"
        | "RunAndGrabBottomLeftWall"
        | "RunAndGrabBottomRightWall" => UiKey::GroupClimb,
        "PeekOverEdge"
        | "JumpFromBottomOfIE"
        | "ThrowIEFromLeft"
        | "ThrowIEFromRight"
        | "RunAndThrowIEFromLeft"
        | "RunAndThrowIEFromRight" => UiKey::GroupWindow,
        "SplitIntoTwo" | "PullUpShimeji" => UiKey::GroupBreed,
        _ => UiKey::GroupOther,
    }
}

impl TrayMenuModel {
    /// トレイメニューを構築する（design §3-11 の 1〜10）:
    ///
    /// 1. Submenu「呼ぶ」
    /// 2. Follow Cursor
    /// 3. Reduce to One
    /// 4. Restore Windows
    /// 5. Submenu「Allowed Behaviours」（6 CheckMenuItem・ラベル順
    ///    [`ALLOWED_MENU_ITEMS`]・checked = `allowed` の対応値）
    /// 6. separator
    /// 7. 一時停止
    /// 8. Dismiss All
    /// 9. separator
    /// 10. Reload
    pub fn build_tray(
        inputs: &MenuInputs,
        allowed: &AllowedSettings,
        lang: &Lang,
    ) -> TrayMenuModel {
        let menu = Menu::new();
        let mut commands = HashMap::new();

        // 1. 呼ぶ
        let spawn = build_spawn_submenu(inputs, &mut commands, lang, UiKey::CallShimeji);
        // 2-4. Follow Cursor / Reduce to One / Restore Windows
        let follow = MenuItem::new(lang.text(UiKey::FollowCursor), true, None);
        commands.insert(follow.id().clone(), TrayCommand::FollowCursor);
        let reduce = MenuItem::new(lang.text(UiKey::ReduceToOne), true, None);
        commands.insert(reduce.id().clone(), TrayCommand::ReduceToOne);
        let restore = MenuItem::new(lang.text(UiKey::RestoreWindows), true, None);
        commands.insert(restore.id().clone(), TrayCommand::RestoreWindows);
        // 5. Allowed Behaviours（6 CheckMenuItem・checked = allowed の対応値）
        let allowed_menu = Submenu::new(lang.text(UiKey::AllowedBehaviours), true);
        let mut allowed_checks = Vec::with_capacity(ALLOWED_MENU_ITEMS.len());
        for (kind, key) in ALLOWED_MENU_ITEMS {
            let check = CheckMenuItem::new(lang.text(key), true, allowed.value(kind), None);
            allowed_checks.push((kind, check.clone()));
            allowed_menu
                .append(&check)
                .expect("failed to append a toggle menu item");
        }
        // 6 / 9. separator
        let separator1 = PredefinedMenuItem::separator();
        let separator2 = PredefinedMenuItem::separator();
        // 7-8. 一時停止 / Dismiss All
        let pause = MenuItem::new(lang.text(UiKey::PauseAnimations), true, None);
        commands.insert(pause.id().clone(), TrayCommand::TogglePauseAll);
        let dismiss = MenuItem::new(lang.text(UiKey::DismissAll), true, None);
        commands.insert(dismiss.id().clone(), TrayCommand::DismissAll);
        // 10. Reload
        let reload = MenuItem::new(lang.text(UiKey::Reload), true, None);
        commands.insert(reload.id().clone(), TrayCommand::Reload);

        menu.append_items(&[&spawn, &follow, &reduce, &restore, &allowed_menu])
            .expect("failed to build the tray menu (head)");
        menu.append_items(&[&separator1, &pause, &dismiss, &separator2, &reload])
            .expect("failed to build the tray menu (tail)");

        TrayMenuModel {
            menu,
            commands,
            allowed_checks,
        }
    }

    /// マスコット右クリック メニュー（design §3-11 最小セット）を構築する:
    /// ① Submenu「呼ぶ」（トレイと同構成）② Submenu「個別行動指定」
    ///（[`BehaviorMenu::selectable`] の各行動 = toggleable 専用項目は含めない・
    /// Java popup setBehaviorMenu L517-522 相当）③ separator ④ 一時停止 / 再開
    ///（`is_paused` 由来のラベル切替・Java popup pauseItem L559 相当）
    /// ⑤ 消す（Java popup disposeMenu L562 相当）。
    /// `selectable` が空でも「個別行動指定」サブメニュー自体は作る。
    pub fn build_popup(
        index: usize,
        inputs: &MenuInputs,
        menu_items: &BehaviorMenu,
        is_paused: bool,
        lang: &Lang,
    ) -> TrayMenuModel {
        let menu = Menu::new();
        let mut commands = HashMap::new();

        // ① 呼ぶ
        let spawn = build_spawn_submenu(inputs, &mut commands, lang, UiKey::CallAnother);
        // ② 個別行動指定（selectable のみ）
        let behavior = Submenu::new(lang.text(UiKey::SetBehaviour), true);
        for key in [
            UiKey::GroupRest,
            UiKey::GroupExercise,
            UiKey::GroupWalk,
            UiKey::GroupJump,
            UiKey::GroupClimb,
            UiKey::GroupWindow,
            UiKey::GroupBreed,
            UiKey::GroupOther,
        ] {
            let mut group = None;
            for name in menu_items
                .selectable
                .iter()
                .filter(|name| behavior_group(name) == key)
            {
                let item = MenuItem::new(lang.behavior_text(name), true, None);
                commands.insert(
                    item.id().clone(),
                    TrayCommand::SetBehaviorFor(index, name.clone()),
                );
                group
                    .get_or_insert_with(|| Submenu::new(lang.text(key), true))
                    .append(&item)
                    .expect("failed to append a behavior menu item");
            }
            if let Some(group) = group {
                behavior
                    .append(&group)
                    .expect("failed to append a behavior group");
            }
        }
        // ③ separator
        let separator = PredefinedMenuItem::separator();
        // ④ 一時停止 / 再開（Java L559: isPaused ? Resume : Pause のラベル切替）
        let pause_key = if is_paused {
            UiKey::ResumeAnimations
        } else {
            UiKey::PauseAnimations
        };
        let pause = MenuItem::new(lang.text(pause_key), true, None);
        commands.insert(pause.id().clone(), TrayCommand::TogglePauseFor(index));
        // ⑤ 消す
        let dismiss = MenuItem::new(lang.text(UiKey::Dismiss), true, None);
        commands.insert(dismiss.id().clone(), TrayCommand::DismissFor(index));

        menu.append_items(&[&spawn, &behavior, &separator, &pause, &dismiss])
            .expect("failed to build the popup menu");

        TrayMenuModel {
            menu,
            commands,
            allowed_checks: Vec::new(),
        }
    }

    /// 所有するメニュー（#10 が TrayIcon / popup 表示へ渡す）。
    pub fn menu(&self) -> &Menu {
        &self.menu
    }

    /// MenuId → コマンド。Allowed Behaviours のトグル id は現在の checked
    ///（= 適用値）を [`TrayCommand::SetAllowed`] に焼き込んで返す。
    ///
    /// 根拠（muda 0.19.3 実物照合・`platform_impl/windows/mod.rs` L1195-1198）:
    /// muda は CheckMenuItem クリック時に MenuEvent 発行**前**にチェック状態を
    /// 自動トグルするため、MenuEvent 受信時点の `is_checked()` は既に
    /// 「クリック後の新値」である。よって [`TrayMenuModel::command_of`] は
    /// その値をそのまま返す（否定しない）。トグルコマンド適用後は
    /// [`TrayMenuModel::sync_allowed`] が muda の状態と settings を冪等に
    /// 整合させる。未知 id は `None`。
    pub fn command_of(&self, id: &MenuId) -> Option<TrayCommand> {
        for (kind, check) in &self.allowed_checks {
            if check.id() == id {
                return Some(TrayCommand::SetAllowed(*kind, check.is_checked()));
            }
        }
        self.commands.get(id).cloned()
    }

    /// 6 CheckMenuItem の checked を `allowed` に同期する（MenuEvent 受信後に
    /// #10 が呼ぶ想定・[`TrayCommand::SetAllowed`] 適用後の UI 反映）。
    /// [`TrayMenuModel::command_of`] は同期後の現在の checked（= 適用値）を
    /// 返す（sync 前後で意味論は不変・muda 自動トグルは実 UI クリック時のみ
    /// 発動するため sync による set_checked では発動しない）。
    pub fn sync_allowed(&self, allowed: &AllowedSettings) {
        for (kind, check) in &self.allowed_checks {
            check.set_checked(allowed.value(*kind));
        }
    }
}
