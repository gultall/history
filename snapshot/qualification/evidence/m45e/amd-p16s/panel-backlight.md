# AMD P16s internal panel backlight

## Fedora observations

- The Radeon at `0000:c4:00.0` reports DCN 3.5. Fedora reports loading DMUB firmware through PSP and initializing DMUB with version `0x09005a00`. See the [host identity](host.txt), [PCI inventory](pci.txt), and [kernel excerpts](fedora-kernel-excerpts.txt).
- The connected, enabled eDP connector is `card1-eDP-1`. Its firmware-supplied EDID identifies product `LEN:41b7` and names the panel `N160JCA-GT1`. The panel database lists this Innolux model as a WLED-backlit LCD. [Panel specifications](https://www.panelook.com/modelsearch.php/DMF5008N-S_Kyocera_N/N160JCA-GT1_Innolux_16.0_LCM_overview_70725.html)
- `amdgpu_bl1` reports type `raw` with `brightness`, `actual_brightness`, and `max_brightness` all `65535` at capture. The `amdgpu` backlight module parameter is `-1` (automatic). The LCD identity, automatic selection, and 16-bit range are consistent with the upstream PWM path. These observations are from Fedora after its graphics driver has initialized the device. [Backlight mode and property selection](https://github.com/torvalds/linux/blob/master/drivers/gpu/drm/amd/display/amdgpu_dm/amdgpu_dm_backlight.c)

The founder read the internal panel's DPCD through Fedora. The result confirms the **advertised VESA backlight control is pin-based**. [Register definitions](https://github.com/torvalds/linux/blob/master/include/drm/display/drm_dp.h#L933-L990) · [Linux VESA backlight capability probe](https://github.com/torvalds/linux/blob/master/drivers/gpu/drm/display/drm_dp_helper.c#L4277-L4299)

| DPCD block | Bytes | Interpretation |
| --- | --- | --- |
| `0x700`–`0x704` | `05 83 85 04 00` | eDP 1.4b. `0x701` advertises timing-controller adjustment, pin-based backlight enable and panel power control, with AUX enable clear. `0x702` advertises PWM-pin brightness, a two-byte brightness format and vertical-blank backlight update, with AUX brightness set clear. `0x703` leaves the panel luminance control capability clear. |
| `0x720`–`0x723` | `00 0a 00 ff` | The AUX backlight enable bit is clear. The mode register reads as DPCD-mode plus AUX frequency-set enable and the brightness registers contain `0x00ff`. Mode register contents do not advertise capabilities. The panel does not advertise AUX brightness, AUX backlight enable or AUX frequency setting. |

## Implementation boundary

The AMD ACPI `_BCM` method hands the brightness request to AMD's ATIF interface. `_Q14` and `_Q15` can deliver brightness keys, and `_LID` plus the lid notifications remain useful for lid state. These are firmware control and notification interfaces. The [AMD firmware analysis](firmware/README.md#touchpad-lid-and-backlight) identifies their resources and side effects. The UEFI GOP interface supplies framebuffer geometry and pixel access and has no backlight control call. [UEFI Graphics Output Protocol](https://uefi.org/specs/UEFI/2.11/12_Protocols_Console_Support.html#graphics-output-protocol)

The Linux DCN 3.5 PWM implementation dispatches through `dcn31_set_backlight_level`. The driver supplies the active timing-generator, panel and power-sequencer instances to its DMUB ABM path. Its DCN 3.1-family panel control also queries PWM state through a DMUB command. Linux's DMUB initialization owns firmware, stack, mailbox and related buffers and configures the corresponding hardware windows. The Fedora observations do not establish that those resources exist after GOP handoff or are available for Ponderosa to take over without disrupting scanout. [DCN 3.5 dispatch](https://github.com/torvalds/linux/blob/master/drivers/gpu/drm/amd/display/dc/hwss/dcn35/dcn35_init.c) · [PWM and DMUB commands](https://github.com/torvalds/linux/blob/master/drivers/gpu/drm/amd/display/dc/hwss/dcn31/dcn31_hwseq.c) · [Panel control](https://github.com/torvalds/linux/blob/master/drivers/gpu/drm/amd/display/dc/dcn31/dcn31_panel_cntl.c) · [DMUB initialization](https://github.com/torvalds/linux/blob/master/drivers/gpu/drm/amd/display/dmub/src/dmub_srv.c)

A backend needs a verified association of the retained internal scanout with its eDP link and power sequencer, and a control interface with documented ownership. The captured capabilities rule out the standard eDP AUX brightness and enable path as a supported implementation for this panel. Target the GPU-side PWM path. Establish either a usable DMUB handoff with owned command buffers and a compatible interface, or documented direct PWM access that can safely cooperate with display firmware and preserve the active scanout. Probe and observe that path before publishing a Ponderosa panel backend. Physical backlight blanking, brightness changes, restoration, and failure isolation still require qualification. Intel DG2's direct PWM assumptions do not establish these properties on DCN 3.5.

## Ponderosa handoff diagnostic

Fedora's read-only `ip_discovery/die/0/DMU/0` attributes report hardware ID `271`, version `3.5.0`, harvest mask `0`, and dword bases `0x12 0xc0 0x34c0 0x9000 0x02403c00 0x3c03c000`. Linux assigns that DMU discovery entry to the DCE register block and maps Radeon register MMIO through BAR5. The captured Strix Radeon revision D1 has a 512 KiB memory BAR5 and a 256 MiB framebuffer BAR0. Its directly upstream bridge forwards the non-prefetchable register window and the prefetchable framebuffer window. [IP Discovery mapping](https://github.com/torvalds/linux/blob/master/drivers/gpu/drm/amd/amdgpu/amdgpu_discovery.c) · [Radeon MMIO mapping](https://github.com/torvalds/linux/blob/master/drivers/gpu/drm/amd/amdgpu/amdgpu_device.c) · [PCI capture](pci.txt)

| Radeon resource | Fedora assigned range | Upstream bridge `00:08.1` range |
| --- | --- | --- |
| BAR0 framebuffer | `0x6000000000`–`0x600fffffff` | `0x6000000000`–`0x60107fffff` |
| BAR5 registers | `0xb0400000`–`0xb047ffff` | `0xb0000000`–`0xb04fffff` |

Ponderosa gathers boot-only `AMD DCN 3.5 handoff` messages when it finds one matching Radeon in D0 with active memory decode, a GOP framebuffer within BAR0, and both windows forwarded by its bridge. The diagnostic maps only the register pages it samples. It reports DMUB enable, its firmware and boot status, ready mailbox read and write pointers, the two hardware panel-sequencer outputs, and the enabled single-stream DisplayPort DIGs. Those DIO mode bits cover both external DisplayPort and eDP. Compare the panel state and active DIG list when qualifying with only the internal panel connected. Capture the whole boot log if GOP ownership or a register read is unavailable. [DCN 3.5 register offsets](https://github.com/torvalds/linux/blob/master/drivers/gpu/drm/amd/include/asic_reg/dcn/dcn_3_5_0_offset.h) · [Register fields](https://github.com/torvalds/linux/blob/master/drivers/gpu/drm/amd/include/asic_reg/dcn/dcn_3_5_0_sh_mask.h) · [DMUB diagnostics and pre-OS firmware probe](https://github.com/torvalds/linux/blob/master/drivers/gpu/drm/amd/display/dmub/src/dmub_dcn35.c) · [DIG clock and mode reads](https://github.com/torvalds/linux/blob/master/drivers/gpu/drm/amd/display/dc/dio/dcn35/dcn35_dio_link_encoder.c)

The diagnostic performs no device writes, AUX transactions, PCI BAR sizing, firmware commands, or mailbox buffer accesses. A ready mailbox, powered panel sequencer, or enabled DIG is an observation. Connecting those observations into a panel route and establishing safe control ownership still require qualification on the physical machine.

## Optional read-only Fedora capture

The founder used the internal connector's root-only AUX character device in Fedora. To repeat, verify the `drm_dp_aux0` symlink still leads to `card1-eDP-1` before reading it. These reads sample registers through the existing Linux driver. [eDP DPCD definitions](https://github.com/torvalds/linux/blob/master/include/drm/display/drm_dp.h)

```bash
readlink -f /sys/class/drm_dp_aux_dev/drm_dp_aux0
sudo python3 - <<'PY'
import os

with open("/dev/drm_dp_aux0", "rb", buffering=0) as aux:
    for address, size in ((0x700, 5), (0x720, 4)):
        try:
            data = os.pread(aux.fileno(), size, address)
            print(f"{address:#05x}: {data.hex(' ')}")
        except OSError as error:
            print(f"{address:#05x}: {error}")
PY
```
