# M34a Expanded launcher and Quick Launch

M36a moves the launcher into a separate process and adds middle-click removal.
See the current process and IPC contract. [M36a desktop shell](M36a-IMPLEMENTATION.md)

Open **Menu** with its taskbar button, Ctrl+Escape, or a standalone tap of either Super key. Type to search registered program names. Point to **Programs** to open its submenu and move across into the list. Click Programs or select it with the keyboard to open it as well. Right Arrow enters at the first visible program. Left Arrow returns to Programs and Escape closes the submenu or dismisses Menu. Use the pointer, arrows and Enter to choose an application. Scroll inside the program list when it extends past the work area. Log out, Shutdown and Restart retain their session behavior.

Use the **+** button next to a program to add it to Quick Launch. Click **−** or right-click the shortcut to remove it. Ctrl+Enter changes the selected program's shortcut according to its current pin state. After editing a shortcut in Menu, the program stays selected and visible. Enter then launches the same program. If a refresh removes the selected registration from the list, choose another program before launching. Each complete left click on an enabled shortcut requests a fresh application instance. Shortcuts appear to the right of Menu and are private to the signed-in account. The taskbar reserves at least half the remaining width for open windows. If the available width shrinks, use Programs or search to reach shortcuts beyond the visible strip. The slot order follows pin order. Launch and shortcut failures show the program name and reason above the desktop for about five seconds. Menu and the task buttons remain usable during that time.

## Register a program

Put a UTF-8 JSONC file ending in `.jsonc` in `/usr/local/launcher`. The system image supplies its own descriptors in `/usr/launcher`. Reopen Menu to discover additions, removals and changes. The desktop lists registrations from both directories by display name and uses the absolute descriptor path as the shortcut identity.

```jsonc
{
  "name": "Example Editor",
  "executable": "/usr/local/example/bin/editor",
  "arguments": ["--graphical"],
  "icon": "/usr/local/example/editor.png"
}
```

The name must contain 1–128 displayable characters. The executable and optional icon use absolute native paths. Arguments are passed literally and follow the executable basename used as argv[0]. The native loader handles ELF and supported shebang scripts. Unknown or duplicate fields, an invalid name or executable, and a target that is absent or isn't a regular file omit that entry. Invalid, unreadable or missing icon data falls through to the next source. Register only software intended for interactive launch by ordinary sessions. Install the package and descriptor with the access rights needed for the intended users. Closing and reopening Menu refreshes the catalog without rebooting.

An optional `file_types` array advertises case-insensitive filename extensions.
An optional `mime_types` array advertises bare MIME names and subtypes.
Either array opts the executable into Open With when it declares at least
one entry. A file launch appends the selected absolute path after the
descriptor's configured arguments. [File association design](M40e-DESIGN.md)

Quick Launch persists an ordered `quick_launch` string array in `~/etc/launcher.jsonc`, using the existing atomic personal settings writer. An entry names a descriptor with its absolute registration path. Temporarily unavailable registrations are hidden on the taskbar until their descriptor and executable return. If the preference cannot be loaded, Programs and search continue to use the discovered catalog while the strip is empty. A failed preference read aborts a shortcut edit before publication and preserves the file. The compositor's launcher worker is the session's single preferences writer.

## Icon format

Supply PNG artwork, preferably 24×24 with transparent margins. Programs, search and Quick Launch share the same resolved icon. The launcher first tries the descriptor's optional PNG, then the optional `.gultall.icon` ELF section, then its built-in generic icon. It reads icon data through normal filesystem access. Image data is limited to 512 KiB and 256×256 source pixels, then fitted into 24×24 with its aspect ratio preserved. These limits bound work for small launcher artwork. Descriptor input is capped at 64 KiB.

Native applications embed the PNG as an ELF PROGBITS section with flags zero, alignment one and no loadable segment, following the command metadata convention. When stripping with LLVM keep both metadata sections explicitly.

```sh
llvm-strip --strip-all --keep-section=.gultall.command --keep-section=.gultall.icon binary
```

Each shipped application supplies its own PNG. Font Demo, Teal Demo and Amber Demo share the same executable and supply distinct descriptor icons. Installer appears on the live installer image where its target exists. The memory-only PNG decoder and its license are in [vendor/lodepng](../vendor/lodepng).

## Operating system integration

The compositor's shell policy owns program selection and Quick Launch geometry. It shares one layout between input, painting and damage tracking. The scene publishes an immutable, fallibly allocated catalog. Discovery or publication errors retain the previous catalog. Optional icon failures use the next available image source. Renderer snapshots pin catalog storage and release old snapshots outside the scene lock.

The scene admits activations into a fallibly grown FIFO under the scene lock. Each queued application activation pins the catalog that supplied its descriptor identity. A shortcut edit carries the requested membership from the activated control. The existing launcher worker takes requests in order, then performs VFS I/O, decoding, preference writes and native spawn outside the lock. It reopens a registration before spawn, so removing it prevents stale activation. The worker reads current preferences and uses the existing atomic writer if the requested membership differs. Duplicate additions preserve slot order and duplicate removals leave the registration absent. Catalog publication remaps selection and mouse captures by descriptor path and keeps a surviving selection in view. Menu pin controls require the same action on press and release. Allocation failure during admission leaves already queued work intact and produces an application-specific error. Spawn preserves signed-in identity, environment and session grants through the existing kernel and SDK interfaces.

The compositor recognizes a Super tap from qualified physical seat transitions across keyboard and pointer devices. A held key or pointer button blocks the candidate. A subsequent key or button press cancels it, and seat recovery clears it. Typematic repeats have no effect. Opening and closing Menu uses the existing client focus and input reset boundaries.

## Qualification

```sh
just test-window-policy
just test-settings
just qualify-m34a build/gultall-system.img PATH-TO-M33-ENROLLED-DISK build/m34a-qualification
```

The QEMU driver uses disposable live and enrolled images and the existing two-account Bitblast fixture. It uses Pillow to compare PNG pixels with captured scanout. Add `--corrections-only` to run the large catalog, rapid-launch, failure-notice and preference-loop guest. Add `--shortcut-intent-only` to verify selection and launch after Ctrl+Enter and check the taskbar and saved preference after two rapid removals. Test the Super key on the designated ThinkPad as described in [DESKTOP-005](../qualification/debt/DESKTOP-005.md). On the shipped image, observe the `Milestone 34a` splash, then exercise the shortcut with an empty desktop and with Terminal focused. Check that holding the key leaves Menu closed until release. Dismiss Menu with Escape and type into Terminal to verify input has returned. Check the Menu button and Ctrl+Escape as well.
