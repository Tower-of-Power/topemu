// SPDX-License-Identifier: MPL-2.0
//! Unit tests for the optional HLE BIOS enhancement in `top-core::ngp`
//! (ADR-0005, S-NGP-SYS §§5–10).

use super::*;
use alloc::vec;
use top_cart::ngp::{Density, Evidence, FlashSave, Timing};
use top_ngp::hle::{CALL_STUB_BASE, CALL_STUB_STRIDE, HleState};
use top_state::Stateful;

/// Build a valid 512 KiB cartridge with `program` at `$200040`.
fn hle_cart(mode: u8, program: &[u8]) -> Cartridge {
    let mut cart = vec![0xff; 0x8_0000];
    cart[..64].fill(0);
    cart[..28].copy_from_slice(b" LICENSED BY SNK CORPORATION");
    cart[28..32].copy_from_slice(&0x20_0040u32.to_le_bytes());
    cart[32..34].copy_from_slice(&[0x12, 0x34]); // BCD catalog ID
    cart[34] = 0x01; // revision
    cart[35] = mode;
    cart[36..48].copy_from_slice(b"TOPEMU HLE  ");
    cart[64..64 + program.len()].copy_from_slice(program);
    Cartridge {
        image: cart.into_boxed_slice(),
        evidence: Evidence::Auto,
        timing: Timing::IMMEDIATE,
    }
}

fn boot_hle(model: Model, mode: u8, program: &[u8]) -> System<Ngp> {
    System::ngp_boot_hle(
        model,
        hle_cart(mode, program),
        &Start::FIXED,
        NonZeroU64::MIN,
    )
    .expect("HLE boot succeeds")
}

#[test]
fn hle_boot_initializes_work_ram_video_mode_and_executes_cartridge() {
    // LD (4000h), A5h ; JR -2
    let mut s = boot_hle(
        Model::Ngpc,
        0x10,
        &[0xf1, 0x00, 0x40, 0x00, 0xa5, 0x68, 0xfe],
    );
    assert!(s.ngp_hle());
    run(&mut s, 8_192);
    assert_eq!(s.ngp_peek(0x4000), 0xa5);
    // Work RAM header cache, chip type, OS version and K2GE native mode.
    assert_eq!(s.ngp_peek(0x6c00), 0x40);
    assert_eq!(s.ngp_peek(0x6c02), 0x20);
    assert_eq!((s.ngp_peek(0x6c04), s.ngp_peek(0x6c05)), (0x12, 0x34));
    assert_eq!(s.ngp_peek(0x6c58), 1); // 4 Mbit on CS0
    assert_eq!(s.ngp_peek(0x6c59), 0); // CS1 absent
    assert_eq!((s.ngp_peek(0x6f80), s.ngp_peek(0x6f81)), (0xff, 0x03));
    assert_eq!(s.ngp_peek(0x6f87), 0x01); // English
    assert_eq!(s.ngp_peek(0x6f90), 0x10); // cart mode
    assert_eq!(s.ngp_peek(0x6f91), 0x10); // NGPC OS version
    assert_eq!(s.ngp_peek(0x6f95), 0x10); // native K2GE
    assert_eq!(s.ngp_peek(0x87e2), 0x00); // native K2GE MODE bit clear
    assert!(s.ngp_powered_on());

    // Mono cartridge on NGPC selects K2GE compatibility mode ($87E2 bit 7 set).
    let mut compat = boot_hle(Model::Ngpc, 0x00, &[0x68, 0xfe]);
    run(&mut compat, 8_192);
    assert_eq!(compat.ngp_peek(0x6f90), 0x00);
    assert_eq!(compat.ngp_peek(0x6f95), 0x00);
    assert_eq!(compat.ngp_peek(0x87e2) & 0x80, 0x80);

    // Mono console reports OS version $00.
    let mut mono = boot_hle(Model::Ngp, 0x00, &[0x68, 0xfe]);
    run(&mut mono, 8_192);
    assert_eq!(mono.ngp_peek(0x6f91), 0x00);
}

