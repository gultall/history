# M44c hardware power attribution

The diagnostic image keeps the clock candidate's runtime policies.
It adds a read-only `/sys/power-attribution` report behind the
`m44c-attribution` build feature. The test-account instructions are
in `~/m44c/ATTRIBUTION.txt`. Capture the lit and lid-blanked intervals
with the same power, brightness, peripherals and firmware setup.
Each script takes two snapshots roughly 120 seconds apart.

## What the endpoints measure

- Battery capacity and monotonic timestamps give whole-system average
  draw. The other existing reports retain sampled scheduler activity,
  brightness, lid sequence and completed storage I/O.
- Raptor Lake-HX package C2, C3, C6, C7, C8, C9 and C10 counters measure
  hardware package residency. For each available counter, divide its
  tick delta by elapsed report seconds times calibrated `tsc_hz`. Keep
  the states separate, since residency counters may have different
  inclusion rules. The package counters cover one socket on the
  designated ThinkPad.
- The package energy counter covers the processor package. Its raw
  ticks are modulo 2³². Take the modular difference, divide by
  `2^package_energy_unit_shift` to get joules, then divide by elapsed
  report seconds for average package watts. Keep the interval short
  enough to prevent a full counter revolution. Use these readings as
  hardware estimates and check them against total battery energy.
- For the Intel display functions at `00:02.0` and `03:00.0`, the
  PCI PM capability provides the D-state at the endpoint. A zero means
  D0. A three means D3hot when configuration space is readable.
  An absent or inaccessible function gives null. D0 alone gives no
  graphics energy or engine residency measurement.
- The DG2 follow-up samples the Arc package energy counter at
  `dg2_sampled_at_ns`. The elapsed DG2 report time and modular delta
  of `dg2_energy_raw`, scaled by `2^dg2_energy_unit_shift`, give
  average Arc package watts. Subtracting the measured packages from
  battery draw leaves other platform loads and conversion losses.

