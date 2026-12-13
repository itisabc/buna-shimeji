use std::collections::HashMap;

use tao::event_loop::EventLoopWindowTarget;
use tao::window::WindowId;

use shimeji::app::manager::Manager;
use shimeji::render::{MascotView, SpriteDraw};
use shimeji::win::window::MoveBatch;

use crate::LOG_TARGET;

#[derive(Default)]
pub(super) struct Views {
    views: Vec<MascotView>,
    last_draw_warns: HashMap<usize, String>,
}

impl Views {
    pub(super) fn locate(&self, window_id: WindowId) -> Option<(usize, &MascotView)> {
        self.views
            .iter()
            .enumerate()
            .find(|(_, view)| view.window().id() == window_id)
    }

    pub(super) fn get(&self, index: usize) -> Option<&MascotView> {
        self.views.get(index)
    }

    /// マスコット窓の不足分補充（1×1 → draw glue で正寸化）。
    pub(super) fn sync(&mut self, target: &EventLoopWindowTarget<()>, manager: &mut Manager) {
        while self.views.len() < manager.count() {
            match MascotView::create(target, 1, 1) {
                Ok(view) => self.views.push(view),
                Err(err) => {
                    log::error!(target: LOG_TARGET, "failed to create mascot window (will retry on next tick): {err}");
                    break;
                }
            }
        }
        // 除去同期（tick retain で消えた mascot index → 降順 remove で対応維持）
        for index in manager.take_removed().into_iter().rev() {
            if index < self.views.len() {
                self.views.remove(index);
            }
        }
    }

    /// draw glue（各マスコットの描画）。
    ///
    /// 2 段階で行う（[`MascotView`] の doc 参照）:
    /// 1. [`MascotView::stage`] で位置を [`MoveBatch`] に積み、内容が変わった個体は DIB を更新して反映を予約
    /// 2. [`MoveBatch::flush`] で全員の移動を 1 バッチ適用 → 予約分を [`MascotView::commit`]（ULW）
    ///
    /// 窓ごとの `SetWindowPos` 呼び出しを避けるため移動を 1 バッチにまとめる。
    /// 成功した個体だけ `needs_repaint` を落とす（失敗は次 tick 再試行）。
    pub(super) fn draw(&mut self, manager: &mut Manager) {
        let Self {
            views,
            last_draw_warns,
        } = self;
        let mut moves = MoveBatch::new(views.len());
        // stage に成功した index（commit を試す対象）。
        let mut staged = vec![false; views.len()];

        let mut to_stage = views.iter_mut().enumerate();
        manager.apply_all(|mascot| {
            let Some((index, view)) = to_stage.next() else {
                // create 失敗で view 未補充 → 次回再試行
                return;
            };
            if mascot.take_image_set_changed() {
                view.reset();
                mascot.set_needs_repaint(true);
            }
            if !mascot.needs_repaint() {
                return;
            }
            // 画像状態（image_ref / center（flip 調整済み）/ 寸法）
            let Some(image_state) = mascot.image() else {
                // frame 取得失敗（None）→ log（連続抑止）+ clear しない（次 tick 再試行）
                warn_once(
                    last_draw_warns,
                    index,
                    "image pose unresolved (mascot holds no image)".to_string(),
                );
                return;
            };
            let Some(frame) = mascot.image_set().frames.get(&image_state.image_ref) else {
                warn_once(
                    last_draw_warns,
                    index,
                    format!("image {} not found in image set", image_state.image_ref),
                );
                return;
            };

            // stage が反転を適用するため、反転済みの center は二重反転を避けて戻す。
            let flip = mascot.look_right();
            let pose_anchor = if flip {
                (
                    i32::try_from(image_state.width).unwrap_or(i32::MAX) - image_state.center.0,
                    image_state.center.1,
                )
            } else {
                image_state.center
            };

            match view.stage_with_motion(
                SpriteDraw {
                    image_ref: &image_state.image_ref,
                    frame,
                    flip,
                    pose_anchor,
                    anchor_pos: mascot.anchor(),
                    tint: mascot.tint_rgb(),
                    glow: mascot.tint_glow(),
                },
                mascot.motion(),
                &mut moves,
            ) {
                Ok(()) => staged[index] = true,
                Err(err) => {
                    warn_once(last_draw_warns, index, format!("draw failed: {err}"));
                }
            }
        });

        // 移動をまとめて適用してから内容（ULW）を反映する。ここで失敗した個体は
        // needs_repaint を残し、次 tick に再試行する。
        let moves_applied = moves.flush();

        let mut to_commit = views.iter_mut().zip(staged).enumerate();
        manager.apply_all(|mascot| {
            let Some((index, (view, true))) = to_commit.next() else {
                return;
            };
            match view.commit(moves_applied) {
                Ok(true) => {
                    mascot.clear_needs_repaint();
                    last_draw_warns.remove(&index);
                }
                // 移動が未反映（HDWP 失敗）→ needs_repaint を残して次 tick にやり直す。
                Ok(false) => {}
                Err(err) => {
                    warn_once(last_draw_warns, index, format!("draw failed: {err}"));
                }
            }
        });
    }
}

/// 「同一内容の連続 warn を出さない」スパム抑止（index 毎に最後の warn 文字列を記憶）。
fn warn_once(memo: &mut HashMap<usize, String>, index: usize, message: String) {
    if memo.get(&index) == Some(&message) {
        return;
    }
    log::warn!(target: LOG_TARGET, "skipped drawing mascot #{index} due to a problem: {message}");
    memo.insert(index, message);
}