#[test]
fn hle_syscalls_via_swi1_and_subroutine_call_work_and_roundtrip_state() {
    // Program using bank 3:
    // 1. VECT_RTCGET ($02) via SWI 1 -> writes 7 calendar bytes to $4100.
    // 2. VECT_CLOCKGEARSET ($01) via CALL ($FF0104) -> gear 2, auto-restore on.
    // 3. VECT_SYSFONTSET ($05) via SWI 1 -> colors $13 into $A000..$AFFF.
    // 4. VECT_GEMODESET ($0E) via SWI 1 -> RA3 = $00 (K1GE compat mode).
    // 5. VECT_COMINIT ($10) + VECT_COMCREATEDATA ($13, $42) + VECT_COMSENDSTATUS ($17).
    // 6. Write marker $5A to $4000 and loop.
    let gear_call = (CALL_STUB_BASE + CALL_STUB_STRIDE).to_le_bytes();
    #[rustfmt::skip]
    let program: Vec<u8> = vec![
        0x17, 0x03,                         // LDF 3 (bank 3)
        // VECT_RTCGET ($02) via SWI 1: RW3 = 2, XHL3 = $004100
        0x20, 0x02,                         // LD W, 2
        0x43, 0x00, 0x41, 0x00, 0x00,       // LD XHL, $004100
        0xf9,                               // SWI 1
        // VECT_CLOCKGEARSET ($01) via CALL: RB3 = 2, RC3 = 1
        0x22, 0x02,                         // LD B, 2
        0x23, 0x01,                         // LD C, 1
        0x1d, gear_call[0], gear_call[1], gear_call[2], // CALL $FF0104
        // VECT_SYSFONTSET ($05) via SWI 1: RW3 = 5, RA3 = $13
        0x20, 0x05,                         // LD W, 5
        0x21, 0x13,                         // LD A, $13
        0xf9,                               // SWI 1
        // VECT_GEMODESET ($0E) via SWI 1: RW3 = $0E, RA3 = $00
        0x20, 0x0e,                         // LD W, $0E
        0x21, 0x00,                         // LD A, $00
        0xf9,                               // SWI 1
        // VECT_COMINIT ($10) via SWI 1
        0x20, 0x10,                         // LD W, $10
        0xf9,                               // SWI 1
        // VECT_COMCREATEDATA ($13) via SWI 1: RB3 = $42
        0x20, 0x13,                         // LD W, $13
        0x22, 0x42,                         // LD B, $42
        0xf9,                               // SWI 1
        // VECT_COMSENDSTATUS ($17) via SWI 1 -> RWA3 = 1
        0x20, 0x17,                         // LD W, $17
        0xf9,                               // SWI 1
        // Done marker at $4000
        0xf1, 0x00, 0x40, 0x00, 0x5a,       // LD ($4000), $5A
        0x68, 0xfe,                         // JR -2
    ];

    let mut s = boot_hle(Model::Ngpc, 0x10, &program);
    run(&mut s, 32_768);
    assert_eq!(s.ngp_peek(0x4000), 0x5a);
    // RTC calendar copied to $4100..$4107 matches Start::FIXED.
    let cal: [u8; 7] = core::array::from_fn(|i| s.ngp_peek(0x4100 + u32::try_from(i).unwrap()));
    assert_eq!(cal, rtc::FIXED);
    // Gear 2 active, auto-restore latched in HleState.
    assert_eq!(s.ngp_peek(0x80), 2);
    assert!(s.machine().hle.state.gear_auto_restore);
    // VECT_SYSFONTSET wrote ' ' ($20) with bg=1 -> 0x5555 at $A000 + $20*16.
    assert_eq!((s.ngp_peek(0xa200), s.ngp_peek(0xa201)), (0x55, 0x55));
    // VECT_GEMODESET switched to K1GE compatibility mode.
    assert_eq!(s.ngp_peek(0x87e2) & 0x80, 0x80);
    assert_eq!(s.ngp_peek(0x6f95), 0x00);
    // VECT_COMSENDSTATUS left RWA3 = 1 (one queued TX byte).
    assert_eq!(s.ngp_registers().banks[3][0] & 0xffff, 1);

    // Positional and File savestate round-trip preserves HleState identically.
    let bytes = snapshot(&s);
    let mut restored = boot_hle(Model::Ngpc, 0x10, &program);
    restored
        .load_ngp_positional(&bytes, &mut restored.state_scratch())
        .unwrap();
    assert_eq!(hash(&mut restored), hash(&mut s));
    assert_eq!(restored.machine().hle.state, s.machine().hle.state);

    let mut scratch = s.state_scratch();
    let (len, chunks) = s.ngp_file_requirements(&mut scratch).unwrap();
    let mut file_bytes = vec![0; len];
    let used = s.save_ngp_file(&mut file_bytes, &mut scratch).unwrap();
    file_bytes.truncate(used);
    assert_eq!(top_state::file::image_epoch(&file_bytes), Ok(EPOCH));

    let mut file_restored = boot_hle(Model::Ngpc, 0x10, &program);
    let report = file_restored
        .load_ngp_file(&file_bytes, &mut scratch, &mut Directory::new(chunks))
        .unwrap();
    assert_eq!(
        report,
        top_state::file::LoadReport {
            compatibility: top_state::file::Compatibility::Exact,
            tainted: false,
        }
    );
    assert_eq!(hash(&mut file_restored), hash(&mut s));
    assert_eq!(file_restored.machine().hle.state, s.machine().hle.state);

    // Loading an HLE File into a stock (non-HLE) machine fails atomically.
    let mut stock = hello(Model::Ngpc);
    let stock_before = hash(&mut stock);
    assert_eq!(
        stock.load_ngp_file(&file_bytes, &mut scratch, &mut Directory::new(chunks)),
        Err(top_state::file::Error::Identity("NGP board and fixture"))
    );
    assert_eq!(stock.cut(), Time::ngp(0));
    assert_eq!(hash(&mut stock), stock_before);

    // Non-HLE validation rejects non-default HleState.
    let mut forged = stock.machine().scalars();
    forged.hle = HleState {
        gear_auto_restore: true,
        ..HleState::NEW
    };
    assert_eq!(
        Machine::validate(&forged, &stock.machine().config),
        Err(StateError::InvalidScalar)
    );
}

