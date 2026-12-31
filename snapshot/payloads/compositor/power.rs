//! The compositor lends the foreground window access to its leased panel.
//! ACPI owns physical blanking. The compositor owns the session lock policy.
use super::{DISPLAY, REPAINT, SCENE, lock_preempts_authorization, status};
use core::sync::atomic::Ordering;
use gultall_settings::power_preferences::{Preferences, remember};
use gultall_syscall as p;

pub(super) fn preview(window: usize, level: u64) -> Result<(), i64> {
    SCENE.with(|s| {
        if !s.can_lock
            || s.handing_off
            || s.shell_role.keyboard_captured()
            || !s.windows.is_active(window)
        {
            return Err(-13);
        }
        status(p::graphics_panel_brightness(
            DISPLAY.load(Ordering::Acquire),
            level,
        ))
        .map(drop)
    })
}

pub(super) struct Session {
    options: Preferences,
    files: gultall_settings::FileChanges<1>,
    sign_in: Option<u64>,
    remembered: Option<u64>,
    panel_absent: bool,
}

impl Session {
    pub(super) fn new(home: &[u8]) -> Self {
        let options = Preferences::load(home).unwrap_or_default();
        Self {
            options,
            files: gultall_settings::FileChanges::new(),
            sign_in: options.fixed.or(options.last),
            remembered: options.last,
            panel_absent: false,
        }
    }

    pub(super) fn poll(&mut self, home: &[u8]) {
        if let Ok(Some(options)) = Preferences::refresh(home, &mut self.files) {
            self.options = options;
            SCENE.with(|s| {
                s.lock_on_lid_close = options.lock_on_close;
                s.saver = options.saver;
            });
        }
        if self.panel_absent {
            return;
        }
        let generation = SCENE.with(|s| s.lock_generation);
        let (brightness, closes) = match crate::panel_status::read() {
            Ok(Some(sample)) => sample,
            Ok(None) => {
                self.panel_absent = true;
                return;
            }
            Err(_) => return,
        };
        let display = DISPLAY.load(Ordering::Acquire);
        // Check the lease latch as well as the physical sequence. The latch
        // survives a close and reopen between samples. The sequence also covers
        // a close while an authorization greeter owns the display.
        let pending = p::graphics_panel_lid_lock(display, self.options.lock_on_close) == 1;
        let (signal, preempt) = SCENE.with(|s| s.observe_lid_sample(generation, pending, closes));
        if signal {
            REPAINT.signal();
        }
        if preempt && lock_preempts_authorization().is_err() {
            super::stop(b"compositor: lid lock handoff failed\n");
        }
        if let Some(level) = self.sign_in {
            if p::graphics_panel_brightness(display, level) == 0 {
                self.sign_in = None;
            }
            // The snapshot preceded the write. Never save the previous
            // session's setting as this account's remembered brightness.
            return;
        }
        if self.remembered != Some(brightness) && remember(home, brightness).is_ok() {
            self.remembered = Some(brightness);
        }
    }
}
