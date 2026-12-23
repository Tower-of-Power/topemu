// SPDX-License-Identifier: MPL-2.0
//! Multiboot (#524). The image below is assembled by hand from the ARM
//! encoding: it stores a marker over its own header and loops.

use alloc::vec;
use core::num::NonZeroU64;

use super::cut;
use crate::{
    System,
    gba::{
        GBA_MULTIBOOT_ENTRY, GBA_MULTIBOOT_STATUS, Gba, GbaConfigError, GbaConsole, GbaContent,
        GbaDebugExt, GbaExt, GbaFirmwareSource, GbaLinkExt, GbaLinkStateExt, GbaMultibootError,
        GbaMultibootImage, GbaMultibootState, GbaMultibootStatus, GbaMultibootTransfer,
        GbaStateExt, SeatId,
        link::{GbaLink, GbaLinkOutput},
    },
};
use top_bus::Size;
use top_state::file::Directory;

const MARKER: u32 = 0x42;

fn image() -> GbaMultibootImage {
    let mut bytes = vec![0; 0xe0].into_boxed_slice();
    // Entry skips the metadata words at C4h.
    bytes[0xc0..0xc4].copy_from_slice(&0xea00_0002u32.to_le_bytes()); // b D0
    for (at, word) in [
        (0xd0, 0xe3a0_0402u32), // mov r0, #0x02000000
        (0xd4, 0xe3a0_1042),    // mov r1, #0x42
        (0xd8, 0xe580_1000),    // str r1, [r0]
        (0xdc, 0xeaff_fffe),    // b .
    ] {
        bytes[at..at + 4].copy_from_slice(&word.to_le_bytes());
    }
    GbaMultibootImage::new(bytes).unwrap()
}

#[test]
fn image_sizes_follow_the_transfer_bounds() {
    for (len, fits) in [
        (0xc7, false),
        (0xc8, true),
        (0x4_0000, true),
        (0x4_0001, false),
    ] {
        let image = GbaMultibootImage::new(vec![0; len].into_boxed_slice());
        assert_eq!(image.is_ok(), fits, "{len:#x}");
        if !fits {
            assert_eq!(image, Err(GbaMultibootError::Size));
        }
    }
}

#[test]
fn sender_pak_carries_the_padded_payload() {
    let image = image();
    let rom = image.sender_rom(GbaMultibootTransfer::Multiplayer);
    assert_eq!(rom[0x2f8..0x2fc], 1u32.to_le_bytes());
    // 20h bytes of payload are padded to the 100h minimum.
    assert_eq!(rom[0x2fc..0x300], 0x100u32.to_le_bytes());
    assert_eq!(rom.len(), 0x300 + 0xc0 + 0x100);
    assert_eq!(rom[0x300..0x3c0], image.bytes()[..0xc0]);
    assert_eq!(rom[0x3c0..0x3e0], image.bytes()[0xc0..]);
}

#[test]
fn direct_preset_has_its_own_identity_and_round_trips_its_record() {
    let image = image();
    let config = image
        .direct_config(
            GbaConsole::Agb001,
            NonZeroU64::MIN,
            GbaFirmwareSource::Open,
            None,
        )
        .unwrap();
    assert_eq!(
        config.identity.content,
        GbaContent::Multiboot(image.media())
    );
    assert!(GbaMultibootState::of(&config.identity).is_some());
    let mut system: System<Gba> = System::new_gba(config).unwrap();
    system.run_to(cut(1_000), &mut ()).unwrap();
    assert_eq!(
        system.debug_peek(cut(1_000), GBA_MULTIBOOT_STATUS, Size::Long),
        Ok(MARKER)
    );

    let mut scratch = system.gba_state_scratch();
    let mut saved = vec![0; system.gba_positional_size()];
    system
        .save_gba_positional(&mut saved, &mut scratch)
        .unwrap();
    let (bytes, chunks) = system.gba_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; bytes];
    let len = system.save_gba_file(&mut file, &mut scratch).unwrap();
    system.run_to(cut(2_000), &mut ()).unwrap();
    system.load_gba_positional(&saved, &mut scratch).unwrap();
    system.run_to(cut(2_000), &mut ()).unwrap();
    system
        .load_gba_file(&file[..len], &mut scratch, &mut Directory::new(chunks))
        .unwrap();
    assert_eq!(system.gba_cut(), cut(1_000));
}

#[test]
fn a_cartridge_boot_refuses_a_multiboot_payload() {
    let image = image();
    let mut config = image
        .direct_config(
            GbaConsole::Agb001,
            NonZeroU64::MIN,
            GbaFirmwareSource::Open,
            None,
        )
        .unwrap();
    let crate::gba::GbaBoot::DirectMultiboot {
        vectors,
        preset_rev,
    } = config.identity.boot
    else {
        unreachable!()
    };
    config.identity.boot = crate::gba::GbaBoot::DirectCart {
        vectors,
        preset_rev,
    };
    assert!(matches!(System::new_gba(config), Err(GbaConfigError::Rom)));
}

#[test]
fn guest_sender_uploads_to_the_empty_receiver() {
    for (transfer, mode) in [
        (GbaMultibootTransfer::Multiplayer, 3),
        (GbaMultibootTransfer::Normal32Fast, 2),
    ] {
        let image = image();
        let config = image
            .cable_config(
                GbaConsole::Agb001,
                NonZeroU64::MIN,
                transfer,
                GbaFirmwareSource::Open,
                None,
            )
            .unwrap();
        let mut system: System<GbaLink> = System::new_gba_link(config).unwrap();
        // The host writes nothing into the receiver.
        assert_eq!(
            system.gba_link_peek(SeatId(1), GBA_MULTIBOOT_ENTRY, Size::Long),
            Some(0)
        );
        // One second of emulated time covers the listen windows and the quiet
        // delay several times over.
        system.run_gba_link(cut(16_777_216), &mut Silent).unwrap();
        let status = system
            .gba_link_peek(SeatId(0), GBA_MULTIBOOT_STATUS, Size::Long)
            .unwrap();
        assert_eq!(
            GbaMultibootStatus::from_word(status),
            GbaMultibootStatus::Done
        );
        let receiver = |address, size| system.gba_link_peek(SeatId(1), address, size);
        assert_eq!(receiver(GBA_MULTIBOOT_STATUS, Size::Long), Some(MARKER));
        assert_eq!(receiver(0x0200_00c4, Size::Byte), Some(mode));
        assert_eq!(receiver(0x0200_00c5, Size::Byte), Some(1));

        let mut scratch = system.gba_link_scratch();
        let mut saved = vec![0; system.gba_link_positional_size()];
        system
            .save_gba_link_positional(&mut saved, &mut scratch)
            .unwrap();
        system
            .load_gba_link_positional(&saved, &mut scratch)
            .unwrap();
    }
}

struct Silent;

impl GbaLinkOutput for Silent {
    fn wants_pixels(&self) -> bool {
        false
    }
}
