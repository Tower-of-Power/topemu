// SPDX-License-Identifier: MPL-2.0
//! Cabinet settings and whole-set diagnostics (ADR-0075).
use super::{FamilyDesktop, one_page};
use top_content::arcade::{Error, RomError};
use top_host_api::{OptionCategory, OptionDef};
use top_i18n::{LocaleSnapshot, t};
use top_runtime::start::StartError;
pub(crate) static DESKTOP: &dyn FamilyDesktop = &Arcade;
struct Arcade;
impl FamilyDesktop for Arcade {
    fn arrange(&self, mut rows: Vec<OptionDef>) -> (Vec<OptionCategory>, Vec<OptionDef>) {
        for row in &mut rows {
            row.category = None;
        }
        one_page(rows)
    }
    fn problem(&self, error: &StartError, locale: &LocaleSnapshot) -> Option<String> {
        let StartError::Content(error) = error else {
            return None;
        };
        Some(match error.downcast_ref::<Error>()? {
            Error::Rom(RomError::Missing(name)) => {
                t!(locale => "error-arcade-missing", member = *name)
            }
            Error::Rom(RomError::WrongLength(name) | RomError::WrongHash(name)) => {
                t!(locale => "error-arcade-wrong", member = *name)
            }
            Error::MissingDisk(name) => {
                t!(locale => "error-arcade-missing",member=format!("{name}.chd"))
            }
            Error::WrongDisk(name) => {
                t!(locale => "error-arcade-wrong",member=format!("{name}.chd"))
            }
            Error::UnknownSet(name) => t!(locale => "error-arcade-set",name=name.as_str()),
            Error::InvalidMarker => locale.t("error-arcade-marker"),
            _ => return None,
        })
    }
}
