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

/// One saved multi-slot MVS cabinet definition (up to 6 games, one backup-RAM image).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CabinetDefEntry {
    pub id: [u8; 16],
    pub name: String,
    pub variant_key: String,
    pub variant_name: String,
    pub slot_count: u8,
    pub filled_slots: u8,
    pub generation: u64,
}

/// One Neo Geo game available to assign to a multi-slot cabinet slot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LibraryGameChoice {
    pub label: String,
    pub path: String,
}

/// Draft state for the "Build a cabinet" panel inside [`ManagerWindow`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CabinetBuilderDraft {
    pub name: String,
    /// Board variant key (`"mv-2b"`, `"mv-2f"`, `"mv-4"`, `"mv-4f"`, `"mv-6"`, `"mv-6f"`).
    pub variant_key: String,
    /// Selected game path per slot (`0..6`); empty string means empty slot.
    pub slots: [String; 6],
}

impl Default for CabinetBuilderDraft {
    fn default() -> Self {
        Self {
            name: "My 4-slot cabinet".into(),
            variant_key: "mv-4f".into(),
            slots: core::array::from_fn(|_| String::new()),
        }
    }
}

/// Supported multi-slot board choices in the cabinet builder: `(key, label, slot_count)`.
pub const MULTISLOT_BOARDS: [(&str, &str, u8); 6] = [
    ("mv-2b", "MV-2B (2 slots)", 2),
    ("mv-2f", "MV-2F (2 slots)", 2),
    ("mv-4", "MV-4 (4 slots)", 4),
    ("mv-4f", "MV-4F (4 slots)", 4),
    ("mv-6", "MV-6 (6 slots)", 6),
    ("mv-6f", "MV-6F (6 slots)", 6),
];

fn multislot_board_info(key: &str) -> (&'static str, &'static str, u8) {
    MULTISLOT_BOARDS
        .into_iter()
        .find(|(k, _, _)| *k == key)
        .unwrap_or(("mv-4f", "MV-4F (4 slots)", 4))
}

/// Immutable snapshot rendered by [`ManagerWindow`].
#[derive(Clone, Debug, Default, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent cabinet and card status flags.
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
    pub active_slot: u8,
    pub slot_count: u8,
    pub led1: u8,
    pub led2: u8,
    pub marquee_lamp: Option<u8>,
    pub saved_cabinets: Vec<CabinetDefEntry>,
    pub library_games: Vec<LibraryGameChoice>,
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
    Coin3,
    Coin4,
    NextGame,
    PrevGame,
    SaveAndLaunchCabinet(CabinetBuilderDraft),
    LaunchCabinet([u8; 16]),
    DeleteCabinet([u8; 16]),
}

/// Persistent open/close state for the memory-card & cabinet manager window.
#[derive(Default)]
pub struct ManagerWindow {
    open: bool,
    builder: CabinetBuilderDraft,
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
            .id(Id::unique("neogeo_manager_window"))
            .open(&mut keep_open)
            .collapsible(false)
            .resizable(true)
            .default_size(vec2(520., 540.))
            .anchor(Align2::CENTER_CENTER, vec2(0., 0.))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    action = draw_contents(ui, model, &mut self.builder);
                });
            });
        if !keep_open || action == Some(ManagerAction::Close) {
            self.open = false;
            return Some(ManagerAction::Close);
        }
        action
    }
}

