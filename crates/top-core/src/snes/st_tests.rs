// SPDX-License-Identifier: MPL-2.0
//! Synthetic integration fixtures for Bandai Sufami Turbo (`PT-923`,
//! `crates/top-snes/src/chips/bsx_st.rs` notes 9–12 and §Fixture list):
//! BIOS admission/rejection, all four ordered slot compositions (A-only, A+B,
//! B-only, neither), empty-slot open-bus/unmapped rules, 0/2/8 KiB per-cartridge
//! SRAM and link-mode execution, A-to-B save migration, duplicate-ROM isolation,
//! irregular-cut determinism, and Positional + File savestate round-trip and
//! composition-mismatch rejection. Zero retail ROM or firmware bytes.

use crate::snes::WithMachine;
use alloc::{boxed::Box, vec};
use core::num::NonZeroU64;
use top_cart::snes::{
    Mapper, SUFAMI_BIOS_JP, SUFAMI_BIOS_JP_ROLE_ID, SlotMediaRole, SufamiBiosError,
    SufamiBiosInput, SufamiSlotError, SufamiSlotId, SufamiSlotInput, SufamiSlotSave,
    SufamiSramPolicy, parse_sufami_slot_header, slot_media_role,
};
use top_state::file::Directory;
use top_time::Time;

use crate::{
    System,
    snes::{
        Board, BootError, BootMode, DebugRequest, IplRequest, Memory, Snes, SnesDebugExt, SnesExt,
        SnesLogicalTarget, SnesRunExt, SnesStateExt, StopOutcome, SufamiBootError,
        SufamiComposition, board::PowerOnPolicy, snes_st_admit_stock_bios, snes_st_digest_bios,
        snes_st_save_key, snes_st_synthetic_bios, snes_st_synthetic_mini_cart,
    },
};

const INSTANCE: NonZeroU64 = NonZeroU64::new(0x9370_0001).unwrap();
const SYNTH_BIOS_ROLE: &str = "snes-sufami-synth-test";
const SLOT_A_MAGIC: u8 = 0xA1;
const SLOT_B_MAGIC: u8 = 0xB2;

/// Hand-traced 36-byte synthetic BIOS program at `$00:8000`:
/// - Writes `0x5A` to `WRAM[$0100]`
/// - Probes Slot A marker (`$20:8040`, open bus `0x20` when empty) -> `WRAM[$0101]`
/// - Probes Slot B marker (`$40:8040`, open bus `0x40` when empty) -> `WRAM[$0102]`
/// - Jumps to Slot A (`JML $20:8100`) if and only if Slot A marker == `0xA1`
/// - Otherwise writes `0x00` to `WRAM[$0103]` and executes `STP` (never promotes B to A).
const BIOS_DISPATCH_PROGRAM: [u8; 36] = [
    0xA9,
    0x5A,
    0x8D,
    0x00,
    0x01,
    0xAF,
    0x40,
    0x80,
    0x20,
    0x8D,
    0x01,
    0x01,
    0xAF,
    0x40,
    0x80,
    0x40,
    0x8D,
    0x02,
    0x01,
    0xAD,
    0x01,
    0x01,
    0xC9,
    SLOT_A_MAGIC,
    0xD0,
    0x04,
    0x5C,
    0x00,
    0x81,
    0x20,
    0xA9,
    0x00,
    0x8D,
    0x03,
    0x01,
    0xDB,
];

/// Hand-traced 31-byte Slot A guest program at `$20:8100`:
/// - Writes `0xA5` to `WRAM[$0103]` (Slot A executed)
/// - Reads Slot B ROM marker (`$40:8040`) -> `WRAM[$0104]`
/// - Reads Slot B SRAM[0] (`$70:8000`) -> `WRAM[$0105]`
/// - Increments by 1 (`CLC; ADC #$01`) and writes to Slot B SRAM[1] (`$70:8001`)
///   and Slot A SRAM[0] (`$60:8000`), then stops (`STP`).
const SLOT_A_LINK_PROGRAM: [u8; 31] = [
    0xA9, 0xA5, 0x8D, 0x03, 0x01, 0xAF, 0x40, 0x80, 0x40, 0x8D, 0x04, 0x01, 0xAF, 0x00, 0x80, 0x70,
    0x8D, 0x05, 0x01, 0x18, 0x69, 0x01, 0x8F, 0x01, 0x80, 0x70, 0x8F, 0x00, 0x80, 0x60, 0xDB,
];

