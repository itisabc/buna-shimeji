//! 個体ごとの状態と行動遷移。環境・行動表・乱数は Manager が所有する。

pub mod action;
pub mod animation;
mod appearance;
pub mod behavior;
pub mod env;
pub mod motion;
pub mod rng;

use std::sync::Arc;

use crate::config::script::{EvalContext, Variables};
use crate::render::imageset::ImageSet;
use appearance::Appearance;
use behavior::{BehaviorError, BehaviorFactory, BehaviorRunner, BehaviorTable};
use env::{
    is_env_path, resolve_env_is_on, resolve_env_path, AreaSlot, AreaState, CursorState, EnvValue,
};

/// 1 tick の秒数（40ms）。色相の前進量 = `TintStyle::rotate` × この値。
const TICK_SECONDS: f32 = 0.04;

/// 矩形（Java `Area` / `Rectangle` 相当の最小セット。right/bottom は含まない）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    /// 幅（Java Area.getWidth() = right - left 相当）。
    pub fn width(&self) -> i32 {
        self.right - self.left
    }
}

/// ScanMove（アフォーダンス探索）用の、あるマスコット 1 体分の観測値。
/// Manager が個体 tick の後にスナップショットを更新するため、後続の個体は
/// 同 tick の最新状態を見る（Java の `Manager.getMascotWithAffordance` が live に
/// リストを走査する挙動の観察等価）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AffordanceScanEntry {
    /// Manager の `mascots` 内 index（[`AffordanceReaction`] の宛先指定に使う）。
    pub index: usize,
    /// 現在の anchor（Java `Mascot.getAnchor()` 相当）。
    pub anchor: (i32, i32),
    /// 放送中の affordance（Java `Mascot.getAffordances()` 相当）。
    pub affordances: Vec<String>,
}

/// ScanMove が到達時に要求する反応（自分と相手の Behavior 差し替え・向き反転）。
/// Java は action の中から `mascot.setBehavior(...)` / `targetMascot.setBehavior(...)`
/// を直接呼ぶが、Rust の action は他個体へ触れない（`&dyn EnvironmentView` + 自 mascot
/// の `&mut` のみ）ため、要求を積んで Manager がループ後に Java と同じ順序
/// （自分 → 相手 → 向き反転）で適用する（pin の前後で要求を溜める既存パターンと同型）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AffordanceArrival {
    /// 自分に設定する Behavior 名（Java `Behaviour` 属性）。
    pub behavior: String,
    /// 相手の index（[`AffordanceScanEntry::index`]）。相手不在は None。
    pub target_index: Option<usize>,
    /// 相手に設定する Behavior 名（Java `TargetBehaviour` 属性）。
    /// `Some(name)` = 差し替える（空文字列は Java 同様「構築を試みて失敗ログ」）、
    /// `None` = 相手の Behavior に触れない（ScanInteract の空 TargetBehaviour）。
    pub target_behavior: Option<String>,
    /// 相手の向きを自分と逆にするか（Java `TargetLook` 属性）。
    pub flip_look: bool,
}

/// Transform 到達時に要求された変身（Java `Transform.transform` L44-54 の
/// `setImageSet` + `setBehavior` 相当）。action は Manager / resolver に触れない
/// （`&dyn EnvironmentView` + 自 mascot の `&mut` のみ）ため要求を積み、Manager が
/// 個体ループ後に画像セットを差し替えて相手 set の Behavior を構築する
/// （ScanMove の [`AffordanceArrival`] と同型の意図的差異）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransformRequest {
    /// 変身先の画像セット名（Java `TransformMascot` 属性）。空文字列は
    /// 「自分の set のまま」を意味する（Java `configuration(...) == null` 相当）。
    pub image_set: String,
    /// 変身先で設定する Behavior 名（Java `TransformBehaviour` 定数。実 XML は
    /// US 綴り `TransformBehavior`）。
    pub behavior: String,
}

