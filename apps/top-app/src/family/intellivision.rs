// SPDX-License-Identifier: MPL-2.0
//! Firmware visibility for the optional Intellivoice (ADR-0050).

use top_content::firmware::Slot;
use top_runtime::config::Config;
use top_session::intv::INTV_VOICE_KEY;

use super::FamilyDesktop;

pub(crate) static DESKTOP: &dyn FamilyDesktop = &Intellivision;

struct Intellivision;

impl FamilyDesktop for Intellivision {
    fn unused_firmware(&self, config: &Config) -> &'static [Slot] {
        let enabled = std::iter::once(&config.options)
            .chain(config.game_options.values())
            .any(|options| {
                options
                    .get(INTV_VOICE_KEY)
                    .is_some_and(|value| value == "on")
            });
        if enabled { &[] } else { &[Slot::IntvSpeech] }
    }
}
