// SPDX-License-Identifier: MPL-2.0
//! The handheld's rows in the system tabs of the docked settings page.

use top_host_api::{OptionCategory, OptionDef};
use top_i18n::{LocaleSnapshot, t};
use top_runtime::start::StartError;
use top_session::wswan::{BootError, ORIENTATION_KEY, OUTPUT_KEY};

use super::{FamilyDesktop, general};

pub(crate) static DESKTOP: &dyn FamilyDesktop = &WonderSwan;

struct WonderSwan;

impl FamilyDesktop for WonderSwan {
    fn arrange(&self, mut rows: Vec<OptionDef>) -> (Vec<OptionCategory>, Vec<OptionDef>) {
        for row in &mut rows {
            let page = match row.key.as_str() {
                ORIENTATION_KEY => "video",
                OUTPUT_KEY => "audio",
                _ => "general",
            };
            row.category = Some(page.into());
        }
        let audio = OptionCategory {
            key: "audio".into(),
            label: "Audio".into(),
            description: String::new(),
        };
        (vec![general(), audio], rows)
    }

    fn problem(&self, error: &StartError, locale: &LocaleSnapshot) -> Option<String> {
        let StartError::Content(error) = error else {
            return None;
        };
        match error.downcast_ref()? {
            BootError::Cartridge => Some(t!(locale => "error-wswan-cartridge")),
            _ => None,
        }
    }
}
