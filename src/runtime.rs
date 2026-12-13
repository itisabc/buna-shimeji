mod views;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use anyhow::{bail, Context};
use tao::event::{ElementState, Event, MouseButton, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop, EventLoopWindowTarget};
use tao::platform::windows::WindowExtWindows;
use tao::window::WindowId;
use tray_icon::menu::{ContextMenu, MenuEvent};
use tray_icon::TrayIcon;

use shimeji::app::environment::Environment;
use shimeji::app::manager::Manager;
use shimeji::app::reload::{load_materials, MaterialError, ReloadMaterial};
use shimeji::i18n::{Lang, UiKey};
use shimeji::mascot::action::factory::XmlBehaviorFactory;
use shimeji::mascot::rng::JavaRandom;
use shimeji::render::imageset::ImageSet;
use shimeji::tray::{
    apply_tray_command, load_tray_icon_rgba, MenuInputs, Settings, TrayCommand, TrayContext,
    TrayMenuModel,
};
use shimeji::win::os_source::{ensure_window_above, Win32OsSource};

use crate::LOG_TARGET;
use views::Views;

fn build_tray_menu(
    context: &TrayContext,
    manager: &Manager,
    settings: &Settings,
    lang: &Lang,
) -> TrayMenuModel {
    TrayMenuModel::build_tray(
        &MenuInputs::new(&context.image_sets, manager.palettes()),
        &settings.allowed,
        lang,
    )
}

fn read_materials(
    context: &TrayContext,
    settings: &Settings,
) -> Result<Vec<ReloadMaterial>, MaterialError> {
    let scales = settings
        .scales()
        .iter()
        .map(|(set, scale)| (set.clone(), *scale))
        .collect();
    load_materials(&context.conf_dir, &context.img_dir, &scales)
}

fn image_resolver(materials: &[ReloadMaterial]) -> impl Fn(&str) -> Option<Arc<ImageSet>> {
    let images: HashMap<_, _> = materials
        .iter()
        .map(|material| (material.name.clone(), Arc::clone(&material.image_set)))
        .collect();
    move |name| images.get(name).cloned()
}

fn behavior_factory(materials: &[ReloadMaterial]) -> Box<XmlBehaviorFactory> {
    Box::new(XmlBehaviorFactory::from_sets(materials.iter().map(
        |material| (material.name.clone(), Arc::clone(&material.actions)),
    )))
}

struct App {
    context: TrayContext,
    manager: Manager,
    settings: Settings,
    tray_model: TrayMenuModel,
    /// LoopDestroyed で明示 drop（Shell_NotifyIcon(NIM_DELETE) ＝ ゴーストアイコン防止）
    tray: Option<TrayIcon>,
    views: Views,
    // mascot 右クリック popup のモデル（選択時 / drain 時に command_of 走査）
    menu_popups: Vec<TrayMenuModel>,
    lang: Lang,
    last_tick: Instant,
}

impl App {
    fn on_new_events(
        &mut self,
        target: &EventLoopWindowTarget<()>,
        control_flow: &mut ControlFlow,
    ) {
        let elapsed = self.last_tick.elapsed();
        if Manager::tick_due(elapsed) {
            self.manager.tick(Instant::now());
            self.last_tick = Instant::now();
            self.views.sync(target, &mut self.manager);

            // needs_repaint を消す前に効果音の再生を判定する。
            self.manager.play_pending_sounds();
            self.views.draw(&mut self.manager);

            // ピン対象窓が TOPMOST になっても、保持マスコット窓が裏へ隠れないようにする。
            if let Some(holder) = self.manager.pinned_holder() {
                if let Some(view) = self.views.get(holder) {
                    ensure_window_above(view.window().hwnd());
                }
            }

            self.drain_menu_events();

            if self.manager.should_exit() {
                *control_flow = ControlFlow::Exit;
                return;
            }
        }
        *control_flow = ControlFlow::WaitUntil(next_tick_deadline(self.last_tick, Instant::now()));
    }

