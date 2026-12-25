// SPDX-License-Identifier: MPL-2.0
//! CART1. The cartridge flash behind the board: direct bus commands, a guest
//! routine in BIOS space, timed operations across a restore, and two selects.
//! The device rules have their own tests in `top-cart`. Everything here is
//! project-authored bytes.
use super::*;
use top_cart::ngp::{Density, Timing};

const SCRIPT: Timing = Timing {
    scope: None,
    program: Some(3_000),
    erase_8k: Some(40_000),
    erase_64k: Some(90_000),
};

/// `LD (nnnnnn),#n` (`F2 lo mid hi 00 n`).
fn store(address: u32, value: u8) -> [u8; 6] {
    let [a, b, c, _] = address.to_le_bytes();
    [0xf2, a, b, c, 0x00, value]
}

/// The unlock pair and a command byte, as a guest routine writes them.
fn command(base: u32, byte: u8) -> Vec<u8> {
    [
        store(base + 0x5555, 0xaa),
        store(base + 0x2aaa, 0x55),
        store(base + 0x5555, byte),
    ]
    .concat()
}

/// A program-byte routine for the BIOS image at `$FF0200`, ending in `JR $`.
fn routine(base: u32, target: u32, value: u8) -> Vec<u8> {
    let mut code = command(base, 0xa0);
    code.extend(store(target, value));
    code.extend([0x68, 0xfe]);
    code
}

/// A testboot pair whose cartridge entry jumps into a routine placed in the
/// BIOS image, so the CPU never fetches from the chip it is commanding.
fn guest(model: Model, cart: Vec<u8>, timing: Timing, code: &[u8]) -> System<Ngp> {
    let mut bios = vec![0xff; BIOS_LEN];
    let reset = [
        6, 7, 0x47, 0, 0x6c, 0, 0, 0x08, 0x3c, 0x20, 0x08, 0x3d, 0xff, 0x08, 0x3e, 0x80, 0x08,
        0x3f, 0x7f, 0x08, 0x5c, 0xff, 0x08, 0x5d, 0xff, 0x08, 0x68, 0x17, 0x08, 0x69, 0x17, 0x08,
        0x6a, 0x10, 0xf1, 0, 0x40, 0, 0, 0xe2, 0x1c, 0, 0x20, 0x20, 0xb0, 0xd8,
    ];
    bios[..reset.len()].copy_from_slice(&reset);
    bios[0xff00..0xff04].copy_from_slice(&[0, 0, 0xff, 0]);
    bios[0x200..0x200 + code.len()].copy_from_slice(code);
    let mut cart = cart;
    cart[..64].fill(0);
    cart[..28].copy_from_slice(b" LICENSED BY SNK CORPORATION");
    cart[28..32].copy_from_slice(&0x20_0040u32.to_le_bytes());
    cart[35] = 16;
    cart[36..48].copy_from_slice(b"TOPEMU FLASH");
    // JP #24 $FF0200
    cart[64..68].copy_from_slice(&[0x1b, 0x00, 0x02, 0xff]);
    System::ngp_testboot_timed(model, bios.into(), cart.into(), timing, NonZeroU64::MIN).unwrap()
}

fn cart_512k() -> Vec<u8> {
    vec![0xff; 0x8_0000]
}

fn booted(model: Model) -> System<Ngp> {
    let mut s = guest(model, cart_512k(), Timing::IMMEDIATE, &[0x68, 0xfe]);
    run(&mut s, 16_384);
    s
}

fn write_all(s: &mut System<Ngp>, bytes: &[(u32, u8)]) {
    for &(a, v) in bytes {
        poke(s, a, v);
    }
}

