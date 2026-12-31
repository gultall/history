//! Preview jobs belong to the window. Switching tabs cancels the old demand
//! without waiting for a decoder. The live viewport is the only pending queue.
use super::{Buffer, Job, Output, Result, Task, Thumb, Window, append, bytes, icons, model, p};
use crate::thumbnail::{Mode, Policy, Preview, Request, Saved};

const RETAINED: usize = 24;

struct Active {
    // Keep the source pinned throughout validation, including cancellation.
    prior: Option<Saved>,
    job: Job,
    index: Option<usize>,
}
pub(super) struct Pool {
    pub policy: Policy,
    limit: usize,
    active: [Option<Active>; 4],
    ready: Buffer<(usize, Option<Saved>)>,
    recent: Buffer<Saved>,
    trim: Option<usize>,
    cleaning: Option<Job>,
    cleared: bool,
}

fn workers(cpus: u64) -> usize {
    match cpus {
        0..=3 => 1,
        4..=7 => 2,
        _ => 4,
    }
}

impl Pool {
    pub fn new(policy: Policy) -> Self {
        #[cfg(not(test))]
        let cpus = {
            let mut n = 1;
            let _ = crate::system_report::read(b"/sys/cpu/summary", |k, v| {
                if k == b"online_cpus" {
                    n = v.number().unwrap_or(1)
                }
                Ok(())
            });
            n
        };
        #[cfg(test)]
        let cpus = 4;
        Self {
            policy,
            limit: workers(cpus),
            active: Default::default(),
            ready: Buffer::new(),
            recent: Buffer::new(),
            trim: None,
            cleaning: None,
            cleared: false,
        }
    }
    fn retire(&mut self, index: usize) {
        if let (_, Some(saved)) = self.ready.swap_remove(index)
            && saved.identity().is_some()
        {
            let _ = append(&mut self.recent, saved);
        }
    }

    fn admit(&mut self, mut saved: Saved) -> Saved {
        if saved.identity().is_some() {
            let pinned = self
                .ready
                .iter()
                .filter_map(|(_, item)| item.as_ref()?.identity())
                .count();
            if pinned >= RETAINED {
                saved.unpin();
            } else if self.recent.len() + pinned >= RETAINED {
                self.recent.rotate_left(1);
                self.recent.pop();
            }
        }
        saved
    }

    pub fn reset(&mut self) {
        self.cleared = false;
        while !self.ready.is_empty() {
            self.retire(self.ready.len() - 1);
        }
        for slot in self.active.iter_mut().flatten() {
            slot.job.cancel();
            slot.index = None;
        }
    }
    pub fn apply(&mut self, policy: Policy) {
        if self.policy != policy {
            self.reset();
            self.recent.clear();
            if policy.cache_mib < self.policy.cache_mib {
                self.trim = Some(self.trim.unwrap_or(usize::MAX).min(policy.slots()));
            }
            self.policy = policy;
        }
    }
    pub fn clear(&mut self) {
        self.reset();
        self.recent.clear();
        self.cleared = true;
        self.trim = Some(0);
    }
    pub fn get(&self, index: usize) -> Option<&Thumb> {
        self.ready
            .iter()
            .find(|x| x.0 == index)?
            .1
            .as_ref()?
            .icon
            .as_ref()
    }
}

impl Window {
    pub(super) fn mime_icon(&self, index: usize) -> Option<&Thumb> {
        if self.page.listing.rows[index].kind != p::FS_FILE_KIND {
            return None;
        }
        let db = self.page.registry.as_ref()?.as_ref().ok()?;
        let id = icons::artwork(Some(db), self.page.listing.name(index))?;
        self.page
            .global_icons
            .iter()
            .find(|icon| icon.id.as_ref() == id)?
            .thumbnail
            .as_ref()
    }

