// SPDX-License-Identifier: MPL-2.0
use egui::{Id, Response, Ui, accesskit::Live};

use crate::design::{Button, Dialog, Tone, space, text};

/// Keep startup warnings readable until dismissed, however long the list is.
/// Returns true when the user dismisses it.
#[must_use]
pub fn show(ui: &Ui, title: &str, messages: &[String]) -> bool {
    matches!(
        ask(
            ui,
            &Message {
                title,
                lines: messages,
                detail: None,
                action: None,
                secondary: None,
                dismiss: None,
            },
        ),
        Answer::Done
    )
}

/// A dialog that explains something, such as why a game did not start.
pub struct Message<'a> {
    pub title: &'a str,
    /// What happened and what to do next, in a player's words.
    pub lines: &'a [String],
    /// The error as the program names it: drawn quieter under the lines,
    /// for a bug report, and the dialog's accessible description.
    pub detail: Option<&'a str>,
    /// A button that does the next step the lines name. It is the one the
    /// dialog leads with and takes the keyboard; "Done" follows it.
    pub action: Option<&'a str>,
    /// Optional second recovery action; dismissal remains noncommittal.
    pub secondary: Option<&'a str>,
    pub dismiss: Option<&'a str>,
}

#[derive(Debug)]
pub enum Answer {
    Open,
    Done,
    /// The action button, as the opener of whatever it opens.
    Action(Response),
    Secondary(Response),
}

/// Draw the dialog for this pass.
#[must_use]
pub fn ask(ui: &Ui, message: &Message<'_>) -> Answer {
    let id = Id::unique("application notice");
    let detail = message
        .detail
        // The detail itself stays as the program reported it (UX-B3).
        .map(|detail| top_i18n::t!("dialog-technical-detail", detail = detail));
    let mut dialog = Dialog::new(id, message.title).tone(Tone::Warning);
    if let Some(detail) = &detail {
        dialog = dialog.description(detail);
    }
    let shown = dialog.show(
        ui.ctx(),
        |ui| {
            egui::ScrollArea::vertical()
                .max_height(280.)
                .show(ui, |ui| {
                    for line in message.lines {
                        let label = ui.label(line);
                        ui.ctx()
                            .accesskit_node_builder(label.id, |node| node.set_live(Live::Polite));
                    }
                    if let Some(detail) = &detail {
                        ui.add_space(space::XS);
                        ui.label(text::help(detail));
                    }
                });
        },
        |ui| {
            // The next step takes the keyboard. Without one, Done does.
            Dialog::focus_first(ui);
            if let Some(action) = message
                .action
                .map(|label| ui.add(Button::primary(label)))
                .filter(Response::clicked)
            {
                return Answer::Action(action);
            }
            if let Some(secondary) = message
                .secondary
                .map(|label| ui.add(Button::secondary(label)))
                .filter(Response::clicked)
            {
                return Answer::Secondary(secondary);
            }
            let done = top_i18n::t!("dialog-done");
            let label = message.dismiss.unwrap_or(done.as_str());
            let dismiss = if message.action.is_some() {
                Button::secondary(label)
            } else {
                Button::primary(label)
            };
            if ui.add(dismiss).clicked() {
                Answer::Done
            } else {
                Answer::Open
            }
        },
    );
    match shown.actions {
        Answer::Open if shown.should_close => Answer::Done,
        answer => answer,
    }
}

/// Show a cancellable, indeterminate host import. Cancel leaves the current game in place.
#[must_use]
pub fn importing(ui: &Ui, name: &str) -> bool {
    preparing(ui, "Preparing companion disc", name)
}

/// The same cancellable import dialog with a content-specific heading.
#[must_use]
pub fn preparing(ui: &Ui, title: &str, name: &str) -> bool {
    let shown = Dialog::new(Id::unique("companion import"), title).show(
        ui.ctx(),
        |ui| {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(name);
            });
        },
        |ui| {
            Dialog::focus_first(ui);
            ui.add(Button::secondary("Cancel launch")).clicked()
        },
    );
    shown.actions || shown.should_close
}

/// Pick the second cartridge while the current game remains open.
#[must_use]
pub fn link_game_gears(ui: &Ui, first: &str) -> Option<crate::shell::ShellCommand> {
    use crate::shell::ShellCommand;
    let shown = Dialog::new(Id::unique("link two game gears"), "Link two Game Gears").show(
        ui.ctx(),
        |ui| {
            ui.label(format!("Game Gear A · {first}"));
            ui.label("Choose a cartridge for Game Gear B.");
        },
        |ui| {
            Dialog::focus_first(ui);
            if ui.add(Button::primary("Use same cartridge")).clicked() {
                Some(ShellCommand::GgSameCartridge)
            } else if ui.add(Button::secondary("Choose cartridge…")).clicked() {
                Some(ShellCommand::GgChooseCartridge)
            } else {
                ui.add(Button::ghost("Cancel"))
                    .clicked()
                    .then_some(ShellCommand::GgCancelLink)
            }
        },
    );
    shown
        .actions
        .or_else(|| shown.should_close.then_some(ShellCommand::GgCancelLink))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MdPlusAnswer {
    Yes,
    No,
    Choose,
    Cancel,
}

/// Explicit consent before turning a folder candidate into a cartridge device.
#[must_use]
pub fn mdplus_pairing(ui: &Ui, game: &str, cue: &str) -> Option<MdPlusAnswer> {
    let heading = format!("Play {game} with MD+ music?");
    let body = format!(
        "{cue} is next to the game. Its tracks play through an emulated MegaSD cartridge. You can change this later in Game settings → Cartridge."
    );
    let shown = Dialog::new(Id::unique("MD+ music pairing"), &heading)
        .description(&body)
        .show(
            ui.ctx(),
            |ui| {
                ui.label(&body);
            },
            |ui| {
                Dialog::focus_first(ui);
                if ui.add(Button::primary("Play with MD+ music")).clicked() {
                    Some(MdPlusAnswer::Yes)
                } else if ui.add(Button::secondary("Play without")).clicked() {
                    Some(MdPlusAnswer::No)
                } else if ui.add(Button::ghost("Choose a different pack…")).clicked() {
                    Some(MdPlusAnswer::Choose)
                } else {
                    None
                }
            },
        );
    shown
        .actions
        .or_else(|| shown.should_close.then_some(MdPlusAnswer::Cancel))
}
