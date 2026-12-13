use super::{motion::MotionFrame, ImageState, Mascot, Rect};
use crate::render::imageset::ImageSet;
use crate::tint::{hsl_to_rgb, TintMode, TintStyle};
use std::sync::Arc;

pub(super) struct Appearance {
    image_set_name: String,
    image_set: Arc<ImageSet>,
    image_set_changed: bool,
    needs_repaint: bool,
    image: Option<ImageState>,
    motion: MotionFrame,
    previous: Option<ImageState>,
    tint: TintStyle,
    tint_hue: f32,
}

impl Appearance {
    pub(super) fn new(name: String, image_set: Arc<ImageSet>) -> Self {
        Self {
            image_set_name: name,
            image_set,
            image_set_changed: false,
            needs_repaint: true,
            image: None,
            motion: MotionFrame::default(),
            previous: None,
            tint: TintStyle::default(),
            tint_hue: 0.0,
        }
    }
}

impl Mascot {
    pub(super) fn advance_tint(&mut self) {
        let state = &mut self.appearance;
        if state.tint.rotate != 0.0 {
            state.tint_hue =
                (state.tint_hue + state.tint.rotate * super::TICK_SECONDS).rem_euclid(360.0);
            state.needs_repaint = true;
        }
    }

    pub fn image(&self) -> Option<&ImageState> {
        self.appearance.image.as_ref()
    }

    pub fn motion(&self) -> MotionFrame {
        self.appearance.motion
    }

    pub(super) fn set_motion(&mut self, motion: MotionFrame) {
        self.appearance.needs_repaint |= self.appearance.motion != motion;
        self.appearance.motion = motion;
    }

    pub fn set_look_right(&mut self, look_right: bool) {
        if self.look_right == look_right {
            return;
        }
        self.look_right = look_right;
        if let Some(image) = self
            .appearance
            .image
            .as_mut()
            .or(self.appearance.previous.as_mut())
        {
            image.center.0 = image.width as i32 - image.center.0;
        }
        self.appearance.needs_repaint = true;
    }

    /// 左右反転を適用した後のアンカー。
    pub fn image_anchor(&self) -> Option<(i32, i32)> {
        self.image().map(|state| state.center)
    }

    pub fn set_image(&mut self, image: Option<ImageState>) {
        let state = &mut self.appearance;
        if state.image == image {
            return;
        }
        // フレームが無い間だけ、境界判定に直前の画像が必要になる。
        state.previous = if image.is_none() {
            state.image.take()
        } else {
            None
        };
        state.image = image;
        state.needs_repaint = true;
    }

    pub fn get_bounds(&self) -> Option<Rect> {
        let state = self.image().or(self.appearance.previous.as_ref())?;
        let left = self.anchor.0 - state.center.0;
        let top = self.anchor.1 - state.center.1;
        Some(Rect {
            left,
            top,
            right: left + state.width as i32,
            bottom: top + state.height as i32,
        })
    }

    pub fn needs_repaint(&self) -> bool {
        self.appearance.needs_repaint
    }

    pub fn clear_needs_repaint(&mut self) {
        self.appearance.needs_repaint = false;
    }

    pub fn set_needs_repaint(&mut self, needs_repaint: bool) {
        self.appearance.needs_repaint = needs_repaint;
    }

    pub fn set_tint_style(&mut self, tint: TintStyle, start_hue: f32) {
        let hue = start_hue.rem_euclid(360.0);
        self.appearance.needs_repaint |=
            self.appearance.tint != tint || self.appearance.tint_hue != hue;
        self.appearance.tint_hue = hue;
        self.appearance.tint = tint;
    }

    pub fn tint_hue(&self) -> f32 {
        self.appearance.tint_hue
    }

    pub fn tint_rgb(&self) -> Option<[u8; 3]> {
        match self.appearance.tint.mode {
            TintMode::Off => None,
            _ => Some(hsl_to_rgb(
                self.appearance.tint_hue,
                self.appearance.tint.sat,
                self.appearance.tint.lum,
            )),
        }
    }

    pub fn tint_glow(&self) -> u8 {
        self.appearance.tint.glow_alpha()
    }

    pub fn image_set_name(&self) -> &str {
        &self.appearance.image_set_name
    }

    /// 同名のポーズでも画像セットが変わったら再描画する。
    pub fn rebind_image_set(
        &mut self,
        image_set_name: impl Into<String>,
        image_set: Arc<ImageSet>,
    ) {
        self.appearance.image_set_changed |= !Arc::ptr_eq(&self.appearance.image_set, &image_set);
        self.appearance.image_set_name = image_set_name.into();
        self.appearance.image_set = image_set;
    }

    pub fn take_image_set_changed(&mut self) -> bool {
        std::mem::take(&mut self.appearance.image_set_changed)
    }

    pub fn image_set(&self) -> &ImageSet {
        &self.appearance.image_set
    }

    pub fn image_set_arc(&self) -> Arc<ImageSet> {
        Arc::clone(&self.appearance.image_set)
    }

    pub fn scale(&self) -> f64 {
        self.appearance.image_set.scale
    }
}