    pub(super) fn collect_previews(&mut self) -> Result<()> {
        // Retain pinned results when they scroll out of view.
        let mut i = 0;
        while i < self.previews.ready.len() {
            if self.visible_icon(self.previews.ready[i].0) {
                i += 1;
            } else {
                self.previews.retire(i);
            }
        }
        for i in 0..self.previews.active.len() {
            let Some(mut slot) = self.previews.active[i].take() else {
                continue;
            };
            if slot.index.is_some_and(|index| !self.visible_icon(index)) {
                slot.job.cancel();
                slot.index = None;
            }
            match slot.job.take() {
                None => self.previews.active[i] = Some(slot),
                Some(output) => {
                    if let Some(index) = slot.index {
                        let image = match output {
                            Ok(Output::Preview(Preview::Reused)) => {
                                slot.prior.take().map(|s| self.previews.admit(s))
                            }
                            Ok(Output::Preview(Preview::Fresh(saved))) => {
                                Some(self.previews.admit(saved))
                            }
                            _ => None,
                        };
                        append(&mut self.previews.ready, (index, image))?;
                        self.dirty = true;
                    }
                }
            }
        }
        if let Some(job) = &mut self.previews.cleaning {
            let Some(done) = job.take() else {
                return Ok(());
            };
            self.previews.cleaning = None;
            if let Err(e) = done {
                self.error = Some(e);
            }
        }
        if let Some(slots) = self.previews.trim {
            if self.previews.active.iter().any(Option::is_some) {
                return Ok(());
            }
            self.previews.cleaning = Some(Job::start(
                Task::ClearCache(bytes(&[&self.home])?, slots),
                self.wake,
            )?);
            self.previews.trim = None;
            return Ok(());
        }
        let mut policy = self.previews.policy;
        // Keep the disk empty after an explicit Clear until the next listing.
        if self.previews.cleared {
            policy.cache_mib = 0;
        }
        if self.page.work.is_some() || policy.mode == Mode::Never || self.page.trash.is_some() {
            return Ok(());
        }
        let Some(Ok(db)) = self.page.registry.as_ref() else {
            return Ok(());
        };
        // Limit concurrent encoded inputs to 64 MiB per File Manager process.
        let limit = self.previews.limit.min(64 / policy.max_mib);
        let mut free = limit.saturating_sub(self.previews.active.iter().flatten().count());
        if free == 0 {
            return Ok(());
        }
        let range = if self.page.layout.enabled {
            0..self.page.listing.rows.len()
        } else {
            self.page.top
                ..(self.page.top + super::view::rows(self.size, false))
                    .min(self.page.listing.rows.len())
        };
        for index in range {
            let row = &self.page.listing.rows[index];
            let Some(inode) = row.inode else { continue };
            if row.kind != p::FS_FILE_KIND
                || !self.visible_icon(index)
                || self.previews.ready.iter().any(|r| r.0 == index)
                || self
                    .previews
                    .active
                    .iter()
                    .flatten()
                    .any(|a| a.index == Some(index))
            {
                continue;
            }
            let name = self.page.listing.name(index);
            let Some(kind) = crate::file_actions::extension(name).and_then(|ext| db.classify(ext))
            else {
                continue;
            };
            let jpeg = match kind.mime.as_ref() {
                b"image/jpeg" => true,
                b"image/png" => false,
                _ => continue,
            };
            let prior = self
                .previews
                .recent
                .iter()
                .position(|s| s.candidate(inode, jpeg))
                .map(|i| self.previews.recent.swap_remove(i));
            let req = Request {
                prior: prior.as_ref().and_then(Saved::identity),
                path: model::child(self.directory(), name)?,
                home: bytes(&[&self.home])?,
                inode,
                jpeg,
                policy,
            };
            let job = Job::start(Task::Preview(req), self.wake)?;
            let slot = self
                .previews
                .active
                .iter_mut()
                .find(|a| a.is_none())
                .unwrap();
            *slot = Some(Active {
                prior,
                job,
                index: Some(index),
            });
            free -= 1;
            if free == 0 {
                break;
            }
        }
        Ok(())
    }
}

#[test]
fn cpu_tiers_bound_parallel_work() {
    assert_eq!([1, 3, 4, 7, 8, 64].map(workers), [1, 1, 2, 2, 4, 4]);
}
