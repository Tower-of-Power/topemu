// SPDX-License-Identifier: MPL-2.0
//! A Transfer Pak is one device in a controller socket (ADR-0065 step 9).
//! The host shelves the Game Boy ROM separately. The unit image is its
//! SHA-256 followed by the Game Boy battery image, with a fixed timestamp
//! because the pak has no host clock input. Neither states nor writes carry
//! the ROM. A successful unit change ends rewind history (ADR-0070 U13).

use alloc::{sync::Arc, vec::Vec};

use top_core::{gb::cart::GbCart, n64::N64Ext};
use top_host_api::{DevicePath, EventError, PortSet as _, SaveId};
use top_state::MemId;

use super::{N64_NO_PAK, N64Session, PORTS, input::connector};
use crate::save_set::{ImageDigest, Lineage, SaveSet, UnitTag};

/// The Game Boy cartridge in a port's Transfer Pak.
#[must_use]
pub const fn transfer_medium(port: u32) -> SaveId {
    SaveId {
        console: 0,
        decl: 4,
        at: connector(port),
    }
}

fn cartridge(port: u32, rom: &[u8]) -> Result<GbCart, EventError> {
    if port >= PORTS || rom.len() < 0x150 {
        return Err(EventError::Refused);
    }
    let id = MemId {
        path: [
            8,
            u8::try_from(port + 1).map_err(|_| EventError::Refused)?,
            2,
            0,
        ],
        key: 1,
    };
    GbCart::new(rom.into(), None, id).map_err(|_| EventError::Refused)
}

fn image(digest: &[u8; 32], cart: &GbCart) -> Result<Vec<u8>, EventError> {
    let mut bytes = digest.to_vec();
    let save = cart
        .durable_now()
        .encode(0)
        .map_err(|_| EventError::Refused)?;
    bytes.extend_from_slice(&save);
    Ok(bytes)
}

/// Shelves a cartridge and returns the first image for a new unit. The host
/// shelves the current unit image before sending `Insert` (ADR-0070 U8).
///
/// # Errors
/// Refuses an unknown port or a cartridge the Game Boy cannot mount.
pub fn transfer_first_image(
    saves: &mut SaveSet,
    port: u32,
    rom: Arc<[u8]>,
) -> Result<Vec<u8>, EventError> {
    let cart = cartridge(port, &rom)?;
    image(&saves.shelve(rom), &cart)
}

impl N64Session {
    pub(super) fn insert_transfer(
        &mut self,
        path: DevicePath,
        unit: UnitTag,
        digest: &ImageDigest,
    ) -> Result<(), EventError> {
        if self.socket_device(path).ok_or(EventError::Unsupported)? != N64_NO_PAK {
            return Err(EventError::Refused);
        }
        let bytes = self.saves.shelved(digest).ok_or(EventError::Refused)?;
        let (base, save) = bytes.split_first_chunk::<32>().ok_or(EventError::Refused)?;
        let rom = self.saves.shelved(base).ok_or(EventError::Refused)?;
        let mut cart = cartridge(path.port, &rom)?;
        cart.import_durable(save).map_err(|_| EventError::Refused)?;
        // Some Game Boy formats accept partial imports. Only a complete,
        // canonical unit image can be replayed as an Insert.
        if image(base, &cart)? != *bytes {
            return Err(EventError::Refused);
        }
        let id = transfer_medium(path.port);
        if !self.saves.put_in(id, unit, &bytes) {
            return Err(EventError::Refused);
        }
        self.system
            .n64_insert_transfer_pak(path, cart, unit)
            .map_err(|_| {
                self.saves.take_out(id);
                EventError::Refused
            })?;
        self.forget_rewind();
        Ok(())
    }

    pub(super) fn update_transfer(&mut self, port: u32, restored: Option<Lineage>) {
        let id = transfer_medium(port);
        let Some(cart) = self.system.machine().transfer_pak_cartridge(id.at) else {
            return;
        };
        let Some(base) = self.saves.image(id).and_then(<[u8]>::first_chunk::<32>) else {
            return;
        };
        // Mount verified the fixed geometry accepted by the battery codec.
        if let Ok(bytes) = image(base, cart) {
            if let Some(lineage) = restored {
                self.saves.restored(id, &bytes, lineage);
            } else {
                self.saves.confirm(id, &bytes);
            }
        }
    }

    /// The last confirmed bytes follow a cartridge out of the controller,
    /// including when the controller itself is unplugged (ADR-0070 U10).
    pub(super) fn remove_transfer(&mut self, port: u32) -> Result<(), top_host_api::ControlError> {
        let id = transfer_medium(port);
        if self.system.machine().has_transfer_pak(id.at) {
            if !self.speculative {
                self.update_transfer(port, None);
            }
            self.system
                .n64_set_pak(id.at, None)
                .map_err(|_| top_host_api::ControlError::Invalid)?;
            self.saves.take_out(id);
            self.forget_rewind();
        }
        Ok(())
    }
}
