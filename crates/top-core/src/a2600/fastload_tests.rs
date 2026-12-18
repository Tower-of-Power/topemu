// SPDX-License-Identifier: MPL-2.0
//! The Supercharger fast load on the console against cartridge note 20, on a
//! synthetic BIOS whose loader entries spin, so any state the game sees came
//! from the fast load. The differential test against the real BIOS is
//! `the_real_bios_and_the_fast_load_leave_the_same_state`.
extern crate std;
use alloc::{boxed::Box, format, string::String, vec, vec::Vec};

use super::cart::tape::{test_load, test_program};
use super::tests::{file, play, positional};
use super::*;

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
/// Page 1 of RAM bank 2: the map byte is (page 1 << 2) | bank 2. The code runs
/// at $F100, outside $F000-F0FF, which would replace the held byte.
const MAP: u8 = 0x06;
/// Mode 2 with the BIOS powered off.
const CONTROL: u8 = 0x09;
const BIOS_SHA1: &str = "cd9d030a59f5bdcc88f1f80a6cc9fc2cd932f7db";

fn config(fast: bool) -> Config {
    Config {
        scheme: Scheme::Ar,
        fast_tape_load: fast,
        ..Config::default()
    }
}

/// A BIOS whose reset target ($FDC1, as in the NTSC image) and loader entries
/// ($F800 and $F80A) each jump to themselves.
fn bios() -> Box<[u8]> {
    let mut image = vec![0xea; 2048];
    for (offset, target) in [(0x5c1, 0xfdc1_u16), (0x000, 0xf800), (0x00a, 0xf80a)] {
        let [low, high] = target.to_le_bytes();
        image[offset..offset + 3].copy_from_slice(&[0x4c, low, high]);
    }
    image[0x7fc..0x7fe].copy_from_slice(&0xfdc1_u16.to_le_bytes());
    image.into()
}

fn console(config: Config, loads: &[Vec<u8>]) -> System<A2600> {
    let media = TapeMedia::A26(loads.concat().into());
    System::a2600_power_on_supercharger(config, &media, bios(), INSTANCE).unwrap()
}

fn run(machine: &mut System<A2600>, cycles: u64) {
    play(machine, cycles * CPU_TICKS);
}

/// Load 0: mark $81 and $A0, then spin. The loader clears $81 and keeps $A0
/// on a later load, and clears both on a first load.
fn marker() -> Vec<u8> {
    test_program(
        0,
        0xf100,
        CONTROL,
        MAP,
        &[
            0xa9, 0xa5, // LDA #$A5
            0x85, 0x81, // STA $81
            0x85, 0xa0, // STA $A0
            0x4c, 0x06, 0xf1, // JMP $F106
        ],
    )
}

/// A load with ID `id` whose program marks $A0 (kept by a later load) and $85
/// (cleared by it), asks for load `wanted` with no delay bits, maps the BIOS
/// and jumps to the loader.
fn asks_for(id: u8, wanted: u8) -> Vec<u8> {
    test_program(
        id,
        0xf100,
        CONTROL,
        MAP,
        &[
            0xa9, 0x77, // LDA #$77
            0x85, 0xa0, // STA $A0
            0x85, 0x85, // STA $85
            0xa9, wanted, // LDA #wanted
            0x85, 0xfa, // STA $FA: the load the guest wants
            0xa9, 0x00, // LDA #0
            0x85, 0x80, // STA $80: no delay
            0xad, 0x00, 0xf0, // LDA $F000: latch $00, mode 0 with the BIOS on
            0xad, 0xf8, 0xff, // LDA $FFF8: commit the held byte
            0x4c, 0x00, 0xf8, // JMP $F800: the loader entry
        ],
    )
}

fn second() -> Vec<u8> {
    test_program(
        1,
        0xf100,
        CONTROL,
        MAP,
        &[
            0xa9, 0xa5, // LDA #$A5
            0x85, 0x81, // STA $81
            0x4c, 0x04, 0xf1, // JMP $F104
        ],
    )
}

