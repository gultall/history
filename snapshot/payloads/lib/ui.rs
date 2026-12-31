#![cfg_attr(not(test), no_std)]

//! Native client-side file picker and message box. The window adapter keeps
//! the application and its owned dialog on the same UI continuation. No
//! document handles are transferred and no filesystem authority is delegated.

#[cfg(not(ui_client))]
#[path = "../association_config.rs"]
#[allow(dead_code)]
mod association_config;
#[path = "buffer.rs"]
mod buffer;
#[path = "../desktop.rs"]
mod desktop;
#[path = "ui/devices.rs"]
pub mod devices;
#[path = "../dialog_paint.rs"]
#[allow(dead_code)]
mod dialog_paint;
#[path = "fs.rs"]
#[allow(dead_code)]
mod fs;
#[cfg(not(ui_client))]
#[path = "../launcher_descriptor.rs"]
#[allow(dead_code)]
mod launcher_descriptor;
#[path = "ui/message.rs"]
#[cfg(not(ui_client))]
mod message;
#[path = "../path_field.rs"]
#[cfg(not(ui_client))]
mod path_field;
#[path = "ui/picker.rs"]
#[cfg(not(ui_client))]
mod picker;
#[cfg_attr(ui_client, allow(dead_code))]
#[path = "ui/style.rs"]
mod style;
#[path = "ui_font.rs"]
#[allow(dead_code)]
mod ui_font;

pub use devices::{
    DeviceKey, EjectOutcome, RemovableDevice, RemovableDevices, eject_device, eject_icon,
    reconcile_eject_outcome,
};
#[path = "ui/model.rs"]
mod model;
pub use model::{Buttons, Choice, Filter, Icon, Mode};

#[cfg(not(ui_client))]
pub use message::Message;
#[cfg(not(ui_client))]
pub use picker::{Action as PickerAction, Picker, Selection};

#[cfg(ui_client)]
#[path = "ui/client.rs"]
mod client;
#[cfg(ui_client)]
pub use client::{Message, Picker, PickerAction, Selection};

#[cfg(any(ui_shared, ui_client))]
#[path = "ui/wire.rs"]
mod wire;

#[cfg(ui_shared)]
#[path = "ui/provider.rs"]
mod provider;
pub use style::{COMPUTER_ICON_WIDTH, computer};

/// Signed native error codes propagate to the window adapter and caller.
pub type Result<T> = core::result::Result<T, i64>;

/// A window event requests another paint, an application result, or dismissal.
pub enum Input<T> {
    Stay,
    Select(T),
    Dismiss,
}

#[cfg(all(ui_shared, test))]
#[path = "ui/form_menu.rs"]
#[allow(dead_code)]
mod form_menu;

#[cfg(ui_shared)]
#[cfg_attr(test, allow(dead_code))]
#[path = "../app_menu.rs"]
mod app_menu;

#[cfg(all(ui_shared, not(test)))]
#[path = "../desktop_client.rs"]
mod desktop_client;

#[cfg(all(ui_shared, not(test)))]
#[path = "../clipboard_client.rs"]
mod clipboard_client;

#[cfg(all(ui_shared, not(test)))]
#[path = "../clipboard_wire.rs"]
mod clipboard_wire;

#[cfg(all(ui_shared, not(test)))]
#[path = "../textbox_clipboard.rs"]
mod textbox;

#[cfg(all(ui_shared, not(test)))]
#[path = "../checkbox.rs"]
mod checkbox;

#[cfg(all(ui_shared, not(test)))]
#[path = "ui/form.rs"]
mod form;

#[cfg(all(ui_shared, not(test)))]
use buffer as storage;