/// マスコットから見たデスクトップ環境の抽象（Java `MascotEnvironment` / `Environment`
/// 相当）。#8 の Environment が実装する。
///
/// 既存 4 メソッド（work_area / screen / multiscreen / eval_context）のシグネチャは
/// #6 で確定済み。#7a（design §1.7(d)）で**同一 trait へ 10 メソッドを追加**した
/// （Action trait が `&dyn EnvironmentView` 固定のため別 trait 化は downcast 必須と
/// なり契約違反）。追加メソッドは OS 依存のため app 側（#8）が実装する。既存の
/// 実装者（テストダブル等）を compile 可能に保つため default 実装は `todo!` であり、
/// 呼ばれると panic する。純関数側（env.rs）はこれらの primitive からスナップショットを
/// 取って評価する。
///
/// #32 で追加した ScanMove 用 2 メソッド（[`EnvironmentView::affordance_scan`] /
/// [`EnvironmentView::queue_affordance_reaction`]）は default 実装を持ち、未実装の
/// テストダブルでもスキャン相手なし / 要求破棄として振る舞う（既存メソッドの
/// `todo!` 方針とは異なる: 呼ばれても panic しない方が安全なため）。
// default 実装は todo! スタブ（引数を消費しない）のため、trait 配下のみ
// 未使用引数警告を抑止する（実装者側の impl には影響しない）。
#[allow(unused_variables)]
pub trait EnvironmentView {
    fn work_area(&self) -> Rect;
    fn screen(&self) -> Rect;
    fn multiscreen(&self) -> bool;
    /// 条件式評価用の環境コンテキスト。
    ///
    /// **platform primitives のみ返せばよい**: `mascot.environment.*` パスは
    /// [`MascotContext`] が `env` モジュールの純関数（design §1.7(f)）で自前解決する
    /// ため、実装側は非 env パス（mascot.custom.* 等のカスタム変数）にのみ応答すればよい。
    fn eval_context(&self) -> &dyn EvalContext;

    /// 画面全体（全モニタ矩形の union・Java `Environment.getScreen()` /
    /// `AbstractEnvironment.screen` 相当）。
    fn screen_area(&self) -> AreaState {
        todo!("app impl at #8")
    }

    /// 全モニタ矩形の列挙（monitor index 順・Java `Environment.getScreens()` /
    /// `AbstractEnvironment.complexScreen` 相当）。
    /// [`AreaSlot::WorkArea(i)`] / [`AreaSlot::Screen(i)`] の `i` は同一モニタ順序を
    /// 共有する（work_area_state の契約参照）。
    fn screens(&self) -> Vec<AreaState> {
        todo!("app impl at #8")
    }

    /// 点を含む work area のスロット（Java `Environment.getWorkAreaAt(int, int)` /
    /// `AbstractEnvironment.getWorkAreaAt` L186-193 相当）。見つからなければ
    /// [`AreaSlot::Invisible`] を返す。
    fn work_area_at(&self, x: i32, y: i32) -> AreaSlot {
        todo!("app impl at #8")
    }

    /// スロットの現在値（Java `Area` への live 参照値のスナップショット相当）。
    /// [`AreaSlot::Invisible`] は invisibleScreen（全 0・visible=false・
    /// AbstractEnvironment L93-98）を返す。スロット index は `screens()` と同じ
    /// monitor index 順で 1:1 対応する。
    fn work_area_state(&self, slot: AreaSlot) -> AreaState {
        todo!("app impl at #8")
    }

    /// アクティブウィンドウの矩形（Java `Environment.getActiveWindow()` 相当・
    /// gating 前の生値。gating は env.rs `active_ie_effective` が行う）。
    fn active_window(&self) -> AreaState {
        todo!("app impl at #8")
    }

    /// アクティブウィンドウ ID。無ければ 0（Java `Environment.getActiveWindowId()` 相当）。
    fn active_window_id(&self) -> i64 {
        todo!("app impl at #8")
    }

