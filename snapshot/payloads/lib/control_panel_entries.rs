//! Settings directory entries shared with the Programs filter.

pub(super) const CONTROL_PANEL: &[u8] = b"/bin/control-panel";

pub(super) struct Entry {
    pub name: &'static str,
    pub description: &'static str,
    pub icon: &'static [u8],
    pub path: &'static [u8],
}

pub(super) const ENTRIES: &[Entry] = &[
    Entry {
        name: "Appearance",
        description: "Wallpaper, Menu and fonts",
        icon: include_bytes!("../../config/icons/large/appearance.png"),
        path: b"/bin/appearance",
    },
    Entry {
        name: "File Associations",
        description: "File types and default apps",
        icon: include_bytes!("../../config/icons/large/file-associations.png"),
        path: b"/bin/file-associations",
    },
    Entry {
        name: "Font Viewer",
        description: "Browse installed fonts",
        icon: include_bytes!("../../config/icons/large/font-viewer.png"),
        path: b"/bin/font-viewer",
    },
    Entry {
        name: "Keyboard",
        description: "Key repeat and delay",
        icon: include_bytes!("../../config/icons/large/keyboard.png"),
        path: b"/bin/keyboard-settings",
    },
    Entry {
        name: "Mouse",
        description: "Buttons, motion and scrolling",
        icon: include_bytes!("../../config/icons/large/mouse.png"),
        path: b"/bin/mouse-settings",
    },
    Entry {
        name: "System",
        description: "Computer and hardware",
        icon: include_bytes!("../../config/icons/large/system-properties.png"),
        path: b"/bin/system-properties",
    },
    Entry {
        name: "Power",
        description: "Battery, brightness and lid",
        icon: include_bytes!("../../config/icons/large/power.png"),
        path: b"/bin/power-settings",
    },
    Entry {
        name: "Date and Time Settings",
        description: "Date and taskbar clock",
        icon: include_bytes!("../../config/icons/large/date-time-settings.png"),
        path: b"/bin/date-time-settings",
    },
    Entry {
        name: "Automatic Login",
        description: "Sign-in at startup",
        icon: include_bytes!("../../config/icons/large/automatic-login.png"),
        path: b"/bin/automatic-login-settings",
    },
    Entry {
        name: "User Manager",
        description: "Manage accounts and tags",
        icon: include_bytes!("../../config/icons/large/user-manager.png"),
        path: b"/bin/user-manager",
    },
];
