# M36g Desktop appearance and mockup review

Open **Menu → Settings → Appearance** in a signed-in session. Appearance
opens as a regular desktop window so you can switch to another app while
you edit. The form groups Desktop background, Menu and Interface font.
Choose Solid color and click the swatch to open Choose Color. The dialog
shows 20 presets alongside Current and New samples.
Advanced exposes numeric RGB fields. OK updates the draft swatch and
the small desktop preview when space allows. Apply updates the desktop. To set the wallpaper fallback color, select it
in Solid mode before switching to Wallpaper image. For wallpaper, choose Stretch,
Center or Tile from Layout. Image fields take absolute VFS paths.
Examples are `/usr/share/wallpapers/granite-lake.jpg` and
`/usr/images/launcher/screenshot.png`. Clear the icon field to use the
built-in pine tree. Choose a bundled font from the font list or type a
custom TrueType path.

**Apply** saves and displays changes. **Close** or Esc discards unapplied
edits. **Restore inherited** removes the personal override and reapplies
the machine and system defaults.

## Preference contract

Appearance and the shell load `desktop.jsonc` through M28e. The system
file supplies the inherited **Menu** label, pine icon and solid `#008080`
teal. A machine
layer can override members in `/data/etc/desktop.jsonc`. The only admitted
personal key is the `desktopAppearance` object in
`$HOME/etc/desktop.jsonc`. The table lists its string members.

| Member | Meaning |
| --- | --- |
| `launcherText` | Up to 48 printable ASCII bytes. An empty value selects “Menu”. The taskbar limits the label to its available width. |
| `launcherIcon` | Absolute image path up to 4096 bytes. An empty or unavailable path uses the built-in pine tree. A custom icon is fit into 24 × 24 pixels with its aspect ratio and transparency preserved. |
| `wallpaper` | Absolute image path up to 4096 bytes. An empty or unavailable path uses the selected color. |
| `mode` | `Solid`, `Stretch`, `Center` or `Tile`. Stretch fills the display independently on each axis. Center clips an oversized image at its midpoint. Tile repeats from the display's top-left edge. |
| `color` | `#RRGGBB` color used in Solid mode, outside a centered image, behind transparency and as the fallback. |
| `uiFont` | Optional absolute TrueType path for interface text. A blank value inherits the default. New applications read the setting at launch. Sign in again to refresh the shell and window chrome. |

The shell reads a static first frame from the supported M36c image
formats. It uses nearest-neighbor sampling, ordinary signed-in VFS rights
and the existing decoder's input, canvas and scratch budgets. A failed
image read or decode keeps the requested path and uses the fallback so it
can be retried. An invalid draft or failed preference write leaves the
applied settings in effect. Appearance replaces the complete personal
object in a single same-directory publication using M28e. If two
Appearance windows save to the same profile, the last publication wins
for the entire object. A syntactically malformed personal file requires
correction before M28e can update it.

The shell worker checks the personal file's identity while the session is
active and reloads after replacement or removal. App saves and restores use
this path. After an external edit in place or a change to machine defaults,
sign in again to reload settings. On a change the worker releases encoded and
decoder scratch storage after opening a still frame. It downscales a custom
launcher icon before transferring ownership to the shell UI. The shell
renders wallpaper into its existing viewport mapping on changes to
preferences or dimensions.

## Composition and input

The shared `payloads/lib/color_picker.rs` widget owns the palette, focus,
RGB validation and transient preview. Applications supply client geometry
and clipping paint hooks, route input to the dialog while it is open, and
receive the RGB value only on acceptance. Appearance retains its managed
window and the dialog blocks input only within that window.

A private role upload announces the current mode dimensions and input
epoch, then streams ordered BGRX chunks followed by a commit marker. The
compositor role worker stages one bounded, privately owned plane. Invalid
offsets, non-opaque words, truncation or stale epochs discard incomplete
data. It takes a reference to the completed plane when it publishes the
shell frame. The renderer draws the plane beneath client surfaces and the
panel and popup above them. Ordinary panel or menu updates reuse the plane.
A different plane or solid color invalidates the output; an unchanged plane
adds no damage. Security takes precedence and retains its separate
presentation. Shell retirement drops its plane and input authority.

Appearance uses the normal managed window input path. The form retains its
draft across focus changes and supports Tab, Shift+Tab, arrows, Enter, Esc,
Ctrl+A and ordinary text editing. The window can be moved, resized or
minimized like other applications.

The taskbar reserves 44 pixels. It groups the Menu button, Quick Launch
strip and task buttons, and shares hit-test
geometry with the renderer. Programs uses a compact cascade with a scroll
indicator and existing wheel and keyboard navigation. The launcher meets
the left edge of the screen and the top of the taskbar. It uses native-size
icons, inset rows, curved panel edges and a lighter border around the
search field. The task buttons use rounded faces with distinct active,
inactive and minimized states.
The window manager draws the blue active and slate inactive title bars,
rounded floating frames with a distinct resize rim, application artwork and
Minimize, Maximize/Restore and Close glyphs.

The private role messages use the existing userspace IPC, mapping and VFS
contracts. There is no syscall ABI change. The syscall reference and both
wrapper libraries already document the operations used here.

The comparison uses Editor in place of the later File Manager. Desktop
icons, clock and tray belong to M40a and M40b. Repeat the comparison as
M39a, M40a and M40b add those elements. M39b supplies shared file dialogs.
M43 reuses the controls and the same preference keys.