    /// アクティブウィンドウの左上を (x, y) へ移動する
    /// （Java `Environment.moveActiveWindow(int, int)` 相当・内部で SetWindowPos）。
    fn move_active_window(&self, x: i32, y: i32) {
        todo!("app impl at #8")
    }

    /// カーソル位置と移動量（Java `Environment.getCursor()` / `Location` 相当）。
    fn cursor(&self) -> CursorState {
        todo!("app impl at #8")
    }

    /// 画像スケーリング倍率（settings.scale の供給経路）。
    fn scaling(&self) -> f64 {
        todo!("app impl at #8")
    }

    /// 投げ（ThrowIE）許可設定（settings.throwing の供給経路）。
    fn throwing_allowed(&self) -> bool {
        todo!("app impl at #8")
    }

    /// 増殖許可設定（settings.breeding の供給経路・design §1.8(f)）。
    fn breeding_allowed(&self) -> bool {
        todo!("app impl at #8")
    }

    /// Transients（Breed の BornTransient 経路）許可設定
    /// （settings.transients の供給経路）。
    fn transients_enabled(&self) -> bool {
        todo!("app impl at #8")
    }

    /// 変身許可設定（settings.transformation の供給経路。Transform は stub のため
    /// Phase 1 の実行経路では未使用・#9 の Toggleable 供給と合わせる）。
    fn transformation_allowed(&self) -> bool {
        todo!("app impl at #8")
    }

    /// Breed 用の追加マスコット要求をキューへ積む
    /// （Java は manager.add() 即時。Rust は次 tick 一括反映 = AGENTS.md §5-6 追加/
    /// 削除キューイング踏襲 → 意図的差異・design §1.8(f)。キューの所有と反映は
    /// Manager（#8）。anchor は出生計算済みの値、look_right は親の向き、
    /// behavior_name は BornBehaviour 属性の評価結果（#8 で 4 引数化・省略時 ""））。
    fn queue_spawn(
        &self,
        image_set_name: &str,
        anchor: (i32, i32),
        look_right: bool,
        behavior_name: &str,
    ) {
        todo!("app impl at #8")
    }

    /// createMascot 経路の追加マスコット要求をキューへ積む（Main.createMascot
    /// L480-505 相当・#9b）。behavior_name は None = drain 時に
    /// buildNextBehavior(None) で構築することを示す（[`Manager::request_spawn`]
    /// `manager::Manager::request_spawn` 経路）。
    fn queue_spawn_next(&self, image_set_name: &str, anchor: (i32, i32), look_right: bool) {
        todo!("app impl at #9b")
    }

    /// 色を指定した createMascot 経路の追加マスコット要求をキューへ積む（R19）。
    ///
    /// [`EnvironmentView::queue_spawn_next`] と同じだが、出現時の確定色 `color` を
    /// 添える。drain は**その色の個体**を作る（[`crate::tint::TintStyle::with_color`]）。
    /// トレイの「色を選んで呼ぶ」が使う経路（Action は使わない）。
    fn queue_spawn_next_colored(
        &self,
        image_set_name: &str,
        anchor: (i32, i32),
        look_right: bool,
        color: crate::tint::PaletteColor,
    ) {
        todo!("app impl at #9b")
    }

    /// 画面外の窓を作業領域へ戻す（Java `WindowsEnvironment.restoreWindows`
    /// L292-347 相当・tray RestoreWindows の供給経路・#9b）。
    fn restore_windows(&self) {
        todo!("app impl at #9b")
    }

    /// Allowed Behaviours トグルの無効判定（Java `Configuration.isBehaviorEnabled`
    /// L583-588 の `disabledBehaviors.get(set).contains(name)` 部相当・#9）。
    ///
    /// 意味論（テストダブル・behavior.rs 呼び出し側と一致）:
    /// **true = その (image_set, behavior) が Allowed Behaviours 無効リストに
    /// 含まれる（= トグル OFF・無効）**。behavior.rs の `is_behavior_enabled` は
    /// `!toggleable || !env.behavior_disabled(set, name)` で Java 等価式
    /// （`!toggleable || !disabled.contains(name)`・短絡評価）を組み立てる。
    ///
    /// 既定実装は false = 無効リスト空 = Java 既定（全 Behavior 有効）。
    /// app 実装（#9b）は settings の無効リスト含有判定で差し替える。
    fn behavior_disabled(&self, image_set: &str, behavior_name: &str) -> bool {
        false
    }