fn bytes(machine: &System<A2600>, from: u16, count: u16) -> Vec<u8> {
    (from..from + count)
        .map(|a| machine.a2600_peek(a))
        .collect()
}

#[test]
fn a_first_load_leaves_the_state_of_note_20() {
    let mut machine = console(config(true), &[marker()]);
    run(&mut machine, 4_000);
    // RIOT RAM: the control byte, the guest's own marks, zero, the stub.
    assert_eq!(machine.a2600_peek(0x80), CONTROL | 0x60);
    for address in 0x81..=0xf9 {
        let expected = if address == 0x81 || address == 0xa0 {
            0xa5
        } else {
            0
        };
        assert_eq!(machine.a2600_peek(address), expected, "{address:#04x}");
    }
    assert_eq!(
        bytes(&machine, 0xfa, 6),
        [0xcd, 0xf8, 0xff, 0x4c, 0x00, 0xf1]
    );
    // The registers the loader leaves, then the guest's loop.
    let registers = machine.a2600_registers();
    assert_eq!((registers.x, registers.y, registers.s), (0xff, 0, 0xff));
    // V and D clear, I set: the power-on path executes CLD and SEI.
    assert_eq!(registers.p & 0x4c, 0x04);
    assert!(
        (0xf106..=0xf108).contains(&registers.pc),
        "{:#06x}",
        registers.pc
    );
    // The page is in RAM bank 2, and the stub's compare applied the control byte.
    let page = 2 * 2048 + 256;
    assert_eq!(
        machine.a2600_cart_ram()[page..page + 9],
        [0xa9, 0xa5, 0x85, 0x81, 0x85, 0xa0, 0x4c, 0x06, 0xf1]
    );
    let [low, high, ..] = machine.a2600_cartridge().banks();
    assert_eq!(low.unwrap().bank, cart::Bank::Ram(2));
    assert_eq!(high.unwrap().bank, cart::Bank::Ram(0));
    // The deck stands at the end of the consumed load and nothing was cued.
    let status = machine.a2600_tape_status().unwrap();
    assert_eq!((status.selected, status.cues), (0, 0));
    assert!(!status.playing);
    assert_eq!(status.position, status.length);
}

#[test]
fn a_later_load_keeps_the_guests_bytes_and_scans_on_from_the_deck() {
    let mut machine = console(config(true), &[asks_for(0, 1), second()]);
    run(&mut machine, 8_000);
    // Load 1 ran: it marked $81 after the loader cleared it.
    assert_eq!(machine.a2600_peek(0x81), 0xa5);
    // $A0 is outside $81-$9D and $FA-$FF, so it survives. $85 is inside.
    assert_eq!(machine.a2600_peek(0xa0), 0x77);
    assert_eq!(machine.a2600_peek(0x85), 0);
    assert_eq!(machine.a2600_peek(0x80), CONTROL);
    assert_eq!(bytes(&machine, 0xfa, 4), [0xcd, 0xf8, 0xff, 0x4c]);
    let registers = machine.a2600_registers();
    // V is clear. D and I stay as the guest had them: a first load set I.
    assert_eq!(registers.p & 0x40, 0);
    assert_eq!((registers.x, registers.y, registers.s), (0xff, 0, 0xff));
    assert!(
        (0xf104..=0xf106).contains(&registers.pc),
        "{:#06x}",
        registers.pc
    );
    // Neither entry asked the host for a load: the fetches were never made.
    let status = machine.a2600_tape_status().unwrap();
    assert_eq!((status.selected, status.cues), (1, 0));
    assert_eq!(status.position, status.length);
}