#[test]
fn hle_flash_erase_and_write_persist_in_flash_save() {
    // Copy 256 bytes from $4200 into CS0 block 9 ($7A000, the 8 KiB save block),
    // after erasing block 9 with VECT_FLASHERS ($08) and programming with VECT_FLASHWRITE ($06).
    #[rustfmt::skip]
    let program: Vec<u8> = vec![
        // Put $42, $99 at $4200..$4201
        0xf1, 0x00, 0x42, 0x00, 0x42,
        0xf1, 0x01, 0x42, 0x00, 0x99,
        0x17, 0x03,                         // LDF 3
        // VECT_FLASHERS ($08): RA3 = 0 (CS0), RB3 = 9 (block 9 at $7A000)
        0x20, 0x08,                         // LD W, $08
        0x21, 0x00,                         // LD A, 0
        0x22, 0x09,                         // LD B, 9
        0xf9,                               // SWI 1
        // VECT_FLASHWRITE ($06): RA3 = 0, RBC3 = 1 (256 bytes), XHL3 = $4200, XDE3 = $7A000
        0x20, 0x06,                         // LD W, $06
        0x21, 0x00,                         // LD A, 0
        0x31, 0x01, 0x00,                   // LD BC, 1
        0x43, 0x00, 0x42, 0x00, 0x00,       // LD XHL, $004200
        0x42, 0x00, 0xa0, 0x07, 0x00,       // LD XDE, $07A000
        0xf9,                               // SWI 1
        // Record RA3 status at $4000 via LD ($4000), $AA and loop.
        0xf1, 0x00, 0x40, 0x00, 0xaa,
        0x68, 0xfe,
    ];
    let mut s = boot_hle(Model::Ngpc, 0x10, &program);
    run(&mut s, 32_768);
    assert_eq!(s.ngp_peek(0x4000), 0xaa);
    assert_eq!(s.ngp_registers().banks[3][0] & 0xff, 0x00); // RA3 = success
    assert_eq!(s.ngp_peek(0x27_a000), 0x42);
    assert_eq!(s.ngp_peek(0x27_a001), 0x99);
    let save = s.ngp_flash_save().expect("cartridge has a flash save");
    assert!(!save.records.is_empty());
}

