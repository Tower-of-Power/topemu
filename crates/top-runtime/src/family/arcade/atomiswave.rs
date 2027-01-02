// SPDX-License-Identifier: MPL-2.0
//! Atomiswave cabinet saves, ADR-0070. Each set has its own cabinet: a battery
//! SRAM file and, beside it, a file with the changes of the boot flash. That
//! file names the firmware by its digest and holds none of its bytes (U-5902).
//!
//! # Boot flash in a movie
//!
//! The file can hold the start of the game's header, which the firmware copies
//! there. A movie leaves those bytes out: [`record`] starts with a mask of 64
//! bits for each 128 KiB of the chip. A set bit, the lowest one first, is a
//! byte of the copied header that is not the one of the firmware. The runs of
//! [`replay::changes`] follow for all the other bytes.

use super::{Booted, Kept, Start, boot_error, replay};
use crate::{
    attachment::image_medium,
    save_media::{FileSize, SaveFolder, SaveStore},
};
use std::{io, num::NonZeroU64, ops::Range};
use top_core::{
    StateError,
    arcade::drivers::atomiswave::{
        BOOT_FLASH_CHANGES_OPTION, COPIED_HEADER_AT, COPIED_HEADER_BYTES, Saves, boot_flash_image,
    },
};
use top_host_api::{
    SaveDecl,
    saves::{ClockPart, FirstImage, SaveForm, SaveOwner, SaveSize},
};
use top_session::{
    ArcadeSession,
    arcade::{BOOT_FLASH, NVRAM},
};

const ROLE: &str = "aw-boot-flash";
/// What the processor sees of the chip at once.
const WINDOW: usize = 128 * 1024;
const COPIED: Range<usize> = COPIED_HEADER_AT..COPIED_HEADER_AT + COPIED_HEADER_BYTES;
// The 512 KiB of IC48, with one mark bit for each byte.
const MAX_BODY: u32 = 512 * 1024 / 8 * 9;
pub(super) const BOOT_FLASH_CHANGES: SaveDecl = SaveDecl {
    key: ROLE,
    label: "Atomiswave boot flash changes",
    owner: SaveOwner::Content { role: ROLE },
    size: SaveSize::UpTo(MAX_BODY),
    form: SaveForm::Family,
    clock: ClockPart::None,
    extension: "sav",
    first: FirstImage::Generated,
};

pub(super) fn boot(start: &Start, folder: Option<SaveFolder>) -> io::Result<Booted> {
    let leave_unfit = folder.as_ref().is_some_and(|f| f.leave_unfit);
    let mut store = folder.map(SaveStore::open).transpose()?;
    let mut kept = Kept::default();
    if let (Some(store), Some((_, firmware))) = (&mut store, boot_flash_image(&start.regions)) {
        let len = start.game.driver.nvram[0].length as u64;
        let sram = store.attach(NVRAM, &start.files(NVRAM)?, FileSize::Exactly(len))?;
        kept.add(NVRAM, sram);
        let flash = store.attach_family_overlay(
            BOOT_FLASH,
            &start.files(BOOT_FLASH)?,
            "arcade",
            &image_medium(ROLE, firmware),
            MAX_BODY,
        )?;
        kept.add(BOOT_FLASH, flash);
    }
    let mounted = match mount(start, &kept) {
        Err(StateError::IncompatibleOption(BOOT_FLASH_CHANGES_OPTION)) if leave_unfit => {
            kept.leave(BOOT_FLASH);
            mount(start, &kept)
        }
        mounted => mounted,
    };
    let session = mounted.map_err(|e| boot_error(&e))?;
    Ok((session, store, kept))
}

pub(super) fn mount(start: &Start, kept: &Kept) -> Result<ArcadeSession, StateError> {
    ArcadeSession::boot_atomiswave(
        start.game,
        &start.regions,
        start.dips.first().copied().unwrap_or_default(),
        Saves {
            sram: kept.get(NVRAM),
            boot_flash: kept.get(BOOT_FLASH),
        },
        NonZeroU64::MIN,
    )
}

type Header = [u8; COPIED_HEADER_BYTES];

/// What a movie holds of the boot flash, empty without a change.
pub(super) fn record(firmware: &[u8], header: &Header, present: &[u8]) -> Vec<u8> {
    let mut base = firmware.to_vec();
    let mut body = Vec::new();
    for (base, present) in base.chunks_mut(WINDOW).zip(present.chunks(WINDOW)) {
        let mut copied = 0_u64;
        let bytes = base[COPIED].iter_mut().zip(&present[COPIED]).zip(header);
        for (bit, ((base, present), header)) in bytes.enumerate() {
            if base != present && present == header {
                *base = *header;
                copied |= 1 << bit;
            }
        }
        body.extend(copied.to_be_bytes());
    }
    body.extend(replay::changes(&base, present));
    if body.iter().all(|&byte| byte == 0) {
        body.clear();
    }
    body
}

/// The save image that [`record`] describes: a mark for each byte of the
/// firmware and the values of the marked ones.
pub(super) fn restore(firmware: &[u8], header: &Header, mut body: &[u8]) -> Option<Vec<u8>> {
    let mut base = firmware.to_vec();
    for base in base.chunks_mut(WINDOW) {
        let (copied, rest) = body.split_first_chunk()?;
        let copied = u64::from_be_bytes(*copied);
        for (bit, (base, header)) in base[COPIED].iter_mut().zip(header).enumerate() {
            if copied & (1 << bit) != 0 {
                *base = *header;
            }
        }
        body = rest;
    }
    let present = replay::apply(&base, body)?;
    let mut image = vec![0; firmware.len() / 8];
    for (at, (value, original)) in present.iter().zip(firmware).enumerate() {
        if value != original {
            image[at / 8] |= 1 << (at % 8);
            image.push(*value);
        }
    }
    Some(image)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_header_of_the_game_stays_out_of_the_record() {
        let firmware = vec![0xff; 4 * WINDOW];
        let header: Header = std::array::from_fn(|at| 0x40 + u8::try_from(at).unwrap());
        let mut flash = firmware.clone();
        assert!(record(&firmware, &header, &flash).is_empty());

        // The third part of the chip has the header alone.
        let third = 2 * WINDOW;
        flash[third + COPIED_HEADER_AT..][..64].copy_from_slice(&header);
        let mut wanted = [0_u8; 32];
        wanted[16..24].fill(0xff);
        assert_eq!(record(&firmware, &header, &flash), wanted);

        // The first one has a byte that is not of the header, and another
        // byte outside of it.
        flash[COPIED].copy_from_slice(&header);
        flash[COPIED_HEADER_AT + 3] = 0x11;
        flash[0x1_c123] = 0x22;
        let body = record(&firmware, &header, &flash);
        assert_eq!(body[..8], (!8_u64).to_be_bytes());
        assert_eq!(
            body[32..],
            [
                0_u8, 1, 0x80, 3, 0, 0, 0, 1, 0x11, 0, 1, 0xc1, 0x23, 0, 0, 0, 1, 0x22
            ]
        );

        let image = restore(&firmware, &header, &body).unwrap();
        let (marks, values) = image.split_at(firmware.len() / 8);
        let set: u32 = marks.iter().map(|byte| byte.count_ones()).sum();
        assert_eq!((set, values.len()), (129, 129));
        assert_eq!(values[..5], [0x40, 0x41, 0x42, 0x11, 0x44]);
        assert_eq!(values[64..66], [0x22, 0x40]);
        assert_eq!(restore(&firmware, &header, &body[..31]), None);
        assert_eq!(restore(&firmware, &header, &body[..body.len() - 1]), None);
    }
}
