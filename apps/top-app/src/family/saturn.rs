// SPDX-License-Identifier: MPL-2.0
//! Name the required stock boot ROM group in the player's language.

use top_content::firmware::saturn::images;
use top_i18n::{LocaleSnapshot, t};
use top_runtime::start::{FirmwareFault, StartError};

use super::FamilyDesktop;
use crate::load_error::slot_name;

pub(crate) static DESKTOP: &dyn FamilyDesktop = &Saturn;

struct Saturn;

impl FamilyDesktop for Saturn {
    fn problem(&self, error: &StartError, locale: &LocaleSnapshot) -> Option<String> {
        let StartError::Firmware(error) = error else {
            return None;
        };
        let image = match &error.fault {
            FirmwareFault::Missing(missing) => missing.first()?,
            FirmwareFault::Wrong { image, .. } | FirmwareFault::Unusable { image, .. } => image,
            FirmwareFault::Catalogue(_) => return None,
        };
        let slot = slot_name(locale, image.slot);
        let hashes = images(image.slot)
            .map(|rom| rom.sha1)
            .collect::<Vec<_>>()
            .join(", ");
        Some(if matches!(error.fault, FirmwareFault::Missing(_)) {
            t!(locale => "error-saturn-missing", slot = slot.as_str(), sha1 = hashes.as_str())
        } else {
            t!(locale => "error-saturn-unusable", slot = slot.as_str(), sha1 = hashes.as_str())
        })
    }
}