/// The case of a 512 KiB dump of an 8 Mbit cartridge: its save blocks are in
/// the half the dump omits.
#[test]
fn hle_save_blocks_above_a_512_kib_dump_survive_a_save_and_a_load() {
    // One BIOS call: LDF 3, W = call, A = chip 0, then the other arguments.
    let erase = |block: u8| vec![0x17, 0x03, 0x20, 0x08, 0x21, 0x00, 0x22, block, 0xf9];
    let write = |to: u32| {
        let mut call = vec![0x17, 0x03, 0x20, 0x06, 0x21, 0x00, 0x31, 0x01, 0x00];
        call.extend([0x43, 0x00, 0x42, 0x00, 0x00, 0x42]); // XHL = $4200, XDE = to
        call.extend(to.to_le_bytes());
        call.push(0xf9);
        call
    };
    let program = [
        // Zero bytes first, so that only an erase can give the later values.
        write(0xf_8000),
        write(0xf_a000),
        vec![0xf1, 0x00, 0x42, 0x00, 0x42],
        vec![0xf1, 0x01, 0x42, 0x00, 0x99],
        erase(16),
        write(0xf_8000),
        erase(17),
        write(0xf_a000),
        vec![0xf1, 0x00, 0x40, 0x00, 0xaa, 0x68, 0xfe],
    ]
    .concat();
    let cart = |density| {
        let mut cart = hle_cart(0x10, &program);
        let chip = top_cart::ngp::Chip::toshiba(density);
        cart.evidence = Evidence::Explicit([Some(chip), None]);
        cart
    };
    let boot = |density, save: Option<&FlashSave>| {
        System::ngp_boot_hle_saved(
            Model::Ngpc,
            cart(density),
            &Start::FIXED,
            save,
            NonZeroU64::MIN,
        )
    };
    let mut s = boot(Density::Mbit8, None).unwrap();
    run(&mut s, 65_536);
    assert_eq!(s.ngp_peek(0x4000), 0xaa);
    assert_eq!(s.ngp_registers().banks[3][0] & 0xff, 0x00);
    let held = |s: &System<Ngp>| {
        let array = s.machine().memory.flash[0].as_ref().unwrap().bytes();
        [0xf_8000, 0xf_8001, 0xf_8100, 0xf_a000, 0xf_a001, 0xf_a100].map(|at| array[at])
    };
    let want = [0x42, 0x99, 0xff, 0x42, 0x99, 0xff];
    assert_eq!(held(&s), want);

    // The durable save holds these two blocks and no other.
    let save = s.ngp_flash_save().unwrap();
    let blocks: Vec<_> = save.records.iter().map(|r| (r.chip, r.block)).collect();
    assert_eq!(blocks, [(0, 16), (0, 17)]);
    let (profile, identity) = cart(Density::Mbit8).save_identity().unwrap();
    let decoded = FlashSave::from_body(&save.to_body(), &identity, &profile).unwrap();
    let mut again = boot(Density::Mbit8, Some(&decoded)).unwrap();
    assert_eq!(held(&again), want);

    // A state holds them too.
    let mut fresh = boot(Density::Mbit8, None).unwrap();
    assert_ne!(held(&fresh), want);
    fresh
        .load_ngp_positional(&snapshot(&s), &mut fresh.state_scratch())
        .unwrap();
    assert_eq!(held(&fresh), want);
    run(&mut again, 65_536);
    assert_eq!(held(&again), want);

    // The same dump on a 4 Mbit chip is another machine: its states carry
    // another identity, and the save is refused.
    let small = boot(Density::Mbit4, None).unwrap();
    assert_ne!(small.ngp_state_identity().0, s.ngp_state_identity().0);
    assert_eq!(
        boot(Density::Mbit4, Some(&decoded)).err(),
        Some(BootError::Flash)
    );
}

#[test]
fn hle_vect_shutdown_completes_the_bios_off_path() {
    // LDF 3 ; LD W, 0 (VECT_SHUTDOWN) ; SWI 1
    let mut s = boot_hle(Model::Ngpc, 0x10, &[0x17, 0x03, 0x20, 0x00, 0xf9]);
    run(&mut s, 16_384);
    assert!(
        s.ngp_shutdown().is_some(),
        "VECT_SHUTDOWN must reach STOP HALT"
    );
    assert!(!s.ngp_powered_on());
}
