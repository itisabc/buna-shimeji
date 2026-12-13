use super::behavior_resolver::ChangeError;
use super::Manager;
use crate::mascot::{AffordanceArrival, AffordanceScanEntry, Mascot, TransformRequest};

impl Manager {
    // 放送が無い場合は各個体の文字列複製を省く。
    pub(super) fn scan_snapshot(mascots: &[Mascot]) -> Vec<AffordanceScanEntry> {
        if !mascots
            .iter()
            .any(|mascot| !mascot.affordances().is_empty())
        {
            return Vec::new();
        }
        mascots
            .iter()
            .enumerate()
            .map(|(index, mascot)| AffordanceScanEntry {
                index,
                anchor: mascot.anchor(),
                affordances: mascot.affordances().to_vec(),
            })
            .collect()
    }

    pub(super) fn apply_pending_actions(&mut self) {
        // 行動の切替中に発生した新しい要求を同じ走査で消費しない。
        let arrivals: Vec<_> = self
            .mascots
            .iter_mut()
            .enumerate()
            .filter_map(|(i, m)| m.take_affordance_arrival().map(|arrival| (i, arrival)))
            .collect();
        for (index, arrival) in arrivals {
            self.apply_affordance_arrival(index, arrival);
        }
        let transforms: Vec<_> = self
            .mascots
            .iter_mut()
            .enumerate()
            .filter_map(|(i, m)| m.take_transform_request().map(|request| (i, request)))
            .collect();
        for (index, request) in transforms {
            self.apply_transform(index, request);
        }
    }

    // メニュー操作と異なり、個体間の要求が失敗しても個体を消さない。
    fn try_transition(&mut self, index: usize, name: &str, source: &str) -> bool {
        match self.change_behavior(index, name) {
            Ok(()) => return true,
            Err(ChangeError::Build(err)) => log::error!(
                r#"{source}: failed to build behavior "{name}" for mascot #{index}: {err}"#
            ),
            Err(ChangeError::Set(err)) => log::error!(
                r#"{source}: failed to set behavior "{name}" for mascot #{index}: {err}"#
            ),
        }
        false
    }

    fn apply_affordance_arrival(&mut self, index: usize, arrival: AffordanceArrival) {
        if !self.try_transition(index, &arrival.behavior, "scan arrival") {
            return;
        }
        let Some(target) = arrival.target_index.filter(|&i| i < self.mascots.len()) else {
            return;
        };
        if let Some(name) = &arrival.target_behavior {
            if !self.try_transition(target, name, "scan arrival") {
                return;
            }
        }
        let mine = self.mascots[index].look_right();
        if arrival.flip_look && self.mascots[target].look_right() == mine {
            self.mascots[target].set_look_right(!mine);
        }
    }

    fn apply_transform(&mut self, index: usize, request: TransformRequest) {
        let mascot = &mut self.mascots[index];
        let target = request.image_set;
        let own_set = mascot.image_set_name();
        if !target.is_empty() && target != own_set {
            match self.resolver.as_mut().and_then(|resolve| resolve(&target)) {
                Some(images) => mascot.rebind_image_set(target, images),
                None => log::warn!(
                    "transform: could not resolve image set `{target}` for mascot #{index}; keeping `{own_set}`"
                ),
            }
        }
        self.reset_tint(index);
        self.try_transition(index, &request.behavior, "transform");
    }
}
