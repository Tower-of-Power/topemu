// SPDX-License-Identifier: MPL-2.0
//! Management of a Jaguar's durable saves: a cartridge's EEPROM, the CD
//! unit's EEPROM and the Memory Track flash, each a whole image.

use egui::{Button, Id, RichText, Ui, Window};
use top_i18n::t;

use crate::design::{self, space, text};

/// One save image on disk.
pub struct Store {
    /// What the image is, in the interface language.
    pub name: String,
    pub path: String,
    /// The file's size, or `None` while nothing was saved.
    pub bytes: Option<u64>,
    /// A running game holds the image: it can be copied out but not changed.
    pub in_use: bool,
}

pub struct Model<'a> {
    pub stores: &'a [Store],
    /// Why there is nothing to list.
    pub empty: Option<&'a str>,
    /// The outcome of the last operation.
    pub message: Option<&'a str>,
    /// The message reports a failure.
    pub failed: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Reload,
    Export(usize),
    Import(usize),
    Delete(usize),
}

/// Draw the save images and return the requested operation. Deleting takes a
/// second press, which `confirm` remembers.
#[must_use]
pub fn draw(
    ui: &Ui,
    model: &Model<'_>,
    open: &mut bool,
    confirm: &mut Option<usize>,
) -> Option<Action> {
    let mut action = None;
    Window::new(t!("jag-saves-title"))
        .id(Id::unique("jaguar saves"))
        .open(open)
        .collapsible(false)
        .default_width(420.)
        .vscroll(true)
        .show(ui.ctx(), |ui| {
            design::comfortable(ui);
            if let Some(message) = model.message {
                let message = RichText::new(message);
                ui.label(if model.failed {
                    message.color(ui.visuals().warn_fg_color)
                } else {
                    message
                });
                ui.add_space(space::XS);
            }
            if let Some(empty) = model.empty {
                ui.label(empty);
            }
            for (index, store) in model.stores.iter().enumerate() {
                if index > 0 {
                    design::divider(ui, space::SM);
                }
                action = draw_store(ui, index, store, confirm).or(action);
            }
            if !model.stores.is_empty() {
                design::divider(ui, space::SM);
                ui.label(text::help(t!("jag-saves-backup-note")));
                if ui.add(Button::new(t!("jag-saves-reload"))).clicked() {
                    action = Some(Action::Reload);
                }
            }
        });
    action
}

fn draw_store(
    ui: &mut Ui,
    index: usize,
    store: &Store,
    confirm: &mut Option<usize>,
) -> Option<Action> {
    let mut action = None;
    ui.strong(&store.name);
    ui.label(store.bytes.map_or_else(
        || t!("jag-saves-empty"),
        |bytes| t!("jag-saves-size", bytes = bytes.to_string()),
    ));
    ui.label(text::help(&store.path));
    if store.in_use {
        ui.label(text::help(t!("jag-saves-in-use")));
    }
    ui.push_id(index, |ui| {
        ui.horizontal_wrapped(|ui| {
            let saved = store.bytes.is_some();
            if ui
                .add_enabled(saved, Button::new(t!("jag-saves-export")))
                .clicked()
            {
                action = Some(Action::Export(index));
            }
            if ui
                .add_enabled(!store.in_use, Button::new(t!("jag-saves-import")))
                .clicked()
            {
                action = Some(Action::Import(index));
            }
            let confirming = *confirm == Some(index);
            let label = if confirming {
                t!("jag-saves-confirm-delete")
            } else {
                t!("jag-saves-delete")
            };
            if ui
                .add_enabled(saved && !store.in_use, Button::new(label))
                .clicked()
            {
                if confirming {
                    *confirm = None;
                    action = Some(Action::Delete(index));
                } else {
                    *confirm = Some(index);
                }
            }
        });
    });
    action
}
