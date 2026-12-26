// SPDX-License-Identifier: MPL-2.0
//! The desktop and living room share the same HDR values and edits.
use super::{ComboBox, SettingsEdit, Ui, VideoPage, focus_ring, text};
use top_gfx::hdr::{AutoHdrMode, HdrSettings};
use top_i18n::t;

/// Edit one preference at a time so several pad actions in one pass compose.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HdrEdit {
    Mode(AutoHdrMode),
    PaperWhite(Option<u16>),
    Peak(Option<u16>),
}

pub(crate) fn rows(settings: HdrSettings) -> [HdrEdit; 3] {
    [
        HdrEdit::Mode(settings.mode),
        HdrEdit::PaperWhite(settings.paper_white_nits),
        HdrEdit::Peak(settings.peak_nits),
    ]
}

impl HdrEdit {
    pub(crate) fn label(self) -> String {
        match self {
            Self::Mode(_) => t!("option-auto-hdr"),
            Self::PaperWhite(_) => t!("option-auto-hdr-white"),
            Self::Peak(_) => t!("option-auto-hdr-peak"),
        }
    }

    pub(crate) fn value(self) -> String {
        match self {
            Self::Mode(AutoHdrMode::Off) => t!("option-auto-hdr-off"),
            Self::Mode(AutoHdrMode::Subtle) => t!("option-auto-hdr-subtle"),
            Self::Mode(AutoHdrMode::Balanced) => t!("option-auto-hdr-balanced"),
            Self::Mode(AutoHdrMode::Vivid) => t!("option-auto-hdr-vivid"),
            Self::PaperWhite(None) | Self::Peak(None) => t!("option-auto-hdr-auto"),
            Self::PaperWhite(Some(nits)) | Self::Peak(Some(nits)) => {
                t!("option-auto-hdr-nits", nits = nits)
            }
        }
    }

    pub(crate) fn help(self) -> String {
        match self {
            Self::Mode(_) => t!("option-auto-hdr-help"),
            Self::PaperWhite(_) => t!("option-auto-hdr-white-help"),
            Self::Peak(_) => t!("option-auto-hdr-peak-help"),
        }
    }

    pub(crate) fn step(self, forward: bool) -> Self {
        let choices = self.choices();
        let index = choices.iter().position(|&value| value == self).unwrap();
        let offset = if forward { 1 } else { choices.len() - 1 };
        choices[(index + offset) % choices.len()]
    }

    fn choices(self) -> Vec<Self> {
        match self {
            Self::Mode(_) => vec![
                Self::Mode(AutoHdrMode::Off),
                Self::Mode(AutoHdrMode::Subtle),
                Self::Mode(AutoHdrMode::Balanced),
                Self::Mode(AutoHdrMode::Vivid),
            ],
            Self::PaperWhite(now) => levels(
                &[80, 100, 120, 150, 180, 200, 203, 220, 250, 300, 350, 400],
                now,
                Self::PaperWhite,
            ),
            Self::Peak(now) => levels(
                &[
                    300, 400, 500, 600, 800, 1000, 1200, 1500, 1600, 2000, 4000, 10_000,
                ],
                now,
                Self::Peak,
            ),
        }
    }
}

fn levels(values: &[u16], now: Option<u16>, make: fn(Option<u16>) -> HdrEdit) -> Vec<HdrEdit> {
    let mut choices = vec![make(None)];
    choices.extend(values.iter().map(|&nits| make(Some(nits))));
    // Step from a custom calibration to the nearest preset in either direction.
    if let Some(nits) = now
        && let Err(index) = values.binary_search(&nits)
    {
        choices.insert(index + 1, make(now));
    }
    choices
}

pub(super) fn show(ui: &mut Ui, page: &VideoPage, edits: &mut Vec<SettingsEdit>) {
    for (index, row) in rows(page.hdr).into_iter().enumerate() {
        let mut picked = row;
        ui.horizontal_wrapped(|ui| {
            let caption = ui.label(text::label(row.label()));
            let response = ComboBox::from_id_salt(("auto hdr", index))
                .selected_text(row.value())
                .show_ui(ui, |ui| {
                    for choice in row.choices() {
                        ui.selectable_value(&mut picked, choice, choice.value());
                    }
                })
                .response
                .labelled_by(caption.id);
            focus_ring(ui, &response);
        });
        if picked != row {
            edits.push(SettingsEdit::Hdr(picked));
        }
        if index == 0
            && let Some(note) = &page.hdr_note
        {
            ui.label(text::help(note.as_str()));
        }
        ui.label(text::help(row.help()));
        if page.hdr.mode == AutoHdrMode::Off {
            break;
        }
    }
}
