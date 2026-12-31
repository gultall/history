# System, Keyboard, Mouse, and Appearance

Open the applets through Menu → Settings → Control Panel. Each applet owns
its window and can outlive the directory. System also opens from Properties
on the built-in Filesystem desktop icon. File Manager continues to own file
and volume properties. The System Advanced tab starts the existing Resource
Monitor.

Control Panel groups the nine applets by task. A single layout maps
each icon to a row, column and hit target for painting, keyboard
navigation and pointer input. Narrow windows wrap each category
independently. Use the arrow keys, Home or End to select an icon and
Enter to open it. A double-click uses the signed-in session’s interval.

Control Panel and the Hardware tree draw the dedicated 48×48 PNGs in
[`config/icons/large`](../config/icons/large) at native size. The shared
decoder checks the dimensions. The launcher keeps its own small icons.

## System observations

| Display | Source |
| --- | --- |
| Running release, build date, architecture, managed RAM | Version 2 of `/sys/summary`, shared with `fetch` and Resource Monitor |
| Uptime | The monotonic boot clock used by `fetch`, formatted as elapsed time |
| Processor model and online logical CPUs | Version 2 of `/sys/cpu/summary` |
| Firmware type | The optional Limine firmware response copied before the loader handoff. `/sys/summary` reports a string or JSON null in `firmware_type`. |
| Manufacturer, model and firmware vendor/version | Version 2 of `/sys/hardware`, populated by [M43d SMBIOS discovery](M43d-IMPLEMENTATION.md). |
| PCI devices | Names under `/sys/pci` use segment-zero bus, slot and function. A read returns version 2 with unsigned `vendor` and `device` IDs and the 24-bit `class` field. |
| USB devices | Version 2 of `/sys/usb` reports native USB identities, port paths, and link speeds. [USB hubs and inventory](M45c-USB-HUBS.md) |
| Input devices | Published keyboard and relative-pointer device nodes enumerated under `/dev`. The applet takes a fresh snapshot when opened. |

The PCI reports copy configuration identity at boot using the existing
segment-zero enumeration. A report read does not probe hardware or expose
BARs, interrupts or input events. An unavailable source and a successful
enumeration with zero rows have separate display states. The inventory is
partial and reflects these sources. Resource Monitor supplies the live view.

Hardware groups the boot inventory by device class and shows published
input nodes separately. Use Up and Down to select a row. Click a category
or press Enter or Space on its heading to expand or collapse it. Home,
End, Page Up, Page Down and the wheel reach entries beyond the viewport.

The [PCI ID Project snapshot](../vendor/pci-ids/README.md) supplies
names in userspace. The build verifies the compressed source after
decompression and generates two sorted indexes and one shared string
pool in `/usr/share/hwdata/pci.bin`. System and `lspci` share the
[userspace library](../payloads/lib/pci_names.rs) for enumeration, class
labels and name lookup. It checks the file version, CRC32C, index order,
offsets and UTF-8 strings before searching the indexes by vendor ID and
vendor/device pair. Lookup needs no network,
writable cache or new kernel interface. The vendor and device pair
identifies a database entry. Class descriptions provide a fallback for
unrecognized devices. Numeric IDs and PCI addresses remain available
regardless of the name match. Enumeration and driver support are
independent.

Run `lspci` for names, `lspci -nn` to include class and vendor/device
codes, or `lspci -n` to bypass the database. Missing or malformed data
leaves the numeric inventory usable. See `man lspci` for details.

## Input preferences

`input.jsonc` uses the system, machine and personal settings layers. Keyboard
and Mouse edit their own named keys using conditional JSONC replacement.
Inherit stages deletion of one personal override. Apply commits and keeps
the window open, OK commits and closes, and Cancel discards pending edits.
A failed publish keeps the draft and reports the failure. Keyboard and
Mouse test gestures use the pending repeat schedule and double-click
interval in their own windows.

An invalid effective preference blocks live updates for both applets.
Each applet opens an owned error with repair instructions when it encounters
invalid preferences. Opening the applet responsible for an invalid value
stages the repair. If saving succeeds while an invalid value still blocks
activation, the applet reports the saved state in an owned error and stays
open, including when the user chose OK. Dismissing the error preserves the
saved values. Applying the repair restores live updates at the compositor's
next settings refresh.

| Key | Accepted input | Shipped default |
| --- | --- | --- |
| `repeat` | Boolean | true |
| `repeat_delay_ms` | 100–1500 ms | 400 ms |
| `repeat_interval_ms` | 15–150 ms | 35 ms |
| `primary_right` | Boolean | false |
| `speed_percent` | 25–300 percent | 100 percent |
| `acceleration` | Boolean | false |
| `double_click_ms` | 150–1000 ms | 500 ms |
| `natural_scroll` | Boolean | inherited from the existing version-1 `compositor.jsonc` preference, otherwise false |

The compositor reads the signed-in home supplied at startup and refreshes
the effective policy at its maintenance cadence. It reads settings outside
the scene lock and publishes a complete validated policy under that lock.
Changing repeat timing cancels the outstanding repeat, and the next
eligible physical press starts a fresh schedule. The existing focus,
release, shortcut and recovery rules still apply. The greeter owns its
separate input path.

The repeat worker waits on a private futex with the current absolute
deadline, or indefinitely when idle. A new eligible press sets the wake
flag after publishing the candidate under the scene lock. The worker
clears that flag before reading the candidate under the same lock. This
lets a shorter delay interrupt an older wait. Every wake and timeout
rechecks the current candidate before delivering a repeat. The installed
`just qualify-m43b` phase `--phase repeat` exercises a live change from
1500 ms to 100 ms while the previous deadline is still pending.

All chrome, shell and client button routing sees logical left for primary
and logical right for secondary. A mapping change waits for both physical
buttons to be up before routing another gesture. Motion retains signed
fractional deltas so reduced speed still moves after several small reports.
Optional acceleration adds up to twice the motion gain as report magnitude
increases. Wheel events bypass pointer scaling. Natural scrolling reverses
vertical touchpad wheel events only.

The compositor uses the effective interval for title bars and includes it
on private shell button events. The window client protocol offers
`CONNECTION_CLICK_TIMING`. Managed clients that opt in receive the same
interval with each button event, including File Manager, Find and the
shared picker dialogs. A client running under another effective account
within the login still uses the signed-in session's interval. Clients
without the option receive the original two-argument button format.
Each surface keeps its existing click target and distance rules.

## Appearance and fonts

The existing Appearance applet groups its settings under Background,
Launcher, Fonts and Desktop. The font previews use the selected face.
Inherit for each font stages removal of that member of `desktopAppearance`.
Restore tab stages inheritance for the current tab. Apply writes only edited
members and preserves comments, neighboring settings, custom shortcuts and
desktop icon positions. Wallpaper, Menu and visibility update through the
shell's existing personal settings refresh. The affected app must reopen to
load a new face, and a fresh login reloads existing desktop chrome.

The interface face continues to use `desktopAppearance.uiFont` and the
Source Sans 3 default. Editor and Terminal resolve `font` from their own
layered settings first, then use `desktopAppearance.monospaceFont`, with
JetBrains Mono NL Regular as the shipped default and fallback. Their
existing optional styles remain app preferences. If an effective face
cannot be opened or fails its font validation, the app retains its existing
shipped-face fallback. Restoring an app override exposes that user's shared
choice, including when the shared selection comes from the machine layer.

The existing file, clock, process and input ABI is sufficient. The syscall
reference and the C and Rust wrappers describe the same contracts as before
this milestone.