#[allow(clippy::result_large_err)]
fn boot_synth_with_role(
    role_id: &'static str,
    bios: &[u8],
    slot_a: SufamiSlotInput<'_>,
    slot_b: SufamiSlotInput<'_>,
) -> Result<System<Snes>, BootError> {
    let spec = snes_st_digest_bios(role_id, bios);
    System::snes_boot_with_sufami_turbo_spec(
        Board::Ntsc3Chip213,
        &spec,
        false,
        SufamiComposition {
            bios: SufamiBiosInput::Image {
                role_id,
                bytes: bios,
            },
            slot_a,
            slot_b,
        },
        PowerOnPolicy::Zeroed,
        INSTANCE,
        IplRequest::OpenIpl,
        BootMode::Play,
    )
}

#[allow(clippy::result_large_err)]
fn boot_synth(
    bios: &[u8],
    slot_a: SufamiSlotInput<'_>,
    slot_b: SufamiSlotInput<'_>,
) -> Result<System<Snes>, BootError> {
    boot_synth_with_role(SYNTH_BIOS_ROLE, bios, slot_a, slot_b)
}

fn run_to(sys: &mut System<Snes>, master: u64) {
    let end = Time::snes_master(master);
    assert_eq!(
        sys.run_snes(end, DebugRequest::default(), &mut ()),
        StopOutcome::Reached(end)
    );
}

fn cart_slot<'a>(rom: &'a [u8], save: Option<SufamiSlotSave<'a>>) -> SufamiSlotInput<'a> {
    SufamiSlotInput::Cartridge {
        rom,
        sram: SufamiSramPolicy::FromHeader,
        save,
    }
}

fn mount_slot(present: bool, rom: &[u8]) -> SufamiSlotInput<'_> {
    if present {
        cart_slot(rom, None)
    } else {
        SufamiSlotInput::Empty
    }
}

fn assert_open_bus(sys: &mut System<Snes>, addresses: &[u32], mdr: u8) {
    for &addr in addresses {
        assert_eq!(
            sys.snes_logical_target(addr),
            Some(SnesLogicalTarget::Unmapped)
        );
        sys.with_machine(|m| m.state.mdr = mdr);
        assert_eq!(sys.with_machine(|m| m.read(addr)), mdr);
        sys.with_machine(|m| m.write(addr, 0xEE, 0, false));
        sys.with_machine(|m| m.state.mdr = mdr);
        assert_eq!(sys.with_machine(|m| m.read(addr)), mdr);
    }
}

#[test]
fn st_bios_admission_and_composition_guards() {
    assert_eq!(
        slot_media_role(Some("st")),
        Some(SlotMediaRole::SufamiTurboSlot)
    );
    assert_eq!(
        slot_media_role(Some("ST")),
        Some(SlotMediaRole::SufamiTurboSlot)
    );
    assert_eq!(
        System::snes_boot(
            Board::Ntsc3Chip213,
            Mapper::SufamiTurbo {
                slot_a: true,
                slot_b: false,
            },
            vec![0; 0x8000].into_boxed_slice(),
            0,
            PowerOnPolicy::Zeroed,
            INSTANCE,
        )
        .err(),
        Some(BootError::SufamiTurbo(SufamiBootError::CompositionRequired))
    );
    assert!(matches!(
        snes_st_admit_stock_bios(SufamiBiosInput::Missing),
        Err(SufamiBiosError::MissingFirmware {
            role_id: SUFAMI_BIOS_JP_ROLE_ID,
            expected_bytes: 262_144,
            ..
        })
    ));
    assert_eq!(
        snes_st_admit_stock_bios(SufamiBiosInput::Image {
            role_id: "snes-bsx-jp-rev1",
            bytes: &[0; 16],
        }),
        Err(SufamiBiosError::WrongRole {
            expected_role: SUFAMI_BIOS_JP_ROLE_ID,
            actual_role: "snes-bsx-jp-rev1",
        })
    );
    assert_eq!(
        snes_st_admit_stock_bios(SufamiBiosInput::Image {
            role_id: SUFAMI_BIOS_JP_ROLE_ID,
            bytes: &vec![0; 0x8000],
        }),
        Err(SufamiBiosError::LengthMismatch {
            role_id: SUFAMI_BIOS_JP_ROLE_ID,
            expected: SUFAMI_BIOS_JP.bytes,
            actual: 0x8000,
        })
    );
    let wrong_256k = vec![0u8; SUFAMI_BIOS_JP.bytes];
    assert!(matches!(
        snes_st_admit_stock_bios(SufamiBiosInput::Image {
            role_id: SUFAMI_BIOS_JP_ROLE_ID,
            bytes: &wrong_256k,
        }),
        Err(SufamiBiosError::DigestMismatch {
            role_id: SUFAMI_BIOS_JP_ROLE_ID,
            ..
        })
    ));
    assert!(matches!(
        System::snes_boot_with_sufami_turbo(
            Board::Ntsc3Chip213,
            SufamiComposition {
                bios: SufamiBiosInput::Missing,
                slot_a: SufamiSlotInput::Empty,
                slot_b: SufamiSlotInput::Empty,
            },
            PowerOnPolicy::Zeroed,
            INSTANCE,
            IplRequest::OpenIpl,
            BootMode::Play,
        ),
        Err(BootError::SufamiTurbo(SufamiBootError::Bios(
            SufamiBiosError::MissingFirmware {
                role_id: SUFAMI_BIOS_JP_ROLE_ID,
                ..
            }
        )))
    ));
}