#[test]
fn the_option_off_runs_the_real_loader_and_a_declined_request_leaves_it_alone() {
    // A load with ID 1 cannot answer a first load, which wants 0.
    let wrong = test_load(1, 1, 3);
    let cases = [
        ("option off", config(false), vec![marker()]),
        (
            "PAL console",
            Config {
                standard: VideoStandard::Pal,
                ..config(true)
            },
            vec![marker()],
        ),
        ("ID too high", config(true), vec![wrong]),
        (
            "not a Supercharger",
            Config {
                scheme: Scheme::Rom4K,
                fast_tape_load: true,
                ..Config::default()
            },
            Vec::new(),
        ),
    ];
    for (case, config, loads) in cases {
        if loads.is_empty() {
            // The option does nothing on another board.
            let cartridge = super::tests::boot(config, &super::tests::program(&[0x02]));
            assert!(cartridge.a2600_tape_status().is_none(), "{case}");
            continue;
        }
        let mut machine = console(config, &loads);
        run(&mut machine, 4_000);
        // The BIOS spins at its reset target, with its RAM and the deck as they were.
        let pc = machine.a2600_registers().pc;
        assert!((0xfdc1..=0xfdc3).contains(&pc), "{case}: {pc:#06x}");
        let status = machine.a2600_tape_status().unwrap();
        assert_eq!((status.selected, status.position), (0, 0), "{case}");
    }
}

#[test]
fn the_option_is_part_of_the_state_identity() {
    let loads = [marker()];
    let mut on = console(config(true), &loads);
    let mut off = console(config(false), &loads);
    run(&mut on, 20);
    run(&mut off, 20);
    let (on_state, off_state) = (file(&on), file(&off));
    assert!(
        off.a2600_load_file(&on_state, &mut off.a2600_file_tools().unwrap())
            .is_err()
    );
    assert!(
        on.a2600_load_file(&off_state, &mut on.a2600_file_tools().unwrap())
            .is_err()
    );
    // A console with the same option takes the state.
    let mut same = console(config(true), &loads);
    same.a2600_load_file(&on_state, &mut same.a2600_file_tools().unwrap())
        .unwrap();
    assert_eq!(positional(&same), positional(&on));
}

#[test]
fn splits_and_restores_agree_across_the_fast_load() {
    let loads = [asks_for(0, 1), second()];
    let until = 400;
    let mut straight = console(config(true), &loads);
    run(&mut straight, until);
    assert_eq!(straight.a2600_peek(0x81), 0xa5, "the fast load ran");
    let expected = positional(&straight);
    // The first fetch after the reset sequence is the trigger, a few cycles in;
    // the second is at the end of load 0's program, a few dozen cycles later.
    for cycle in (5..=14).chain(40..=60) {
        for edge in [
            cycle * CPU_TICKS - 1,
            cycle * CPU_TICKS,
            cycle * CPU_TICKS + 1,
        ] {
            let mut split = console(config(true), &loads);
            play(&mut split, edge);
            let mut slot = split.slot();
            split.save(&mut slot).unwrap();
            let saved = file(&split);
            run(&mut split, until);
            assert_eq!(positional(&split), expected, "split at {edge}");
            split.load(&mut slot).unwrap();
            run(&mut split, until);
            assert_eq!(positional(&split), expected, "restored at {edge}");
            let mut from_file = console(config(true), &loads);
            from_file
                .a2600_load_file(&saved, &mut from_file.a2600_file_tools().unwrap())
                .unwrap();
            run(&mut from_file, until);
            assert_eq!(positional(&from_file), expected, "File at {edge}");
        }
    }
}

/// Load 0 whose last instruction before the loader entry writes the TIA: it
/// asks for load 1, maps the BIOS, jumps to the end of its page and runs
/// `LDA #$55; STA COLUBK` at $F7FC, so the fetch at $F800 follows a TIA write.
fn writes_the_tia_before_the_loader() -> Vec<u8> {
    let mut page = vec![0xea; 256];
    let code = [
        0xa9, 0x01, // LDA #1
        0x85, 0xfa, // STA $FA: the load the guest wants
        0xa9, 0x00, // LDA #0
        0x85, 0x80, // STA $80: no delay
        0xad, 0x00, 0xf0, // LDA $F000: latch $00
        0xad, 0xf8, 0xff, // LDA $FFF8: mode 0 with the BIOS on
        0x4c, 0xfc, 0xf7, // JMP $F7FC
    ];
    page[..code.len()].copy_from_slice(&code);
    page[0xfc..].copy_from_slice(&[0xa9, 0x55, 0x85, 0x09]);
    // Page 7 of RAM bank 2, so the program's last byte is $F7FF.
    test_program(0, 0xf700, CONTROL, 0x1e, &page)
}