    /// ScanMove 用の読み取り専用スナップショット（Manager が個体 tick の後に更新）。
    /// 既定は空 = スキャン相手なし（Java の「該当 affordance を持つ個体が居ない」
    /// と同じ扱いになる）。実装は clone を返す（小型・呼び出しは 1 tick 数回）。
    fn affordance_scan(&self) -> Vec<AffordanceScanEntry> {
        Vec::new()
    }

    /// 指定 anchor に 2 体以上のマスコットが居るか（Java
    /// `Manager.hasOverlappingMascotsAtPoint` L581-601 相当）。`Interact` が
    /// 継続判定に使う。既定 false = 重なりなし（テストダブルは未実装で安全）。
    fn overlapping_mascots_at(&self, _anchor: (i32, i32)) -> bool {
        false
    }

    /// 効果音の有効判定（Java `Sounds.isEnabled()` = `Settings.sounds`）。
    /// 既定 false = 鳴らさない（テストダブルは未実装で安全）。本番
    /// [`Environment`](crate::app::environment::Environment) は settings 値を返す。
    fn sounds_enabled(&self) -> bool {
        false
    }

    /// 保留音の再生（Java `Mascot.apply` L699-707: `Sounds.isEnabled() && sound != null`
    /// かつ同じ音が再生中でないとき頭から再生）。`image_set` は音声ファイルのパス解決
    /// （Java `Main.getSoundFilePath` L446-461: `img/<set>/sound/` → `sound/<set>/` →
    /// `sound/`）に使う。
    ///
    /// 音声の実体（デコード・再生デバイス）は Phase 2 で
    /// [`SoundPlayer`](crate::app::environment::SoundPlayer) 実装として接続する。
    /// それまでの本番実装は既定の no-op バックエンドへ委譲し「要求が届く」ところまで
    /// 配線する（design §1.10 (z-12)）。
    fn play_sound(&self, _image_set: &str, _sound: &str, _volume: f32) {}

    /// 効果音の停止（Java `Mute.apply` L28-52 相当）。
    /// `Some(name)` = その効果音ファイルの再生中クリップを停止（Sounds の有効/無効に
    /// 関わらず停止する）、`None` = 効果音が有効なときだけ全停止。
    fn stop_sound(&self, _image_set: &str, _sound: Option<&str>) {}

    /// 式評価の `Math.random()` へ供給する [0,1) 一様乱数
    /// （[`EvalContext::random_unit`](crate::config::script::EvalContext::random_unit) の
    /// 供給経路）。本番 [`Environment`](crate::app::environment::Environment) は
    /// 注入済み [`Rng`] を返す。既定実装はテストダブル用に OS シードの
    /// [`JavaRandom`](crate::mascot::rng::JavaRandom) を使う。
    ///
    /// 行動選択・Dragged/Regist が使う [`Rng`]（Manager 注入）とは別インスタンスで、
    /// 式評価専用のストリームである（2026-09-19 の意図的差異。Java は
    /// `Math.random()` が単一グローバルだが、Rust は `&mut dyn Rng` の受け渡し構造上
    /// 分離している。テストでは注入で固定できる）。
    fn random_unit(&self) -> f64 {
        rng::JavaRandom::from_os().unit()
    }
}

/// Java `Math.random()` 相当の [0,1) 一様乱数の抽象。
/// グローバル可変状態を避けるため呼び出し側（#8 Manager / テスト）から注入する
/// （design.md §1.5）。Java の Math.random() 呼び出し 1 回 = unit() 1 回。
pub trait Rng {
    fn unit(&mut self) -> f64;
}

