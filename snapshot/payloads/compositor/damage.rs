//! Bounded output damage. Regions are disjoint after coalescing.
use super::{
    ImageRef, Pointer, SHOW_SHELL, Slot, SurfaceDamage,
    shell_role::ShellFrame,
    storage::Buffer,
    window::{Chrome, Rect, Snapshot},
};

// Each region costs a separate fenced transfer/flush pair. Keep command work
// bounded and use one full upload for fragmented or predominantly dirty frames.
const MAX_REGIONS: usize = 8;

pub(super) struct Damage {
    screen: Rect,
    regions: [Rect; MAX_REGIONS],
    used: usize,
}

impl Damage {
    pub fn new(screen: Rect) -> Self {
        Self {
            screen,
            regions: [Rect::new(0, 0, 0, 0); MAX_REGIONS],
            used: 0,
        }
    }

    pub fn full(&mut self) {
        self.regions[0] = self.screen;
        self.used = 1;
    }

    pub fn add(&mut self, area: Rect) {
        let mut area = area.intersection(self.screen);
        if area.empty() {
            return;
        }
        let mut index = 0;
        while index < self.used {
            let existing = self.regions[index];
            if area.intersection(existing).empty() {
                index += 1;
            } else {
                area = area.union(existing);
                self.used -= 1;
                self.regions[index] = self.regions[self.used];
                index = 0;
            }
        }
        if self.used == MAX_REGIONS {
            self.full();
            return;
        }
        self.regions[self.used] = area;
        self.used += 1;
    }

