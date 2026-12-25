// SPDX-License-Identifier: MPL-2.0
//! The memories that a console itself keeps, in the library's Saves tab
//! (ADR-0070 §2.9): what each is, and its factory reset.
//!
//! Every game on the same console has the same memory, so the reset asks first.

use egui::{Response, Ui};
use top_i18n::t;

use crate::design::{self, Button, space, text};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Memory {
    /// "Console memory", in the interface language.
    pub label: String,
    /// Something is in its file.
    pub saved: bool,
}

/// Draws the memories. Gives the place in the list of the one to reset, and the
/// controls in their order.
pub fn rows(ui: &mut Ui, memories: &[Memory]) -> (Option<usize>, Vec<Response>) {
    let mut reset = None;
    let mut controls = Vec::new();
    for (index, memory) in memories.iter().enumerate() {
        ui.push_id(("console memory", index), |ui| {
            ui.add_space(space::MD);
            if row(ui, memory, &mut controls) {
                reset = Some(index);
            }
        });
    }
    (reset, controls)
}

fn row(ui: &mut Ui, memory: &Memory, controls: &mut Vec<Response>) -> bool {
    ui.label(text::section(&memory.label));
    let asking = ui.scope_id().with("asking");
    if !memory.saved {
        ui.data_mut(|data| data.remove::<bool>(asking));
        ui.label(text::help(t!("console-memory-new")));
        return false;
    }
    let mut button = |ui: &mut Ui, button: Button<'_>| {
        let response = ui.add(button.small());
        design::focus_ring(ui, &response);
        let clicked = response.clicked();
        controls.push(response);
        clicked
    };
    if !ui.data(|data| data.get_temp(asking).unwrap_or(false)) {
        ui.label(text::help(t!("console-memory-shared")));
        if button(ui, Button::secondary(&t!("console-memory-reset"))) {
            ui.data_mut(|data| data.insert_temp(asking, true));
        }
        return false;
    }
    ui.label(text::body(t!("console-memory-question")));
    let mut reset = false;
    ui.horizontal_wrapped(|ui| {
        reset = button(ui, Button::danger(&t!("console-memory-confirm")));
        if button(ui, Button::secondary(&t!("console-memory-cancel"))) || reset {
            ui.data_mut(|data| data.remove::<bool>(asking));
        }
    });
    reset
}