/// ホットスポット（Java `animation.Hotspot` の Phase 1 最小セット）。
/// 資産に hotspot 定義が 0 件のため contains 判定は未実装（behavior.rs の (C) 注記）。
#[derive(Debug, Clone)]
pub struct Hotspot {
    /// クリック時に遷移する Behavior 名。空文字列は Java の null（遷移なし）相当。
    pub behaviour: String,
}

/// 現在表示中の画像の状態（Java `MascotImage` の描画に必要な部分相当）。
/// `center` は flip（look_right）調整済みの画像アンカー。
#[derive(Debug, Clone, PartialEq)]
pub struct ImageState {
    pub image_ref: String,
    pub center: (i32, i32),
    pub width: u32,
    pub height: u32,
}

/// 条件式評価のために mascot 変数を固定したスナップショット。
/// buildNextBehavior の条件評価はこのスナップショットに対して行われるため、
/// 評価結果が同一 tick 内の mascot 状態の途中変化に依存しない。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EvalSnapshot {
    pub anchor: (i32, i32),
    pub look_right: bool,
    pub total_count: i32,
}

/// [`EvalSnapshot`] + 環境コンテキストの合成（Java buildNextBehavior の
/// `new VariableMap()` + `context.put("mascot", mascot)` 相当）。
///
/// - `mascot.anchor.x` / `mascot.anchor.y` / `mascot.totalCount` / `mascot.lookRight`
///   はスナップショットから返す
/// - `mascot.environment.*`（値 18 パス + isOn ターゲット 11 パス = 29 パス）は
///   `env` モジュールの純関数で**自前解決**する（design §1.7(f)。snapshot.anchor /
///   look_right + env primitives。eval_context の実装が env パスを知らなくてもよい）
/// - それ以外のパス（`mascot.custom.*` 等のカスタム変数）は
///   [`EnvironmentView::eval_context`] へ同一パス文字列で委譲する
///   （#7a で env パスが委譲対象から除外された）
pub struct MascotContext<'a> {
    pub snapshot: &'a EvalSnapshot,
    pub env: &'a dyn EnvironmentView,
}

impl EvalContext for MascotContext<'_> {
    fn number(&self, path: &str) -> Option<f64> {
        match path {
            "mascot.anchor.x" => Some(f64::from(self.snapshot.anchor.0)),
            "mascot.anchor.y" => Some(f64::from(self.snapshot.anchor.1)),
            "mascot.totalCount" => Some(f64::from(self.snapshot.total_count)),
            _ if is_env_path(path) => {
                match resolve_env_path(self.env, self.snapshot.anchor, path) {
                    Some(EnvValue::Number(n)) => Some(n),
                    _ => None,
                }
            }
            _ => self.env.eval_context().number(path),
        }
    }

    fn boolean(&self, path: &str) -> Option<bool> {
        match path {
            "mascot.lookRight" => Some(self.snapshot.look_right),
            "mascot.canWallKick" => {
                Some(action::wall_kick::route(self.env, self.snapshot.anchor).is_some())
            }
            _ if is_env_path(path) => {
                match resolve_env_path(self.env, self.snapshot.anchor, path) {
                    Some(EnvValue::Boolean(b)) => Some(b),
                    _ => None,
                }
            }
            _ => self.env.eval_context().boolean(path),
        }
    }

    fn is_on(&self, target: &str, x: f64, y: f64) -> bool {
        if is_env_path(target) {
            return resolve_env_is_on(self.env, self.snapshot.look_right, target, x, y);
        }
        self.env.eval_context().is_on(target, x, y)
    }

    /// 式評価の `Math.random()` は `EnvironmentView` の注入済み rng へ委譲する
    /// （design §1.8(e) の rng 注入を式評価へ拡張・2026-09-19）。
    fn random_unit(&self) -> f64 {
        self.env.random_unit()
    }
}