#[test]
fn a_tia_write_in_flight_does_not_make_the_decision_depend_on_the_cut() {
    let loads = [writes_the_tia_before_the_loader(), second()];
    let until = 600;
    let mut straight = console(config(true), &loads);
    run(&mut straight, until);
    // The fast load answered the request that follows the write.
    assert_eq!(straight.a2600_peek(0x81), 0xa5, "load 1 ran");
    // The program's `STA COLUBK` was still in flight at the handoff and the
    // loader's zeroing supersedes it: the write must not land after it.
    assert_eq!(straight.a2600_tia_view().colours, [0; 4], "COLUBK cleared");
    let expected = positional(&straight);
    // A cut at each cycle around the program's end, including the one between
    // the write and the fetch at $F800, must give the state of the straight run.
    for cycle in 15..=50 {
        for edge in [
            cycle * CPU_TICKS - 1,
            cycle * CPU_TICKS,
            cycle * CPU_TICKS + 1,
        ] {
            let mut split = console(config(true), &loads);
            play(&mut split, edge);
            let mut slot = split.slot();
            split.save(&mut slot).unwrap();
            let saved = file(&split);
            run(&mut split, until);
            assert_eq!(split.a2600_peek(0x81), 0xa5, "split at {edge}: load 1 ran");
            assert_eq!(
                split.a2600_tia_view().colours,
                [0; 4],
                "split at {edge}: COLUBK"
            );
            assert_eq!(positional(&split), expected, "split at {edge}");
            split.load(&mut slot).unwrap();
            run(&mut split, until);
            assert_eq!(positional(&split), expected, "restored at {edge}");
            let mut from_file = console(config(true), &loads);
            from_file
                .a2600_load_file(&saved, &mut from_file.a2600_file_tools().unwrap())
                .unwrap();
            run(&mut from_file, until);
            assert_eq!(positional(&from_file), expected, "File at {edge}");
        }
    }
}

/// Load 0 that underflows the RIOT timer in the last cycle before the loader
/// entry: `LDA #2; STA TIM1T; JMP $F800` wraps the counter on the jump's final
/// cycle, so the timer is free-running at the boundary.
fn underflows_the_timer_before_the_loader() -> Vec<u8> {
    test_program(
        0,
        0xf100,
        CONTROL,
        MAP,
        &[
            0xa9, 0x01, // LDA #1
            0x85, 0xfa, // STA $FA: the load the guest wants
            0xa9, 0x00, // LDA #0
            0x85, 0x80, // STA $80: no delay
            0xad, 0x00, 0xf0, // LDA $F000: latch $00
            0xad, 0xf8, 0xff, // LDA $FFF8: mode 0 with the BIOS on
            0xa9, 0x02, // LDA #2
            0x8d, 0x94, 0x02, // STA $0294: TIM1T
            0x4c, 0x00, 0xf8, // JMP $F800: the counter wraps on its last cycle
        ],
    )
}

#[test]
fn the_handoff_timer_does_not_depend_on_the_guests_timer() {
    // Load 1 starts at $F104 so its handoff can be told from load 0's.
    let second = test_program(
        1,
        0xf104,
        CONTROL,
        MAP,
        &[0xa9, 0xa5, 0x85, 0x81, 0x4c, 0x04, 0xf1],
    );
    let mut machine = console(
        config(true),
        &[underflows_the_timer_before_the_loader(), second],
    );
    let mut at = 0;
    loop {
        assert!(at < 1_000 * CPU_TICKS, "the second handoff never came");
        let stub = bytes(&machine, 0xfa, 4) == [0xcd, 0xf8, 0xff, 0x4c];
        if stub
            && bytes(&machine, 0xfe, 2) == [0x04, 0xf1]
            && machine.a2600_next_opcode() == Some(0xfa)
        {
            break;
        }
        at += CPU_TICKS;
        play(&mut machine, at);
    }
    // INTIM $0A, 31 cycles left of the 64, the expiry flag clear: the state the
    // real loader leaves, whatever the guest did to the timer.
    let timer = machine.a2600_riot_view().registers;
    assert_eq!(
        (
            timer.timer,
            timer.interval,
            timer.remaining,
            timer.timer_flag
        ),
        (0x0a, 64, 31, false)
    );
}

