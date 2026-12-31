//! Firmware scanout panel discovery and backlight control.
#[cfg(not(feature = "qualification"))]
mod amd_handoff;
mod policy;
use crate::{pci, sync::Lock};
use policy::State;
#[cfg(not(feature = "qualification"))]
use {crate::memory, gultall_core::Error};

#[cfg(not(feature = "qualification"))]
const PCH_PPS: u64 = 0xc7200;
#[cfg(not(feature = "qualification"))]
const PANEL_ON: u32 = 1 << 31;
#[cfg(not(feature = "qualification"))]
const BACKLIGHT_ON: u32 = 1 << 2;
#[cfg(not(feature = "qualification"))]
const PWM: u64 = 0xc8250;
#[cfg(not(feature = "qualification"))]
const PWM_ON: u32 = 1 << 31;
#[cfg(not(feature = "qualification"))]
const PWM_INVERTED: u32 = 1 << 29;
const PWM_FREQUENCY: u64 = 4;
const PWM_DUTY: u64 = 8;
#[cfg(all(feature = "m44c-attribution", not(feature = "qualification")))]
const DG2_ENERGY_UNIT: u64 = 0x145938;

struct Panel {
    backend: Backend,
    range: Range,
    state: State,
    #[cfg(feature = "m44c-attribution")]
    energy: Option<(pci::Function, pci::Region)>,
}

#[cfg_attr(feature = "qualification", allow(dead_code))]
enum Backend {
    Mmio {
        registers: pci::Region,
        control: u32,
    },
    #[cfg(feature = "m44b-panel-tests")]
    Simulated(core::sync::atomic::AtomicU32),
}

#[derive(Clone, Copy)]
struct Range {
    period: u32,
    inverted: bool,
}

impl Range {
    fn duty(self, level: u32) -> u32 {
        if self.inverted {
            self.period - level
        } else {
            level
        }
    }
}

static PANEL: Lock<Option<Panel>> = Lock::new(None);

#[cfg(not(feature = "qualification"))]
fn registers(bar: u64, offset: u64, len: u64) -> Result<pci::Region, Error> {
    let start = bar.checked_add(offset).ok_or(Error::Invalid)?;
    Ok(pci::Region {
        base: memory::device_map(start, len)?,
        len,
    })
}

/// Map the PWM and panel-state registers before the scheduler publishes the
/// boot mappings. The supported platform supplies DG2's assigned 64-bit BAR0.
#[cfg(not(feature = "qualification"))]
pub(crate) fn discover() {
    amd_handoff::report();
    match probe() {
        Ok(panel) => {
            crate::klog::public!(
                "DG2 backlight: PWM period={} inverted={}",
                panel.range.period,
                panel.range.inverted
            );
            *PANEL.lock() = Some(panel);
        }
        Err(error) => {
            #[cfg(feature = "m44b-panel-tests")]
            {
                let mut state = State::new(800, 400);
                let _ = state.lid(true, Some(400));
                *PANEL.lock() = Some(Panel {
                    backend: Backend::Simulated(core::sync::atomic::AtomicU32::new(400)),
                    range: Range {
                        period: 800,
                        inverted: false,
                    },
                    state,
                    #[cfg(feature = "m44c-attribution")]
                    energy: None,
                });
                crate::klog::public!("DG2 backlight: M44b simulated panel active");
                let _ = error;
            }
            #[cfg(not(feature = "m44b-panel-tests"))]
            crate::klog::public!("DG2 backlight probe unavailable: {error:?}");
        }
    }
}

#[cfg(not(feature = "qualification"))]
fn probe() -> Result<Panel, Error> {
    let mut gpus = pci::functions().filter(|function| {
        function.read(0) == 0x56b0_8086
            && function.read(8) >> 8 == 0x030000
            && function.word(0x2c) == 0x17aa
    });
    let gpu = gpus.next().ok_or(Error::Unsupported)?;
    if gpus.next().is_some() || gpu.word(4) & 2 == 0 || gpu.read(0x10) & 7 != 4 {
        return Err(Error::Unsupported);
    }
    // Avoid sizing or disabling the BAR of a GPU currently scanning out GOP.
    let bar = u64::from(gpu.read(0x14)) << 32 | u64::from(gpu.read(0x10) & !15);
    if bar == 0 || !bar.is_multiple_of(gultall_core::PAGE) {
        return Err(Error::Invalid);
    }
    let pps = registers(bar, PCH_PPS, 8)?;
    let pwm = registers(bar, PWM, 12)?;
    let control = pwm.r32(0);
    let period = pwm.r32(PWM_FREQUENCY);
    let duty = pwm.r32(PWM_DUTY);
    if pps.r32(0) & PANEL_ON == 0
        || pps.r32(4) & BACKLIGHT_ON == 0
        || control == u32::MAX
        || control & PWM_ON == 0
        || period == 0
        || period == u32::MAX
        || duty > period
    {
        return Err(Error::Unsupported);
    }
    let range = Range {
        period,
        inverted: control & PWM_INVERTED != 0,
    };
    let selected = range.duty(duty);
    if selected == 0 {
        return Err(Error::Unsupported);
    }
    Ok(Panel {
        backend: Backend::Mmio {
            registers: pwm,
            control,
        },
        range,
        state: State::new(period, selected),
        #[cfg(feature = "m44c-attribution")]
        energy: registers(bar, DG2_ENERGY_UNIT, 8)
            .ok()
            .map(|region| (gpu, region)),
    })
}