pub struct Mascot {
    appearance: Appearance,
    /// 実行中の Behavior（Java `Mascot.behavior` 相当）。
    /// 遷移の take/put-back を behavior.rs からも行うため crate 内公開。
    pub(crate) behavior: Option<BehaviorRunner>,
    anchor: (i32, i32),
    look_right: bool,
    time: i32,
    action_starts: usize,
    animating: bool,
    paused: bool,
    dragging: bool,
    total_count: i32,
    variables: Variables,
    cursor: Option<(i32, i32)>,
    sound: Option<String>,
    sound_volume: f32,
    affordances: Vec<String>,
    hotspots: Vec<Hotspot>,
    remove_pending: bool,
    /// #30 item 5: pin 窓の holder 特定用ミラー。真実は `Environment.pinned` で、
    /// Manager が必ず同期する（非保持・非 pin は None）。
    pinned_window: Option<i64>,
    /// ScanMove 到達時に要求された反応（#32・Manager がループ後に適用）。
    /// action は自 Behavior を構築できない（table / factory を持たない）ため要求を積む
    /// （Java `ScanMove.tick` L122-137 の setBehavior 呼び出し相当・意図的差異）。
    affordance_arrival: Option<AffordanceArrival>,
    /// Transform 到達時に要求された変身（#33・Manager がループ後に適用）。
    /// action は resolver / 他 set の table に触れないため要求を積む
    /// （Java `Transform.transform` L44-54 相当・意図的差異）。
    transform_request: Option<TransformRequest>,
}

impl Mascot {
    /// Java コンストラクタ + フィールド初期化相当（Mascot.java L102-263）。
    /// ウィンドウ生成は #8 renderer glue が担当するためここには無い。
    pub fn new(
        image_set_name: impl Into<String>,
        image_set: Arc<ImageSet>,
        anchor: (i32, i32),
    ) -> Self {
        Mascot {
            appearance: Appearance::new(image_set_name.into(), image_set),
            behavior: None,
            anchor,
            look_right: false,
            time: 0,
            action_starts: 0,
            animating: true,
            paused: false,
            dragging: false,
            total_count: 1,
            variables: Variables::new(),
            cursor: None,
            sound: None,
            sound_volume: 0.0,
            affordances: Vec::new(),
            hotspots: Vec::new(),
            remove_pending: false,
            pinned_window: None,
            affordance_arrival: None,
            transform_request: None,
        }
    }

    /// 1 tick 進める（Mascot.java L613-656 逐語）。
    /// animating でない（= paused または停止済み）か behavior が無ければ何もしない。
    /// behavior.next() が Err のときはログ + dispose（Java はエラー表示 + dispose）。
    /// time++ は try/catch の外側なのでエラー時も実行される。
    pub fn tick(
        &mut self,
        env: &dyn EnvironmentView,
        table: &BehaviorTable,
        factory: &mut dyn BehaviorFactory,
        rng: &mut dyn Rng,
    ) {
        self.action_starts = 0;
        if !self.is_animating() {
            return;
        }
        self.advance_tint();
        // take/put-back: next 内の遷移は self.behavior を直接差し替えるため、
        // 遷移済みなら take した古い runner は破棄する。
        let Some(mut runner) = self.behavior.take() else {
            // Java L613-625: time++ は `behavior != null` の内側（behavior 無しでは増えない）
            return;
        };
        if let Err(err) = runner.next(self, env, table, factory, rng) {
            log::error!("failed to get next Behavior: {err}");
            self.dispose();
        }
        self.time += 1;
        if self.behavior.is_none() {
            self.behavior = Some(runner);
        }
    }

    /// マウスボタン押下（Mascot.java L430-447 の behavior 委譲部分逐語）。
    /// ポップアップ（右クリック）判定と左ボタン判定は呼び出し側（#8/#9）の責務。
    pub fn mouse_pressed(
        &mut self,
        point: (i32, i32),
        env: &dyn EnvironmentView,
        table: &BehaviorTable,
        factory: &mut dyn BehaviorFactory,
        rng: &mut dyn Rng,
    ) -> Result<(), BehaviorError> {
        if self.paused {
            return Ok(());
        }
        let Some(mut runner) = self.behavior.take() else {
            return Ok(());
        };
        let result = runner.mouse_pressed(self, point, env, table, factory, rng);
        if self.behavior.is_none() {
            self.behavior = Some(runner);
        }
        result
    }