    pub fn regions(&self) -> &[Rect] {
        let regions = &self.regions[..self.used];
        let area = |r: &Rect| i64::from(r.w) * i64::from(r.h);
        if regions.iter().map(area).sum::<i64>() * 3 >= area(&self.screen) * 2 {
            core::slice::from_ref(&self.screen)
        } else {
            regions
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Layer {
    pub bounds: Rect,
    pub chrome: Option<Chrome>,
    rank: usize,
    active: bool,
    maximized: bool,
}

pub(super) struct Visual {
    pub pointer: Pointer,
    pub windows: Snapshot,
    pub layers: Buffer<Option<Layer>>,
    pub modal: bool,
    pub work_height: i32,
    pub shell: Option<ShellFrame>,
    pub preview: Option<super::hover::Preview>,
}

impl Visual {
    pub const fn new() -> Self {
        Self {
            pointer: Pointer {
                x: 0,
                y: 0,
                alternate: false,
            },
            windows: Snapshot::new(),
            layers: Buffer::new(),
            modal: false,
            work_height: 0,
            shell: None,
            preview: None,
        }
    }

    pub fn reserve(&mut self, capacity: usize) -> crate::desktop::Result<()> {
        self.windows.reserve(capacity)?;
        self.layers.reserve(capacity)
    }

    pub fn capture(&mut self, pointer: Pointer, images: &[Option<ImageRef>], slots: &[Slot]) {
        self.pointer = pointer;
        self.layers.clear();
        for (i, image) in images.iter().enumerate() {
            let layer = image.as_ref().and_then(|image| {
                let image = image.info();
                let managed = slots[i].peer.as_ref().is_some_and(|peer| peer.managed);
                (!SHOW_SHELL || !managed).then(|| {
                    let height = image.height as i32;
                    let y = (i / 3).saturating_mul(140).saturating_add(24);
                    Layer {
                        bounds: Rect::new(
                            24 + (i % 3) as i32 * 180,
                            y.min((i32::MAX - height) as usize) as i32,
                            image.width as i32,
                            height,
                        ),
                        chrome: None,
                        rank: i,
                        active: false,
                        maximized: false,
                    }
                })
            });
            self.layers.push(layer);
        }
        if SHOW_SHELL {
            for (rank, (i, chrome, maximized)) in self.windows.visible().enumerate() {
                self.layers[i] = Some(Layer {
                    bounds: chrome.bounds,
                    chrome: Some(*chrome),
                    rank,
                    active: self.windows.active == Some(i),
                    maximized,
                });
            }
        }
    }

    pub fn damage(
        &self,
        screen: Rect,
        previous: Option<&Self>,
        updates: &[SurfaceDamage],
    ) -> Damage {
        let mut damage = Damage::new(screen);
        let Some(previous) = previous else {
            damage.full();
            return damage;
        };
        if self.modal != previous.modal {
            damage.full();
            return damage;
        }
        let old = previous.shell.as_ref();
        let new = self.shell.as_ref();
        let shell_changed = old.map(|f| f.sequence) != new.map(|f| f.sequence);
        if shell_changed {
            let wallpaper_changed = match (
                old.and_then(|frame| frame.wallpaper.as_ref()),
                new.and_then(|frame| frame.wallpaper.as_ref()),
            ) {
                (Some(old), Some(new)) => !old.same_storage(new),
                (None, None) => false,
                _ => true,
            };
            if self.modal
                || wallpaper_changed
                || old.map(|f| f.background) != new.map(|f| f.background)
                || old.map(|f| f.panel) != new.map(|f| f.panel)
            {
                damage.full();
                return damage;
            }
            for frame in [old, new].into_iter().flatten() {
                damage.add(frame.panel);
                damage.add(frame.popup);
            }
        }
        if self.pointer != previous.pointer {
            for pointer in [self.pointer, previous.pointer] {
                damage.add(super::paint::pointer_bounds(pointer.x, pointer.y));
            }
        }
        if self.modal {
            return damage;
        }
        let task_top = self.work_height;
        let work = Rect::new(0, 0, screen.w, task_top);
        for (index, &update) in updates.iter().enumerate() {
            let before = previous.layers.get(index).copied().flatten();
            let after = self.layers[index];
            if before != after {
                for layer in [before, after].into_iter().flatten() {
                    damage.add(layer.bounds.intersection(work));
                }
            }
            if let Some(layer) = after {
                let content = if layer.chrome.is_some() {
                    layer.bounds.content()
                } else {
                    layer.bounds
                };
                if let Some(area) = update.output(content) {
                    damage.add(area.intersection(work));
                }
            }
        }
        if SHOW_SHELL {
            let before = &previous.windows;
            let after = &self.windows;
            if previous.preview != self.preview {
                for preview in [previous.preview, self.preview].into_iter().flatten() {
                    damage.add(preview.bounds(screen.w, task_top));
                }
            } else if let Some(preview) = self.preview {
                let index = preview.index;
                if updates[index] != SurfaceDamage::None
                    || before.switch_chrome(index) != after.switch_chrome(index)
                {
                    damage.add(preview.bounds(screen.w, task_top));
                }
            }
            let before_layout = before.switch_layout(screen.w, task_top);
            let after_layout = after.switch_layout(screen.w, task_top);
            let order_changed = *before.switch_order != *after.switch_order;
            if order_changed || before.switch_selected != after.switch_selected {
                for layout in [before_layout.as_ref(), after_layout.as_ref()]
                    .into_iter()
                    .flatten()
                {
                    damage.add(layout.bounds);
                }
            } else if let Some(layout) = after_layout {
                for at in layout.first..layout.end {
                    let index = after.switch_order[at];
                    if !matches!(updates[index], SurfaceDamage::None)
                        || before.switch_chrome(index) != after.switch_chrome(index)
                    {
                        damage.add(layout.card(at));
                    }
                }
            }
        }
        damage
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entering_and_leaving_security_redraws_the_entire_screen() {
        let screen = Rect::new(0, 0, 800, 600);
        let desktop = Visual::new();
        let mut security = Visual::new();
        security.modal = true;
        assert_eq!(
            security.damage(screen, Some(&desktop), &[]).regions(),
            &[screen]
        );
        assert_eq!(
            desktop.damage(screen, Some(&security), &[]).regions(),
            &[screen]
        );
        assert!(
            security
                .damage(screen, Some(&security), &[])
                .regions()
                .is_empty()
        );
    }

    #[test]
    fn clips_and_coalesces_overlapping_output() {
        let screen = Rect::new(0, 0, 100, 100);
        let mut damage = Damage::new(screen);
        damage.add(Rect::new(-10, -5, 25, 20));
        damage.add(Rect::new(12, 10, 8, 20));
        damage.add(Rect::new(100, 2, 4, 9));
        damage.add(Rect::new(85, 87, 30, 40));
        assert_eq!(
            damage.regions(),
            &[Rect::new(0, 0, 20, 30), Rect::new(85, 87, 15, 13)]
        );
    }

    #[test]
    fn falls_back_for_fragmented_or_large_damage() {
        let screen = Rect::new(0, 0, 100, 100);
        let mut damage = Damage::new(screen);
        damage.add(Rect::new(5, 0, 80, 90));
        assert_eq!(damage.regions(), &[screen]);

        let mut damage = Damage::new(screen);
        for i in 0..=MAX_REGIONS {
            damage.add(Rect::new(i as i32 * 4, 0, 1, 1));
        }
        assert_eq!(damage.regions(), &[screen]);
    }
}