#[test]
fn st_slot_validation_errors() {
    let bios = snes_st_synthetic_bios(&[0xDB], 0x8000, 0xB0);

    assert_eq!(
        boot_synth(&bios, cart_slot(&[], None), SufamiSlotInput::Empty).err(),
        Some(BootError::SufamiTurbo(SufamiBootError::Slot(
            SufamiSlotError::InvalidRomExtent {
                slot: SufamiSlotId::SlotA,
                bytes: 0,
            }
        )))
    );

    let bad_sram = snes_st_synthetic_mini_cart(&[0xDB], 3, SLOT_A_MAGIC, 1);
    assert_eq!(
        boot_synth(&bios, cart_slot(&bad_sram, None), SufamiSlotInput::Empty).err(),
        Some(BootError::SufamiTurbo(SufamiBootError::Slot(
            SufamiSlotError::InvalidSramExtent {
                slot: SufamiSlotId::SlotA,
                bytes: 0x1800,
            }
        )))
    );

    let batteryless = snes_st_synthetic_mini_cart(&[0xDB], 0, SLOT_A_MAGIC, 1);
    let dummy_save = Some(SufamiSlotSave {
        save_key: [1; 32],
        initial_bytes: None,
    });
    assert_eq!(
        boot_synth(
            &bios,
            cart_slot(&batteryless, dummy_save),
            SufamiSlotInput::Empty
        )
        .err(),
        Some(BootError::SufamiTurbo(SufamiBootError::Slot(
            SufamiSlotError::UnexpectedSaveForBatteryless {
                slot: SufamiSlotId::SlotA,
            }
        )))
    );

    let cart_8k = snes_st_synthetic_mini_cart(&[0xDB], 4, SLOT_A_MAGIC, 1);
    let short_save = Some(SufamiSlotSave {
        save_key: [2; 32],
        initial_bytes: Some(&[0; 0x800]),
    });
    assert_eq!(
        boot_synth(
            &bios,
            cart_slot(&cart_8k, short_save),
            SufamiSlotInput::Empty
        )
        .err(),
        Some(BootError::SufamiTurbo(SufamiBootError::Slot(
            SufamiSlotError::SaveLengthMismatch {
                slot: SufamiSlotId::SlotA,
                expected: 0x2000,
                actual: 0x800,
            }
        )))
    );

    let shared_save = Some(SufamiSlotSave {
        save_key: snes_st_save_key(&cart_8k, 0x2000, 0),
        initial_bytes: None,
    });
    assert_eq!(
        boot_synth(
            &bios,
            cart_slot(&cart_8k, shared_save),
            cart_slot(&cart_8k, shared_save)
        )
        .err(),
        Some(BootError::SufamiTurbo(SufamiBootError::Slot(
            SufamiSlotError::DuplicateSaveKey
        )))
    );
}

fn assert_slot_rom_window(
    sys: &mut System<Snes>,
    slot: SufamiSlotId,
    present: bool,
    magic: u8,
    low_bank: u32,
    high_bank: u32,
    sram_addrs: [u32; 2],
) {
    let base_marker = (low_bank << 16) | 0x8040;
    let mirror_marker = (high_bank << 16) | 0x8040;
    if present {
        assert_eq!(
            sys.snes_logical_target(base_marker),
            Some(SnesLogicalTarget::DevicePort)
        );
        assert_eq!(sys.snes_peek(base_marker), Some(magic));
        assert_eq!(sys.snes_peek(mirror_marker), Some(magic));
        assert_eq!(
            sys.snes_peek(((low_bank + 1) << 16) | 0xFFE0),
            Some(magic + 1)
        );
        assert_eq!(sys.snes_peek(((low_bank + 2) << 16) | 0xFFE0), Some(magic));
        assert_eq!(
            sys.snes_peek(((high_bank + 0x1F) << 16) | 0xFFE0),
            Some(magic + 1)
        );
        sys.with_machine(|m| m.write(base_marker, 0xFF, 0, false));
        assert_eq!(sys.snes_peek(base_marker), Some(magic));
    } else {
        assert!(sys.snes_sufami_slot_rom(slot).is_none());
        assert!(sys.snes_sufami_slot_sram(slot).is_none());
        assert_open_bus(
            sys,
            &[base_marker, mirror_marker, sram_addrs[0], sram_addrs[1]],
            0x5D,
        );
    }
}