/// The real BIOS, from `TOP_A2600_SUPERCHARGER_BIOS`, after its digest check.
fn real_bios() -> Option<Box<[u8]>> {
    use sha1::{Digest, Sha1};
    let bios =
        std::fs::read(std::env::var_os("TOP_A2600_SUPERCHARGER_BIOS")?).expect("read the BIOS");
    assert_eq!(alloc::format!("{:x}", Sha1::digest(&bios)), BIOS_SHA1);
    Some(bios.into())
}

/// Execution address of the final load of every differential case, in the
/// order RIOT RAM $FE and $FF hold it. Earlier loads run at $F100.
const FINAL_PAGE_2: [u8; 2] = [0x00, 0xf2];
/// Lower-window RAM bank of each control mode.
const LOWER: [u8; 8] = [2, 0, 2, 0, 2, 1, 2, 1];

/// A final load that spins at $F200, in the bank the mode shows in the lower
/// window.
fn final_load(id: u8, mode: u8) -> Vec<u8> {
    let map = (2 << 2) | LOWER[usize::from(mode)];
    test_program(id, 0xf200, mode << 2, map, &[0x4c, 0x00, 0xf2])
}

/// A final load that spins at $F200 and supplies `pages` as (bank, page)
/// pairs, in tape order, each filled with `fill` plus its index. The page that
/// lands where the control byte's lower window shows $F200 (bank 2, page 2,
/// for the mode-2 control byte used here) starts with the spin, so the game
/// that follows the handoff leaves the stub alone.
fn custom_load(id: u8, pages: &[(u8, u8)], fill: u8) -> Vec<u8> {
    let sum = |bytes: &[u8]| bytes.iter().fold(0u8, |sum, &b| sum.wrapping_add(b));
    let mut block = vec![0; 8448];
    for (index, &(bank, page)) in pages.iter().enumerate() {
        let payload = &mut block[index * 256..(index + 1) * 256];
        payload.fill(fill.wrapping_add(u8::try_from(index).unwrap()));
        if (bank, page) == (2, 2) {
            payload[..3].copy_from_slice(&[0x4c, 0x00, 0xf2]);
        }
        let map = (page << 2) | bank;
        let total = sum(&block[index * 256..(index + 1) * 256]).wrapping_add(map);
        block[0x2010 + index] = map;
        block[0x2040 + index] = 0x55_u8.wrapping_sub(total);
    }
    let header = &mut block[0x2000..0x2008];
    header.copy_from_slice(&[
        0x00,
        0xf2,
        CONTROL,
        u8::try_from(pages.len()).unwrap(),
        0,
        id,
        0x24,
        0x02,
    ]);
    header[4] = 0x55_u8.wrapping_sub(sum(header));
    block
}

/// What a program can read at the first fetch of $00FA.
struct Handoff {
    registers: Registers,
    riot_ram: Vec<u8>,
    cart_ram: Vec<u8>,
    windows: [Option<cart::Bank>; 2],
    timer: RiotRegisters,
    tia: TiaView,
    audio: SoundView,
    selected: usize,
}

fn handoff(machine: &System<A2600>) -> Handoff {
    let [low, high, ..] = machine.a2600_cartridge().banks();
    Handoff {
        registers: machine.a2600_registers(),
        riot_ram: bytes(machine, 0x80, 0x80),
        cart_ram: machine.a2600_cart_ram().to_vec(),
        windows: [low.map(|w| w.bank), high.map(|w| w.bank)],
        timer: machine.a2600_riot_view().registers,
        tia: machine.a2600_tia_view(),
        audio: machine.a2600_sound_view(),
        selected: machine.a2600_tape_status().unwrap().selected,
    }
}

