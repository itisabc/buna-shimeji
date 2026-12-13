use super::{table_for, Manager, LOG_TARGET};
use crate::app::environment::SpawnRequest;
use crate::mascot::{Mascot, Rng};
use crate::tint::{Palette, PaletteColor, StartPhase, TintMode, TintStyle};
use std::collections::HashMap;

fn draw_allowed_color<'a>(palette: &'a Palette, rng: &mut dyn Rng) -> Option<&'a PaletteColor> {
    let population: Vec<&PaletteColor> = palette.allowed_colors().collect();
    if population.is_empty() {
        return None;
    }
    let index = (rng.unit() * population.len() as f64) as usize;
    Some(population[index])
}

fn apply_tint(mascot: &mut Mascot, declared: TintStyle, rng: &mut dyn Rng) {
    let hue = match declared.mode {
        TintMode::Off => 0.0,
        TintMode::Fixed(hue) => hue,
        _ => match declared.start {
            StartPhase::Fixed(hue) => hue,
            StartPhase::Random => (rng.unit() * 360.0) as f32,
        },
    };
    mascot.set_tint_style(declared, hue);
}

impl Manager {
    pub fn request_spawn(&mut self, image_set_name: &str) {
        let look_right = self.rng.unit() < 0.5;
        self.environment_view()
            .queue_spawn_next(image_set_name, (-4000, -4000), look_right);
    }

    pub fn request_spawn_random(&mut self, image_sets: &[String]) {
        if image_sets.is_empty() {
            log::warn!(target: LOG_TARGET, "ignoring spawn request: no image sets are available");
            return;
        }
        let index = (self.rng.unit() * image_sets.len() as f64) as usize;
        self.request_spawn(&image_sets[index]);
    }

    /// メニューで選んだ色は、次の tick までに Reload があっても保持する。
    pub fn request_spawn_colored(&mut self, image_set_name: &str, color_id: &str) {
        let Some(color) = self.palette_color(image_set_name, color_id) else {
            log::warn!(target: LOG_TARGET,
                "ignoring coloured spawn for `{image_set_name}`: unknown colour id `{color_id}`"
            );
            return;
        };
        let look_right = self.rng.unit() < 0.5;
        self.environment_view().queue_spawn_next_colored(
            image_set_name,
            (-4000, -4000),
            look_right,
            color,
        );
    }

    fn palette_color(&self, image_set_name: &str, color_id: &str) -> Option<PaletteColor> {
        let palette = self.set_palettes.get(image_set_name)?;
        let index = palette.index_of_id(color_id)?;
        palette.get(index).cloned()
    }

    pub fn palettes(&self) -> &HashMap<String, Palette> {
        &self.set_palettes
    }

    pub fn color_capable_sets(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .set_palettes
            .iter()
            .filter(|(_, palette)| !palette.is_empty())
            .map(|(name, _)| name.clone())
            .collect();
        names.sort();
        names
    }

    pub(super) fn reset_tint(&mut self, index: usize) {
        let mascot = &mut self.mascots[index];
        let style = self
            .set_tints
            .get(mascot.image_set_name())
            .copied()
            .unwrap_or_default();
        apply_tint(mascot, style, self.rng.as_mut());
    }

    fn spawn_style(&mut self, set: &str, color: Option<PaletteColor>) -> TintStyle {
        let declared = self.set_tints.get(set).copied().unwrap_or_default();
        if let Some(color) = color {
            return declared.with_color(&color);
        }
        let Some(palette) = self.set_palettes.get(set).filter(|p| !p.is_empty()) else {
            return TintStyle::default();
        };
        if declared.mode != TintMode::Random {
            return declared;
        }
        match draw_allowed_color(palette, self.rng.as_mut()) {
            Some(color) => declared.with_color(color),
            None => {
                log::warn!(target: LOG_TARGET, "no allowed colour to draw for `{set}`: spawning without a colour");
                TintStyle::default()
            }
        }
    }

    pub(super) fn spawn(&mut self, request: SpawnRequest) {
        let resolved = match self.resolver.as_mut() {
            Some(resolver) => resolver(&request.image_set_name),
            None => {
                log::warn!(target: LOG_TARGET, "skipping spawn: image set resolver is not configured");
                None
            }
        };
        let Some(image_set) = resolved else {
            log::warn!(target: LOG_TARGET,
                "skipping spawn: could not resolve image set `{}`",
                request.image_set_name
            );
            return;
        };

        let style = self.spawn_style(&request.image_set_name, request.tint);
        let mut mascot = Mascot::new(request.image_set_name, image_set, request.anchor);
        mascot.set_look_right(request.look_right);
        apply_tint(&mut mascot, style, self.rng.as_mut());
        let env = &self.environment;
        let table = table_for(&self.set_tables, &self.table, mascot.image_set_name());
        let factory = self.factory.as_mut();
        let rng = self.rng.as_mut();
        let built = match &request.behavior_name {
            None => table.build_next_behavior(None, &mut mascot, env, factory, rng),
            Some(name) => table.build_behavior(name, &mut mascot, env, factory, rng),
        };
        match built {
            Ok(runner) => {
                if let Err(err) = mascot.set_behavior(Some(runner), env, table, factory, rng) {
                    log::error!(target: LOG_TARGET, "failed to initialize behavior of spawned mascot: {err}");
                } else {
                    self.mascots.push(mascot);
                }
            }
            Err(err) => {
                log::error!(target: LOG_TARGET,
                    "failed to build behavior `{}` of spawned mascot: {err}",
                    request.behavior_name.as_deref().unwrap_or("(null)")
                );
            }
        }
    }
}
