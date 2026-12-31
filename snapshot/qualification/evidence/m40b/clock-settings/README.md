# M40b clock editor qualification

The installed clock editor uses runtime commit
`d6ec19dfbb59e6d3e6d6c8ad2ab2d39f76196e2a`. The preceding
[tray qualification](../tray/README.md) covers the app-owned tray
implementation before the clock editor extension.

The installed KVM guest opened the calendar flyout, browsed forward one
month, and launched Date and Time Settings. It saved Alice's time-only
24-hour display with seconds, then read the preferences back from her
native home filesystem. The owner entered the same guest with the
default format. The driver verified that Alice could not apply a machine
time change, rejected a nonexistent spring DST time, and showed both
autumn offsets for a repeated hour. The owner's wrong password was
rejected. After the owner supplied the correct password, the system wrote
UTC epoch `1835465640` to the RTC. The taskbar settings window and
`now` showed 12:34 MST on 29 February 2028. The guest reset and read
`1835465652` from its RTC during the next boot.
[Flyout](clock-flyout.png) · [Date & Time](date-time-settings.png) ·
[Taskbar Clock](clock-preferences.png) · [DST choice](dst-fold.png) ·
[Applied](authorization-complete.png) · [Guest serial](guest-serial.tar.gz) ·
[now](now.txt) · [RTC reboot witness](rtc-reboot.txt)

The production clock/session regression and opt-in tray regression passed
in separate KVM guests. They exercised the version label and release,
clock, lock and unlock, logout, power controls, and two-owner tray
registration and action routing. Formatting, configured Clippy,
`just build-system`, 111 window-policy tests and five civil-time tests
passed. The first interactive runs found a blocking window poll and a
bottom-clipped settings footer in cascaded placement. The final build
corrects the poll and opts into fitted initial placement. Physical RTC
write and persistence on the ThinkPad are unverified.
[Reproduction commands](../../../../docs/M40b-IMPLEMENTATION.md#installed-qualification)

Five installed KVM boots per image reached graphical sign-in on the first
attempt, with byte-identical enrolled data. Median time was **9,307.50 ms**
for accepted M40a and **9,300.92 ms** for the integrated M40b candidate,
a decrease of **6.59 ms (0.07%)** within the qualification threshold.
[Summary](boot-summary.json) · [Ten boot records](boot-runs.tar.gz)