#[test]
fn st_mapper_identity_and_slot_matrix_windows() {
    assert_eq!(Mapper::from_sufami_turbo_identity(0x6F), None);
    assert_eq!(Mapper::from_sufami_turbo_identity(0x74), None);

    let bios = snes_st_synthetic_bios(&[0xDB], 0x8000, 0xB0);
    let cart_a = snes_st_synthetic_mini_cart(&[0xDB], 1, SLOT_A_MAGIC, 2);
    let cart_b = snes_st_synthetic_mini_cart(&[0xDB], 1, SLOT_B_MAGIC, 2);

    for (has_a, has_b, tag) in [
        (false, false, 0x70u8),
        (true, false, 0x71u8),
        (false, true, 0x72u8),
        (true, true, 0x73u8),
    ] {
        let mut sys = boot_synth(
            &bios,
            mount_slot(has_a, &cart_a),
            mount_slot(has_b, &cart_b),
        )
        .unwrap();
        let expected = Mapper::SufamiTurbo {
            slot_a: has_a,
            slot_b: has_b,
        };
        assert_eq!(sys.snes_mapper(), expected);
        assert_eq!(expected.identity(), tag);
        assert_eq!(Mapper::from_sufami_turbo_identity(tag), Some(expected));
        assert!(sys.snes_has_sufami_turbo());
        assert_eq!(
            sys.snes_sufami_scalars().unwrap().link_mode(),
            has_a && has_b
        );

        assert_eq!(
            sys.snes_logical_target(0x00_FFE0),
            Some(SnesLogicalTarget::Rom(0x7FE0))
        );
        for addr in [0x00_FFE0u32, 0x01_FFE0, 0x1F_FFE0, 0x80_FFE0, 0x9F_FFE0] {
            assert_eq!(sys.snes_peek(addr), Some(0xB0));
        }
        sys.with_machine(|m| m.write(0x00_FFE0, 0x00, 0, false));
        assert_eq!(sys.snes_peek(0x00_FFE0), Some(0xB0));

        assert_slot_rom_window(
            &mut sys,
            SufamiSlotId::SlotA,
            has_a,
            SLOT_A_MAGIC,
            0x20,
            0xA0,
            [0x60_8000, 0xE0_8000],
        );
        assert_slot_rom_window(
            &mut sys,
            SufamiSlotId::SlotB,
            has_b,
            SLOT_B_MAGIC,
            0x40,
            0xC0,
            [0x70_8000, 0xF0_8000],
        );
        assert_open_bus(
            &mut sys,
            &[
                0x20_7FFF, 0x40_7FFF, 0x60_7FFF, 0x70_7FFF, 0x64_8000, 0x74_8000, 0xE4_8000,
                0xF4_8000,
            ],
            0x47,
        );
    }
}

#[test]
fn st_bios_execution_a_only_and_link_mode() {
    let bios = snes_st_synthetic_bios(&BIOS_DISPATCH_PROGRAM, 0x8000, 0xB0);
    let cart_a = snes_st_synthetic_mini_cart(&SLOT_A_LINK_PROGRAM, 1, SLOT_A_MAGIC, 1);
    let cart_b = snes_st_synthetic_mini_cart(&[0xDB], 1, SLOT_B_MAGIC, 1);

    // A-only: BIOS boots A; B stays open bus (0x40 ROM / 0x70 SRAM).
    let mut a_only = boot_synth(
        &bios,
        SufamiSlotInput::Cartridge {
            rom: &cart_a,
            sram: SufamiSramPolicy::FromHeader,
            save: None,
        },
        SufamiSlotInput::Empty,
    )
    .unwrap();
    run_to(&mut a_only, 4000);
    let a_wram = a_only.snes_memory(Memory::Wram);
    assert_eq!(
        &a_wram[0x0100..=0x0105],
        &[0x5A, SLOT_A_MAGIC, 0x40, 0xA5, 0x40, 0x70]
    );
    assert_eq!(
        a_only.snes_sufami_slot_sram(SufamiSlotId::SlotA).unwrap()[0],
        0x71
    );

    // A + B link mode: Slot A reads Slot B ROM & SRAM and updates both SRAM arrays.
    let mut initial_b_sram = vec![0u8; 0x800];
    initial_b_sram[0] = 0x3A;
    let mut linked = boot_synth(
        &bios,
        SufamiSlotInput::Cartridge {
            rom: &cart_a,
            sram: SufamiSramPolicy::FromHeader,
            save: None,
        },
        SufamiSlotInput::Cartridge {
            rom: &cart_b,
            sram: SufamiSramPolicy::FromHeader,
            save: Some(SufamiSlotSave {
                save_key: snes_st_save_key(&cart_b, 0x800, 0),
                initial_bytes: Some(&initial_b_sram),
            }),
        },
    )
    .unwrap();
    run_to(&mut linked, 4000);
    let link_wram = linked.snes_memory(Memory::Wram);
    assert_eq!(
        &link_wram[0x0100..=0x0105],
        &[0x5A, SLOT_A_MAGIC, SLOT_B_MAGIC, 0xA5, SLOT_B_MAGIC, 0x3A]
    );
    assert_eq!(
        linked.snes_sufami_slot_sram(SufamiSlotId::SlotA).unwrap()[0],
        0x3B
    );
    assert_eq!(
        &linked.snes_sufami_slot_sram(SufamiSlotId::SlotB).unwrap()[..2],
        &[0x3A, 0x3B]
    );
}

