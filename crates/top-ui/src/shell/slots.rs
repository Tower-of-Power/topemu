// SPDX-License-Identifier: MPL-2.0
use egui::{
    Button, ColorImage, Frame, Id, RichText, ScrollArea, TextureHandle, TextureOptions, Ui, vec2,
};

use top_i18n::t;

use super::{ShellCommand, ShellModel, focus_ring};
use crate::{
    ListFocus,
    design::{self, radius, space, text},
};

pub const SLOT_COUNT: usize = 10;
const NUMBERS: [SlotNumber; SLOT_COUNT] = [
    SlotNumber(1),
    SlotNumber(2),
    SlotNumber(3),
    SlotNumber(4),
    SlotNumber(5),
    SlotNumber(6),
    SlotNumber(7),
    SlotNumber(8),
    SlotNumber(9),
    SlotNumber(10),
];

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct SlotNumber(u8);

impl Default for SlotNumber {
    fn default() -> Self {
        NUMBERS[0]
    }
}

impl SlotNumber {
    #[must_use]
    pub fn new(number: u8) -> Option<Self> {
        number
            .checked_sub(1)
            .and_then(|index| NUMBERS.get(usize::from(index)))
            .copied()
    }

    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }

    /// Index into a game's slot snapshot, ordered from slot 1 to slot 10.
    #[must_use]
    pub fn index(self) -> usize {
        usize::from(self.0 - 1)
    }

    pub(super) fn adjacent(self, forward: bool) -> Self {
        let offset = if forward { 1 } else { SLOT_COUNT - 1 };
        NUMBERS[(self.index() + offset) % SLOT_COUNT]
    }
}

/// A checked borrow of RGB8 pixels from the host's F3b slot inspection.
#[derive(Clone, Copy, Debug)]
pub struct SlotThumbnail<'a> {
    size: [usize; 2],
    rgb: &'a [u8],
}

impl<'a> SlotThumbnail<'a> {
    #[must_use]
    pub fn from_rgb(size: [usize; 2], rgb: &'a [u8]) -> Option<Self> {
        let [width, height] = size;
        let len = width.checked_mul(height)?.checked_mul(3)?;
        (len > 0 && rgb.len() == len).then_some(Self { size, rgb })
    }

    /// Width and height, in pixels.
    #[must_use]
    pub fn size(&self) -> [usize; 2] {
        self.size
    }

    /// The pixels, three bytes each, row by row.
    #[must_use]
    pub fn rgb(&self) -> &'a [u8] {
        self.rgb
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SavedSlot<'a> {
    pub label: &'a str,
    /// When the slot file was written, formatted by the shell for display
    /// (as `LastPlayed::label`). The file carries no host time of its own.
    pub saved: Option<&'a str>,
    pub field: u64,
    pub thumbnail: Option<SlotThumbnail<'a>>,
}

struct PreviewTexture {
    size: [usize; 2],
    rgb: Vec<u8>,
    handle: TextureHandle,
}

#[derive(Default)]
pub(super) struct SlotPicker {
    focus: ListFocus<SlotNumber>,
    return_to: Option<Id>,
    open: bool,
    texture: Option<PreviewTexture>,
    /// The saved slot a Save would replace, waiting for the user to confirm.
    confirm: Option<SlotNumber>,
    focus_confirm: bool,
    save_button: Option<Id>,
}

impl SlotPicker {
    pub(super) fn open(&mut self, opener: Id, slot: SlotNumber) {
        self.return_to = Some(opener);
        self.focus.request(slot);
        self.open = true;
        self.confirm = None;
    }

    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    /// Put the picker away without a choice, as Escape does: Guide over the
    /// game closes it (UX-A4).
    pub(super) fn close(&mut self) {
        if self.open {
            self.open = false;
            self.confirm = None;
            self.reset_texture();
        }
    }

    pub(super) fn restore_focus(&mut self, ui: &Ui, opener: Id) {
        if !self.open && self.return_to == Some(opener) {
            // The modal's layer is still active on the pass after dismissal.
            // Wait for that layer to leave before focusing the menu button.
            if ui.memory(|memory| memory.is_above_modal_layer(ui.layer_id())) {
                self.return_to = None;
                ui.memory_mut(|memory| memory.request_focus(opener));
            } else {
                ui.ctx().request_repaint();
            }
        }
    }

