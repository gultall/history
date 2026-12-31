# System configuration conventions

Gultall uses JSONC for human-editable configuration. The Rust init supervisor
reads service definitions from `/etc/init/*.jsonc` and
`/data/etc/init/*.jsonc`. The production image ships `desktop.jsonc` and
`shell.jsonc` in the system directory. Use the machine directory to add
services or override shipped definitions. The GPT qualification image also
packages the startup diagnostics. [Configuration and service definitions](../docs/fs_layout.md#configuration-and-service-definitions)

The initial system time policy is **UTC RTC storage** and **America/Denver local
time with daylight saving**. See [the system time policy](../docs/TIME-POLICY.md)
for offsets, transitions, verification examples and the M13a/M43c/M61a handoff.
M43c reads the machine timezone from `/data/etc/timezone.jsonc`. The
optional `database` field defaults to `/usr/share/zoneinfo`, and `zone`
defaults to `America/Denver`. Per-user settings control clock formatting.
See the [timezone configuration contract](../docs/M43c-IMPLEMENTATION.md).

`version.jsonc` is the authoritative development-image version from M12c onward.
Its strict JSON schema is `{"version":1,"label":"Milestone 13a"}` (JSON is a JSONC
subset). Rebuild after changing it; the build snapshots and packages identical
bytes at `/etc/version.jsonc` and derives the kernel's early splash label. Missing
or invalid data displays `Version unknown` with diagnostics. Future milestones
must advance this file, including subdivision suffixes. See
[version handoff and startup reporting](../docs/M12c-IMPLEMENTATION.md).

Init services may additionally set `"startup": "completed"` with `once` or
`fatal_nonzero` to keep the splash until successful one-shot completion. Omission
means successful launch, suitable for long-lived services. This does not change
launch order. Failure of required startup work fatally stops boot with diagnostics.

Init configures the default seat before launching services and retains the
management and bound device handles. The ordinary shell uses the
`{"name":"default-console","rights":63}` foreground console grant, as
established by M15e. Authorized diagnostics can explicitly request a
`default-seat` subscription with rights 4 (consume) or 20 (consume and
output). Each launch gets a fresh unsynchronized subscription. The consumer
must call seat SYNC before reading.

The default console service is `init/shell.jsonc`, packaged as
`/etc/init/shell.jsonc`. It uses `"start":"after-startup"` to launch after init
has observed successful required startup work and finished splash diagnostics.
Optional `"start":"immediate"` preserves the old default when the field is
omitted. A deferred service may not also specify `"startup":"completed"`, since
that would wait on itself. Deferred launch intent is logged before spawn to avoid
racing the child's initial prompt; failures still report and stop startup.
These settings change no grant rights or respawn delays. The keyboard echo program
is selected only by explicit test configuration, not the normal shell service.

Init initializes the normal service environment with `HOME=/home/root` and
`PATH=/bin:/usr/local/bin`. The kernel's initial init environment is empty.
Service launch and respawn use independent snapshots. The compositor passes its
startup environment to Menu applications, and Terminal passes that environment
to the ordinary shell. Recovery loads the shipped shell definition with
`PATH=/bin` and no configured home. See the
[filesystem boot contract](../docs/fs_layout.md#volumes-and-boot) and
[variable and PATH behavior](../docs/M13c-IMPLEMENTATION.md).

## Login startup

Save a script at `/data/etc/login.gultall`, then create
`/data/etc/init/login.jsonc` with this service definition.

```jsonc
{
  "version": 1,
  "start": "after-startup",
  "path": "/bin/shell",
  "args": ["shell", "/data/etc/login.gultall"],
  "wait": "once",
  "grants": []
}
```

For example, put `echo session-started > "$HOME/session-started"` in the
script. Restart Gultall to start a fresh normal session, then open Terminal
and run `cat "$HOME/session-started"`. Init launches the service once per
normal boot, after required startup work. It records the script's exit
status in the system log. Remove the service file or set `"enabled": false`
to disable future launches.
[Session boundary and authentication handoff](../docs/M31e-IMPLEMENTATION.md#login-startup-before-and-after-authentication)

## Desktop fonts

`fonts.jsonc` is packaged at `/etc/fonts.jsonc`. Its version 1 schema
requires an absolute `default_font` path. The packaged value selects
`/usr/fonts/LiberationSans-Regular.ttf`.

`compositor.jsonc` is packaged at `/etc/compositor.jsonc`. Example settings

```jsonc
{
  "version": 1,
  "natural_scroll": false,
  "font": "/usr/fonts/JetBrainsMonoNL-Regular.ttf"
}
```

Remove the `font` key to inherit the shared default. The optional
`natural_scroll` setting defaults to `false`. Swipe up to scroll toward
earlier lines and down to scroll toward later lines. Set it to `true`
for the touchscreen-style direction. The setting applies to the touchpad.
Mouse wheel direction stays the same.
The compositor reads
these files at process startup. Build fixtures can substitute either file
with `GULTALL_FONTS_CONFIG` or `GULTALL_COMPOSITOR_CONFIG`.

### Control Panel

Open **Menu → Settings → Control Panel** to browse the desktop settings
applets. Press Enter on a selection or double-click it to open an independent
window. Closing Control Panel leaves those windows open.

Apply commits the current draft and leaves the dialog open. OK commits and
closes it. Cancel discards edits made since the last successful save. Using an
inherited setting removes its personal override. Settings edits retain
unrelated values and comments around the edited fields.

**Automatic Login** is a machine setting for installed systems. It starts
Off. The owner or an authorized administrator can choose an eligible
ordinary account. Init stores the account's stable ID and applies it at the
next boot. After logout, sign in manually. Anyone with physical access can
use the selected account after startup without entering its password.

### Shared UI font

Source Sans 3 Regular is the shipped default for desktop chrome, menus,
buttons and ordinary labels. Inter Regular, Noto Sans Regular and Liberation
Sans Regular are also installed. Choose **Menu → Settings → Appearance**
and select a face in **Interface font**. To use another installed face,
type its absolute TrueType path in the font field. Font Viewer lists the
installed faces. A blank field inherits the configured default. Reopen
applications to pick up a saved preference. Sign out and back in to refresh the
desktop, including window titles and the shell. The compositor can still
use its explicit `font` setting.

The sign-in screen and installer use the system default in
`/etc/fonts.jsonc`. The packaged font files and their SIL Open Font License
notices are installed in `/usr/fonts`.
[Source Sans 3 3.052R](https://github.com/adobe-fonts/source-sans/releases/tag/3.052R) ·
[Inter 4.1](https://github.com/rsms/inter/releases/tag/v4.1) ·
[Noto Sans 2.015](https://github.com/notofonts/latin-greek-cyrillic/releases/tag/NotoSans-v2.015)

### Terminal and Editor fonts

In Editor or Terminal, open **App → Settings** to change the default
monospace font or restore the inherited font. Reopen a window to use the
saved face. Editor also lets you change tab width and restore its inheritance
independently. A successful save updates tab layout in the current Editor.

New windows read their respective `terminal.jsonc` or `editor.jsonc` through
the layered settings library. Put machine defaults in `/data/etc/` and
personal overrides in `$HOME/etc/`. Omitted keys inherit. A font preference
takes an absolute path to a supported monospaced TrueType face. Both apps
use JetBrains Mono NL if the regular choice fails.

For example, in `$HOME/etc/terminal.jsonc`:

```jsonc
{
  "font": "/usr/fonts/DejaVuSansMono.ttf",
  "bold_font": "/usr/fonts/DejaVuSansMono-Bold.ttf"
}
```

Editor accepts `font` alongside `tab_width`. The Markdown preview also
accepts `bold_font`, `italic_font` and `bold_italic_font`. These keys take
absolute paths to compatible monospaced TrueType faces. With the default
regular face, omitted style keys select the bundled JetBrains Mono NL
faces. For a custom regular face, configure its companion files explicitly.
Missing or incompatible faces fall back to synthetic styles. If Bold Italic
is missing, Editor can slant Bold or thicken Italic when available.

Terminal uses the configured
bold face if its cell geometry matches the regular face. With a custom
regular face and an omitted or incompatible bold face, bold text uses the
regular face. The shipped JetBrains Mono NL pair supplies the default.

### Desktop appearance

`desktop.jsonc` is packaged at `/etc/desktop.jsonc`. Put machine defaults in
`/data/etc/desktop.jsonc`. **Menu → Settings → Appearance** saves the
`desktopAppearance` override in `$HOME/etc/desktop.jsonc`. Its members
control the Menu label and icon, wallpaper path, placement, fallback
color and interface font. The font list includes all four bundled UI faces
and the field accepts an absolute path to a custom TrueType face.
**Restore inherited** removes the personal appearance overrides and reapplies
the lower layers. [Settings and values](../docs/M36g-IMPLEMENTATION.md#preference-contract)

Use **Control Panel → Appearance → Desktop** (**Removable Volumes**) or
**Show Removable Volumes** / **Hide Removable Volumes** in the desktop
background menu to set `desktopAppearance.showRemovableVolumes`. The default
is hidden. Mounted volumes appear by their mount names and offer **Open**,
**Open Terminal Here** and **Unmount**. Hiding the icons leaves the volumes
mounted.

### Taskbar clock

Click the clock, open **Change date and time settings…**, and select
**Taskbar Clock**. The **Apply** button saves `taskbarClock` in
`$HOME/etc/clock.jsonc`. Choose **Use inherited** followed by **Apply** or
**OK** to restore the inherited clock display. The object uses boolean `showDate`, `showWeekday`,
`showTime`, `showSeconds`, and `use24Hour` values. The default shows the date
with an abbreviated weekday above 12-hour time without seconds. Weekday
display applies when the date is visible. Date & Time applies machine-wide changes
through the authenticated RTC operation. [Clock settings](../docs/M40b-IMPLEMENTATION.md#clock-settings-and-system-time)

## Shell history profiles

An interactive shell selects its history from its inherited absolute `HOME`
at startup. The owner profile uses `/home/root`. To open a separate history
profile from Terminal, prepare a private home on the data volume and run
`HOME=/home/other shell`. Each new shell uses its own startup home even if
`HOME` changes later in that shell. Terminals on the same profile save to the
same directory and read its latest entries when they start.

New images and fresh installs give the owner home mode `0700`.
Provision custom and retained homes with private access before using them
under a multi-user permission model. Recovery without user data keeps
history in the current shell. [History storage and retention](../docs/M31i-IMPLEMENTATION.md)

## Shell prompt

The text-console shell and graphical Terminal shell load the prompt once
per shell process. The shipped defaults come from `config/shell.jsonc`,
packaged at `/etc/shell.jsonc`. Put machine-wide overrides in
`/data/etc/shell.jsonc` and personal overrides in `$HOME/etc/shell.jsonc`.
Start a new shell to apply edits. Recovery sessions without a home skip the
personal layer. The separate `/etc/init/shell.jsonc` defines the text-console
service. `GULTALL_SHELL_CONFIG` selects a different shipped defaults file at
build time.

```jsonc
{
  "version": 1,
  "prompt": [
    { "text": "{user}@gultall", "foreground": "bright-green" },
    { "text": ":{cwd} $ " }
  ]
}
```

Version 1 accepts an optional nonempty array of segments. Each segment requires
`text` and accepts an optional `foreground` and boolean `bold`. Text accepts
printable ASCII, `{cwd}` for the current absolute working directory, and
`{user}` for the signed-in account name from the kernel. The name is cached
when the interactive shell starts. Sessions without an account display `?`.
Use `{{` and `}}` for literal braces. Other placeholders are invalid. Color names
are `default`, `black`, `red`, `green`, `yellow`, `blue`, `magenta`,
`cyan`, and `white`, with a `bright-` variant for each of the eight colors.
The shell applies style per segment and restores defaults for typed input.
Consoles without ANSI presentation show the same text in their default style.

Missing layers and keys inherit existing settings. An override can specify
just `prompt`, which replaces the entire inherited array. The personal
allowlist admits only the top-level `prompt` key. The shell independently
validates the effective version and prompt schema after merging the layers.
Unknown or duplicate keys, invalid values, and read or allocation errors give
one startup diagnostic and select the built-in plain prompt. An absent effective
configuration or omitted `prompt` selects it quietly. A directory that cannot
be reported displays `<cwd unavailable>`.


## Directory listing colors

`config/ls.jsonc` ships as `/etc/ls.jsonc`. On an ANSI console, `ls` uses
blue for directories, cyan for symlinks, yellow for device nodes, and green for
files marked executable in the shipped bright palette. Other regular files use
the console default.

For machine-wide changes, edit `/data/etc/ls.jsonc`. For your own changes,
edit `$HOME/etc/ls.jsonc`. Each invocation reads a fresh snapshot. An
override can contain only the settings you want to change.

```jsonc
{
  "color": true,
  "colors": {
    "directory": "bright-green",
    "symlink": "magenta"
  }
}
```

Set `"color": false` to disable the whole palette, or use `"default"`
for any one type. Palette keys are `file`, `directory`, `device`,
`symlink` and `executable`. Color names are `black`, `red`, `green`, `yellow`, `blue`,
`magenta`, `cyan`, `white`, their `bright-` variants, and `default`.
The effective schema uses version 1. The shipped configuration provides
the version for partial overrides. Missing or invalid settings and consoles
without ANSI support use plain output.

### Tab and folder preferences

Terminal Settings saves `inherit_directory` in `$HOME/etc/terminal.jsonc`.
It defaults to `true`. Each new tab reads the setting when it opens.

File Manager Settings saves `folders_first` (default `true`),
`sort_key` (default `"name"`, also `"size"` or `"date"`) and
`descending` (default `false`) in `$HOME/etc/file-manager.jsonc`.
Date uses last modification time. Sorting applies to List and unplaced
icons across tabs. See [tab and folder behavior](../docs/M47e-IMPLEMENTATION.md).

File Manager Settings → Thumbnails also saves these account defaults in
`$HOME/etc/file-manager.jsonc`.

| Key | Default | Values |
| --- | --- | --- |
| `thumbnails` | `"local"` | `"local"` (ext4 and RAM), `"always"`, `"never"` |
| `thumbnail_limit_mib` | 16 | 4, 16, 32 |
| `thumbnail_cache_mib` | 16 | 0 (off), 4, 16, 64 |

Clearing the disk cache takes effect on OK. The current view can still
display previews in memory. See [thumbnail generation](../docs/UI-METADATA.md#thumbnail-generation).