#[allow(clippy::too_many_lines)] // Keep the manager sections and their actions together.
fn draw_contents(
    ui: &mut Ui,
    model: &ManagerModel,
    builder: &mut CabinetBuilderDraft,
) -> Option<ManagerAction> {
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
    if model.has_card_slot {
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
    } else {
        ui.label(text::help(
            "This board variant has no physical memory-card slot. Card reads return open bus.",
        ));
    }

    ui.add_space(space::MD);
    ui.label(text::label("Cabinet & backup RAM"));
    if model.is_mvs {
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
    } else {
        ui.label(text::help(
            "AES home consoles have no cabinet backup RAM, DIP switches, or RTC battery.",
        ));
    }

    if model.slot_count > 1 {
        ui.add_space(space::MD);
        ui.label(text::label("Multi-slot cabinet"));
        ui.horizontal_wrapped(|ui| {
            Chip::new(
                &format!("Slot {} / {}", model.active_slot + 1, model.slot_count),
                Tone::Accent,
            )
            .small()
            .show(ui);
            ui.label(text::help(format!(
                "LED 1: {:02X}   ·   LED 2: {:02X}",
                model.led1, model.led2
            )));
            for idx in 0..model.slot_count {
                let lit = model.marquee_lamp == Some(idx);
                Chip::new(
                    &format!("M{}", idx + 1),
                    if lit { Tone::Success } else { Tone::Neutral },
                )
                .small()
                .show(ui);
            }
        });
        ui.add_space(space::XS);
        ui.horizontal_wrapped(|ui| {
            if ui.add(Button::secondary("Prev game").small()).clicked() {
                action = Some(ManagerAction::PrevGame);
            }
            if ui.add(Button::secondary("Next game").small()).clicked() {
                action = Some(ManagerAction::NextGame);
            }
            if ui.add(Button::secondary("Coin 3").small()).clicked() {
                action = Some(ManagerAction::Coin3);
            }
            if ui.add(Button::secondary("Coin 4").small()).clicked() {
                action = Some(ManagerAction::Coin4);
            }
        });
    }

    ui.add_space(space::MD);
    ui.label(text::label("Build a cabinet"));
    ui.label(text::help(
        "Group up to 6 Neo Geo games in one MVS cabinet with its own shared 64 KiB backup RAM.",
    ));
    ui.horizontal(|ui| {
        ui.label("Name");
        ui.add(egui::TextEdit::singleline(&mut builder.name).desired_width(180.));
        let (_, selected_label, builder_slots) = multislot_board_info(&builder.variant_key);
        egui::ComboBox::from_id_salt("neogeo_cabinet_board")
            .selected_text(selected_label)
            .show_ui(ui, |ui| {
                for (key, label, _) in MULTISLOT_BOARDS {
                    ui.selectable_value(&mut builder.variant_key, key.into(), label);
                }
            });
        let _ = builder_slots;
    });
    let (_, _, builder_slots) = multislot_board_info(&builder.variant_key);
    egui::Grid::new("neogeo_cabinet_slots_grid")
        .num_columns(2)
        .show(ui, |ui| {
            for slot in 0..usize::from(builder_slots) {
                ui.label(format!("Slot {}", slot + 1));
                let current_label = if builder.slots[slot].is_empty() {
                    "(Empty)"
                } else {
                    model
                        .library_games
                        .iter()
                        .find(|g| g.path == builder.slots[slot])
                        .map_or("(Selected file)", |g| g.label.as_str())
                };
                egui::ComboBox::from_id_salt(("neogeo_cabinet_slot", slot))
                    .selected_text(current_label)
                    .width(300.)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut builder.slots[slot], String::new(), "(Empty)");
                        for game in &model.library_games {
                            ui.selectable_value(
                                &mut builder.slots[slot],
                                game.path.clone(),
                                &game.label,
                            );
                        }
                    });
                ui.end_row();
            }
        });
    ui.add_space(space::XS);
    if ui
        .add(Button::secondary("Build & launch cabinet").small())
        .clicked()
    {
        action = Some(ManagerAction::SaveAndLaunchCabinet(builder.clone()));
    }

    if !model.saved_cabinets.is_empty() {
        ui.add_space(space::SM);
        ui.label(text::label("Saved cabinets"));
        egui::Grid::new("neogeo_saved_cabinets_grid")
            .num_columns(5)
            .striped(true)
            .show(ui, |ui| {
                for cab in &model.saved_cabinets {
                    ui.label(&cab.name);
                    ui.label(text::help(&cab.variant_name));
                    ui.label(text::help(format!(
                        "{}/{} games",
                        cab.filled_slots, cab.slot_count
                    )));
                    ui.label(text::help(format!("gen {}", cab.generation)));
                    ui.horizontal(|ui| {
                        if ui.add(Button::secondary("Launch").small()).clicked() {
                            action = Some(ManagerAction::LaunchCabinet(cab.id));
                        }
                        if ui.add(Button::secondary("Delete").small()).clicked() {
                            action = Some(ManagerAction::DeleteCabinet(cab.id));
                        }
                    });
                    ui.end_row();
                }
            });
    }

    ui.add_space(space::LG);
    ui.horizontal(|ui| {
        if ui.add(Button::primary("Done")).clicked() {
            action = Some(ManagerAction::Close);
        }
    });
    action
}