/// Sample the PCU energy registers only on the adopted firmware GPU while
/// its PCI function is in D0 and still decodes its boot MMIO aperture.
#[cfg(feature = "m44c-attribution")]
pub(crate) fn dg2_energy(gpu: pci::Function) -> Option<(u8, u32)> {
    let panel = PANEL.lock();
    let (owner, region) = panel.as_ref()?.energy?;
    if owner.0 != gpu.0 || gpu.word(4) & 2 == 0 {
        return None;
    }
    let unit = region.r32(0);
    let energy = region.r32(4);
    (unit != 0 && unit != u32::MAX && energy != u32::MAX)
        .then_some((((unit >> 8) & 0x1f) as u8, energy))
}

impl Panel {
    fn level(&self) -> Option<u32> {
        let duty = match &self.backend {
            Backend::Mmio { registers, control } => {
                if registers.r32(0) != *control || registers.r32(PWM_FREQUENCY) != self.range.period
                {
                    return None;
                }
                registers.r32(PWM_DUTY)
            }
            #[cfg(feature = "m44b-panel-tests")]
            Backend::Simulated(duty) => duty.load(core::sync::atomic::Ordering::Acquire),
        };
        (duty <= self.range.period).then(|| self.range.duty(duty))
    }

    fn apply(&self, level: u32) {
        let duty = self.range.duty(level);
        match &self.backend {
            Backend::Mmio { registers, .. } => {
                registers.w32(PWM_DUTY, duty);
                // Flush the posted write before releasing ownership.
                registers.r32(PWM_DUTY);
            }
            #[cfg(feature = "m44b-panel-tests")]
            Backend::Simulated(cell) => {
                cell.store(duty, core::sync::atomic::Ordering::Release);
            }
        }
    }
}

pub(crate) fn available() -> bool {
    PANEL.lock().is_some()
}

/// Read the selected brightness and the physical lid close sequence together.
pub(crate) fn snapshot() -> Option<(u64, u64)> {
    let state = PANEL.lock();
    let panel = state.as_ref()?;
    Some((panel.state.brightness(), panel.state.close_sequence()))
}

/// Preview or apply a sign-in setting. The caller holds display lease admission.
pub(crate) fn select(level: u64) -> Result<u64, i64> {
    if !(1..=10_000).contains(&level) {
        return Err(-22);
    }
    let mut state = PANEL.lock();
    let panel = state.as_mut().ok_or(-19)?;
    let observed = panel.level().ok_or(-11)?;
    if let Some(output) = panel.state.select(level, observed) {
        panel.apply(output);
    }
    Ok(0)
}

/// Latch subsequent lid closures until the graphics worker clears scanout.
pub(crate) fn arm(armed: bool) -> Result<u64, i64> {
    let mut state = PANEL.lock();
    let panel = state.as_mut().ok_or(-19)?;
    Ok(u64::from(panel.state.arm(armed)))
}

#[cfg(feature = "m44b-panel-tests")]
pub(crate) fn test_lid(open: bool) -> Result<u64, i64> {
    if !available() {
        return Err(-19);
    }
    gultall_panel_lid(u8::from(open));
    Ok(0)
}

/// Called after firmware graphics retires the lease and clears its pixels.
pub(crate) fn retire_display() {
    let mut state = PANEL.lock();
    if let Some(panel) = state.as_mut() {
        let observed = panel.level();
        if let Some(output) = panel.state.retire_display(observed) {
            panel.apply(output);
        }
    }
}

/// A valid _LID transition is required before keys change the panel. Closing
/// saves the live brightness and drives zero active PWM duty without modesetting.
#[unsafe(no_mangle)]
extern "C" fn gultall_panel_lid(open: u8) {
    let open = open != 0;
    let mut state = PANEL.lock();
    let Some(panel) = state.as_mut() else { return };
    let level = panel.level();
    if let Some(output) = panel.state.lid(open, level) {
        panel.apply(output);
        drop(state);
        crate::klog::public!(
            "DG2 backlight: lid {} level={output}",
            if open { "open" } else { "closed" }
        );
    }
}

/// Apply one step for an ACPI notification. If firmware already changed the
/// duty since our last selection, adopt its adjustment without adding a step.
#[unsafe(no_mangle)]
extern "C" fn gultall_panel_brightness(brighter: u8) {
    let brighter = brighter != 0;
    crate::klog::public!(
        "ACPI panel: brightness {}",
        if brighter { "up" } else { "down" }
    );
    let mut state = PANEL.lock();
    let Some(panel) = state.as_mut() else { return };
    let Some(level) = panel.level() else {
        drop(state);
        crate::klog::public!("DG2 backlight: PWM state changed since boot");
        return;
    };
    if let Some(output) = panel.state.press(brighter, level) {
        panel.apply(output);
        drop(state);
        crate::klog::public!("DG2 backlight: brightness level={output}");
    }
}
