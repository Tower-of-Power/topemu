// SPDX-License-Identifier: MPL-2.0
//! The Supercharger's cassette deck: a bar under the picture and a menu.
//!
//! The deck has Play, Stop and Rewind, and a load chooser for a tape that
//! holds several games or levels. The bar shows the deck as the running
//! machine reports it, so a loaded state or a rewind cannot leave it out of
//! step. Opening another recording starts a new session from the Game menu.
use egui::{Panel, Role, Ui, accesskit::Toggled};
use top_host_api::{TapeKey, TapeStatus};
use top_i18n::t;

use super::{Shell, ShellCommand, ShellModel};
use crate::design::{self, Button, space, text};

/// Minutes and seconds of a position on the tape.
fn clock(samples: u64, rate: u32) -> String {
    let seconds = samples / u64::from(rate.max(1));
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// Where the head is, in words for the status line and a screen reader.
fn progress(tape: &TapeStatus) -> String {
    t!(
        "shell-tape-progress",
        position = clock(tape.position, tape.rate),
        length = clock(tape.length, tape.rate)
    )
}

/// The line that says what the game is waiting for, when it is waiting.
fn waiting(tape: &TapeStatus) -> Option<String> {
    (!tape.playing && tape.cues != 0).then(|| {
        if tape.requested_id == 0 {
            t!("shell-tape-waiting")
        } else {
            t!("shell-tape-waiting-id", id = tape.requested_id.to_string())
        }
    })
}

impl Shell {
    /// The deck under the picture, while a Supercharger is running.
    pub(super) fn tape_bar(ui: &mut Ui, model: &ShellModel<'_>, out: &mut Vec<ShellCommand>) {
        let Some(tape) = model.status.tape() else {
            return;
        };
        let frame = design::bar(ui);
        Panel::bottom("tape deck").frame(frame).show(ui, |ui| {
            ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                node.set_role(Role::Toolbar);
                node.set_label(t!("shell-tape-region"));
            });
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(space::SM, space::XS);
                ui.label(text::label(t!("shell-tape-label")));
                for (label, name, key, down, hint) in [
                    (
                        "shell-tape-play",
                        "shell-tape-play-name",
                        TapeKey::Play,
                        tape.playing,
                        "shell-tape-play-hint",
                    ),
                    (
                        "shell-tape-stop",
                        "shell-tape-stop-name",
                        TapeKey::Stop,
                        false,
                        "shell-tape-stop-hint",
                    ),
                    (
                        "shell-tape-rewind",
                        "shell-tape-rewind-name",
                        TapeKey::Rewind,
                        false,
                        "shell-tape-rewind-hint",
                    ),
                ] {
                    let label = t!(label);
                    let button = if down {
                        Button::primary(&label)
                    } else {
                        Button::secondary(&label)
                    };
                    let response = ui.add(button.small());
                    // The toolbar has its own Stop and Rewind: name these apart.
                    ui.ctx().accesskit_node_builder(response.id, |node| {
                        node.set_label(t!(name));
                    });
                    if response.on_hover_text(t!(hint)).clicked() {
                        out.push(ShellCommand::Tape(key));
                    }
                }
                if tape.loads > 1 {
                    ui.separator();
                    ui.label(text::help(t!("shell-tape-load-label")));
                    for index in 0..tape.loads {
                        let chosen = index == tape.selected;
                        let label = (index + 1).to_string();
                        let button = if chosen {
                            Button::primary(&label)
                        } else {
                            Button::secondary(&label)
                        };
                        let response = ui.add(button.small().min_width(space::XXXL));
                        let name = t!("shell-tape-load-name", load = index + 1, loads = tape.loads);
                        ui.ctx().accesskit_node_builder(response.id, |node| {
                            node.set_label(name);
                            node.set_toggled(if chosen {
                                Toggled::True
                            } else {
                                Toggled::False
                            });
                        });
                        let hint = t!("shell-tape-load-hint", load = index + 1, loads = tape.loads);
                        if response.on_hover_text(hint).clicked() && !chosen {
                            out.push(ShellCommand::Tape(TapeKey::Cue(index)));
                        }
                    }
                }
                ui.separator();
                ui.label(text::help(progress(&tape)));
                if let Some(line) = waiting(&tape) {
                    ui.separator();
                    ui.label(text::help(line));
                }
            });
        });
    }

    /// The Tape submenu of the Console menu. It lists the same controls as
    /// the bar, so a keyboard player finds them.
    pub(super) fn tape_menu_items(ui: &mut Ui, tape: &TapeStatus, out: &mut Vec<ShellCommand>) {
        ui.menu_button(t!("shell-menu-tape"), |ui| {
            for (label, key) in [
                ("shell-tape-play", TapeKey::Play),
                ("shell-tape-stop", TapeKey::Stop),
                ("shell-tape-rewind", TapeKey::Rewind),
            ] {
                super::menu_item(ui, &t!(label), true, ShellCommand::Tape(key), out);
            }
            if tape.loads > 1 {
                ui.separator();
                for index in 0..tape.loads {
                    let chosen = index == tape.selected;
                    let label = t!("shell-menu-tape-load", load = index + 1);
                    if design::menu_indent(ui, |ui| ui.radio(chosen, label)).clicked() {
                        if !chosen {
                            out.push(ShellCommand::Tape(TapeKey::Cue(index)));
                        }
                        ui.close();
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deck() -> TapeStatus {
        TapeStatus {
            loads: 2,
            selected: 0,
            playing: false,
            position: 44_100 * 75,
            length: 44_100 * 300,
            rate: 44_100,
            cues: 0,
            requested_id: 0,
        }
    }

    #[test]
    fn the_position_reads_as_minutes_and_seconds() {
        assert_eq!(progress(&deck()), "1:15 of 5:00");
        assert_eq!(clock(0, 0), "0:00");
    }

    #[test]
    fn the_game_is_waiting_only_after_it_entered_the_loader() {
        let mut tape = deck();
        assert_eq!(waiting(&tape), None);
        tape.cues = 1;
        assert!(waiting(&tape).unwrap().contains("waiting for a load"));
        tape.requested_id = 7;
        assert!(waiting(&tape).unwrap().contains("ID 7"));
        tape.playing = true;
        assert_eq!(waiting(&tape), None);
    }
}
