# Gultall / NOOTNOOT GUI design

Status: approved **dark visual direction** and existing approved interaction model; implementation contracts and exact metrics remain subject to architecture review. This document distinguishes normative decisions from illustrative artwork and proposed design tokens. Generated mockups are **visual references**, not pixel-accurate acceptance criteria.

## Scope

- **M17:** compositor foundation. Exact compositor mechanisms and acceptance requirements remain subject to milestone architecture.
- **M18a:** Provide a bottom-left `Menu` launcher with a separate entry for each of the two demonstration clients. Windows support focus, move, resize and Close. Close is the only title-bar button at this stage.
- **M18b:** Add Minimize, Maximize and Restore, plus one task button per top-level window. Maximize leaves the taskbar accessible. A minimized window returns through its task button in its previous state.
- **M19b:** Add Terminal to the same menu. Each selection opens a new Terminal window running its own instance of the existing shell.
- **M21:** Add Editor alongside Terminal so both can run at once.
- **M32:** Follow the [login screen](login%20screen.png) for the boot and logout greeter. Omit minimize, maximize and close buttons. Use the [installer accounts step](os_installer_accounts.png) between storage layout and review. Describe the available automatic-login configuration until Control Panel ships.
- **M34a:** Expand the existing menu with program search and Programs. Show Settings when a working destination is available. Add configurable Quick Launch beside the M18b task buttons. Give each built-in desktop application its own recognizable icon. Carry this convention forward as each new desktop application ships. The full desktop mockups show the intended appearance as these features arrive.
- **M34b:** Switch between windows in most-recently-used order using the [Alt+Tab overlay](Gultall%20Alt%2BTab%20Window%20Switcher.png).
- **M34c:** Open the [Find dialog](Gultall%20Find%20Dialog%20at%20Sunset%20Lake.png) from Menu to search for files and folders.
- **M36a:** Run the graphical desktop shell in its own process. The compositor owns input routing, frame controls and window state. The shell draws the desktop and panel and requests window actions.
- **M36b:** Introduce shared per-window menu bars in Pine Pairs, Summit Stacks and Scopa, and retrofit existing applications, including Editor and Terminal. Provide App → Exit by default, show assigned keyboard shortcuts, and route Alt+F4 through the focused window’s normal close handling. [Menu commands and interaction requirements](../milestones/36/36b.md)
- **M36b–M36f:** Add launcher entries for Pine Pairs, Summit Stacks, Scopa, Image Viewer, Font Viewer, the structured JSON/JSONC editor and Calculator as each ships.
- **M36g:** Deliver per-user Appearance settings and compare the running desktop to the [modern dark desktop reference](dark_style_modern_ref.png). Review the pictured File Manager, desktop icons and tray as their owning milestones ship.
- **M36h:** Launch Screenshot from Programs or search to save the visible desktop as a PNG in the signed-in user’s home directory.
- **M36i:** Launch Paint from Programs or search. Show the active drawing tool and selected color beside the canvas.
- **M38–M43d** · Add each user-facing application to Menu as it ships, including Resource Monitor, File Manager, User Manager and Control Panel (Settings).
- **M39a:** In File Manager, double-click a folder to navigate or a file to open it in its associated application. Open With offers a one-time choice or a per-user default. M40a desktop file shortcuts use the same association. Use the [Permissions](ACL%20properties.png), [Change Icon](Icon%20properties.png), and [Open With](Gultall%20Open%20With%20Workflow.png) mockups for the new workflows. Properties shows the owner and supports editing permissions and tag rules. Ownership changes arrive in M42a.
- **M39b:** Use shared [Open and Save dialogs](Gultall%20OS%20File%20Dialog%20Showcase.png) for graphical file selection, including in Editor.
- **M39c:** Introduce the clipboard and a per-window Edit menu with Cut, Copy, and Paste in Editor. Font Viewer can copy a selected character for pasting into Editor.
- **M40a:** Deliver shell-managed desktop icons with controls for adding and removing shortcuts and managing the default icons.
- **M40d:** Support drag and drop in File Manager, including across File Manager windows, with visible copy or move feedback. [Drag interaction and transfer behavior](../docs/M40d-DESIGN.md)
- **M40e:** Let the user view, change, and reset the default app for a file type. Show the readable type name and recognized extensions.
- **M40e:** File Associations in Menu shows each file type's readable name, MIME key and filename extensions. Set a personal default or reset an existing override. Legacy extension exceptions are shown separately and take precedence until reset. Open and Save retain Computer and Home shortcuts, show the current folder and nearby ancestors, and label the Up control. [Association behavior](../docs/M40e-DESIGN.md)
- **M40f:** Editor shows Markdown source beside an independently scrollable preview. View → Markdown Preview toggles it. [Preview interaction](../docs/M40f-DESIGN.md)
- **M42a:** Add ownership changes to File Manager Properties using the reviewed authorization policy.
- **M42c:** Follow the User Manager references for the [account list](Gultall%20User%20Manager%201.png), [Properties](Gultall%20User%20Manager%202.png), [New User](Gultall%20User%20Manager%203.png), [Add Tags](Gultall%20User%20Manager%204.png), [Change Password](Gultall%20User%20Manager%205.png), and [Retire User](Gultall%20User%20Manager%206.png). Existing usernames are immutable. A temporary password marked for replacement is changed at graphical sign-in before a session opens.
- **M42d:** Deliver graphical Run As for launcher entries and application shortcuts using M37a authentication and authorization.