    /// マウス入力（window id → view index）。
    fn on_window_event(
        &mut self,
        target: &EventLoopWindowTarget<()>,
        window_id: WindowId,
        event: WindowEvent<'_>,
    ) {
        match event {
            WindowEvent::Resized(_) => {}
            WindowEvent::CloseRequested => {}
            WindowEvent::MouseInput { state, button, .. } => {
                let Some((index, _)) = self.views.locate(window_id) else {
                    return;
                };
                match (state, button) {
                    (ElementState::Pressed, MouseButton::Left) => {
                        // スクリーン座標契約（GetCursorPos 物理・PMv2）
                        let point = target
                            .cursor_position()
                            .map_or((0, 0), |pos| (pos.x as i32, pos.y as i32));
                        if let Err(err) = self.manager.mouse_pressed_at(index, point) {
                            log::error!(target: LOG_TARGET, "failed to handle mouse press: {err}");
                            self.manager.dismiss_at(index);
                        }
                    }
                    (ElementState::Released, MouseButton::Left) => {
                        // トグル ON なら解放点直下の窓を pin する。
                        let point = target
                            .cursor_position()
                            .map_or((0, 0), |pos| (pos.x as i32, pos.y as i32));
                        if let Err(err) = self.manager.mouse_released_at(index, point) {
                            log::error!(target: LOG_TARGET, "failed to handle mouse release: {err}");
                            self.manager.dismiss_at(index);
                        }
                    }
                    (ElementState::Released, MouseButton::Right) => {
                        self.open_popup(index);
                    }
                    _ => {}
                }
            }
            // ドラッグ追従用（スクリーン座標）
            WindowEvent::CursorMoved { position, .. } => {
                let Some((index, view)) = self.views.locate(window_id) else {
                    return;
                };
                if let Ok(outer) = view.window().outer_position() {
                    let point = (outer.x + position.x as i32, outer.y + position.y as i32);
                    self.manager.set_cursor_position_at(index, Some(point));
                }
            }
            _ => {}
        }
    }

    /// 選択された時のみモデルを保持する（未選択で閉じたモデルは回収者がいないため破棄）。
    fn open_popup(&mut self, index: usize) {
        let Some(set_name) = self.manager.image_set_name_at(index) else {
            return;
        };
        let Some(view) = self.views.get(index) else {
            return;
        };
        let menu_items = self.manager.behavior_menu_items(&set_name);
        let is_paused = self.manager.is_paused_at(index).unwrap_or(false);
        let model = TrayMenuModel::build_popup(
            index,
            &MenuInputs::new(&self.context.image_sets, self.manager.palettes()),
            &menu_items,
            is_paused,
            &self.lang,
        );
        // `None` はカーソル位置。選択された項目の MenuEvent は同期送信済み。
        let hwnd = view.window().hwnd();
        let selected = unsafe { model.menu().show_context_menu_for_hwnd(hwnd, None) };
        if selected {
            self.menu_popups.push(model);
        }
    }

    /// トレイ / popup メニューコマンドの drain・適用。
    /// - tray コマンド → 適用 + `sync_allowed`
    /// - popup コマンド → [`apply_tray_command`]（SetAllowed 無し・sync 不要・
    ///   選択された popup は保持から除去）
    /// - 未知 id は warn で無視
    fn drain_menu_events(&mut self) {
        while let Ok(menu_event) = MenuEvent::receiver().try_recv() {
            let id = menu_event.id().clone();
            if let Some(command) = self.tray_model.command_of(&id) {
                self.apply_command(command);
                self.tray_model.sync_allowed(&self.settings.allowed);
                continue;
            }
            if let Some(position) = self
                .menu_popups
                .iter()
                .position(|model| model.command_of(&id).is_some())
            {
                let popup = self.menu_popups.swap_remove(position);
                if let Some(command) = popup.command_of(&id) {
                    self.apply_command(command);
                }
                continue;
            }
            log::warn!(target: LOG_TARGET, "ignoring unknown menu id: {id:?}");
        }
    }

    fn apply_command(&mut self, command: TrayCommand) {
        match command {
            TrayCommand::Reload => self.reload(),
            other => {
                apply_tray_command(&mut self.manager, &mut self.settings, other, &self.context)
            }
        }
    }

    /// トレイメニューを set の色の宣言（`tint.xml`）で作り直す（Reload 後）。
    ///
    /// 「呼ぶ」の色の一覧は Reload が読み直したパレットから作るため、素材を差し替えたら
    /// メニューも作り直す（muda の `Menu` は Rc 共有 Clone なので、新モデルの menu を
    /// トレイへ差し替える）。
    fn rebuild_tray_menu(&mut self) {
        let model = build_tray_menu(&self.context, &self.manager, &self.settings, &self.lang);
        if let Some(tray) = &self.tray {
            tray.set_menu(Some(Box::new(model.menu().clone())));
        }
        self.tray_model = model;
    }

