// SPDX-License-Identifier: MPL-2.0
use std::ops::Range;
use top_core::{Board, Play, Time};

mod support;

use support::{emit, header, machine, sound_boot};

const MD_NTSC_HZ: u64 = 3 * 53_693_175;

#[test]
#[ignore = "host performance measurement"]
fn idle_host_time() {
    let mut rom = header();
    emit(&mut rom, &[0x4e72, 0x2700, 0x4e71]);
    let mut md = machine(Board::EARLY_NTSC, &rom, 1);
    md.run_until(&mut Play, Time::md(MD_NTSC_HZ), &mut md.slot());
    let start = std::time::Instant::now();
    for s in 2..=100_001 {
        md.run_until(&mut Play, Time::md(MD_NTSC_HZ * s), &mut md.slot());
    }
    println!(
        "idle: {:.1} ns host per emulated second (100,000 cuts)",
        start.elapsed().as_secs_f64() * 10_000.0
    );
}

fn busy_host_time(name: &str, rom: &[u8]) {
    let mut md = machine(Board::EARLY_NTSC, rom, 1);
    md.run_until(&mut Play, Time::md(MD_NTSC_HZ), &mut md.slot());
    let start = std::time::Instant::now();
    md.run_until(&mut Play, Time::md(MD_NTSC_HZ * 4), &mut md.slot());
    println!(
        "{name}: {:.4} host seconds per emulated second",
        start.elapsed().as_secs_f64() / 3.0
    );
}

/// The 68000 alone, fetching from the cartridge and writing work RAM; the
/// Z80 stays in reset. Every bus cycle goes through the scheduler.
#[test]
#[ignore = "host performance measurement"]
fn main_cpu_host_time() {
    let mut rom = header();
    // loop: ADDQ.W #1,$FF0000 / BRA.S loop
    emit(&mut rom, &[0x5279, 0x00ff, 0x0000, 0x60f8]);
    busy_host_time("68000 busy, Z80 in reset", &rom);
}

/// Both CPUs running: the scheduler alternates them at each frontier.
#[test]
#[ignore = "host performance measurement"]
fn both_cpus_host_time() {
    let mut rom = header();
    // loop: INC (HL) / JR loop, with HL in sound RAM.
    sound_boot(&mut rom, &[0x21, 0x00, 0x10, 0x34, 0x18, 0xfd]);
    emit(&mut rom, &[0x5279, 0x00ff, 0x0000, 0x60f8]);
    busy_host_time("68000 and Z80 busy", &rom);
}

#[path = "support/zex.rs"]
mod zex;

fn run_exerciser(name: &str, tests: Range<usize>) {
    let shard = tests.start;
    let (rom, output, expected) = zex::zex_rom(name, tests.clone());
    let mut md = machine(Board::EARLY_NTSC, &rom, 1);
    let mut recovery = md.slot();
    let start = std::time::Instant::now();
    let mut seconds = 0;
    let mut shown = 0;
    let mut transcript;
    loop {
        seconds += 1;
        md.run_until(&mut Play, Time::md(MD_NTSC_HZ * seconds), &mut recovery);
        let ram = md.sound_ram();
        let ptr = usize::from(u16::from_le_bytes([ram[8], ram[9]]));
        transcript = std::str::from_utf8(&ram[output..ptr]).unwrap();
        let lines = transcript.match_indices("\n\r").count();
        if lines != shown || seconds % 300 == 0 {
            eprintln!(
                "{name}/{shard}: {lines} lines at {seconds} emulated s, last {:?}",
                transcript.rsplit("\n\r").next()
            );
            shown = lines;
        }
        if md.sound_registers().pc == 5 {
            break;
        }
        assert!(seconds < 14_400, "{name}/{shard} stalled: {transcript}");
    }
    let host = start.elapsed().as_secs_f64();
    let mut lines = transcript.split("\n\r");
    assert_eq!(lines.next(), Some("Z80 instruction exerciser"));
    for (test, crc) in expected {
        assert_eq!(
            lines.next(),
            Some(format!("{test}  OK").as_str()),
            "{name}/{shard}: expected CRC {:08x}\n{transcript}",
            u32::from_be_bytes(crc)
        );
    }
    assert_eq!(lines.next(), Some("Tests complete"));
    println!(
        "{name}/{shard}: {} CRCs passed, {host:.3} host seconds / {seconds} emulated seconds ({:.6} s/s)",
        tests.len(),
        host / f64::from(u32::try_from(seconds).unwrap())
    );
}

macro_rules! exercise {
    ($doc:ident, $all:ident, $range:expr) => {
        #[test]
        #[ignore = "requires the pinned private ZEX corpus"]
        fn $doc() {
            run_exerciser("zexdoc", $range);
        }

        #[test]
        #[ignore = "requires the pinned private ZEX corpus"]
        fn $all() {
            run_exerciser("zexall", $range);
        }
    };
}

exercise!(zexdoc_00, zexall_00, 0..1);
exercise!(zexdoc_01, zexall_01, 1..5);
exercise!(zexdoc_05, zexall_05, 5..6);
exercise!(zexdoc_06, zexall_06, 6..7);
exercise!(zexdoc_07, zexall_07, 7..8);
exercise!(zexdoc_08, zexall_08, 8..13);
exercise!(zexdoc_13, zexall_13, 13..34);
exercise!(zexdoc_34, zexall_34, 34..67);