- **M43a–M43d:** Follow the [Control Panel studies](m43/README.md). Use independent windows, reuse existing application entry points and add Time Zone to Date and Time Settings. Use the grouped icon directory and expandable Hardware inventory specified in M43b. M43d fills in machine identity from SMBIOS. The unified sidebar is a comparison only.

## Behavioral defaults and precedence (approved)

If interaction behavior is not explicitly defined in this document or in an approved milestone/architecture contract, **use Windows 2000 behavior as the default reference** only when all of the following hold:

1. The behavior is applicable and well defined in Windows 2000.
2. It does not conflict with an explicit Gultall/NOOTNOOT requirement, an accepted architecture contract, or a newer design decision.
3. It is not a generally recognized harmful, insecure, inaccessible, or otherwise negative UI anti-pattern.
4. It fits the actual capabilities and scope of the milestone; this fallback does **not** automatically expand M17, M18a or M18b deliverables.

The fallback governs **user-observable interactions**, not Windows implementation internals, system calls, file formats, security models or undocumented historical quirks. If the analogy is ambiguous or an exception applies, document the decision and choose a coherent alternative rather than claiming Windows 2000 settles it. An explicit future decision overrides this fallback.

### Accepted interaction defaults

- **Focus and stacking:** Clicking an inactive top-level window activates it and brings it forward. Its taskbar button activates it; clicking the active window's taskbar button minimizes it.
- **Window movement and sizing:** Drag the title bar to move; resize by any supported border/corner; maximize within the work area without covering the taskbar; restore the pre-maximize geometry; minimize to a taskbar button. Partial off-screen positioning is allowed while keeping a usable portion of the title bar reachable.
- **Taskbar mapping:** One button per top-level window, with no grouping by application. An application may own multiple windows.
- **Taskbar Close:** Middle-clicking a window's task button sends the same Close request as the title-bar control, including for a minimized window.
- **Dialogs:** Application-modal dialogs may block interaction with their parent as appropriate; system-wide modality is not required initially.
- **Desktop icons:** Single click selects; double click activates; drag repositions freely; Ctrl-click extends selection; right click opens a context menu; positions persist across sessions. Free positioning is the default; optional snap-to-grid may be added later.
- **Close semantics:** Closing a window sends its owning application a close request. It is not an implicit request for the shell to terminate the process. The application can dismiss, confirm, or exit as appropriate.
- **Display modes:** M17–M18b may use the display/framebuffer mode established at boot. Runtime resolution changes are not an initial requirement.

These defaults describe externally visible behavior, not mandatory compositor-versus-shell ownership or a prescribed process protocol. Detailed input delivery, window close negotiation, state persistence and taskbar interactions still need sound architectural contracts.

## Confirmed visual requirements

### Desktop