#[test]
fn bus_commands_program_erase_acknowledge_and_identify() {
    let mut s = booted(Model::Ngpc);
    let base = 0x20_0000;
    // Program clears bits only.
    for value in [0xf0, 0x3c] {
        write_all(
            &mut s,
            &[
                (base + 0x5555, 0xaa),
                (base + 0x2aaa, 0x55),
                (base + 0x5555, 0xa0),
                (base + 0x1000, value),
            ],
        );
    }
    assert_eq!(s.ngp_peek(base + 0x1000), 0x30);
    assert_eq!(s.ngp_peek(base + 0x1001), 0xff);
    // Block erase of block 0, then one acknowledge read on any offset.
    write_all(
        &mut s,
        &[
            (base + 0x5555, 0xaa),
            (base + 0x2aaa, 0x55),
            (base + 0x5555, 0x80),
            (base + 0x5555, 0xaa),
            (base + 0x2aaa, 0x55),
            (base + 0x1234, 0x30),
        ],
    );
    assert_eq!(bus_read(&mut s, base + 0x40), 0xff);
    assert_eq!(s.ngp_peek(base + 0x1000), 0xff);
    // Autoselect and its alias window, then reset back to the array.
    write_all(
        &mut s,
        &[
            (base + 0x5555, 0xaa),
            (base + 0x2aaa, 0x55),
            (base + 0x5555, 0x90),
        ],
    );
    let ids: Vec<u8> = (0..4).map(|i| bus_read(&mut s, base + i)).collect();
    assert_eq!(ids, [0x98, 0xab, 0x02, 0x80]);
    assert_eq!(bus_read(&mut s, base + 0x4000), 0x98);
    poke(&mut s, base, 0xf0);
    // Block 0 held the header and is erased. The 512 KiB array repeats
    // through the 2 MiB window for reads.
    assert_eq!(s.ngp_peek(base + 1), 0xff);
    assert_eq!(s.ngp_peek(base + 0x8_0001), 0xff);
    assert_eq!(s.ngp_peek(base + 0x8_1000), 0xff);
}

#[test]
fn protection_survives_reset_and_blocks_program_and_erase() {
    let mut s = booted(Model::Ngp);
    let base = 0x20_0000;
    // Protect block 1, then try to program and erase it.
    write_all(
        &mut s,
        &[
            (base + 0x5555, 0xaa),
            (base + 0x2aaa, 0x55),
            (base + 0x5555, 0x9a),
            (base + 0x5555, 0xaa),
            (base + 0x2aaa, 0x55),
            (base + 0x1_0010, 0x9a),
            (base + 0x5555, 0xaa),
            (base + 0x2aaa, 0x55),
            (base + 0x5555, 0xa0),
            (base + 0x1_0020, 0x00),
        ],
    );
    assert_eq!(s.ngp_peek(base + 0x1_0020), 0xff);
    write_all(
        &mut s,
        &[
            (base + 0x5555, 0xaa),
            (base + 0x2aaa, 0x55),
            (base + 0x5555, 0x80),
            (base + 0x5555, 0xaa),
            (base + 0x2aaa, 0x55),
            (base + 0x1_0000, 0x30),
        ],
    );
    // The rejected erase still acknowledges once.
    assert_eq!(bus_read(&mut s, base), 0xff);
    // Reset keeps the lock, other blocks program normally.
    poke(&mut s, base, 0xf0);
    write_all(
        &mut s,
        &[
            (base + 0x5555, 0xaa),
            (base + 0x2aaa, 0x55),
            (base + 0x5555, 0xa0),
            (base + 0x1_0020, 0x00),
            (base + 0x5555, 0xaa),
            (base + 0x2aaa, 0x55),
            (base + 0x5555, 0xa0),
            (base + 0x2_0020, 0x00),
        ],
    );
    assert_eq!(s.ngp_peek(base + 0x1_0020), 0xff);
    assert_eq!(s.ngp_peek(base + 0x2_0020), 0x00);
    // Locks are part of the state and restore.
    let mut fresh = guest(Model::Ngp, cart_512k(), Timing::IMMEDIATE, &[0x68, 0xfe]);
    fresh
        .load_ngp_positional(&snapshot(&s), &mut fresh.state_scratch())
        .unwrap();
    assert_eq!(hash(&mut fresh), hash(&mut s));
    write_all(
        &mut fresh,
        &[
            (base + 0x5555, 0xaa),
            (base + 0x2aaa, 0x55),
            (base + 0x5555, 0xa0),
            (base + 0x1_0030, 0x00),
        ],
    );
    assert_eq!(fresh.ngp_peek(base + 0x1_0030), 0xff);
}

#[test]
fn a_bios_space_routine_programs_the_same_device() {
    let code = routine(0x20_0000, 0x20_2000, 0x5a);
    let mut straight = guest(Model::Ngpc, cart_512k(), Timing::IMMEDIATE, &code);
    run(&mut straight, 60_000);
    assert_eq!(straight.ngp_peek(0x20_2000), 0x5a);
    assert_eq!(straight.ngp_peek(0x20_2001), 0xff);

    // Split runs and a restore in the middle of the command sequence agree.
    let mut split = guest(Model::Ngpc, cart_512k(), Timing::IMMEDIATE, &code);
    let mut restored = guest(Model::Ngpc, cart_512k(), Timing::IMMEDIATE, &code);
    for edge in [17_000, 18_001, 19_999, 22_222, 30_000, 60_000] {
        run(&mut split, edge);
        run(&mut restored, edge);
        let image = snapshot(&restored);
        restored = guest(Model::Ngpc, cart_512k(), Timing::IMMEDIATE, &code);
        restored
            .load_ngp_positional(&image, &mut restored.state_scratch())
            .unwrap();
    }
    assert_eq!(hash(&mut split), hash(&mut straight));
    assert_eq!(hash(&mut restored), hash(&mut straight));
}