/// The loader has written the stub and the address of the final load.
fn finished(machine: &System<A2600>) -> bool {
    bytes(machine, 0xfa, 4) == [0xcd, 0xf8, 0xff, 0x4c] && bytes(machine, 0xfe, 2) == FINAL_PAGE_2
}

/// Run `machine` to the first fetch of $00FA of the final load. Coarse steps
/// find the cycles around the handoff, then the machine goes back one step and
/// advances a CPU cycle at a time, so the fetch is not stepped over.
fn run_to_handoff(machine: &mut System<A2600>, limit: u64) -> bool {
    let mut slot = machine.slot();
    let mut at = 0;
    while at < limit {
        machine.save(&mut slot).unwrap();
        let before = at;
        at += 250 * CPU_TICKS;
        play(machine, at);
        if finished(machine) {
            machine.load(&mut slot).unwrap();
            at = before;
            while at < limit {
                if finished(machine) && machine.a2600_next_opcode() == Some(0x00fa) {
                    return true;
                }
                at += CPU_TICKS;
                play(machine, at);
            }
            return false;
        }
    }
    false
}

/// Print what the differential does not assert: the residue and the values
/// the unknowns U-3100 to U-3103 ask for.
fn report(name: &str, block: &[u8], real: &Handoff, fast: &Handoff) {
    let differing = |a: &[u8], b: &[u8]| a.iter().zip(b).filter(|(a, b)| a != b).count();
    // Per page of the 6 KiB: S supplied, = equal to the seeded bytes the fast
    // load leaves, otherwise the number of distinct bytes the real loader
    // left and the first four of them.
    let supplied: Vec<usize> = (0..usize::from(block[0x2003]))
        .map(|page| {
            let map = usize::from(block[0x2010 + page]);
            (map & 3) * 2048 + ((map >> 2) & 7) * 256
        })
        .collect();
    let pages: Vec<String> = (0..24)
        .map(|index| {
            let (bank, page) = (index / 8, index % 8);
            let at = bank * 2048 + page * 256;
            let (r, f) = (&real.cart_ram[at..at + 256], &fast.cart_ram[at..at + 256]);
            let mut distinct = r.to_vec();
            distinct.sort_unstable();
            distinct.dedup();
            if supplied.contains(&at) {
                format!("{bank}.{page}:S")
            } else if r == f {
                format!("{bank}.{page}:=")
            } else {
                format!("{bank}.{page}:d{}{:02x?}", distinct.len(), &r[..4])
            }
        })
        .collect();
    std::eprintln!("{name}: RAM pages {}", pages.join(" "));
    std::eprintln!(
        "{name}: delay bits real {:#04x} fast {:#04x}; A real {:#04x} fast {:#04x}; \
         timer real {:?} fast {:?}; cart RAM bytes differing {}; $9E-$F9 differing {}",
        real.riot_ram[0] & 0xe0,
        fast.riot_ram[0] & 0xe0,
        real.registers.a,
        fast.registers.a,
        real.timer,
        fast.timer,
        differing(&real.cart_ram, &fast.cart_ram),
        differing(&real.riot_ram[0x1e..0x7a], &fast.riot_ram[0x1e..0x7a]),
    );
}

fn differential_cases() -> Vec<(String, Vec<Vec<u8>>)> {
    let mut cases: Vec<(String, Vec<Vec<u8>>)> = vec![
        // Final loads of 24 pages (every bank and page) and of fewer.
        (
            "24 pages".into(),
            vec![custom_load(
                0,
                &(0..24).map(|i| (i / 8, i % 8)).collect::<Vec<_>>(),
                0x10,
            )],
        ),
        (
            "5 pages".into(),
            vec![custom_load(
                0,
                &[(2, 2), (0, 0), (0, 1), (1, 3), (2, 7)],
                0x40,
            )],
        ),
    ];
    for mode in 0..8 {
        cases.push((format!("control mode {mode}"), vec![final_load(0, mode)]));
    }
    // Multi-loads with IDs 0, 4 and 5: in order, and skipping load 4.
    cases.push((
        "IDs 0, 4, 5 in order".into(),
        vec![asks_for(0, 4), asks_for(4, 5), final_load(5, 2)],
    ));
    cases.push((
        "IDs 0, 4, 5 skipping 4".into(),
        vec![asks_for(0, 5), asks_for(4, 5), final_load(5, 2)],
    ));
    cases
}

