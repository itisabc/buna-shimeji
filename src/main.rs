// release は GUI サブシステム（コンソール非表示）。debug（cargo run）は
// コンソール表示のまま（既定 false の show_console と整合）。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod runtime;

use std::os::windows::io::AsRawHandle;

use anyhow::{bail, Context};
use tao::event_loop::EventLoop;

use windows::core::HSTRING;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Console::{
    AllocConsole, AttachConsole, GetConsoleWindow, SetConsoleOutputCP, SetStdHandle,
    ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
};
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

use shimeji::app::assets::{resolve_assets, AssetDirs};
use shimeji::i18n::Lang;
use shimeji::tray::{Settings, TrayContext};
use shimeji::win::os_source::restore_topmost_on_panic;
use shimeji::win::window::{SingleInstance, SingleInstanceError};

/// 単一起動 mutex 名（ユーザーセッション内単一・`Local\` 名前空間）。
const SINGLE_INSTANCE_MUTEX: &str = "Local\\ShimejiSingleInstance";
const LOG_TARGET: &str = module_path!();

/// エントリポイント（エラー捕捉のみ・本体は [`try_main`]）。
/// Err は [`report_fatal`] でコンソールまたは MessageBox に表示して非ゼロ終了する。
fn main() {
    if let Err(err) = try_main() {
        report_fatal(&err);
        std::process::exit(1);
    }
}

fn try_main() -> anyhow::Result<()> {
    // 1. exe ディレクトリ（欠落パス入りエラーで終了）
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(|dir| dir.to_path_buf()))
        .context("could not determine the executable directory")?;

    // 2. settings.toml（パースエラー等はファイルパスを添えて終了・handoff ⑪。
    //    不在時は既定値が返る）
    let settings_path = exe_dir.join("conf").join("settings.toml");
    let settings = Settings::load(&settings_path)
        .with_context(|| format!("failed to load {}", settings_path.display()))?;

    // 3. show_console = true のときだけコンソールを確保（既定 false = 非表示）
    if settings.general.show_console {
        attach_console();
    }

    // 4. ログ（既定 info・RUST_LOG 尊重）
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    // 4b. panic フック: プロセス異常終了時に pin 中の WS_EX_TOPMOST を best-effort で
    //     剥がしてから既存フック（既定の panic 表示）へ委譲する（#30 item 5）。
    //     pin が無ければ `restore_topmost_on_panic` は no-op。
    {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            restore_topmost_on_panic();
            previous(info);
        }));
    }

    // 5. 資産ディレクトリ（欠落パス入りエラーで終了）
    let AssetDirs { conf_dir, img_dir } = resolve_assets(&exe_dir)?;

    // 5b. UI 文言辞書（env_logger 初期化後 = warn を消さない・design §4.2）
    let lang = Lang::load(&conf_dir.join("lang"), &settings.general.language);

    // 6. settings.toml が無ければ既定設定で初回生成する（失敗しても起動は止めない）
    match Settings::create_default_if_missing(&settings_path) {
        Ok(true) => log::info!("created {} with default settings", settings_path.display()),
        Ok(false) => {}
        Err(err) => log::warn!(
            "failed to create {} (continuing with default settings): {err}",
            settings_path.display()
        ),
    }

    // 7. 単一起動（ドロップ防止のため _guard 束縛）
    let _guard = match SingleInstance::acquire(SINGLE_INSTANCE_MUTEX) {
        Ok(guard) => guard,
        Err(SingleInstanceError::AlreadyRunning) => {
            bail!("another instance is already running (single instance only)");
        }
        Err(err @ SingleInstanceError::CreateFailed(_)) => return Err(err.into()),
    };

    // 8. tao EventLoop（UserEvent 型 = ()。構築は失敗時に panics・tao 仕様）
    let event_loop = EventLoop::<()>::new();
    runtime::run(
        event_loop,
        TrayContext {
            conf_dir,
            img_dir,
            image_sets: Vec::new(),
        },
        settings,
        lang,
    )
}

/// 起動時にコンソールを確保し、標準出力 / 標準エラーを繋ぐ（settings.toml の
/// `general.show_console = true` 時のみ呼ぶ）。いずれの失敗も無視して続行する。
///
/// - 既にコンソールがある場合（debug ビルド・親コンソール継承時）は確保不要
/// - 無い場合: 親プロセスのコンソールへ [`AttachConsole`] を試し、失敗したら
///   [`AllocConsole`] で新規確保
/// - `CONOUT$` を読み書きモードで開き、そのハンドルを [`SetStdHandle`] で
///   `STD_OUTPUT_HANDLE` / `STD_ERROR_HANDLE` に設定する。ハンドルはプロセス
///   終了まで有効に保つ（[`std::mem::forget`] で File を drop させない）
/// - [`SetConsoleOutputCP`]`(65001)`（UTF-8）で日本語ログの文字化けを防ぐ
fn attach_console() {
    // 既存コンソール判定（GetConsoleWindow は無コンソール時 NULL）
    let has_console = unsafe { !GetConsoleWindow().is_invalid() };
    if !has_console {
        // 親コンソールへ attach（GUI サブシステムからの起動時）。無ければ新規確保。
        if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) }.is_err() {
            let _ = unsafe { AllocConsole() };
        }
    }

    // CONOUT$ を読み書きで開いて std ハンドルへ接続する（開けなければ無視）
    if let Ok(file) = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("CONOUT$")
    {
        let handle = HANDLE(file.as_raw_handle());
        unsafe {
            let _ = SetStdHandle(STD_OUTPUT_HANDLE, handle);
            let _ = SetStdHandle(STD_ERROR_HANDLE, handle);
        }
        // ここで drop するとハンドルが閉じ std 出力が壊れる。プロセス終了まで保持する。
        std::mem::forget(file);
    }

    // 出力コードページを UTF-8 に（日本語ログの文字化け防止）
    let _ = unsafe { SetConsoleOutputCP(65001) };
}

/// 致命的起動エラーを表示する（[`main`] の Err 経路）。パニックしない。
///
/// - コンソールがある場合（[`GetConsoleWindow`] 非 null）: `eprintln!` で
///   原因チェーン付き（`{:#}`）を表示
/// - 無い場合（release 通常起動）: [`MessageBoxW`]（本文 = エラー、タイトル
///   "Shimeji"（英語固定・design §4.2）、`MB_OK | MB_ICONERROR`）
fn report_fatal(err: &anyhow::Error) {
    let has_console = unsafe { !GetConsoleWindow().is_invalid() };
    if has_console {
        eprintln!("{err:#}");
    } else {
        let text = HSTRING::from(format!("{err:#}"));
        let caption = HSTRING::from("Shimeji");
        unsafe {
            MessageBoxW(None, &text, &caption, MB_OK | MB_ICONERROR);
        }
    }
}