The probe reads a fixed MSR list on bare-metal Intel family 6 model
`0xb7`. An unsupported register returns null through a trap fixup
limited to that one kernel instruction. A package sample keeps local
preemption disabled until the counter reads finish. PCI reads use the
existing serialized configuration accessor. Collection is on demand
at trial boundaries and needs no new syscall or background polling.
The DG2 energy probe maps the counter page at boot after the existing
Lenovo DG2 panel probe adopts an active firmware display. It reads the
PCU mirror registers only in D0 with memory decoding enabled. These
registers are in the DG2 range that i915 reads without GT forcewake.
[Linux residency counter maps](https://github.com/torvalds/linux/blob/master/arch/x86/events/intel/cstate.c)
· [Linux x86 MSR definitions](https://github.com/torvalds/linux/blob/master/arch/x86/include/asm/msr-index.h)
· [i915 DG2 energy counter](https://kernel.googlesource.com/pub/scm/linux/kernel/git/torvalds/linux/+/69050f8d6d075dc01af7a5f2f550a8067510366f/drivers/gpu/drm/i915/i915_hwmon.c)
· [i915 DG2 forcewake ranges](https://github.com/torvalds/linux/blob/master/drivers/gpu/drm/i915/intel_uncore.c)

## Build

```sh
mkdir -p build/m44c-attribution
GULTALL_M44C_ATTRIBUTION=1 python3 tools/gultall.py build --system --firmware-desktop --system-image build/m44c-attribution/p16-system.img
python3 tools/prepare_m44c_trials.py build/m44c-attribution/p16-system.img build/m44c-attribution/p16-trials.img --attribution
```

The first packed physical image has SHA-256
`4a49c502d901d6032bcbb9ae83bf69884dca6f41cb01048336b00a93936f9c38`.
An ordinary KVM guest saved both endpoints through a shortened copy of
the packaged script and reported unavailable hardware counters as null.
A disposable guest using the same trap fixup successfully read EFER,
recovered from a reserved MSR read, and continued at the shell. The
[first P16 results](../qualification/evidence/m44c/attribution/README.md)
show about 9.7 W of CPU-package power in both captured scenarios.

The DG2 follow-up is `build/m44c-dg2/p16-trials.img` with SHA-256
`50ff3e68fd7e8fea80d6ba956a5b6db92ca9664063f8476174b7305e97faa16c`.
It uses the same script and output folders as the first experiment.
The [physical Arc measurements](../qualification/evidence/m44c/dg2/README.md)
show 10.73 W with the panel lit and with the lid closed.

## Fedora reference

Use Fedora on the same P16 with the same firmware graphics setting,
charge range and peripherals. If Fedora boots internally, record that
storage difference. Start with the blanked-panel test so the brightness
calibration across operating systems is irrelevant. Prevent automatic
sleep during the test. A temporary systemd inhibitor covers sleep and
logind's low-level lid handling while the capture runs.

```sh
sudo -v
systemd-inhibit --what=sleep:handle-lid-switch --who=M44c \
    python3 tools/capture_m44c_fedora.py ~/m44c-fedora-lid
```

Close the lid within the opening 30 seconds and leave it closed for at
least three minutes. Confirm that the panel goes dark and that the system
stays awake. For a lit comparison, leave the panel open and record its
brightness. Use a new output directory for every run and retain the
whole directory. The script saves turbostat's one-shot summary and raw
battery and GPU endpoints. The Linux graphics driver may briefly wake
the GPU to read its energy sensor, so the script reads runtime status
before energy at each endpoint. When the sensor is unavailable the record
shows null. If turbostat is unavailable on the host, install the Fedora
package providing it before starting the run.
[turbostat one-shot mode](https://github.com/torvalds/linux/blob/master/tools/power/x86/turbostat/turbostat.8)
· [Linux hwmon energy units](https://docs.kernel.org/hwmon/sysfs-interface.html#energy)
· [systemd inhibitor options](https://www.freedesktop.org/software/systemd/man/latest/systemd-inhibit.html)

## HLT and MWAIT comparison

The [Fedora reference](../qualification/evidence/m44c/fedora/README.md)
recorded 89.63% package C3 residency and 3.39 W CPU-package power in
the lid-closed trial. Gultall recorded zero C3 residency and 9.51 W
in the comparable scenario. The next image adds a second Limine entry
so the two idle paths share the same kernel and data volume.

Build the firmware-desktop attribution image as above and pass
`--idle-menu` to the image preparer. Open `~/m44c/IDLE-AB.txt` from
the live account. Run the lid-closed trial first in the HLT entry
and then at a comparable battery level in the MWAIT entry.
The prepared image is `build/m44c-idle/p16-trials.img` with SHA-256
`bedfc9d479d2ab7b53946dcc50661bc651865724832041974fe4d9648024ddcd`.

The experiment adopts the captured P16 ACPI hint `0x60` on the
designated product with the ACPI PM timer registered. Each logical
CPU must advertise the Raptor Lake-HX signature, MONITOR, interrupt
break, the hint's substate and an always-running APIC timer. Idle entry
uses the existing queue check with interrupts masked. The monitored
address is in permanent per-CPU memory. Timer, reschedule and device
interrupts provide the existing wake path, with MWAIT enabling
interrupt break before interrupts are re-enabled. The APIC tick,
deadline service, and PM wrap maintenance retain their cadence.
`mwait_entries` counts requests, while the hardware residency
counters show states attained. This build keeps unsupported CPUs
on HLT. QEMU checks the fallback. The hardware entry requires the P16.
[Intel MWAIT instruction](https://cdrdv2-public.intel.com/789581/325383-sdm-vol-2abcd.pdf)
· [Linux substate validation](https://github.com/torvalds/linux/blob/master/drivers/idle/intel_idle.c)

The [first physical pair](../qualification/evidence/m44c/mwait/README.md)
verified MWAIT on all 28 logical CPUs and measured 7.37% package C2
and 3.02% package C3. Average battery draw was 36.84 W versus 41.32 W
on HLT. More matched runs are needed to establish variation.

## Idle tick experiment

The founder reported system-wide sluggishness on the physical P16
when using **M44c MWAIT with idle ticks masked** from `e652a46b`.
That arm is withdrawn. Use either entry of the two-entry image in the
HLT and MWAIT section above. The completed physical HLT and ordinary
MWAIT captures remain the reference for those modes.

The withdrawn arm masked periodic APIC delivery on idle secondary CPUs
and restored it on their next interrupt. KVM with four vCPUs and HLT
fallback delivered 398.1 ticks/s in the reference and 307.2 ticks/s
with masking. Both guests completed the shortened Terminal capture.
The guest test measured tick delivery and eventual wakeup. It did
not measure short-deadline overshoot or input latency on the P16.

The shared deadline worker is notified by the periodic timer handler
on each CPU. Masking secondary idle ticks can leave the bootstrap CPU's
nominal 10 ms tick as the next opportunity to notify it. With all
ticks present, their phases can give more frequent opportunities.
This gives a concrete hypothesis for the sluggishness. The physical
report alone does not establish the cause. A future idle-tick change
needs a deadline wake source independent of idle scheduler ticks and
physical checks of short waits, input and desktop response before
collecting power results.

## Combined power image

Build one firmware-desktop image with attribution and package its Power
menu and smoke test.

```sh
mkdir -p build/m44c-combined
GULTALL_M44C_ATTRIBUTION=1 python3 tools/gultall.py build --firmware-desktop \
  --system-image build/m44c-combined/system.img
python3 tools/prepare_m44c_trials.py --power-menu \
  build/m44c-combined/system.img build/m44c-combined/p16-combined.img
```

The menu defaults to **Power saving (USB port active)** after 12 seconds.
**Recovery** uses the kernel defaults. The two **USB suspend diagnostic**
entries try selective suspend with periodic and deadline timers,
respectively. Other entries vary one power feature. Limine's editor
allows combinations for one boot. The
[`POWER-BOOT.txt`](../qualification/fixtures/m44c/POWER-BOOT.txt)
instructions and smoke script are on the data partition.

| Command-line key | Kernel default | Behavior when on |
| --- | --- | --- |
| `mwait` | off | Request the validated P16 MONITOR/MWAIT hint |
| `idle-deadline` | off | BSP one-shot clockevent and AP idle tick suppression |
| `nvme-apst` | off | Program eligible idle states for NVMe |
| `pcie-link-reporting` | off | Report firmware ASPM and L1 substate controls for NVMe links |
| `usb-selective-suspend` | off | Suspend the native USB boot disk's port while idle |
| `ext4-cache-mixing` | on | Mix block-group bits into the clean cache index |
| `desktop-settings-cache` | on | Reuse desktop settings until their file revisions change |

Put `=on`, `=off`, or `=default` after each key. Replace the existing
value when editing a preset. Conflicting or invalid assignments log a
boot warning and resolve to the affected feature's kernel default.
Hardware and driver restrictions also fall back to default behavior.
The BSP copies the options before Limine memory is reclaimed.
`/sys/m44c-power-profile` is a version-1 JSON report of the resolved
requests. Hardware activation is logged separately.

The BSP clockevent takes the earliest pending software deadline, running
scheduler quantum, or maintenance wake. An earlier timer registered
on another CPU prompts the BSP to rearm. The timer worker still does
deadline queue work outside interrupt context. APs retain their running
scheduler tick and stop it while idle. The BSP services the ACPI PM
counter within its wrap bound. CPU busy percentages derived from the
scheduler tick have a different sampling basis with this mode enabled.

NVMe APST uses an advertised non-operational state with a combined
entry and exit latency of at most 25 ms after one second of inactivity.
Unsupported tables and rejected requests fall back to ordinary NVMe
operation. PCIe settings remain firmware-owned. The P16's captured
`_OSC` can write platform state even during a query, and the audited
runtime AML interface has no ownership path for those writes. The
combined image reports firmware link controls and leaves them in place.

USB selective suspend keeps the controller and its DMA ownership
active. The storage owner serializes port U3 and BOT I/O. After two
seconds without storage activity, the worker attempts U3 on the selected
root port. A new read, write, or flush resumes the port before issuing
the command. An exact Stop Endpoint completion can arrive after a
stopped-transfer notification for the same slot and endpoint. The
driver consumes that notification, then waits for the matching command.
For a completed Context State Error, the driver can abandon suspend and
restart stopped rings if the original port is in U0 and all endpoints
are still running or stopped. An ambiguous completion, failed resume, or
a change of device identity can still retire the mounted transport. The
log records the link register, controller status, endpoint states, and
any rejected Stop Endpoint completion code.

A P16 failure photo from the original combined image showed USB
selective suspend fail with `Invalid` on root port 18 before the first
successful U3 log. The controller then stopped. The original log did not
identify the failing stage. The revised default leaves the USB port
active so that the other power changes can be measured independently.
The two diagnostic entries control for the timer policy. Press Esc at
the boot splash to expose the log if the boot disk stops responding.
[Linux xHCI port suspend](https://codebrowser.dev/linux/linux/drivers/usb/host/xhci-hub.c.html#458)
· [Linux xHCI stopped-transfer handling](https://codebrowser.dev/linux/linux/drivers/usb/host/xhci-ring.c.html#2887)

The revised QEMU checks verified the default with USB suspend disabled,
USB 2 suspend and resume with periodic timers, and SuperSpeed suspend
and resume with deadline timers. The guests completed the packaged
file-copy check. Invalid and conflicting options produced boot warnings
and fell back while unrelated requests stayed enabled. The physical
port-18 failure has not been reproduced with this diagnostic build.

KVM guest checks booted the native USB system into the desktop with
All-in and Recovery. With All-in, the USB 2 and USB 3 profiles both
entered U3, resumed for file I/O, and retained the copied data. The
combined run with an emulated NVMe controller also shut down cleanly.
That controller advertised no eligible APST target and remained
usable through the fallback path.

A four-vCPU guest probe completed 96 sleeps each with the periodic
and one-shot timer policies, using deadlines of 250 µs, 1 ms, and
3 ms. Neither mode returned before its deadlines. Worst observed
lateness was 3.83 ms with periodic timing and 0.49 ms with the one-shot
timer. A five-second quiet window recorded 397.3 scheduler samples per
second with the periodic timer and zero with the one-shot policy.
The [physical P16 default-entry runs](../qualification/evidence/m44c/combined-p16/README.md)
confirmed MWAIT on all 28 logical CPUs and measured 58.74% package C3
residency with the lid closed. They captured battery draw with USB
selective suspend disabled. Drive APST residency and the USB suspend
diagnostic remain unverified on the P16.
[POWER-003 follow-up](../qualification/debt/POWER-003.md)
