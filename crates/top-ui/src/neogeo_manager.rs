// SPDX-License-Identifier: MPL-2.0
//! Neo Geo memory-card and MVS cabinet manager window (ADR-0021, F-NG-DESK).
//!
//! Renders the live durable-storage controls backed by `top_session::neogeo_persist`
//! and `top_session::neogeo_saves` (PR #1218):
//! - Memory cards (user objects): list, create new blank card, insert/swap, eject,
//!   write-protect toggle, and export 2,048-byte image.
//! - MVS cabinet: cabinet id, backup RAM status, and BIOS-change policy choice
//!   (keep existing, start a fresh generation, or allocate a new cabinet).
//! - Clear detached-saves warning when a foreign restore or store conflict detached
//!   durable writes to session-private copies.

use egui::{Align2, Context, Id, Ui, Window, vec2};

use crate::design::{Button, Chip, DARK, Tone, space, text};

/// One stored memory card listed in the manager.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CardEntry {
    pub id: [u8; 16],
    pub label: String,
    pub generation: u64,
    pub write_protected: bool,
    pub active: bool,
}

/// BIOS-change migration choice surfaced for MVS cabinets.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BiosMigrationChoice {
    Keep,
    FreshGeneration,
    NewCabinet,
}

/// Immutable snapshot rendered by [`ManagerWindow`].
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ManagerModel {
    pub board_name: String,
    pub is_mvs: bool,
    pub has_card_slot: bool,
    pub card_inserted: bool,
    pub card_write_protected: bool,
    pub saves_detached: bool,
    pub cabinet_id: Option<String>,
    pub cabinet_generation: u64,
    pub bios_change_notice: Option<String>,
    pub status_note: Option<String>,
    pub cards: Vec<CardEntry>,
}

/// User action emitted by [`ManagerWindow`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ManagerAction {
    Close,
    NewCard,
    InsertCard([u8; 16]),
    EjectCard,
    SetWriteProtect(bool),
    ExportCard,
    BiosMigration(BiosMigrationChoice),
}

/// Persistent open/close state for the memory-card & cabinet manager window.
#[derive(Default)]
pub struct ManagerWindow {
    open: bool,
}

impl ManagerWindow {
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self) {
        self.open = true;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    /// Draw the manager window when open and return any requested action.
    pub fn show(&mut self, ctx: &Context, model: &ManagerModel) -> Option<ManagerAction> {
        if !self.open {
            return None;
        }
        let mut action = None;
        let mut keep_open = self.open;
        Window::new("Memory card & cabinet")
            .id(Id::new("neogeo_manager_window"))
            .open(&mut keep_open)
            .collapsible(false)
            .resizable(false)
            .default_size(vec2(460., 380.))
            .anchor(Align2::CENTER_CENTER, vec2(0., 0.))
            .show(ctx, |ui| {
                action = draw_contents(ui, model);
            });
        if !keep_open || action == Some(ManagerAction::Close) {
            self.open = false;
            return Some(ManagerAction::Close);
        }
        action
    }
}

fn draw_contents(ui: &mut Ui, model: &ManagerModel) -> Option<ManagerAction> {
    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        ui.label(text::heading(&model.board_name));
        if model.saves_detached {
            Chip::new("Session-private", Tone::Warning).small().show(ui);
        } else {
            Chip::new("Shared store", Tone::Success).small().show(ui);
        }
    });
    if model.saves_detached {
        ui.label(
            egui::RichText::new(
                "Saves are private to this session after an external restore or store conflict. \
                 Progress is kept in savestates. Reopen the console to resume shared saves.",
            )
            .color(DARK.warning_text),
        );
    }
    if let Some(note) = &model.status_note {
        ui.label(text::help(note));
    }

    ui.add_space(space::MD);
    ui.label(text::label("Memory card (2 KiB JEIDA)"));
    if !model.has_card_slot {
        ui.label(text::help(
            "This board variant has no physical memory-card slot. Card reads return open bus.",
        ));
    } else {
        ui.horizontal_wrapped(|ui| {
            let status = if model.card_inserted {
                "Inserted"
            } else {
                "Empty"
            };
            Chip::new(
                status,
                if model.card_inserted {
                    Tone::Success
                } else {
                    Tone::Neutral
                },
            )
            .small()
            .show(ui);
            let mut wp = model.card_write_protected;
            if ui
                .add_enabled(
                    model.card_inserted,
                    egui::Checkbox::new(&mut wp, "Write-protect"),
                )
                .changed()
            {
                action = Some(ManagerAction::SetWriteProtect(wp));
            }
            if model.card_inserted && ui.add(Button::secondary("Eject").small()).clicked() {
                action = Some(ManagerAction::EjectCard);
            }
            if model.card_inserted && ui.add(Button::secondary("Export…").small()).clicked() {
                action = Some(ManagerAction::ExportCard);
            }
            if ui.add(Button::secondary("New card").small()).clicked() {
                action = Some(ManagerAction::NewCard);
            }
        });
        ui.add_space(space::XS);
        if model.cards.is_empty() {
            ui.label(text::help(
                "No cards stored yet. Create one to start saving.",
            ));
        } else {
            egui::Grid::new("neogeo_cards_grid")
                .num_columns(4)
                .striped(true)
                .show(ui, |ui| {
                    for card in &model.cards {
                        ui.label(&card.label);
                        ui.label(text::help(format!("gen {}", card.generation)));
                        if card.write_protected {
                            Chip::new("Locked", Tone::Warning).small().show(ui);
                        } else {
                            Chip::new("Writable", Tone::Neutral).small().show(ui);
                        }
                        if card.active {
                            Chip::new("Active", Tone::Accent).small().show(ui);
                        } else if ui.add(Button::secondary("Insert").small()).clicked() {
                            action = Some(ManagerAction::InsertCard(card.id));
                        }
                        ui.end_row();
                    }
                });
        }
    }

    ui.add_space(space::MD);
    ui.label(text::label("Cabinet & backup RAM"));
    if !model.is_mvs {
        ui.label(text::help(
            "AES home consoles have no cabinet backup RAM, DIP switches, or RTC battery.",
        ));
    } else {
        let cab_id = model.cabinet_id.as_deref().unwrap_or("—");
        ui.label(format!(
            "Cabinet ID: {cab_id}   ·   64 KiB backup RAM (gen {})",
            model.cabinet_generation
        ));
        if let Some(notice) = &model.bios_change_notice {
            ui.add_space(space::XS);
            ui.label(egui::RichText::new(notice).color(DARK.warning_text));
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add(Button::secondary("Keep backup RAM").small())
                    .clicked()
                {
                    action = Some(ManagerAction::BiosMigration(BiosMigrationChoice::Keep));
                }
                if ui
                    .add(Button::secondary("Fresh generation").small())
                    .clicked()
                {
                    action = Some(ManagerAction::BiosMigration(
                        BiosMigrationChoice::FreshGeneration,
                    ));
                }
                if ui.add(Button::secondary("New cabinet").small()).clicked() {
                    action = Some(ManagerAction::BiosMigration(
                        BiosMigrationChoice::NewCabinet,
                    ));
                }
            });
        }
    }

    ui.add_space(space::LG);
    ui.horizontal(|ui| {
        if ui.add(Button::primary("Done")).clicked() {
            action = Some(ManagerAction::Close);
        }
    });
    action
}
