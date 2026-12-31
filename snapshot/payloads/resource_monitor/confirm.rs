use crate::{
    Window,
    desktop::Result,
    desktop_client::Client,
    model::TerminationContext,
    system_report::Text,
    ui_dialogs::{self, Buttons, Choice, Icon, Message},
};
use core::fmt::Write;
use gultall_text::Font;

pub(super) struct Target {
    pub pid: u64,
    pub name: Text<128>,
    pub context: TerminationContext,
}

pub(super) fn show(parent: &Client<Window>, font: &mut Font, target: &Target) -> Result<bool> {
    let mut pid = Text::<28>::new();
    write!(pid, "PID {}", target.pid).map_err(|_| -22)?;
    let ordinary = [
        target.name.as_str(),
        pid.as_str(),
        "Unsaved work may be lost.",
    ];
    let (title, lines, buttons, default) = match target.context {
        TerminationContext::Ordinary => (
            "End this process?",
            &ordinary[..],
            Buttons::CustomCancel("End Process"),
            Choice::Cancel,
        ),
        TerminationContext::Compositor => (
            "End the desktop compositor?",
            &[
                "Ending this process will sign you out and close",
                "the applications and background jobs in this session.",
                "Unsaved work may be lost.",
            ][..],
            Buttons::CustomCancel("End Process"),
            Choice::Cancel,
        ),
        TerminationContext::Init => (
            "Init must keep running",
            &[
                "Init supervises services and local login.",
                "Ending it would stop normal system operation.",
            ][..],
            Buttons::Ok,
            Choice::Ok,
        ),
    };
    let message = Message::new(title, lines, Icon::Warning, buttons, default)?;
    ui_dialogs::message(parent, font, message).map(|choice| choice == Some(Choice::Custom))
}
