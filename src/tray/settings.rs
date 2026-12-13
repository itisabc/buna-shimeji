use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::i18n::DEFAULT_LANGUAGE;

use super::LOG_TARGET;

/// settings.toml の入出力エラー（パース / シリアライズ / io の 3 経路）。
#[derive(Debug, Error)]
pub enum SettingsError {
    /// settings.toml の読み込み（パース）に失敗（Java L63-67 の IOException 相当）。
    #[error("failed to load settings.toml: {0}")]
    Parse(#[from] toml::de::Error),
    /// settings.toml の書き出し（シリアライズ）に失敗。
    #[error("failed to write settings.toml: {0}")]
    Serialize(#[from] toml::ser::Error),
    /// settings.toml の読み書き（io）に失敗（保存先ディレクトリ不在等）。
    #[error("settings.toml I/O failed: {0}")]
    Io(#[from] std::io::Error),
    /// imagesets.scale が非有限（NaN / ±inf）または 0 以下。
    /// 設定不正として起動エラー経路に載せる（上限は設けない）。
    #[error("invalid settings.toml imagesets.scale ({0} = {1}): specify a positive finite value")]
    InvalidScale(String, f64),
}

/// Allowed Behaviours トグルの種別（トレイ「Allowed Behaviours」サブメニューの
/// 各項目 → [`SetAllowed`](super::TrayCommand::SetAllowed) の対象）。
#[derive(Clone, Copy)]
pub enum AllowedKind {
    /// 増殖（Java `Breeding`）。
    Breeding,
    /// Transients（Java `Transients`）。
    Transients,
    /// 変身（Java `Transformation`）。
    Transformation,
    /// 投げ（Java `Throwing`）。
    Throwing,
    /// 効果音（Java `Sounds`・#36 で `Manager::set_sounds_enabled` へ実配線）。
    Sounds,
    /// 画面間移動（Java `Multiscreen`）。
    Multiscreen,
    /// ドロップしたウィンドウを最前面固定（Rust 独自拡張・機能 #30・design §1.10(z)）。
    PinDroppedWindow,
}

/// Allowed Behaviours 6 トグル（Java Settings.java L89-94 逐語・全て既定 true）。
/// TOML は design §3-14 の `[allowed]` セクション。欠落フィールドは既定 true 補完。
/// `Debug` は [`Settings`] の derive 連鎖（`expect_err` 表示）要件。
#[derive(Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AllowedSettings {
    /// Java L89 `Breeding`（増殖）。
    pub breeding: bool,
    /// Java L90 `Transients`。
    pub transients: bool,
    /// Java L91 `Transformation`（変身）。
    pub transformation: bool,
    /// Java L92 `Throwing`（投げ）。
    pub throwing: bool,
    /// Java L93 `Sounds`（効果音。#36 で `Environment::sounds_enabled` へ実配線）。
    pub sounds: bool,
    /// Java L94 `Multiscreen`（画面間移動）。
    pub multiscreen: bool,
    /// ドロップしたウィンドウを最前面固定（Rust 独自拡張・機能 #30・**既定 false**）。
    /// Java の Allowed Behaviours には無い項目で、ユーザーの自発ドロップ時のみ発動する。
    pub pin_dropped_window: bool,
}

impl Default for AllowedSettings {
    /// Java Settings.java L89-94 逐語（全て true）。
    fn default() -> AllowedSettings {
        AllowedSettings {
            breeding: true,
            transients: true,
            transformation: true,
            throwing: true,
            sounds: true,
            multiscreen: true,
            pin_dropped_window: false,
        }
    }
}

/// set 単位の画像 scale（design §3-14 の `[imagesets] scale = { ... }`）。
/// Reload 時の素材読み込みに使う（[`Settings::scales`]）。
/// `Debug` は [`Settings`] の derive 連鎖（`expect_err` 表示）要件。
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ImagesetsSettings {
    /// set 名 → scale（BTreeMap で save 出力を辞書順に固定）。
    pub scale: BTreeMap<String, f64>,
}

/// アクティブウィンドウ選別の whitelist / blacklist（design §3-14 の
/// `[interactive_windows]`）。Java `Settings` の `interactiveWindows` /
/// `interactiveWindowsBlacklist` 相当で、`Win32OsSource` の
/// `is_interactive_by_title` へ注入される。
///
/// 各項目は load 時に加工しない（trim・空要素除去・正規化なし・verbatim 保持）。
/// trim 後空判定や部分一致は下流の `is_interactive_by_title` が担う。
/// `#[serde(default)]` でセクション欠落・キー欠落の双方を空リストに補完する。
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct InteractiveWindowsSettings {
    /// 反応対象タイトルの部分一致リスト（空 = 非使用）。
    pub whitelist: Vec<String>,
    /// 反応除外タイトルの部分一致リスト（空 = 非使用）。
    pub blacklist: Vec<String>,
}

/// 一般設定（design §3-14 の `[general]`）。TOML 出力で先頭セクションに置くため
/// [`Settings`] の最初のフィールドに据える。欠落メンバは `#[serde(default)]` で
/// 補完（`show_console` 既定 false・`language` 既定 [`DEFAULT_LANGUAGE`]・後方互換）。
#[derive(Debug, Serialize, Deserialize)]
pub struct GeneralSettings {
    /// コンソール表示（既定 false。main が起動時の窓表示制御に参照）。
    #[serde(default)]
    pub show_console: bool,
    /// UI 言語コード（既定 [`DEFAULT_LANGUAGE`] = "en"。`conf/lang/<code>.toml` を選択）。
    #[serde(default = "default_language")]
    pub language: String,
}

/// `language` の serde 既定値（[`DEFAULT_LANGUAGE`] を共用・後方互換）。
fn default_language() -> String {
    DEFAULT_LANGUAGE.to_string()
}

impl Default for GeneralSettings {
    /// `show_console = false` / `language = `[`DEFAULT_LANGUAGE`]。
    fn default() -> GeneralSettings {
        GeneralSettings {
            show_console: false,
            language: default_language(),
        }
    }
}

/// settings.toml の強型（design §3-14 形状・Java `Settings` のうち Phase 1 が
/// 持つ部分のみ）。`#[serde(default)]` で欠落セクション / フィールドを既定補完・
/// 未知キーは無視（`deny_unknown_fields` は付けない・前方互換）。
/// `Debug` はテストの `expect_err`（Ok 側表示）要件。
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Settings {
    /// 一般設定（先頭 = TOML 出力の `[general]` を最初に出す・design §3-14）。
    #[serde(default)]
    pub general: GeneralSettings,
    /// 6 トグル（既定 true・[`AllowedSettings::default`]）。
    #[serde(default)]
    pub allowed: AllowedSettings,
    /// set 名 → 無効 Behavior 名リスト（Java L31 `disabledBehaviors` 相当・
    /// design §3-14 の `[disabled_behaviors]`。BTreeMap で save 出力を辞書順に固定）。
    #[serde(default)]
    pub disabled_behaviors: BTreeMap<String, Vec<String>>,
    /// set 単位 scale（design §3-14 の `[imagesets] scale = { ... }`）。
    #[serde(default)]
    pub imagesets: ImagesetsSettings,
    /// アクティブウィンドウ選別の whitelist / blacklist
    /// （design §3-14 の `[interactive_windows]`・[`Win32OsSource`] へ注入）。
    /// 後方互換: セクション欠落は空リスト補完。
    ///
    /// [`Win32OsSource`]: crate::win::os_source::Win32OsSource
    #[serde(default)]
    pub interactive_windows: InteractiveWindowsSettings,
}

macro_rules! allowed_fields {
    ($($kind:ident => $field:ident),+ $(,)?) => {
        impl AllowedSettings {
            pub(super) fn value(&self, kind: AllowedKind) -> bool {
                match kind {
                    $(AllowedKind::$kind => self.$field,)+
                }
            }

            fn set(&mut self, kind: AllowedKind, value: bool) -> &'static str {
                match kind {
                    $(AllowedKind::$kind => {
                        self.$field = value;
                        stringify!($field)
                    },)+
                }
            }
        }
    };
}

allowed_fields! {
    Breeding => breeding,
    Transients => transients,
    Transformation => transformation,
    Throwing => throwing,
    Sounds => sounds,
    Multiscreen => multiscreen,
    PinDroppedWindow => pin_dropped_window,
}

// =====================================================================
// settings.toml の説明コメント
// =====================================================================
// serde シリアライザはコメントを出力できないため、生成した TOML 本文へ手で挿入する。
// [`with_help`] を通した本文が「初回生成物」と「保存物」の共通形なので、
// 同梱テンプレート `conf/settings.default.toml` もこの形に一致させる。

/// `[general]` 見出しの直後へ添える説明。
const GENERAL_HELP: &str = "\
# --- [general] ---
# show_console : true にするとログ表示用のコンソールウィンドウを確保する（既定 false・通常は不要）
# language     : UI 文言の言語。同梱は \"en\"（英語・既定） / \"ja\"（日本語）。反映は次回起動時
# 記入例: language = \"ja\"
";

/// `[allowed]` 見出しの直後へ添える説明（トレイの Allowed Behaviours と同義）。
const ALLOWED_HELP: &str = "\
# --- [allowed] 許可する行為（トレイの Allowed Behaviours と同じ・true で許可）---
# トレイから切り替えると、このファイルへその場で保存される。
# breeding           : しめじを増やす動作（分裂）
# transients         : 特殊効果（一定時間で消える増殖個体の発生）
# transformation     : スキン変更、変身
# throwing           : ウィンドウを投げる行為
# sounds             : 効果音の許可
# multiscreen        : マルチモニターで複数の画面をまたいで動作するのを許可
# pin_dropped_window : ドロップしたウィンドウを最前面に固定（既定 false・Rust 版独自）
";

/// `[disabled_behaviors]` 見出しの直後へ添える説明と記入例。
const DISABLED_BEHAVIORS_HELP: &str = "\
# --- [disabled_behaviors] 特定の Behavior を止める（任意）---
# 形式は `set 名 = [\"Behavior 名\", ...]`。Behavior 名は conf/behaviors.xml の名前（英語表記）。
# 記入例: Shimeji = [\"SitDown\", \"SplitIntoTwo\"]
";

/// `[imagesets.scale]` 見出しの直後へ添える説明と記入例。
const IMAGESETS_SCALE_HELP: &str = "\
# --- [imagesets.scale] 画像セットごとの拡大率（任意）---
# 形式は `set 名 = 倍率`。既定は 1.0（等倍）。0 より大きい有限値のみ有効。
# 記入例: Shimeji = 0.5   # 解像度 2 倍の画像セットを 128px 相当で使う
";

/// `[interactive_windows]` の末尾へ添える説明と記入例。
///
/// `[interactive_windows]` は [`Settings`] の最後のフィールドなので、末尾追記で
/// 同セクションの説明として読める。各例はコメントアウトしてあり、
/// 有効化する場合は既存の設定行を書き換える（部分一致・大文字小文字を区別）。
const INTERACTIVE_WINDOWS_HELP: &str = "\
# --- [interactive_windows] 記入例 ---
# whitelist = [\"メモ帳\", \"Visual Studio Code\"]   # タイトル部分一致で反応対象にする
# blacklist = [\"タスク マネージャー\"]              # 部分一致で除外する（whitelist より優先）
# 注意: whitelist と blacklist の両方が空のときは、どのウィンドウにも反応しません。
#
# 壁キックで駆け上がる（WallKickClimb）を試すには
# 1. 上の whitelist = [] を whitelist = [\"メモ帳\"] に書き換え、しめじを再起動します。
#    窓を投げてほしくない場合は、[allowed] の throwing を false にしておきます。
# 2. メモ帳の最大化を解除し、画面の左右どちらかに約200px（96～480px）の隙間を空けます。
#    窓の上に96px以上空け、窓の下端は画面下の床から320px以内に置きます。
# 3. 画面下のしめじを右クリック →「行為の設定」→「壁・天井」→「壁キックで駆け上がる」。
#    条件が合えば、しめじが自分から登ることもあります。
";

/// TOML 本文へ上記の説明コメントを挿入する（初回生成とトグル操作時の保存で共用）。
///
/// 見出し行の直後・`[interactive_windows]` は末尾へ入れるため、値の並びは変わらない
/// （コメントは TOML の解釈に影響しない）。保存のたびに同じ挿入を行うので、
/// トレイ操作で設定が上書き保存されても説明はファイルに残る。
fn with_help(mut text: String) -> String {
    for (header, help) in [
        ("[general]\n", GENERAL_HELP),
        ("[allowed]\n", ALLOWED_HELP),
        ("[disabled_behaviors]\n", DISABLED_BEHAVIORS_HELP),
        ("[imagesets.scale]\n", IMAGESETS_SCALE_HELP),
    ] {
        if let Some(pos) = text.find(header) {
            text.insert_str(pos + header.len(), help);
        }
    }
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(INTERACTIVE_WINDOWS_HELP);
    text
}

impl Settings {
    /// settings.toml を読み込む（Java Settings.java load L61-68 相当）。
    /// ファイル不在は `Ok(既定値)`（Java L62 `Files.isRegularFile` 逐語・
    /// 読み飛ばし = 既定適用）。パース失敗は [`SettingsError::Parse`]。
    /// 欠落セクション / フィールドは既定補完・未知キーは無視。
    /// `imagesets.scale` が非有限または 0 以下なら [`SettingsError::InvalidScale`]。
    /// 旧 `[tint]` セクションは警告して無視する（色の宣言は `conf/<set>/tint.xml` へ移った）。
    pub fn load(path: &Path) -> Result<Settings, SettingsError> {
        // Java L62: if (Files.isRegularFile(path)) — 無ければ既定のまま
        if !path.is_file() {
            return Ok(Settings::default());
        }
        let text = std::fs::read_to_string(path)?;
        // 旧 `[tint]` セクション（許可色）は 2026-09-23 のスライス 11 で撤去した。色の宣言は
        // `conf/<set>/tint.xml` へ移ったため、残っていれば 1 回だけ知らせる（無視する）。
        let value: toml::Value = toml::from_str(&text)?;
        if value.get("tint").is_some() {
            log::warn!(
                target: LOG_TARGET,
                "[tint] is no longer used: declare colours in <set>/tint.xml instead (ignoring it)"
            );
        }
        // 欠落補完は serde default・未知キーは serde が無視する
        let settings: Settings = value.try_into()?;
        settings.validate_scales()?;
        Ok(settings)
    }

