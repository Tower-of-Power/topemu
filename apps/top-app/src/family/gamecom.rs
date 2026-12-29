// SPDX-License-Identifier: MPL-2.0
//! The Game.com on the desktop (ADR-0052).

use top_content::Family;
use top_host_api::{OptionCategory, OptionDef};
use top_i18n::{LocaleSnapshot, t};
use top_runtime::start::{FirmwareFault, Image, StartError};
use top_session::{GAMECOM_MODEL_KEY, GamecomBootError, gamecom::CartridgeError};

use super::{FamilyDesktop, general};
use crate::{attached::Slot, load_error::slot_name};

pub(crate) static DESKTOP: &dyn FamilyDesktop = &Gamecom;

struct Gamecom;

/// The first slot holds the game itself. The Pocket Pro has no second one.
const SLOTS: &[Slot] = &[Slot {
    family: Family::Gamecom,
    role: "cartridge.2",
    label: "library-slot-gamecom-second",
}];

impl FamilyDesktop for Gamecom {
    fn arrange(&self, mut rows: Vec<OptionDef>) -> (Vec<OptionCategory>, Vec<OptionDef>) {
        let general = general();
        for row in &mut rows {
            let (page, help) = if row.key == GAMECOM_MODEL_KEY {
                (
                    general.key.as_str(),
                    "The console that runs the game. It changes the next time the game starts.",
                )
            } else {
                ("video", "The colors of the five shades of the screen.")
            };
            row.category = Some(page.into());
            help.clone_into(&mut row.description);
        }
        (vec![general], rows)
    }

    fn slots(&self) -> &'static [Slot] {
        SLOTS
    }

    fn problem(&self, error: &StartError, locale: &LocaleSnapshot) -> Option<String> {
        Some(match error {
            StartError::Firmware(error) => firmware_text(locale, &error.fault)?,
            StartError::NoSlot { role } => {
                let slot = SLOTS.iter().find(|slot| slot.role == role)?;
                t!(locale => "error-gamecom-no-slot", slot = locale.t(slot.label))
            }
            StartError::Content(error) => match error.downcast_ref()? {
                GamecomBootError::Cartridge(error) => cartridge_text(locale, *error),
                _ => return None,
            },
            StartError::Start(_) => return None,
        })
    }
}

fn firmware_text(locale: &LocaleSnapshot, fault: &FirmwareFault) -> Option<String> {
    let name = |image: &Image| {
        let slot = slot_name(locale, image.slot);
        t!(
            locale => "error-gamecom-firmware-image",
            slot = slot.as_str(),
            size = image.len.to_string(),
            sha1 = image.sha1
        )
    };
    Some(match fault {
        FirmwareFault::Missing(images) => {
            let names: Vec<_> = images.iter().map(name).collect();
            t!(locale => "error-gamecom-firmware-missing", images = names.join("; "))
        }
        // The slots of this family say what is wrong in words of their own.
        FirmwareFault::Wrong { image, sha1, .. } => t!(
            locale => "error-gamecom-firmware-unusable",
            image = name(image),
            detail = sha1.as_str()
        ),
        FirmwareFault::Unusable { image, detail } => t!(
            locale => "error-gamecom-firmware-unusable",
            image = name(image),
            detail = detail.as_str()
        ),
        FirmwareFault::Catalogue(_) => return None,
    })
}

/// The words for a cartridge image the slot cannot hold.
fn cartridge_text(locale: &LocaleSnapshot, error: CartridgeError) -> String {
    match error {
        CartridgeError::Empty => t!(locale => "error-gamecom-cart-empty"),
        CartridgeError::TooLarge(len) | CartridgeError::NotPowerOfTwo(len) => {
            t!(locale => "error-gamecom-cart-size", size = len.to_string())
        }
    }
}
