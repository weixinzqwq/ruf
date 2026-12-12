//! Read the owning Flash movie's idle reference without instantiating any AVM2 objects.
use super::{ClassBinding, registration};
use crate::avm2::{Class, QName};
use crate::character::Character;
use crate::library::Library;
use crate::string::AvmString;
use gc_arena::Mutation;
use std::collections::HashMap;
use swf::Twips;

#[derive(Default)]
pub(crate) struct BattleConfig {
    pub(super) idle: Option<(Twips, Twips, registration::Bounds)>,
    pub(super) last_frames: HashMap<u32, u32>,
}

impl BattleConfig {
    pub(crate) fn read<'gc>(
        class: Class<'gc>,
        library: &Library<'gc>,
        mc: &Mutation<'gc>,
        binding: &ClassBinding,
    ) -> Option<Self> {
        let id = binding.spine_key.strip_prefix("fight:")?;
        let face = binding.battle_face()?;
        let (movie, _) = class.library_symbol()?;
        let domain = library.library_for_movie(movie)?.try_avm2_domain()?;
        // Action bitmaps and the config may be in different parts of a split SWF.
        let symbol = |name: String| {
            let qname = QName::new(class.name().namespace(), AvmString::new_utf8(mc, name));
            let mut current = domain;
            loop {
                if let Some(sibling) = current.classes().get(qname).copied() {
                    let (owner, id) = sibling.library_symbol()?;
                    return library.library_for_movie(owner)?.character_by_id(id);
                }
                current = current.parent_domain()?;
            }
        };
        let Character::BinaryData(data) = symbol(format!("Pet{id}Config_{face}_MovieConfig"))? else {
            return None;
        };
        let bytes = data.to_vec();
        let movie = std::str::from_utf8(&bytes).ok()?;
        Some(Self::parse(movie, || {
            // Prefer the actual Bitmap when the first observed frame is already idle 0.
            if binding.frame_idx == Some(0) && binding.animation.ends_with("_1") {
                return None;
            }
            let Character::Bitmap(bitmap) = symbol(format!("pet{id}_{face}_1_0"))? else {
                return None;
            };
            let size = bitmap.compressed().size();
            if size.width > 4096 || size.height > 4096 {
                return None;
            }
            let image = bitmap.compressed().decode().ok()?.to_rgba();
            registration::bitmap_bounds(image.width(), image.data())
        }))
    }

    pub(super) fn parse(text: &str, idle_bounds: impl FnOnce() -> Option<registration::Bounds>) -> Self {
        let mut result = Self::default();
        let mut idle = None;
        for group in text.trim_start_matches('\u{feff}').split('#') {
            let Some((action, rows)) = group.split_once(':') else {
                continue;
            };
            let action = action.rsplit_once('$').map_or(action, |(_, id)| id);
            let Ok(action) = action.parse::<u32>() else {
                continue;
            };
            let rows = rows.trim_end_matches(';');
            if action == 1 {
                let mut first = rows.split(';').next().unwrap_or_default().split(',');
                let pixel = |s: &str| {
                    s.parse::<f64>().ok().filter(|p| p.is_finite()).map(Twips::from_pixels)
                };
                if first.next() == Some("0")
                    && let Some(x) = first.next().and_then(pixel)
                    && let Some(y) = first.next().and_then(pixel)
                {
                    idle = Some((x, y));
                }
            } else if matches!(action, 2 | 4 | 6) {
                // Repeated or sparse bitmap IDs cannot identify the playhead unambiguously.
                let frames = rows.split(';').try_fold(0u32, |expected, row| {
                    let index = row.split_once(',')?.0.parse::<u32>().ok()?;
                    (index == expected).then_some(expected + 1)
                });
                if let Some(frames) = frames.filter(|n| *n > 1) {
                    result.last_frames.insert(action, frames - 1);
                }
            }
        }
        result.idle = idle.and_then(|(x, y)| Some((x, y, idle_bounds()?)));
        result
    }

    pub(super) fn action_time(&self, binding: &ClassBinding, duration: f32) -> Option<f32> {
        let frame = binding.frame_idx?;
        let action = binding.animation.split_once('_')?.1.parse::<u32>().ok()?;
        let last = *self.last_frames.get(&action)?;
        (frame <= last).then(|| frame as f32 / last as f32 * duration)
    }
}
