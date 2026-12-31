#![cfg_attr(not(test), no_std)]
#![cfg_attr(test, allow(dead_code))]

mod clipboard_client;
mod clipboard_wire;
#[path = "lib/buffer.rs"]
#[allow(dead_code)]
mod storage;
use storage as buffer;
mod desktop;
mod desktop_client;
mod desktop_geometry;
mod ui_dialogs;
use ui_dialogs::{dialog_paint, textbox};
mod input_applet;
#[allow(dead_code)]
mod path_field;
#[path = "lib/ui/text_field.rs"]
mod text_field;

#[path = "lib/ui_font.rs"]
#[allow(dead_code)]
mod ui_font;

input_applet::applet!(true);