    /// マウスボタン解放（Mascot.java L455-471 の behavior 委譲部分逐語）。
    pub fn mouse_released(
        &mut self,
        env: &dyn EnvironmentView,
        table: &BehaviorTable,
        factory: &mut dyn BehaviorFactory,
        rng: &mut dyn Rng,
    ) -> Result<(), BehaviorError> {
        if self.paused {
            return Ok(());
        }
        let Some(mut runner) = self.behavior.take() else {
            return Ok(());
        };
        let result = runner.mouse_released(self, env, table, factory, rng);
        if self.behavior.is_none() {
            self.behavior = Some(runner);
        }
        result
    }

    /// Behavior を設定して初期化する（Java setBehavior L962-967 逐語）。
    /// Java は代入→init の順で既存 behavior を**置き換える**ため、こちらも先に
    /// 旧 runner を破棄してから init する（#9d: Reload の同名再構築 / 再選択が
    /// 既存 behavior 持ちの mascot に対して新 runner を反映するために必須）。
    /// init 中に遷移が起きた場合は遷移先が採用される（Java も setBehavior が
    /// 再帰的に呼ばれるため同じ構造・design.md 補足 9 参照）。
    pub fn set_behavior(
        &mut self,
        behavior: Option<BehaviorRunner>,
        env: &dyn EnvironmentView,
        table: &BehaviorTable,
        factory: &mut dyn BehaviorFactory,
        rng: &mut dyn Rng,
    ) -> Result<(), BehaviorError> {
        // 初期化中に別の行動へ遷移できるよう、古い行動を先に外す。
        self.behavior = None;
        if let Some(runner) = behavior {
            behavior::set_behavior_and_init(runner, self, env, table, factory, rng)?;
        } else {
            self.set_motion(Default::default());
        }
        Ok(())
    }

    /// 実行中の Behavior 名（Java getBehavior の name 部分相当）。
    pub fn behavior_name(&self) -> Option<&str> {
        self.behavior.as_ref().map(|runner| runner.name.as_str())
    }

    /// アンカー（Java getAnchor/setAnchor L804-816）。
    pub fn anchor(&self) -> (i32, i32) {
        self.anchor
    }

    pub fn set_anchor(&mut self, anchor: (i32, i32)) {
        if self.anchor != anchor {
            self.anchor = anchor;
            self.set_needs_repaint(true);
        }
    }

    pub fn look_right(&self) -> bool {
        self.look_right
    }

    /// 生成からの tick 数（Java getTime L941-943）。
    pub fn time(&self) -> i32 {
        self.time
    }

    /// Java isAnimating L997-999。
    pub fn is_animating(&self) -> bool {
        self.animating && !self.paused
    }