#[test]
fn st_bios_execution_b_only_and_neither_no_promotion() {
    let bios = snes_st_synthetic_bios(&BIOS_DISPATCH_PROGRAM, 0x8000, 0xB0);
    let cart_b = snes_st_synthetic_mini_cart(&[0xDB], 1, SLOT_B_MAGIC, 1);

    let mut initial_b_sram = vec![0u8; 0x800];
    initial_b_sram[0] = 0x3A;

    // B-only: BIOS sees B media, Slot A is open bus (0x20), never promotes B to A.
    let mut b_only = boot_synth(
        &bios,
        SufamiSlotInput::Empty,
        SufamiSlotInput::Cartridge {
            rom: &cart_b,
            sram: SufamiSramPolicy::FromHeader,
            save: Some(SufamiSlotSave {
                save_key: snes_st_save_key(&cart_b, 0x800, 0),
                initial_bytes: Some(&initial_b_sram),
            }),
        },
    )
    .unwrap();
    run_to(&mut b_only, 4000);
    assert_eq!(
        &b_only.snes_memory(Memory::Wram)[0x0100..=0x0103],
        &[0x5A, 0x20, SLOT_B_MAGIC, 0x00]
    );
    assert_eq!(
        &b_only.snes_sufami_slot_sram(SufamiSlotId::SlotB).unwrap()[..2],
        &[0x3A, 0x00]
    );

    // Neither: BIOS runs with both sockets undriven.
    let mut neither = boot_synth(&bios, SufamiSlotInput::Empty, SufamiSlotInput::Empty).unwrap();
    run_to(&mut neither, 4000);
    assert_eq!(
        &neither.snes_memory(Memory::Wram)[0x0100..=0x0103],
        &[0x5A, 0x20, 0x40, 0x00]
    );
}

#[test]
fn st_sram_capacities_0_2k_8k_and_mirroring() {
    assert_eq!(parse_sufami_slot_header(&[0; 0x37]), None);

    let bios = snes_st_synthetic_bios(&[0xDB], 0x8000, 0xB0);
    let cart_0k = snes_st_synthetic_mini_cart(&[0xDB], 0, SLOT_A_MAGIC, 1);
    let cart_2k = snes_st_synthetic_mini_cart(&[0xDB], 1, SLOT_A_MAGIC, 1);
    let cart_8k = snes_st_synthetic_mini_cart(&[0xDB], 4, SLOT_B_MAGIC, 1);

    let header_none = parse_sufami_slot_header(&cart_0k).unwrap();
    let header_two_k = parse_sufami_slot_header(&cart_2k).unwrap();
    let header_eight_k = parse_sufami_slot_header(&cart_8k).unwrap();
    assert_eq!(header_none.declared_sram_bytes(), 0);
    assert_eq!(header_two_k.declared_sram_bytes(), 0x800);
    assert_eq!(header_eight_k.declared_sram_bytes(), 0x2000);
    assert!(
        header_none.valid_sram_extent()
            && header_two_k.valid_sram_extent()
            && header_eight_k.valid_sram_extent()
    );

    // 0 KiB battery-less Slot A has no SRAM responder.
    let mut sys_0k = boot_synth(
        &bios,
        SufamiSlotInput::Cartridge {
            rom: &cart_0k,
            sram: SufamiSramPolicy::FromHeader,
            save: None,
        },
        SufamiSlotInput::Empty,
    )
    .unwrap();
    assert!(sys_0k.snes_sufami_slot_sram(SufamiSlotId::SlotA).is_none());
    assert_open_bus(&mut sys_0k, &[0x60_8000, 0xE0_8000], 0x6E);
    assert!(
        sys_0k
            .snes_sufami_import_sram(SufamiSlotId::SlotA, &[])
            .is_err()
    );

    // 2 KiB Slot A + 8 KiB Slot B mirroring checks.
    let mut sys = boot_synth(
        &bios,
        SufamiSlotInput::Cartridge {
            rom: &cart_2k,
            sram: SufamiSramPolicy::FromHeader,
            save: None,
        },
        SufamiSlotInput::Cartridge {
            rom: &cart_8k,
            sram: SufamiSramPolicy::FromHeader,
            save: None,
        },
    )
    .unwrap();
    assert_eq!(
        sys.snes_sufami_slot_sram(SufamiSlotId::SlotA)
            .unwrap()
            .len(),
        0x800
    );
    assert_eq!(
        sys.snes_sufami_slot_sram(SufamiSlotId::SlotB)
            .unwrap()
            .len(),
        0x2000
    );
    sys.with_machine(|m| m.write(0x60_8005, 0x11, 0, false));
    for addr in [0x60_8005u32, 0x60_8805, 0x61_8005, 0xE0_8005, 0xE3_F805] {
        assert_eq!(sys.snes_peek(addr), Some(0x11));
    }
    sys.with_machine(|m| m.write(0x70_8005, 0x22, 0, false));
    sys.with_machine(|m| m.write(0x70_9005, 0x33, 0, false));
    assert_eq!(
        (
            sys.snes_peek(0x70_8005),
            sys.snes_peek(0x70_9005),
            sys.snes_peek(0x70_A005),
            sys.snes_peek(0xF0_9005),
        ),
        (Some(0x22), Some(0x33), Some(0x22), Some(0x33))
    );
}

