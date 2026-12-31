# M43 Control Panel studies

[Open the local HTML study](index.html) in a desktop browser. Switch between M43a and the full panel using the study toolbar above the desktop. Select an icon or tab to navigate. Existing applications open reference images, so use browser Back to return. Values, hardware details and font samples are illustrative. The prototype does not apply preferences or emulate input timing.

![Completed Control Panel](home.png)

## M43a

[Control Panel and settings infrastructure](../../milestones/43/43a.md) starts with [six entries](base.png). Open independent windows from Menu → Settings → Control Panel. The same programs remain available from their other entry points.

| Entry | Destination |
|---|---|
| [Appearance](../../qualification/evidence/m36g/appearance.png) | Existing `/bin/appearance` with M36g preferences |
| [File Associations](../../qualification/evidence/m40e/configurable/association-selected.png) | Existing `/bin/file-associations` for types, exceptions and defaults |
| [Font Viewer](../../qualification/evidence/m36d-three-panes/font-viewer.png) | Existing `/bin/font-viewer` for browsing installed faces |
| [Date and Time Settings](../../qualification/evidence/m40b/clock-settings/date-time-settings.png) | Existing `/bin/date-time-settings` with [Taskbar Clock](../../qualification/evidence/m40b/clock-settings/clock-preferences.png) |
| [User Manager](../Gultall%20User%20Manager%201.png) | Existing `/bin/user-manager` for accounts, passwords and tags |
| [Automatic Login](login.png) | New machine setting. The picture shows an enabled account. Installed systems default to Off. |

Compare [Automatic Login in a separate window](login.png) with [the unified sidebar](login-0-unified.png). The sidebar makes browsing easy but consumes space and would require embedding existing tools. Use the independent window model, preserving each program's own permission checks and editing behavior.

Quick Launch stays in the launcher. Welcome, Editor and Terminal keep their application-specific controls.

## M43b

[System information, input and appearance](../../milestones/43/43b.md) adds three entries to the [full directory](home.png) and updates Appearance in place.

| Applet | Frames and review points |
|---|---|
| System | [General](system.png), [Computer](system-1.png), [Hardware](system-2.png) and [Advanced](system-3.png). Use the founder-approved expandable device groups, icons and offline PCI names in place of the illustrative Hardware rows. Show unavailable data explicitly and open Resource Monitor for live measurements. |
| Keyboard | [Repeat and typing test](keyboard.png). Test the proposed delay and rate before applying. |
| Mouse | [Buttons, movement and scrolling](mouse.png). Test the interval on the folder icon. Keep the touchpad option independent of the mouse wheel. |
| Appearance | [Background](appearance.png), [Launcher](appearance-1.png), [Fonts](appearance-2.png) and [Desktop](appearance-3.png). Restore individual font defaults without losing other choices. |

## M43c

[System time zone and local time](../../milestones/43/43c.md) adds [Time Zone](time-2.png) to Date and Time Settings. Denver and Phoenix show the same time in December but differ in July. Preview the selected zone at the same instant and preserve the [existing repeated-hour choice](../../qualification/evidence/m40b/clock-settings/dst-fold.png) when editing local time.

## M43d

[SMBIOS hardware identification](../../milestones/43/43d.md) supplies System’s Computer tab with the same validated manufacturer, model and firmware information used by `fetch`.

## Period comparisons

Installed sets varied by edition, hardware and packages. These examples inform the design without defining a compatibility target.

| Reference | Useful precedent |
|---|---|
| [Windows 95 and 98](https://mskb.pkisolutions.com/kb/149648) | Display, Date/Time, Mouse, Keyboard, Regional Settings, Accessibility and Printers gave common jobs recognizable names. Group closely related controls on tabs. |
| [Windows NT 4](https://ftpmirror.your.org/pub/misc/bitsavers/pdf/microsoft/windows_NT_4.0/Hill_-_Windows_NT_Shell_Scripting_1998.pdf#page=81) | Services exposed machine administration alongside desktop settings. Make authority and effects on other users explicit. |
| [Windows 2000](https://elhacker.info/manuales/OReilly%204%20GB%20Collection/O%27Reilly%20-%20MCSE%20in%20a%20Nutshell%20The%20Windows%202000%20Exams.pdf#page=35) | Folder Options, Users and Passwords, Administrative Tools and Power Options shared an icon grid. A directory can launch substantial tools without absorbing their interfaces. |
| [Linux with KDE Control Center](https://www.novell.com/documentation/opensuse103/opensuse103_kdeuser/data/sec_kde_cust_kcontrol.html) | A navigable host and separately launchable modules can coexist. Linux desktops and distribution administration tools varied. This documented KDE example is later than Windows 2000. |