- The **default desktop wallpaper remains classic teal**, potentially as a small tiled image. This is independent of the **approved dark UI theme** used for windows, menus, dialogs and the taskbar. A dark interface does not imply a dark desktop wallpaper.
- In M36g Appearance, users may select a solid background color or a background image and choose among **Stretch**, **Center**, and **Tile** display modes.
- Behavior of undersized images, clipping, and any future aspect-preserving scaling mode is not otherwise specified.
- **Desktop icons are freely rearrangeable.** The shell displays entries from the signed-in user's `~/Desktop` alongside the built-in icons and persists their positions per user.
- Default icons are exactly: **Trash**, **Home** (opens the file browser at the current user's home directory), and **Filesystem** (opens the file browser at `/`). Their exact labels and artwork may be refined without changing these actions.
- Users can add desktop icons for files, directories, application shortcuts, or shell-defined operations (for example, Shutdown).

### Windows

- Rectangular, overlapping windows in an early-Windows visual style.
- Active windows use **shaded deep-blue title bars**; **inactive windows use charcoal/neutral grey title bars**. Use the approved dark-style mockups and provisional theme tokens below; do not interpret generated image pixels as exact colors.
- Windows have **thick, visible borders** in the classic Windows style. The precise dimensions and resize hit targets remain to be defined.
- Titles appear on the left. Window controls use the **classic left-to-right order: Minimize, Maximize, Close**, on the right. Do not invent a new ordering or control scheme.
- Control glyphs are white. Minimize and Maximize or Restore use the active title bar's base blue. Close is red.
- Dialogs may have fewer controls, according to their capabilities; do not render inert Minimize/Maximize controls solely for consistency.
- The grey client areas in the sketch are placeholders; application content is separate from window chrome.

### Taskbar

- A taskbar runs along the bottom of the desktop.
- A launcher/menu button appears at the left.
- A **user-configurable Quick Launch strip** sits immediately to the right of the Menu button, separated visually from the open-window task buttons. It contains a small, chosen set of application launch icons, analogous to Windows 2000 Quick Launch.
- Application/window task buttons appear to the right of Quick Launch. A quick-launch icon starts a program; it is **not** an indication that the program is already running.
- No Recent Programs or recently used items area is required or desired.
- A status area at the right presents at least the clock, volume and battery in the concept sketch. M40b introduces the clock and app-owned tray icons. M44 adds live ThinkPad battery and AC status. M54a adds tray volume control for QEMU audio and M54b qualifies it on ThinkPad speakers and headphones.
- The shell keeps the battery beside the clock in the tray row. It uses the concept sketch's horizontal silver battery and segmented green fill, with the numeric charge alongside it. On AC a plug meets the battery terminal. Low charge uses amber. An empty, neutral gauge with an em dash indicates unavailable charge. The gauge alone fits in a narrow tray.
- [M44b](../milestones/44/44b.md) adds a Power applet in Control Panel for the percentage display, sign-in brightness and lid-close locking.
- The status/tray area is **extensible**. Applications register icons and context menus. M40b defines their encoding, ownership and event delivery. [Tray protocol](../docs/M40b-IMPLEMENTATION.md#public-tray-protocol)
- The **taskbar is dark charcoal** with subtle beveled outlines and visibly separated Menu, Quick Launch, open-window buttons and system-tray regions.

### Launcher menu

- The taskbar's launcher button has a **user-configurable text label and icon**. M36g supplies a default icon and the label `Menu`.
- Activating this button displays a Windows-style start/launcher menu above it.
- The menu has a search box for programs.
- The main menu remains deliberately **sparse**: the program search box, `Programs`, `Find`, `Settings`, and session and power controls. **No recent applications list and no directly pinned or frequently-used applications in the menu.**
- `Find` offers **Files or Folders…**, which opens the M34c file search dialog. The search box in Menu continues to search programs.
- `Programs` and `Settings` can lead to submenus.
- The `Programs` submenu lists available applications. Example entries in the sketch are File Manager, Terminal, Editor, Compiler and Browser; these are representative, not a promise that each ships with the initial launcher.
- Starting in M40a, right-click a **Programs** entry to open **Add to Desktop** and **Add to Quick Launch**. These commands replace the inline pin button beside each entry. Quick Launch shortcuts can still be removed from the strip.
- At M26, place labeled Shutdown and Restart controls below a divider at the bottom of the existing application list. Follow the red power and blue restart icons in the dark-style reference. At M32, place Log out directly above Shutdown and Restart as shown in the [logout mockup](logout_menu.png). It returns to graphical sign-in. M40b adds Lock using M34d session locking.

### Quick Launch strip

- The user can configure **a handful of applications** to appear as icon-sized launch buttons between `Menu` and the open-window buttons.
- Quick Launch is independent of both the application list in `Programs` and the window list in the taskbar. It remains visible whether its applications are running or not.
- The particular default shortcuts, ordering/reordering UI, persistence format, overflow behavior and whether icons have text tooltips remain to be designed.
- Quick-launch actions initiate application launches; whether a second activation starts another instance or activates an existing one is an application/launcher policy to specify, not something to assume.

## Desktop icons and extensible tray

- The shell owns desktop presentation, layout, built-in icons, and activation. The signed-in user's `~/Desktop` stores user-created entries.
- Desktop icons may target **files**, **directories**, **application launches**, or **shell actions** such as Shutdown. Shell actions must be dispatched through explicit, validated operations rather than interpreted as arbitrary executable strings.
- Center the white labels beneath their icons and give them a subtle shadow. Selection tints the icon and adds a highlight behind the label. The spacing around each icon stays available as desktop background. Application shortcuts use the application's launcher artwork.
- The initial desktop has exactly three required icons: **Trash** (the shell's trash destination/action), **Home** (open file browser at the current user's home), and **Filesystem** (open file browser at `/`). Do not assume `/home/gultall` or another hard-coded home path.
- Drag a file or directory from File Manager onto empty desktop space to create a native symlink in `~/Desktop` at the drop position. Double-click resolves the target and uses File Manager's default action, including the user's file association or the M39g folder-action preference. A folder shortcut also offers **Open Contents**.
- **Move to Trash** and **Delete Permanently…** act on the desktop entry. A shortcut operation affects the symlink and preserves its target. For an actual folder, the operation applies to that folder and its contents.
- Right-click empty desktop space for **Arrange Icons by Name**, **New Folder**, and **Configure Desktop…**. Arrange repositions icons once and preserves free placement afterward. New Folder creates a directory in `~/Desktop`. Configure opens Appearance with per-user **Trash**, **Home**, and **Filesystem** visibility checkboxes.
- **Programs → Add to Desktop** creates an application shortcut that references the selected launcher registration. The desktop's **New Shell Action Shortcut…** creates a shortcut for a defined shell operation such as Shutdown or Restart.
- Double-clicking **Trash** opens a dedicated File Manager view of the signed-in user's trashed items across volumes. The window uses the Trash icon in its title bar. Each item's context menu offers **Restore** and **Delete**.
- Store each trashed item on its source volume under `.trash/<uuid>`. Gultall's installer and filesystem formatter provision a system-owned sticky `.trash` at the root of each new native ext4 volume. Create the private child on first use using the current account's stable UUID.
- **Move to Trash** attempts to provision usable private Trash storage on demand on any volume that lacks it. If setup fails, leave the item in place, report that Trash is unavailable, and offer **Delete Permanently…** as a separate, confirmed action.
- **Restore** tries the original path. If that fails, offer the standard folder picker for another destination, including a folder on a different volume. Cancel leaves the item in Trash. Restore preserves any item already at the destination.
- **Trash → Empty** asks for confirmation. Holding Shift while choosing **Empty** skips confirmation.
- The ordinary File Manager item menu offers **Move to Trash** and **Delete Permanently…**. Delete on a selection moves it to Trash. Shift+Delete and **Delete Permanently…** ask for confirmation before permanent removal.
- An application can request a tray icon through a defined shell-facing interface. The tray is **not** a list of application windows or an extension of Quick Launch.
- Design the tray protocol around an explicit registration owner, teardown when that owner exits, icon updates, user activation, and isolation between applications. Do not assume an application can draw directly into the taskbar or register an arbitrary callback pointer across process boundaries.
- M40b delivers and exercises the app-to-shell tray interface.

### M40a desktop implementation context

- **Ownership and authorization.** Provision `~/Desktop` for existing and new profiles under the signed-in account's home. The shell presents its entries and persists icon positions and built-in visibility as per-user settings. Keep pointer routing within the existing compositor boundary. File Manager receives the desktop drop position from the compositor and creates a link to the literal selected path under the user's ordinary filesystem authority. A name collision leaves the existing entry intact. File Manager-to-folder copy and move gestures belong to M40d.
- **Activation.** Use the [shared M39a Open action](../docs/M39a-IMPLEMENTATION.md#file-open-action) for the resolved file path. Apply [M39g folder actions](../docs/M39g-IMPLEMENTATION.md) to the resolved directory, using its backing mount, confirmation, and quarantine checks. Missing targets or launcher registrations should produce a visible error and leave the shortcut available for removal. Application shortcuts use the existing launcher path, and shortcut shell actions use the existing dispatch and authority checks for the selected operation.
- **Qualification.** Exercise all four shortcut types in an installed guest. Check drag-to-desktop creation, opening a document with a per-user association override, folder activation and **Open Contents**, both Programs context actions, arrangement, free placement, and the three Appearance toggles. Verify layout and visibility after logout and across two accounts. The [milestone demonstration](../milestones/40/40a.md), [M36g visual comparison](../milestones/36/36g.md), and [boot-time comparison](../docs/BUILD-QUALIFICATION.md#boot-time-comparison) apply. Verify the `Milestone 40a` startup label and release `0.40.1` through `/sys/summary` and `fetch` as described in the [implementation workflow](../IMPL_AGENT.md#os-version-maintenance).

### M40a Trash implementation plan

- **Provisioning.** Put `.trash` in the common native ext4 formatter so the installer and `format -T ext4` create it before publishing the filesystem. Give the packaged live image the same layout. On first use, attempt safe setup wherever usable storage is missing. Provision existing system-managed Gultall data volumes through system authority scoped to `.trash`, and use ordinary mount-root permissions on foreign volumes. Validate directory type, mount identity, ownership, and sticky protection. Create the caller's UUID directory with a private ACL at publication. Check ownership and privacy when reopening it. Refuse to follow symlinks, use covered directories, or overwrite existing entries during setup.
- **Move.** Use the backing mount and identity of the selected directory entry, including for symlinks. Persist recovery metadata with the original volume-relative path before moving the item. Use a unique entry and a conditional same-volume rename with no replacement, keeping the selected inode pinned through adoption. Preserve the inode and its native ACL and quarantine mark. Empty reservations left by interruption can be cleaned up. When a payload is present but its record is invalid, keep the payload visible as an item requiring recovery.
- **List and restore.** Combine the signed-in account's entries on currently mounted volumes. Use current mount paths to resolve saved volume-relative locations. Recheck the source and destination at restore time. Use no-replace rename within a volume. Across volumes, stage a copy under ordinary destination permissions, preserve required metadata and quarantine, and publish without replacement. Copy symlinks as symlinks with their original target text. The [M39a transfer path](../docs/M39a-IMPLEMENTATION.md) needs additional staging and coverage for this stronger restore contract. Remove the Trash entry only after the complete destination is durable. If copying fails or the picker is cancelled, retain the Trash entry. If the destination was published and source cleanup fails, report both locations and retain the remaining Trash data for recovery.
- **Delete.** **Delete** in the Trash view permanently removes the selected entry with confirmation. **Trash → Empty** applies to the entries shown across current mounts. Detaching a volume removes its entries from the view until it returns. Walk stored directory trees without following links or crossing mounts. Report individual failures and keep remaining items visible. Shift bypasses confirmation only for **Trash → Empty**.
- **Qualification.** Verify fresh installation and in-guest formatting, first-use setup on an upgraded Gultall data volume and success and denial on foreign volumes, two-account isolation, and volume detach and reattach. Exercise restores to the original path and through the picker on the same and different volumes, including cancellation, collision, insufficient destination space, and interruption before and after destination publication. Verify both Empty Trash gestures and that shortcut removal preserves its target.

## Launcher interaction conventions (proposed details under approved Windows 2000 fallback)

The user has approved Windows 2000 as the default reference for unspecified behavior, subject to the precedence and anti-pattern exceptions below. The following launcher-specific details are proposed applications of that policy, not independently approved API contracts.

1. Clicking the menu button toggles the launcher; clicking outside dismisses it.
2. Pointer and keyboard activation are both supported; Enter activates the selected item and Escape closes the menu or active submenu.
3. Entering a search query filters launchable programs by display name; the search feature should not require indexing files or network access.
4. Selecting an application launches it and dismisses the launcher. Launch failures should not silently disappear.
5. Hover or click expands a submenu, but a single activation policy should be selected to avoid inconsistent behavior.
6. Lock, Logout, Shutdown, and Restart invoke distinct session and power operations, with confirmation policy to be decided.
7. The launcher must remain inside usable screen bounds even on small displays. Submenus may open on the opposite side near the right screen edge.
8. Settings entries should represent implemented settings only; do not create nonfunctional items merely to match the mockup.

## Architectural constraints to resolve

- **Ownership:** the desktop shell owns the taskbar, launcher contents, menu state and user-facing configuration. The compositor should not hard-code programs, menu labels or shutdown policies.
- **Input:** specify who owns keyboard focus and pointer grabs while the launcher/submenu is open. Avoid delivering the same activation to underlying applications.
- **Application discovery:** define how launchable programs are registered or discovered. A static initial registry is acceptable if explicitly chosen; filesystem scanning is not inherently required.
- **Configuration:** define the persistence and validation rules for the button's configurable label/icon. The default must work without a user configuration file.
- **Power controls:** determine which privileged service accepts shutdown/restart requests, how authorization works, and how failure is presented. A GUI must not require direct privileged hardware access.
- **Resource lifetime:** specify what happens when the shell, launcher, or launched process exits unexpectedly.
- **Rendering:** specify font, bitmap/image decoding, alpha blending (if any), and pixel alignment based on actual M17 compositor capabilities rather than assuming modern graphical effects.
- **Decoration policy:** the window-management layer/shell chooses and presents window chrome and supported controls; avoid binding application surface drawing to a particular title-bar gradient, border width, or control bitmap. Exact ownership of decoration surfaces depends on the M17 architecture.
- **Tray protocol:** define registration, identity, icon updates, input actions, capabilities, resource limits and cleanup for app-supplied icons. Rendering the tray stays under shell control.
- **Desktop icons:** establish the desktop model separately from the file manager, even if both consume the same underlying registry or filesystem facilities.

## Open design questions

1. Final exact palette, font metrics, asset formats, gradient/shading algorithm, border widths and control dimensions require an implementation-level theme token decision; a **provisional palette and size guidance** is given below.
2. Should `Programs` expand on hover, click, or both? Should search results replace the menu contents or appear in a separate panel?
3. Which applications, if any, should be included in Quick Launch by default, and how should users configure and order them?
4. Which triggers, if any, should M34d adopt for a Windows NT-inspired Lock, Logout, Shutdown and Restart dialog? Evaluate Ctrl+Alt+Del and a short power-button press independently.
5. How should the launcher fit a long custom label on narrow displays?
6. How should the tray lay out registered icons alongside the clock when space is limited?
7. What persistence format, collision behavior, icon add/remove workflow and Trash semantics should implement the accepted icon interaction defaults?
8. M40b defines icon and menu registration and activation on a session-scoped connection. [Tray protocol](../docs/M40b-IMPLEMENTATION.md#public-tray-protocol)
9. Should stretching preserve aspect ratio? Center mode uses the configured background color for uncovered areas.

## Approved visual direction: dark Windows 2000-inspired UI

The user has accepted the **dark variant** of the modernized Win95/Windows 2000 design as the new visual baseline. This supersedes the earlier light-grey controls/taskbar mockups, but does **not** supersede the Windows 2000 interaction fallback or any explicitly accepted behavior elsewhere in this document.

**Appearance requirements**

- Preserve the classic explicit model: overlapping rectangular windows, thick grabbable borders, clear title bars, distinct active/inactive states, window controls ordered **Minimize / Maximize / Close**, bottom taskbar, standalone Quick Launch strip, separate open-window buttons, system tray, freely placed desktop icons and sparse nested Start-style menu.
- Surfaces: dark charcoal, slate and near-black for taskbar, menu, window frame, dialog and application chrome. Text and controls must remain legible against these backgrounds.
- Active title bars: **deep, slightly shaded blue**, with light text. Inactive title bars: **neutral dark grey**, with reduced visual emphasis and light text. Shading should be restrained and consistent, not glassy, translucent or exaggeratedly glossy.
- Borders: strongly delineated, classic **beveled and visually thick**; subtle highlights and shadows create depth. Do not collapse borders into borderless panels, and do not replace the classic title bar with application-specific custom chrome by default.
- Active buttons and selected menu/list entries: distinct saturated-blue highlights. Inactive and disabled states must remain visually distinguishable from active controls.
- Controls: keep classic iconography/metaphors, including yellow folder icons, simple terminal glyphs, desktop Computer/Filesystem, Home and Trash, power and restart symbols. Icon colors are allowed to contrast against dark UI; icons do not have to be monochromatic.
- Typography: readable, clean system sans-serif for chrome, compact but not cramped. Monospaced text is appropriate for terminal contents. Legible labels take precedence over reproducing low-resolution bitmap-font artifacts.
- Taskbar: dark bottom bar with discrete regions and visible separators; selected/active window button uses blue emphasis while inactive window buttons use dark neutral chrome. The Menu button's **text and icon remain user-configurable**, default text `Menu`; the mockups show a pine-tree icon.
- Menus/dialogs: same dark surface and bevel language as windows, visible keyboard/pointer focus, restrained highlighting. No Recent section, no automatically pinned items in the start menu. Log out joins the power controls at M32 and Lock joins them at M40b.
- Desktop wallpaper: default **teal** tiled background, not the photographic scene depicted in the earlier dark variant. Users may instead choose an image and use Stretch, Center or Tile. Do not imply the dark theme requires a sunset background.
- Icons: default Trash, Home and Filesystem, user-rearrangeable with persistent coordinates. Sample icons inside mockups are not additional required defaults.

### Provisional theme tokens, for consistent implementation

These are **suggested starting values, not individually approved exact pixel/color requirements**. An implementation agent may tune them for its actual rendering/font capabilities while preserving the accepted appearance and documenting the values chosen.

| Token | Suggested value | Application |
| --- | --- | --- |
| `desktop.default` | `#008080` | Teal tiled wallpaper/base |
| `chrome.background` | `#24272C` | Main dark panels and dialogs |
| `chrome.raised` | `#30343B` | Raised buttons and toolbars |
| `chrome.recessed` | `#171A1F` | Text fields, recessed content frames |
| `chrome.border.light` | `#727982` | Bevel highlight |
| `chrome.border.dark` | `#090B0E` | Bevel shadow |
| `text.primary` | `#F0F2F5` | Primary chrome text |
| `text.muted` | `#A7AFBA` | Secondary/disabled text (keep disabled visually distinct) |
| `title.active.top` | `#1851AD` | Active blue title gradient start |
| `title.active.bottom` | `#09265E` | Active blue title gradient end |
| `title.inactive` | `#4B4F56` | Inactive grey title bar |
| `selection.active` | `#1754B3` | Menu selection, task button, selected icon |
| `terminal.background` | `#0D0F13` | Illustrative terminal client surface, app-controlled |

Provisional geometry: title bar approximately **28–34 logical pixels**, chrome frame approximately **4–6 logical pixels**, taskbar approximately **44–52 logical pixels**, and icon assets approximately **24–32 pixels** for taskbar/menu or **40–48 pixels** for desktop. These are **design targets only**, not ABI constraints or mandatory constants. Define scaling, hit targets, layout bounds and text metrics explicitly during implementation. Avoid fractional placements that blur 1-pixel strokes in a software renderer.

### Visual reference files

The following PNGs are located alongside this document. Use each for its stated purpose; **do not infer unapproved OS features from illustrative application contents or decorative icons**.

| Reference | Role | Important details |
| --- | --- | --- |
| [`dark_style_modern_ref.png`](dark_style_modern_ref.png) | M36g comparison target | Window chrome, icon treatment, cascading menu, taskbar layout and optional wallpaper scene. |
| [`00-dark-style-reference.png`](00-dark-style-reference.png) | Approved dark aesthetic direction | Deep-blue active bar, charcoal windows/menus/taskbar, thick bevels, taskbar organization, readable contrast. Its photographic wallpaper is optional, **not the default**. |
| [`01-desktop-and-windows.png`](01-desktop-and-windows.png) | Windows and desktop reference | Three default desktop objects, blue active vs grey inactive windows, frame/border depth, overlapping windows, taskbar sections. |
| [`02-launcher-and-programs.png`](02-launcher-and-programs.png) | Launcher reference | Search, Programs submenu, Settings, separate Shutdown/Restart, no Recents or pinned menu area, Quick Launch in taskbar. |
| [`Gultall OS File Dialog Showcase.png`](Gultall%20OS%20File%20Dialog%20Showcase.png) | M39b file dialogs | Dark owned Open, Save and folder pickers, standard messages, and safe confirmation defaults. |
| [`03-wallpaper-settings.png`](03-wallpaper-settings.png) | Settings/dialog reference | Dark app-modal styling, wallpaper preview and Stretch/Center/Tile configuration. The wallpaper-picker UI layout itself is illustrative, not prescribed. |

The illustrated **File Manager, Terminal and Settings** applications are representative scene content. Their full menus, folder structures, features and paths are **not** M17–M18b acceptance commitments. Their appearance should be treated as examples for applications to follow, not as evidence that the compositor must implement applications' widgets.

### Theme and component ownership

- **Theme** defines presentation tokens, rendering assets and metrics; it is **not** a kernel or cross-process window ABI. Applications should use shared UI primitives/assets where available but cannot be required to embed a window-manager-specific gradient.
- **Compositor** handles composition and its approved rendering/input responsibilities. It must not hard-code title-bar colors, app inventory, start-menu entries or user preferences into a low-level kernel interface.
- **Window management / desktop shell** provides decoration policy, active/inactive visual state, taskbar, launcher, Quick Launch, wallpaper, desktop icons, and tray presentation according to the accepted architecture. Where ownership is split, define the boundary rather than assume all are in one process.
- **Application** owns its client content and semantics. Mockup toolbar controls and widgets are not automatically required compositor primitives.
- If alpha blending, shadows, gradients, image scaling or bitmap decoding would substantially widen the early milestones, prioritize a **visually coherent opaque approximation** (for instance a stepped or banded gradient and hard-edged shadow) over silently introducing a complex graphics stack. Record compromises against the reference.

## Acceptance-oriented observable scenarios (proposed)

- With default settings, the desktop displays the teal background **with dark charcoal desktop chrome**, bottom taskbar and a `Menu` button.
- Active and inactive title bars are visibly distinct (shaded deep blue vs dark grey); controls appear in Minimize, Maximize, Close order, with unsupported controls absent from applicable dialogs, and thick visible borders.
- Selecting Stretch, Center or Tile produces the corresponding wallpaper rendering behavior.
- On a fresh profile, the shell displays Trash, Home, and Filesystem icons. Activating Home opens the file browser in the current user's home directory; activating Filesystem opens it at `/`.
- The user can reposition desktop icons freely, and the shell persists the resulting layout across sessions.
- The shell can add user-selected icons representing files, directories, applications, and shell operations. Their activation dispatches to the corresponding target, not a hard-coded universal file-open operation.
- Trash is visible by default; its operational semantics must be defined before full acceptance testing.
- At M40b, an application registers and updates a tray icon, receives its activation, and leaves no icon behind when it exits.
- The launcher opens and closes without exposing input to applications behind it.
- Programs and Settings entries can be navigated and their submenus can be dismissed predictably. No Recent Programs section or duplicate list of pinned applications appears in the main menu.
- Configured Quick Launch buttons appear between Menu and the open-window task buttons and launch their associated applications independently of task-button state.
- Search finds a registered app by name and initiates a launch request.
- Configuring a new menu button label and icon changes the visible button, and falling back to defaults remains possible.
- Lock returns the owner to the same session after reauthentication. Logout returns to graphical login. Shutdown and Restart activate different backend requests; failures are visible rather than silent.

These scenarios are candidates for eventual milestone acceptance, not an assertion that all are mandatory in M18a or M18b. The approved defaults above are design decisions; final milestone scope and architectural ownership must still be reviewed.