    /// `imagesets.scale` の各値を検証する（異常入力の防御・タスク #20）。
    /// 非有限（NaN / ±inf）または 0 以下は設定不正として Err。
    /// 上限は設けない（巨大 scale はフレーム単位の寸法ガードで安全化）。
    fn validate_scales(&self) -> Result<(), SettingsError> {
        for (set, scale) in &self.imagesets.scale {
            if !scale.is_finite() || *scale <= 0.0 {
                return Err(SettingsError::InvalidScale(set.clone(), *scale));
            }
        }
        Ok(())
    }

    /// 起動後の手編集を失わないよう、トレイから変更したキーだけを最新のファイルに反映する。
    pub(super) fn set_allowed(
        &mut self,
        path: &Path,
        kind: AllowedKind,
        value: bool,
    ) -> anyhow::Result<()> {
        let key = self.allowed.set(kind, value);
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                let text = with_help(toml::to_string(self)?);
                write_new(path, |file| file.write_all(text.as_bytes()))?;
                return Ok(());
            }
            Err(err) => return Err(err.into()),
        };
        let current: Settings = toml::from_str(&text)?;
        current.validate_scales()?;
        let mut doc = text.parse::<toml_edit::Document>()?;
        if !doc.contains_key("allowed") {
            doc["allowed"] = toml_edit::table();
        }
        let allowed = doc["allowed"]
            .as_table_like_mut()
            .ok_or_else(|| anyhow::anyhow!("expected an allowed table"))?;
        let entry = allowed.entry(key).or_insert(toml_edit::Item::None);
        let mut replacement = toml_edit::Value::from(value);
        if let Some(previous) = entry.as_value() {
            *replacement.decor_mut() = previous.decor().clone();
        }
        *entry = toml_edit::value(replacement);
        replace_if_unchanged(path, &text, &doc.to_string())?;
        Ok(())
    }

    /// settings.toml を上書き保存する（Java Settings.java save L194-267 相当）。
    /// 出力は決定的（構造体フィールド順 + BTreeMap 辞書順）。
    /// [`with_help`] を通すため、説明コメントは保存のたびに付き直す。
    pub fn save(path: &Path, settings: &Settings) -> Result<(), SettingsError> {
        let text = with_help(toml::to_string(settings)?);
        std::fs::write(path, text)?;
        Ok(())
    }

    /// settings.toml が無ければ既定値で新規生成する（初回起動時の土台作成）。
    /// - 不在 → [`Settings::default`] の TOML に [`with_help`] の説明コメントを添えて
    ///   生成し `Ok(true)`（同梱テンプレート `conf/settings.default.toml` と同一内容）
    /// - 既存 → 何もせず `Ok(false)`（手編集を上書きしない）
    /// - 書込失敗 → エラーをそのまま伝播
    pub fn create_default_if_missing(path: &Path) -> Result<bool, SettingsError> {
        if path.is_file() {
            return Ok(false);
        }
        let text = with_help(toml::to_string(&Self::default())?);
        write_new(path, |file| file.write_all(text.as_bytes()))?;
        Ok(true)
    }

    /// set 単位 scale の参照。
    pub fn scales(&self) -> &BTreeMap<String, f64> {
        &self.imagesets.scale
    }
}

fn write_new(path: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(path)?;
    let result = write(&mut file).and_then(|()| file.sync_all());
    drop(file);
    if result.is_err() {
        fs::remove_file(path)?;
    }
    result
}

fn replace_if_unchanged(path: &Path, original: &str, updated: &str) -> io::Result<()> {
    let path = path.canonicalize()?;
    let temp = path.with_extension(format!("toml.{}.tmp", std::process::id()));
    write_new(&temp, |file| file.write_all(updated.as_bytes()))?;
    let result = (|| {
        if fs::read_to_string(&path)? != original {
            return Err(io::Error::other("settings changed while saving"));
        }
        fs::rename(&temp, &path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

#[cfg(test)]
#[test]
fn failed_first_write_does_not_leave_partial_settings() {
    let path = std::env::temp_dir().join(format!("shimeji-{}-partial.toml", std::process::id()));
    let result = write_new(&path, |file| {
        file.write_all(b"[allowed]\nsounds = ")?;
        Err(io::Error::other("simulated write failure"))
    });
    assert!(result.is_err());
    assert!(!path.exists());
}
