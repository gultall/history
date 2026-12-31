# Terminal Settings follow-up

Runtime commit `97ed938f29b0a5f6ccc5f90c5e0f2c220b4883e5` on
`milestone_39c_dev` moves the saved paste option to Terminal’s
**App → Settings**. Welcome and Terminal share the checkbox renderer. The
compositor still serializes preference writes and stores the same
personal override. The owned dialog leaves Terminal’s output drain and
window loop active. The clipboard history controls remain in Clipboard
Preferences. No syscall or SDK contract changed.

The production system build, `just fmt`, `just lint`, and `just
test-window-policy test-terminal-grid` passed. On the installed KVM guest,
the clipboard demo confirmed a new user sees the unchecked control, Space
toggles it, Enter saves it, and reopening reads the saved value. A mouse
toggle followed by Escape preserved the saved value. The clipboard applet
saved its entry count, dropped an entry, and cleared the history. The
existing Editor, Font Viewer and foreground Terminal clipboard flows also
passed. The test preserved both keys in the same personal settings file.

[Default dialog](terminal-settings-default-ready.png) ·
[Checked dialog](terminal-settings-checked.png) ·
[Clipboard Preferences](preferences-clipboard.png) ·
[Saved preferences](settings.json) · [Image fingerprints](images.sha256)

Five matched installed KVM boots per image used four vCPUs, 1 GiB RAM,
the same OVMF firmware, and the same enrolled data. Median time to graphical sign-in was **9,313.4 ms for M39b** and **9,371.6 ms for M39c**, up **58.2 ms (0.63%)**, within threshold.
[Boot summary](boot-summary.json) · [Individual boots](boot-runs.tar.gz)