#[test]
fn timed_program_is_pending_across_a_restore_and_completes_once() {
    let code = routine(0x20_0000, 0x20_2000, 0x5a);
    let new = || guest(Model::Ngpc, cart_512k(), SCRIPT, &code);
    let mut straight = new();
    // Find the tick the program byte is stored by stepping until busy.
    let mut start = 0;
    for edge in (32..20_000).step_by(32) {
        run(&mut straight, edge);
        if straight.machine().flash.busy(0) {
            start = edge;
            break;
        }
    }
    assert!(start != 0, "the routine never started a timed program");
    let deadline = straight.machine().flash.deadline().unwrap();
    assert!(deadline > start && deadline <= start + 3_000 + 32);
    // Status while busy: the byte reads as status, not as the array.
    assert_eq!(straight.ngp_peek(0x20_2000) & 0x80, 0x80); // DQ7 = !data bit 7
    assert_eq!(
        straight.ngp_peek(0x20_0100),
        straight.ngp_peek(0x20_0000 + 0x100)
    );

    let mut restored = new();
    run(&mut restored, start);
    run(&mut straight, deadline - 1);
    run(&mut restored, deadline - 1);
    let image = snapshot(&restored);
    let mut resumed = new();
    resumed
        .load_ngp_positional(&image, &mut resumed.state_scratch())
        .unwrap();
    assert!(resumed.machine().flash.busy(0));
    assert_eq!(hash(&mut resumed), hash(&mut straight));
    // A restore inside the busy window is not allowed to drop the operation,
    // and a cut at the deadline tick still shows it pending (exclusive cut).
    run(&mut straight, deadline);
    run(&mut resumed, deadline);
    assert!(straight.machine().flash.busy(0));
    assert_eq!(hash(&mut resumed), hash(&mut straight));
    run(&mut straight, deadline + 1);
    run(&mut resumed, deadline + 1);
    assert!(!straight.machine().flash.busy(0));
    assert_eq!(straight.ngp_peek(0x20_2000), 0x5a);
    assert_eq!(resumed.ngp_peek(0x20_2000), 0x5a);
    assert_eq!(hash(&mut resumed), hash(&mut straight));
    run(&mut straight, deadline + 5_000);
    run(&mut resumed, deadline + 5_000);
    assert_eq!(hash(&mut resumed), hash(&mut straight));
}

/// The write test the Color BIOS makes on the top block of a 16 Mbit cartridge
/// when its logo ends (#4286, U-1355), in project-authored code: `$AA`, then
/// `$55` over it, each polled with no time limit.
#[test]
fn a_firmware_style_write_test_of_the_top_block_ends() {
    const CELL: u32 = 0x3f_db80;
    const MARK: u32 = 0x4000;
    let wait = |value| {
        let [a, b, c, _] = CELL.to_le_bytes();
        // loop: CP (cell),value; JR NZ,loop
        [0xc2, a, b, c, 0x3f, value, 0x6e, 0xf8]
    };
    let mut code = Vec::new();
    for (value, result) in [(0xaa, 0xaa), (0x55, 0x00)] {
        code.extend(command(0x20_0000, 0xa0));
        code.extend(store(CELL, value));
        code.extend(wait(result));
    }
    code.extend(store(MARK, 0x5a));
    code.extend([0x68, 0xfe]);
    let mut s = guest(
        Model::Ngpc,
        vec![0xff; 0x20_0000],
        Timing::MEASURED_16M,
        &code,
    );
    run(&mut s, 60_000);
    assert_eq!(s.ngp_peek(MARK), 0x5a, "the write test ended");
    assert_eq!(s.ngp_peek(CELL), 0x00);
}

#[test]
fn a_forged_pending_operation_is_refused() {
    let code = routine(0x20_0000, 0x20_2000, 0x5a);
    let new = || guest(Model::Ngpc, cart_512k(), SCRIPT, &code);
    let mut s = new();
    for edge in (32..20_000).step_by(32) {
        run(&mut s, edge);
        if s.machine().flash.busy(0) {
            break;
        }
    }
    assert!(s.machine().flash.busy(0));
    let good = snapshot(&s);
    // The same image into a machine whose timing profile has no such
    // operation fails identity before any state changes.
    let mut other = guest(Model::Ngpc, cart_512k(), Timing::IMMEDIATE, &code);
    let before = hash(&mut other);
    assert!(
        other
            .load_ngp_positional(&good, &mut other.state_scratch())
            .is_err()
    );
    assert_eq!(hash(&mut other), before);
}

