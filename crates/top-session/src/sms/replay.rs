// SPDX-License-Identifier: MPL-2.0
//! What a movie's manifest asks of a Master System or Game Gear session
//! (ADR-0042 §2.4). Everything here reads the machine and changes nothing.
use top_core::{cartridge::sms::Board, sms::SmsStateExt};

use super::SmsSession;
use crate::MediumIdentity;

impl SmsSession {
    /// The digest of the machine's state schema.
    #[must_use]
    pub const fn schema_digest(&self) -> u64 {
        self.system.state().schema_digest()
    }

    /// The cartridge payload as loaded.
    #[must_use]
    pub fn cartridge_identity(&self) -> MediumIdentity {
        let payload = self.system.sms_payload_identity();
        MediumIdentity {
            sha256: payload.sha256,
            bytes: payload.bytes,
        }
    }

    /// The firmware the console boots, if it boots one.
    #[must_use]
    pub fn bios_identity(&self) -> Option<MediumIdentity> {
        self.system.sms_bios().map(|bios| MediumIdentity {
            sha256: bios.sha256(),
            bytes: bios.size(),
        })
    }

    /// The effective wiring of the cartridge.
    #[must_use]
    pub fn cartridge_wiring(&self) -> Board {
        self.system.sms_cartridge_board()
    }
}