    pub fn set_animating(&mut self, animating: bool) {
        self.animating = animating;
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Java setPaused L1246-1253 の paused 更新部分（トレイ通知は #9）。
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    pub fn set_dragging(&mut self, dragging: bool) {
        self.dragging = dragging;
    }

    pub fn cursor_position(&self) -> Option<(i32, i32)> {
        self.cursor
    }

    /// #30 item 5: このマスコットが保持中の pin 窓 id（holder 特定用ミラー）。
    /// 真実は `Environment.pinned` で、Manager が同期する。
    pub fn pinned_window(&self) -> Option<i64> {
        self.pinned_window
    }

    /// #30 item 5: pin 窓ミラーを設定する（Manager 専用・holder 特定用）。
    pub fn set_pinned_window(&mut self, id: Option<i64>) {
        self.pinned_window = id;
    }

    /// Java setCursorPosition L1320-1332（カーソル描画更新は renderer glue）。
    pub fn set_cursor_position(&mut self, cursor: Option<(i32, i32)>) {
        self.cursor = cursor;
    }

    /// リソース解放 + Manager からの削除依頼（Java dispose L713-730 のうち
    /// ウィンドウ破棄を除く部分）。削除反映は次 tick（remove_pending・#8）。
    pub fn dispose(&mut self) {
        self.animating = false;
        // affordances をクリアしてインタラクションに参加しないようにする（Java コメント踏襲）
        self.affordances.clear();
        self.remove_pending = true;
    }

    pub fn remove_pending(&self) -> bool {
        self.remove_pending
    }

    pub fn affordances(&self) -> &[String] {
        &self.affordances
    }

    /// affordances を丸ごと設定する（design §1.8(b) の next() 毎 affordances 更新の
    /// 検証用 setter。実運用の更新は action がクリア / 追加で行う）。
    pub fn set_affordances(&mut self, affordances: Vec<String>) {
        self.affordances = affordances;
    }

    /// affordances を全消去する（Java ActionBase.next L108-110 相当）。
    pub(crate) fn clear_affordances(&mut self) {
        self.affordances.clear();
    }

    /// affordances に 1 件追加する（Java ActionBase.next L112 相当）。
    pub(crate) fn add_affordance(&mut self, affordance: String) {
        self.affordances.push(affordance);
    }

    /// ScanMove 到達時の反応を要求する（#32）。action は自 Behavior を構築できないため
    /// 要求を積み、Manager がループ後に Java と同じ順序（自分 → 相手 → 向き反転）で
    /// 適用する。1 tick に 1 回しか到達しないため後勝ちで実質 1 件。
    pub(crate) fn request_affordance_arrival(&mut self, arrival: AffordanceArrival) {
        self.affordance_arrival = Some(arrival);
    }

    /// 溜まった到達時要求を取り出す（Manager がループ後に適用・#32）。
    pub fn take_affordance_arrival(&mut self) -> Option<AffordanceArrival> {
        self.affordance_arrival.take()
    }

    /// Transform 到達時の変身を要求する（#33）。action は resolver / 変身先 set の
    /// BehaviorTable を持たないため要求を積み、Manager がループ後に適用する。
    /// 1 tick に 1 回しか到達しないため後勝ちで実質 1 件。
    pub(crate) fn request_transform(&mut self, request: TransformRequest) {
        self.transform_request = Some(request);
    }

    /// 溜まった変身要求を取り出す（Manager がループ後に適用・#33）。
    pub fn take_transform_request(&mut self) -> Option<TransformRequest> {
        self.transform_request.take()
    }

    /// スクリプト用カスタム変数マップ（Java getVariables L1339-1344）。
    /// 現経路では未使用（Phase 2 の agent 用フック）。
    pub fn variables(&self) -> &Variables {
        &self.variables
    }

    pub fn set_total_count(&mut self, total_count: i32) {
        self.total_count = total_count;
    }

    pub fn sound(&self) -> Option<&str> {
        self.sound.as_deref()
    }

    /// 保留音の音量（`set_sound` と対で更新・Java `Volume` 属性）。
    pub fn sound_volume(&self) -> f32 {
        self.sound_volume
    }

    pub fn set_sound(&mut self, sound: Option<String>, volume: f32) {
        self.sound = sound;
        self.sound_volume = volume;
    }

    pub fn hotspots(&self) -> &[Hotspot] {
        &self.hotspots
    }

    pub fn set_hotspots(&mut self, hotspots: Vec<Hotspot>) {
        self.hotspots = hotspots;
    }

    /// ホットスポット クリック中か（Java isHotspotClicked L1296 逐語）。
    pub fn is_hotspot_clicked(&self) -> bool {
        self.cursor.is_some()
    }

    /// 条件式評価用のスナップショット。buildNextBehavior の条件評価は
    /// この値に固定される（呼び出し時点の mascot 状態）。
    pub fn eval_snapshot(&self) -> EvalSnapshot {
        EvalSnapshot {
            anchor: self.anchor,
            look_right: self.look_right,
            total_count: self.total_count,
        }
    }
}