/// 4 MiB with different halves, so both selects are fitted and writable.
fn cart_4m() -> Vec<u8> {
    let mut cart: Vec<u8> = (0..0x40_0000u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13).to_le_bytes()[0])
        .collect();
    cart[0x20_0000 + 77] ^= 0x55;
    cart
}

#[test]
fn two_selects_keep_independent_command_state() {
    let mut s = guest(Model::Ngpc, cart_4m(), Timing::IMMEDIATE, &[0x68, 0xfe]);
    run(&mut s, 16_384);
    let cs0 = 0x20_0000;
    let cs1 = 0x80_0000;
    // The halves differ at this offset only.
    let off = 77;
    let before = [s.ngp_peek(cs0 + off), s.ngp_peek(cs1 + off)];
    // Half a command in each window does not advance the other.
    write_all(&mut s, &[(cs0 + 0x5555, 0xaa), (cs1 + 0x5555, 0xaa)]);
    write_all(&mut s, &[(cs0 + 0x2aaa, 0x55)]);
    write_all(&mut s, &[(cs1 + 0x5555, 0xa0)]); // not a command on CS1's progress
    write_all(&mut s, &[(cs0 + 0x5555, 0x90)]);
    assert_eq!(bus_read(&mut s, cs0), 0x98);
    assert_eq!(bus_read(&mut s, cs0 + 1), 0x2f);
    assert_eq!(s.ngp_peek(cs1 + off), before[1]);
    poke(&mut s, cs0, 0xf0);
    // CS1 programs into its own array and leaves CS0 alone.
    write_all(
        &mut s,
        &[
            (cs1 + 0x5555, 0xaa),
            (cs1 + 0x2aaa, 0x55),
            (cs1 + 0x5555, 0xa0),
            (cs1 + off, 0x00),
        ],
    );
    assert_eq!(s.ngp_peek(cs1 + off), 0x00);
    assert_eq!(s.ngp_peek(cs0 + off), before[0]);
    // A file save and load carries both arrays as patches over the bases.
    let mut scratch = s.state_scratch();
    let (len, chunks) = s.ngp_file_requirements(&mut scratch).unwrap();
    let mut bytes = vec![0; len];
    let actual = s.save_ngp_file(&mut bytes, &mut scratch).unwrap();
    let mut fresh = guest(Model::Ngpc, cart_4m(), Timing::IMMEDIATE, &[0x68, 0xfe]);
    fresh
        .load_ngp_file(&bytes[..actual], &mut scratch, &mut Directory::new(chunks))
        .unwrap();
    assert_eq!(fresh.ngp_peek(cs1 + off), 0x00);
    assert_eq!(hash(&mut fresh), hash(&mut s));
}

#[test]
fn a_missing_second_select_reads_zero_and_ignores_every_write() {
    let mut s = booted(Model::Ngpc);
    let hash_before = hash(&mut s);
    for a in [0x80_0000, 0x80_5555, 0x9f_ffff] {
        assert_eq!(s.ngp_peek(a), 0);
    }
    write_all(
        &mut s,
        &[
            (0x80_5555, 0xaa),
            (0x80_2aaa, 0x55),
            (0x80_5555, 0xa0),
            (0x80_0001, 0x12),
            (0x80_5555, 0x90),
        ],
    );
    assert_eq!(bus_read(&mut s, 0x80_0000), 0);
    assert_eq!(bus_read(&mut s, 0x80_0001), 0);
    assert_eq!(hash(&mut s), hash_before);
    // Wide reads reach the flash as successive byte strobes: the
    // acknowledge read clears on the first byte.
    write_all(
        &mut s,
        &[
            (0x20_5555, 0xaa),
            (0x20_2aaa, 0x55),
            (0x20_5555, 0x80),
            (0x20_5555, 0xaa),
            (0x20_2aaa, 0x55),
            (0x21_0000, 0x30),
        ],
    );
    let word = top_tlcs900::Request {
        address: 0x20_0000,
        bytes: 2,
        lanes: 3,
        ..top_tlcs900::Request::IDLE
    };
    s.access(&KEY).with_auxiliary(|m| {
        m.board.beat = Some(board::Beat {
            req: word,
            end: 0,
            abandoned: false,
            mode_write: false,
        });
    });
    let m = s.machine();
    let data = m
        .board
        .sample_main(&m.config, &m.memory, &m.mcu, &m.rtc, &m.flash, 0);
    // Low byte is the acknowledge, the high byte is already the array.
    assert_eq!(data.value, 0x4cff);
}