    pub(super) fn reset_texture(&mut self) {
        self.texture = None;
    }

    pub(super) fn show(
        &mut self,
        ui: &Ui,
        slots: &[Option<SavedSlot<'_>>; SLOT_COUNT],
        selected: &mut SlotNumber,
        model: &ShellModel<'_>,
        commands: &mut Vec<ShellCommand>,
    ) {
        if !self.open {
            return;
        }
        let id = Id::unique("shell save slots");
        // No entrance fade, as the settings window (F10b): the keyboard
        // lands on a row that is already drawn.
        let dialog = design::modal(id).show(ui.ctx(), |ui| {
            // Name egui's own dialog node, the modal area's root.
            ui.ctx().accesskit_node_builder(id, |n| {
                n.set_label(t!("shell-slots-title"));
                n.set_modal();
            });
            ui.label(text::heading(t!("shell-slots-title")));
            if slots.iter().all(Option::is_none) {
                ui.label(RichText::new(t!("shell-slots-empty")).strong());
                // Without a picture to save, the reason under the
                // buttons is the instruction to follow, not this one.
                if !model.save_needs_advance() {
                    ui.label(RichText::new(t!("shell-slots-empty-help")).weak());
                }
            }
            ui.add_space(space::SM);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    let height = (ui.ctx().content_rect().height() - 150.).clamp(54., 260.);
                    self.focus.show_rows(
                        ui,
                        ScrollArea::vertical()
                            .max_height(height)
                            .auto_shrink([true, true]),
                        &NUMBERS,
                        24.,
                        true,
                        |ui, &number, _, tab_stop| {
                            let label = if slots[number.index()].is_some() {
                                t!("shell-slots-row-saved", slot = number.get())
                            } else {
                                t!("shell-slots-row-empty", slot = number.get())
                            };
                            let sense = if tab_stop {
                                egui::Sense::click()
                            } else {
                                egui::Sense::CLICK
                            };
                            // `add_sized` would centre the text; rows align left.
                            let response = ui.add(
                                Button::selectable(tab_stop, label)
                                    .min_size(vec2(132., 24.))
                                    .sense(sense),
                            );
                            ui.ctx().accesskit_node_builder(response.id, |node| {
                                node.set_selected(tab_stop);
                            });
                            if response.clicked()
                                || ui.input(|input| {
                                    input.has_accesskit_action_request(
                                        response.id,
                                        egui::accesskit::Action::Focus,
                                    )
                                })
                            {
                                response.request_focus();
                            }
                            focus_ring(ui, &response);
                            response
                        },
                    );
                });
                if let Some(&next) = self.focus.row()
                    && next != *selected
                {
                    *selected = next;
                    commands.push(ShellCommand::SelectSlot(next));
                }
                if self.confirm != Some(*selected) {
                    self.confirm = None;
                }
                ui.vertical(|ui| self.preview(ui, slots[selected.index()]));
            });
            design::divider(ui, space::MD);
            if self.confirm == Some(*selected) {
                self.confirm_overwrite(ui, *selected, !model.status.rejoining, commands);
                return;
            }
            let saved = slots[selected.index()].is_some();
            self.actions(ui, *selected, saved, model, commands);
        });
        if dialog.should_close() {
            self.open = false;
            self.reset_texture();
            ui.ctx().request_repaint();
        }
    }

    fn actions(
        &mut self,
        ui: &mut Ui,
        selected: SlotNumber,
        saved: bool,
        model: &ShellModel<'_>,
        commands: &mut Vec<ShellCommand>,
    ) {
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !model.status.integrity && !model.status.rejoining && saved,
                    design::Button::secondary(&t!("shell-slots-load")),
                )
                .clicked()
            {
                commands.push(ShellCommand::LoadSlot(selected));
                ui.close();
            }
            let ready = !model.save_needs_advance();
            let can_save = ready
                && !model.status.rejoining
                && model.game.is_some_and(|game| game.video.is_some());
            let mut save =
                ui.add_enabled(can_save, design::Button::secondary(&t!("shell-slots-save")));
            if !ready {
                // The reason is also the control's description, so a screen
                // reader says why Save is dimmed (the session saves only
                // with a completed picture: `save_slot`).
                let reason = t!("shell-save-needs-picture-in-picker");
                save = save.on_disabled_hover_text(reason.as_str());
                ui.ctx().accesskit_node_builder(save.id, |node| {
                    node.set_description(reason);
                });
            }
            self.save_button = Some(save.id);
            if save.clicked() {
                if saved {
                    self.confirm = Some(selected);
                    self.focus_confirm = true;
                } else {
                    commands.push(ShellCommand::SaveSlot(selected));
                    ui.close();
                }
            }
            if ui
                .add(design::Button::ghost(&t!("shell-slots-close")))
                .clicked()
            {
                ui.close();
            }
        });
        if model.save_needs_advance() {
            ui.add(egui::Label::new(t!("shell-save-needs-picture-in-picker")).wrap());
        }
    }

    /// Replacing a save cannot be undone, so the picker asks first. The
    /// focus goes to Cancel, and Cancel returns it to Save.
    fn confirm_overwrite(
        &mut self,
        ui: &mut Ui,
        slot: SlotNumber,
        ready: bool,
        commands: &mut Vec<ShellCommand>,
    ) {
        ui.label(t!("shell-slots-replace-question", slot = slot.get()));
        ui.horizontal(|ui| {
            if ui
                .add_enabled(ready, design::Button::danger(&t!("shell-slots-replace")))
                .clicked()
            {
                commands.push(ShellCommand::SaveSlot(slot));
                self.confirm = None;
                ui.close();
            }
            let cancel_id = ui.next_auto_id();
            if std::mem::take(&mut self.focus_confirm) {
                ui.memory_mut(|memory| memory.request_focus(cancel_id));
            }
            if ui
                .add(design::Button::secondary(&t!("dialog-cancel")))
                .clicked()
            {
                self.confirm = None;
                if let Some(save) = self.save_button {
                    ui.memory_mut(|memory| memory.request_focus(save));
                }
            }
        });
    }

    fn preview(&mut self, ui: &mut Ui, slot: Option<SavedSlot<'_>>) {
        let thumbnail = slot.and_then(|slot| slot.thumbnail);
        if let Some(thumb) = thumbnail {
            if !self
                .texture
                .as_ref()
                .is_some_and(|texture| texture.size == thumb.size && texture.rgb == thumb.rgb)
            {
                let image = ColorImage::from_rgb(thumb.size, thumb.rgb);
                let handle =
                    ui.ctx()
                        .load_texture("save slot thumbnail", image, TextureOptions::NEAREST);
                self.texture = Some(PreviewTexture {
                    size: thumb.size,
                    rgb: thumb.rgb.to_vec(),
                    handle,
                });
            }
        } else {
            self.reset_texture();
        }
        Frame::new()
            .fill(design::DARK.sunken)
            .corner_radius(radius::MD)
            .inner_margin(4)
            .show(ui, |ui| {
                if let Some(texture) = &self.texture {
                    // Twice the thumbnail's size, with square pixels kept.
                    ui.add(
                        egui::Image::from_texture(&texture.handle)
                            .fit_to_exact_size(vec2(192., 144.))
                            .alt_text(t!("shell-slots-thumbnail")),
                    );
                } else {
                    ui.allocate_ui_with_layout(
                        vec2(192., 144.),
                        egui::Layout::centered_and_justified(egui::Direction::TopDown),
                        |ui| {
                            ui.label(RichText::new(t!("shell-slots-no-preview")).weak());
                        },
                    );
                }
            });
        if let Some(slot) = slot {
            if !slot.label.is_empty() {
                ui.add(egui::Label::new(RichText::new(slot.label).strong()).truncate());
            }
            if let Some(saved) = slot.saved {
                ui.label(t!("shell-slots-saved-at", saved = saved));
            }
            ui.label(RichText::new(t!("shell-slots-field", field = slot.field.to_string())).weak());
        }
    }
}
