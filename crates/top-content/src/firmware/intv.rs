// SPDX-License-Identifier: MPL-2.0
//! Intellivision firmware identities (ADR-0050). The lengths and digests are
//! the console's own table. The GROM and the optional speech ROM have the
//! same length, so only the digest distinguishes their slots.

use top_core::intv::{FIRMWARE, FirmwareIdentity, FirmwareRole, Model};

use super::{Known, Slot};

/// The slots with the image each one takes.
const SLOTS: [(Slot, FirmwareRole, Option<Model>); 5] = [
    (
        Slot::IntvExec,
        FirmwareRole::Executive,
        Some(Model::MasterComponent),
    ),
    (
        Slot::IntvSearsExec,
        FirmwareRole::Executive,
        Some(Model::Sears),
    ),
    (
        Slot::IntvTwoExec,
        FirmwareRole::Executive,
        Some(Model::IntellivisionII),
    ),
    (Slot::IntvGrom, FirmwareRole::Grom, None),
    (Slot::IntvSpeech, FirmwareRole::SpeechRom, None),
];

/// The image a slot takes. `None` for the slot of another system.
#[must_use]
pub fn image(slot: Slot) -> Option<&'static FirmwareIdentity> {
    let (_, role, model) = SLOTS.into_iter().find(|(own, ..)| *own == slot)?;
    FIRMWARE
        .iter()
        .find(|image| image.role == role && image.model == model)
}

/// The two slots a model starts from: its Executive and the graphics ROM.
#[must_use]
pub const fn slots(model: Model) -> [Slot; 2] {
    let executive = match model {
        Model::MasterComponent => Slot::IntvExec,
        Model::Sears => Slot::IntvSearsExec,
        Model::IntellivisionII => Slot::IntvTwoExec,
    };
    [executive, Slot::IntvGrom]
}

pub(super) fn identify(size: u64, sha1: &str) -> Option<Known> {
    SLOTS.into_iter().find_map(|(slot, ..)| {
        let image = image(slot)?;
        (image.bytes as u64 == size && image.sha1 == sha1).then_some(Known {
            slot,
            sha1: image.sha1,
            revision: "Stock",
            cd: None,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::firmware::Dump;

    #[test]
    fn each_slot_takes_its_own_image_only() {
        for (slot, role, _) in SLOTS {
            let image = image(slot).unwrap();
            assert_eq!(image.role, role);
            assert_eq!(slot.size(), image.bytes as u64);
            assert_eq!(identify(slot.size(), image.sha1).unwrap().slot, slot);
            assert!(identify(slot.size() + 1, image.sha1).is_none());
            let unknown = Dump::identify("rom.bin".into(), &vec![0; image.bytes], &[]);
            assert!(unknown.validate_slot(slot).is_err());
        }
        assert!(image(Slot::Tmss).is_none());
    }

    #[test]
    fn a_model_asks_for_the_images_of_that_model() {
        for model in [Model::MasterComponent, Model::Sears, Model::IntellivisionII] {
            for slot in slots(model) {
                let image = image(slot).unwrap();
                assert!(image.model.is_none_or(|owner| owner == model));
            }
        }
    }
}