#[test]
fn st_explicit_sram_override_and_cold_import_guard() {
    let bios = snes_st_synthetic_bios(&[0xDB], 0x8000, 0xB0);
    let cart_0k = snes_st_synthetic_mini_cart(&[0xDB], 0, SLOT_A_MAGIC, 1);

    let mut sys = boot_synth(
        &bios,
        SufamiSlotInput::Cartridge {
            rom: &cart_0k,
            sram: SufamiSramPolicy::Explicit(0x2000),
            save: None,
        },
        SufamiSlotInput::Empty,
    )
    .unwrap();
    let seed = vec![0xCCu8; 0x2000];
    sys.snes_sufami_import_sram(SufamiSlotId::SlotA, &seed)
        .unwrap();
    assert_eq!(sys.snes_peek(0x60_9FFF), Some(0xCC));
    assert!(
        sys.snes_sufami_import_sram(SufamiSlotId::SlotA, &[0; 0x800])
            .is_err()
    );
    assert!(
        sys.snes_sufami_import_sram(SufamiSlotId::SlotB, &seed)
            .is_err()
    );
    run_to(&mut sys, 500);
    assert!(
        sys.snes_sufami_import_sram(SufamiSlotId::SlotA, &seed)
            .is_err()
    );
}

#[test]
fn st_save_migration_a_to_b_follows_cartridge_identity() {
    let bios = snes_st_synthetic_bios(&BIOS_DISPATCH_PROGRAM, 0x8000, 0xB0);
    let cart_x_prog = [
        0xA9, 0x42, 0x8F, 0x00, 0x80, 0x60, 0xA9, 0x99, 0x8F, 0x01, 0x80, 0x60, 0xDB,
    ];
    let cart_x = snes_st_synthetic_mini_cart(&cart_x_prog, 1, SLOT_A_MAGIC, 1);
    let cart_y = snes_st_synthetic_mini_cart(&SLOT_A_LINK_PROGRAM, 1, SLOT_A_MAGIC, 1);

    // Session 1: Cart X runs in Slot A and writes 0x42, 0x99 to its SRAM.
    let key_x = snes_st_save_key(&cart_x, 0x800, 0);
    let mut first_session = boot_synth(
        &bios,
        SufamiSlotInput::Cartridge {
            rom: &cart_x,
            sram: SufamiSramPolicy::FromHeader,
            save: Some(SufamiSlotSave {
                save_key: key_x,
                initial_bytes: None,
            }),
        },
        SufamiSlotInput::Empty,
    )
    .unwrap();
    run_to(&mut first_session, 4000);
    let exported_x = first_session
        .snes_sufami_slot_sram(SufamiSlotId::SlotA)
        .unwrap()
        .to_vec();
    assert_eq!(&exported_x[..2], &[0x42, 0x99]);

    // Session 2: Move Cart X's save binding unchanged from Slot A to Slot B under Cart Y.
    assert_eq!(snes_st_save_key(&cart_x, 0x800, 0), key_x);
    let mut second_session = boot_synth(
        &bios,
        SufamiSlotInput::Cartridge {
            rom: &cart_y,
            sram: SufamiSramPolicy::FromHeader,
            save: Some(SufamiSlotSave {
                save_key: snes_st_save_key(&cart_y, 0x800, 0),
                initial_bytes: None,
            }),
        },
        SufamiSlotInput::Cartridge {
            rom: &cart_x,
            sram: SufamiSramPolicy::FromHeader,
            save: Some(SufamiSlotSave {
                save_key: key_x,
                initial_bytes: Some(&exported_x),
            }),
        },
    )
    .unwrap();
    run_to(&mut second_session, 4000);
    assert_eq!(second_session.snes_memory(Memory::Wram)[0x0105], 0x42);
    assert_eq!(
        second_session
            .snes_sufami_slot_sram(SufamiSlotId::SlotA)
            .unwrap()[0],
        0x43
    );
    assert_eq!(
        &second_session
            .snes_sufami_slot_sram(SufamiSlotId::SlotB)
            .unwrap()[..2],
        &[0x42, 0x43]
    );
}

