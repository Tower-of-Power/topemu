// SPDX-License-Identifier: MPL-2.0
//! Diagnostics for incomplete or mismatched CPS Changer game units.
use super::FamilyDesktop;
use top_content::arcade::{Error, RomError};
use top_i18n::{LocaleSnapshot, t};
use top_runtime::start::StartError;

pub(crate) static DESKTOP: &dyn FamilyDesktop = &Home;
struct Home;
impl FamilyDesktop for Home {
    fn problem(&self, error: &StartError, locale: &LocaleSnapshot) -> Option<String> {
        let StartError::Content(error) = error else {
            return None;
        };
        Some(match error.downcast_ref::<Error>()? {
            Error::Rom(RomError::Missing(name)) => {
                t!(locale => "error-cps-changer-missing", member = *name)
            }
            Error::Rom(RomError::WrongLength(name) | RomError::WrongHash(name)) => {
                t!(locale => "error-cps-changer-wrong", member = *name)
            }
            Error::UnknownSet(_) | Error::InvalidMarker => locale.t("error-cps-changer-set"),
            _ => return None,
        })
    }
}