#[test]
fn geometry_is_part_of_the_state_identity() {
    let a = guest(Model::Ngpc, cart_512k(), Timing::IMMEDIATE, &[0x68, 0xfe]);
    let b = guest(Model::Ngpc, cart_512k(), SCRIPT, &[0x68, 0xfe]);
    let mut big = cart_512k();
    big.resize(0x10_0000, 0xff);
    let c = guest(Model::Ngpc, big, Timing::IMMEDIATE, &[0x68, 0xfe]);
    let ids = [&a, &b, &c].map(|s| s.ngp_state_identity().0);
    assert_ne!(ids[0], ids[1]);
    assert_ne!(ids[0], ids[2]);
    assert_eq!(
        a.machine().config.profile.chip(0).map(|c| c.density),
        Some(Density::Mbit4)
    );
}

/// Media-gated: the stock BIOS probes a real cartridge's flash. `NGP_BIOS_DIR`
/// holds `ngp.bin`/`ngpc.bin`, `NGP_CART_DIR` holds `mono.bin` and `color.bin`.
/// The default suite needs neither. Only hashes are printed.
#[test]
fn stock_bios_probes_real_cartridges() {
    let (Some(bios_dir), Some(cart_dir)) = (
        std::env::var_os("NGP_BIOS_DIR"),
        std::env::var_os("NGP_CART_DIR"),
    ) else {
        return;
    };
    for (model, bios, cart) in [
        (Model::Ngp, "ngp.bin", "mono.bin"),
        (Model::Ngpc, "ngpc.bin", "color.bin"),
    ] {
        if std::env::var("NGP_ONLY").is_ok_and(|only| only != alloc::format!("{model:?}")) {
            continue;
        }
        let bios = std::fs::read(std::path::Path::new(&bios_dir).join(bios)).unwrap();
        let image = std::fs::read(std::path::Path::new(&cart_dir).join(cart)).unwrap();
        let sha1 = alloc::format!("{:x}", sha1::Sha1::digest(&image));
        let header = top_cart::ngp::classify(&image, false, false).unwrap();
        let mut s = System::ngp_cartridge(
            model,
            bios.into(),
            Cartridge {
                image: image.into(),
                evidence: top_cart::ngp::Evidence::Auto,
                timing: Timing::IMMEDIATE,
            },
            rtc::FIXED,
            NonZeroU64::MIN,
        )
        .unwrap();
        s.submit_ngp(Time::ngp(90 * Grid::FIELD), Input::Power(true))
            .unwrap();
        s.submit_ngp(Time::ngp(120 * Grid::FIELD), Input::Power(false))
            .unwrap();
        // Optional: press A every 60 fields to walk the virgin setup screens.
        let play: u64 = std::env::var("NGP_PLAY_FIELDS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        for field in [100, 130, 200, 400] {
            run(&mut s, field * Grid::FIELD);
            std::println!(
                "{model:?} {sha1} field {field}: type {:#x}/{:#x} pc {:#x} color {}",
                s.ngp_peek(0x6c58),
                s.ngp_peek(0x6c59),
                s.machine().cpu.instruction_address(),
                header.color,
            );
        }
        // The BIOS reports 1, 2 or 3 for a recognized 4, 8 or 16 Mbit chip
        // on CS0 and 0 for an empty CS1 (Flash §6).
        let density = s.machine().config.profile.chip(0).unwrap().density;
        let expected = match density {
            Density::Mbit4 => 1,
            Density::Mbit8 => 2,
            Density::Mbit16 => 3,
        };
        assert_eq!((s.ngp_peek(0x6c58), s.ngp_peek(0x6c59)), (expected, 0));
        let mut field = 400;
        while field < play {
            s.submit_ngp(Time::ngp((field + 1) * Grid::FIELD), Input::Pad(0x10))
                .unwrap();
            s.submit_ngp(Time::ngp((field + 9) * Grid::FIELD), Input::Pad(0))
                .unwrap();
            field += 60;
            run(&mut s, field * Grid::FIELD);
            if field % 240 == 40 {
                std::println!(
                    "{model:?} field {field}: pc {:#x} busy {} locks {:#x}",
                    s.machine().cpu.instruction_address(),
                    s.machine().flash.busy(0),
                    s.machine().flash.locks(0),
                );
            }
        }
    }
}