#[test]
fn st_duplicate_rom_distinct_saves_isolated_and_reset_durable() {
    let bios = snes_st_synthetic_bios(&[0xDB], 0x8000, 0xB0);
    let cart = snes_st_synthetic_mini_cart(&[0xDB], 1, SLOT_A_MAGIC, 1);

    let mut initial_a = vec![0u8; 0x800];
    initial_a[0] = 0x42;
    let left_key = snes_st_save_key(&cart, 0x800, 1);
    let right_key = snes_st_save_key(&cart, 0x800, 2);
    assert_ne!(left_key, right_key);

    let mut dup = boot_synth(
        &bios,
        SufamiSlotInput::Cartridge {
            rom: &cart,
            sram: SufamiSramPolicy::FromHeader,
            save: Some(SufamiSlotSave {
                save_key: left_key,
                initial_bytes: Some(&initial_a),
            }),
        },
        SufamiSlotInput::Cartridge {
            rom: &cart,
            sram: SufamiSramPolicy::FromHeader,
            save: Some(SufamiSlotSave {
                save_key: right_key,
                initial_bytes: None,
            }),
        },
    )
    .unwrap();

    dup.with_machine(|m| m.write(0x60_8010, 0xAA, 0, false));
    dup.with_machine(|m| m.write(0x70_8010, 0xBB, 0, false));
    assert_eq!(
        dup.snes_sufami_slot_sram(SufamiSlotId::SlotA).unwrap()[0],
        0x42
    );
    assert_eq!(
        dup.snes_sufami_slot_sram(SufamiSlotId::SlotB).unwrap()[0],
        0x00
    );
    assert_eq!(
        dup.snes_sufami_slot_sram(SufamiSlotId::SlotA).unwrap()[0x10],
        0xAA
    );
    assert_eq!(
        dup.snes_sufami_slot_sram(SufamiSlotId::SlotB).unwrap()[0x10],
        0xBB
    );

    assert!(dup.snes_reset_at(Time::snes_master(200)));
    run_to(&mut dup, 600);
    assert_eq!(
        dup.snes_sufami_slot_sram(SufamiSlotId::SlotA).unwrap()[0x10],
        0xAA
    );
    assert_eq!(
        dup.snes_sufami_slot_sram(SufamiSlotId::SlotB).unwrap()[0x10],
        0xBB
    );
}

#[test]
fn st_irregular_cuts_and_positional_file_roundtrip() {
    let bios = snes_st_synthetic_bios(&BIOS_DISPATCH_PROGRAM, 0x8000, 0xB0);
    let cart_a = snes_st_synthetic_mini_cart(&SLOT_A_LINK_PROGRAM, 1, SLOT_A_MAGIC, 2);
    let cart_b = snes_st_synthetic_mini_cart(&[0xDB], 1, SLOT_B_MAGIC, 2);
    let mut init_b = vec![0u8; 0x800];
    init_b[0] = 0x51;

    let make = || {
        boot_synth(
            &bios,
            SufamiSlotInput::Cartridge {
                rom: &cart_a,
                sram: SufamiSramPolicy::FromHeader,
                save: None,
            },
            SufamiSlotInput::Cartridge {
                rom: &cart_b,
                sram: SufamiSramPolicy::FromHeader,
                save: Some(SufamiSlotSave {
                    save_key: snes_st_save_key(&cart_b, 0x800, 0),
                    initial_bytes: Some(&init_b),
                }),
            },
        )
        .unwrap()
    };

    let mut uninterrupted = make();
    run_to(&mut uninterrupted, 4000);

    let mut cut_run = make();
    for cut in [220, 415, 730] {
        run_to(&mut cut_run, cut);
    }

    let mut scratch = cut_run.state_scratch();
    let mut pos_buf = vec![0u8; cut_run.snes_positional_len()];
    cut_run
        .save_snes_positional(&mut pos_buf, &mut scratch)
        .unwrap();
    let mut restored = make();
    restored
        .load_snes_positional(&pos_buf, &mut scratch)
        .unwrap();

    run_to(&mut restored, 1111);
    let (file_size, file_entries) = restored.snes_file_requirements(&mut scratch).unwrap();
    let mut file_buf = vec![0u8; file_size];
    let file_len = restored
        .save_snes_file(&mut file_buf, &mut scratch)
        .unwrap();
    let mut file_restored = make();
    file_restored
        .load_snes_file(
            &file_buf[..file_len],
            &mut scratch,
            &mut Directory::new(file_entries),
        )
        .unwrap();

    for cut in [1850, 4000] {
        run_to(&mut file_restored, cut);
    }

    assert_eq!(
        uninterrupted.snes_memory(Memory::Wram),
        file_restored.snes_memory(Memory::Wram)
    );
    assert_eq!(
        uninterrupted.snes_registers(),
        file_restored.snes_registers()
    );
    assert_eq!(
        uninterrupted.snes_sufami_scalars(),
        file_restored.snes_sufami_scalars()
    );
    let slot_a = uninterrupted
        .snes_sufami_slot_sram(SufamiSlotId::SlotA)
        .unwrap();
    let slot_b = uninterrupted
        .snes_sufami_slot_sram(SufamiSlotId::SlotB)
        .unwrap();
    assert_eq!(
        Some(slot_a),
        file_restored.snes_sufami_slot_sram(SufamiSlotId::SlotA)
    );
    assert_eq!(
        Some(slot_b),
        file_restored.snes_sufami_slot_sram(SufamiSlotId::SlotB)
    );
    assert_eq!((slot_a[0], slot_b[1]), (0x52, 0x52));
}