    fn reload(&mut self) {
        match read_materials(&self.context, &self.settings) {
            Ok(materials) => {
                self.manager
                    .set_image_set_resolver(image_resolver(&materials));
                self.manager.set_factory(behavior_factory(&materials));
                self.manager.reload(materials);
                self.rebuild_tray_menu();
            }
            Err(err) => {
                log::error!(target: LOG_TARGET, "reload failed; keeping current state: {err}");
            }
        }
    }
}

fn next_tick_deadline(last_tick: Instant, now: Instant) -> Instant {
    now + Manager::next_delay(now - last_tick)
}

#[cfg(test)]
#[test]
fn interrupted_wait_preserves_deadline_without_catching_up_overdue_ticks() {
    use std::time::Duration;
    let last = Instant::now();
    for (elapsed_ms, deadline_ms) in [(0, 40), (30, 40), (39, 40), (100, 140)] {
        assert_eq!(
            next_tick_deadline(last, last + Duration::from_millis(elapsed_ms)),
            last + Duration::from_millis(deadline_ms)
        );
    }
}

fn initialize(mut context: TrayContext, settings: Settings, lang: Lang) -> anyhow::Result<App> {
    let materials = match read_materials(&context, &settings) {
        Ok(materials) => materials,
        Err(err) => bail!("failed to load materials at startup: {err}"),
    };
    if materials.is_empty() {
        bail!(
            "no valid image sets found: expected image set folders (containing PNGs) under {}",
            context.img_dir.display()
        );
    }

    context.image_sets = materials
        .iter()
        .map(|material| material.name.clone())
        .collect();

    let mut manager = Manager::new(
        Environment::new(Win32OsSource::new(
            settings.interactive_windows.whitelist.clone(),
            settings.interactive_windows.blacklist.clone(),
        )),
        materials[0].table.clone(),
        behavior_factory(&materials),
        Box::new(JavaRandom::from_os()),
    );
    manager.set_image_set_resolver(image_resolver(&materials));
    manager.reload(materials);

    manager.set_breeding_allowed(settings.allowed.breeding);
    manager.set_transients_enabled(settings.allowed.transients);
    manager.set_transformation_allowed(settings.allowed.transformation);
    manager.set_throwing_allowed(settings.allowed.throwing);
    manager.set_multiscreen(settings.allowed.multiscreen);
    manager.set_sounds_enabled(settings.allowed.sounds);

    manager.set_sound_player(Box::new(shimeji::win::sound::WinSoundPlayer::new(
        context.img_dir.clone(),
    )));
    manager.set_pin_dropped_window_allowed(settings.allowed.pin_dropped_window);
    manager.set_disabled_behaviors(settings.disabled_behaviors.clone());

    manager.request_spawn_random(&context.image_sets);

    let tray_model = build_tray_menu(&context, &manager, &settings, &lang);
    let (icon_rgba, icon_width, icon_height) =
        load_tray_icon_rgba(&context.img_dir.join("icon.png"));
    let tray_icon = tray_icon::TrayIconBuilder::new()
        .with_menu(Box::new(tray_model.menu().clone()))
        .with_icon(
            tray_icon::Icon::from_rgba(icon_rgba, icon_width, icon_height)
                .context("failed to create tray icon")?,
        )
        .with_tooltip(lang.text(UiKey::Shimeji))
        .build()
        .context("failed to create tray icon")?;
    // 「LoopDestroyed で明示 drop」のため Option 化
    let tray = Some(tray_icon);

    Ok(App {
        context,
        manager,
        settings,
        tray_model,
        tray,
        views: Views::default(),
        menu_popups: Vec::new(),
        last_tick: Instant::now(),
        lang,
    })
}

pub(super) fn run(
    event_loop: EventLoop<()>,
    context: TrayContext,
    settings: Settings,
    lang: Lang,
) -> anyhow::Result<()> {
    let mut app = initialize(context, settings, lang)?;

    event_loop.run(move |event, target, control_flow| {
        match event {
            Event::NewEvents(_) => app.on_new_events(target, control_flow),
            Event::WindowEvent {
                window_id, event, ..
            } => {
                app.on_window_event(target, window_id, event);
            }
            // 終了前 cleanup（tao 0.37 内部で process::exit(exit_code) が走るため
            // handler 側の明示 exit は不要。ゴーストトレイアイコン防止の drop のみ）
            Event::LoopDestroyed => {
                let app = &mut app;
                drop(app.tray.take());
                app.menu_popups.clear();
                app.manager.unpin_pinned_window();
            }
            _ => {}
        }
    });
}