/// The differential test of note 20: run the real loader to the first fetch of
/// $00FA, run the fast load from the same power-on state, and compare what a
/// program can read. Equal: the registers but A and the flags, RIOT RAM but the
/// bytes U-3100 leaves open, the load's own RAM pages, the windows and control,
/// the TIA registers and collision latches, and the silent audio. The values
/// the note leaves to U-3100 to U-3103 (timer, residue pages, calibrated delay
/// bits, accumulator) are printed for the unknowns to record, not asserted.
#[test]
#[ignore = "requires the SHA-1 verified NTSC BIOS in TOP_A2600_SUPERCHARGER_BIOS"]
fn the_real_bios_and_the_fast_load_leave_the_same_state() {
    let Some(bios) = real_bios() else {
        return;
    };
    let limit = 40 * config(false).ticks_per_second();
    for (name, loads) in differential_cases() {
        let media = TapeMedia::A26(loads.concat().into());
        let power = |fast| {
            System::a2600_power_on_supercharger(config(fast), &media, bios.clone(), INSTANCE)
                .unwrap()
        };
        let (mut real, mut fast) = (power(false), power(true));
        real.a2600_submit_input(Time::md(0), Input::Tape(TapeKey::Play))
            .unwrap();
        assert!(run_to_handoff(&mut real, limit), "{name}: the real loader");
        assert!(run_to_handoff(&mut fast, limit), "{name}: the fast load");
        let (real, fast) = (handoff(&real), handoff(&fast));
        // A real deck only changes `selected` on a cue; the fast load names the
        // load it consumed.
        assert_eq!(fast.selected, loads.len() - 1, "{name}: the load consumed");
        assert_eq!(real.riot_ram[0], fast.riot_ram[0], "{name}: $80");
        assert_eq!(
            real.riot_ram[1..0x1e],
            fast.riot_ram[1..0x1e],
            "{name}: $81-$9D"
        );
        assert_eq!(
            real.riot_ram[0x7a..],
            fast.riot_ram[0x7a..],
            "{name}: $FA-$FF"
        );
        assert_eq!(real.windows, fast.windows, "{name}: windows");
        let (r, f) = (real.registers, fast.registers);
        assert_eq!(
            (r.x, r.y, r.s, r.pc),
            (f.x, f.y, f.s, f.pc),
            "{name}: registers"
        );
        assert_eq!((r.p | f.p) & 0x40, 0, "{name}: V");
        assert_eq!(r.p & 0x4c, f.p & 0x4c, "{name}: D and I");
        assert_eq!(r.a, f.a, "{name}: A");
        assert_eq!(real.timer, fast.timer, "{name}: timer");
        let (r, f) = (real.tia, fast.tia);
        assert_eq!(
            (r.nusiz, r.colours, r.control, r.playfield, r.collisions),
            (f.nusiz, f.colours, f.control, f.playfield, f.collisions),
            "{name}: TIA registers"
        );
        assert_eq!(
            real.audio
                .channels
                .map(|c| (c.control, c.frequency, c.volume)),
            fast.audio
                .channels
                .map(|c| (c.control, c.frequency, c.volume)),
            "{name}: audio registers"
        );
        // The pages the final load supplies are equal.
        let block = loads.last().unwrap();
        for page in 0..usize::from(block[0x2003]) {
            let map = usize::from(block[0x2010 + page]);
            let at = (map & 3) * 2048 + ((map >> 2) & 7) * 256;
            assert_eq!(
                real.cart_ram[at..at + 256],
                fast.cart_ram[at..at + 256],
                "{name}: page {page} at {at:#06x}"
            );
        }
        report(&name, block, &real, &fast);
    }
}