#[test]
fn st_savestate_rejects_composition_mismatches() {
    let bios = snes_st_synthetic_bios(&BIOS_DISPATCH_PROGRAM, 0x8000, 0xB0);
    let cart_a = snes_st_synthetic_mini_cart(&SLOT_A_LINK_PROGRAM, 1, SLOT_A_MAGIC, 2);
    let cart_b = snes_st_synthetic_mini_cart(&[0xDB], 1, SLOT_B_MAGIC, 2);
    let cart_b_8k = snes_st_synthetic_mini_cart(&[0xDB], 4, SLOT_B_MAGIC, 2);
    let mut alt_bios: Box<[u8]> = bios.clone();
    alt_bios[0x7FE0] ^= 0xFF;

    let mut base = boot_synth(&bios, cart_slot(&cart_a, None), cart_slot(&cart_b, None)).unwrap();
    run_to(&mut base, 730);

    let mut pos_scratch = base.state_scratch();
    let mut pos_buf = vec![0u8; base.snes_positional_len()];
    base.save_snes_positional(&mut pos_buf, &mut pos_scratch)
        .unwrap();
    let (file_size, file_entries) = base.snes_file_requirements(&mut pos_scratch).unwrap();
    let mut file_buf = vec![0u8; file_size];
    let file_len = base
        .save_snes_file(&mut file_buf, &mut pos_scratch)
        .unwrap();

    let mismatched = vec![
        // Swapped Slot A and Slot B.
        boot_synth(&bios, cart_slot(&cart_b, None), cart_slot(&cart_a, None)).unwrap(),
        // Slot B emptied.
        boot_synth(&bios, cart_slot(&cart_a, None), SufamiSlotInput::Empty).unwrap(),
        // Different BIOS digest.
        boot_synth(
            &alt_bios,
            cart_slot(&cart_a, None),
            cart_slot(&cart_b, None),
        )
        .unwrap(),
        // Different BIOS role identifier.
        boot_synth_with_role(
            "snes-sufami-synth-alt-role",
            &bios,
            cart_slot(&cart_a, None),
            cart_slot(&cart_b, None),
        )
        .unwrap(),
        // Different Slot B SRAM capacity (8 KiB vs 2 KiB).
        boot_synth(&bios, cart_slot(&cart_a, None), cart_slot(&cart_b_8k, None)).unwrap(),
    ];

    for mut other in mismatched {
        let initial_cut = other.cut();
        assert_ne!(other.snes_state_identity().0, base.snes_state_identity().0);
        assert!(
            other
                .load_snes_positional(&pos_buf, &mut other.state_scratch())
                .is_err()
        );
        assert_eq!(other.cut(), initial_cut);
        assert!(
            other
                .load_snes_file(
                    &file_buf[..file_len],
                    &mut other.state_scratch(),
                    &mut Directory::new(file_entries),
                )
                .is_err()
        );
        assert_eq!(other.cut(), initial_cut);
    }
}

#[test]
fn play_fast_matches_the_reference_with_two_slots() {
    let bios = snes_st_synthetic_bios(&BIOS_DISPATCH_PROGRAM, 0x8000, 0x5A);
    let rom_a = snes_st_synthetic_mini_cart(&SLOT_A_LINK_PROGRAM, 4, SLOT_A_MAGIC, 2);
    let rom_b = snes_st_synthetic_mini_cart(&[], 4, SLOT_B_MAGIC, 2);
    for (a, b) in [(true, true), (true, false), (false, true)] {
        let boot = || boot_synth(&bios, mount_slot(a, &rom_a), mount_slot(b, &rom_b)).unwrap();
        for reset_at in [None, Some(25_001), Some(39_375)] {
            super::assert_play_matches_reference(boot, reset_at);
        }
    }
}
