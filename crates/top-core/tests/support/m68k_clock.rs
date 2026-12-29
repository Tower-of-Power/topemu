// SPDX-License-Identifier: MPL-2.0
//! The opt-in 68000 clock multiplier: rate, isolation, identity and restore.
use super::*;
use top_core::{FileError, MainClock, StateError, cartridge::Format};

const CLOCKS: [MainClock; 3] = [MainClock::Stock, MainClock::OneAndHalf, MainClock::Double];

fn open(board: Board, rom: &[u8], clock: MainClock, strict: bool, id: u64) -> System<top_core::Md> {
    System::load_image(
        board,
        rom,
        Format::Raw,
        Box::new([]),
        &[],
        MdOptions {
            main_clock: clock,
            strict_video: strict,
            ..MdOptions::default()
        },
        NonZeroU64::new(id).unwrap(),
    )
    .unwrap()
}

fn run(md: &mut System<top_core::Md>, at: u64) {
    let at = Time::md(at);
    assert_eq!(
        md.run_until(&mut Play, at, &mut md.slot()),
        RunOutcome::Reached(at)
    );
}

fn file(md: &mut System<top_core::Md>) -> Vec<u8> {
    let mut tools = md.file_tools(0).unwrap();
    let mut bytes = vec![0; tools.size_bound()];
    let used = md.save_file(&mut bytes, &mut tools).unwrap();
    bytes.truncate(used);
    bytes
}

fn image(rom: &[u8]) -> Vec<u8> {
    let mut rom = rom.to_vec();
    rom.resize(0x800, 0);
    rom
}

/// Main loop of 18 clocks that counts in D0, beside a Z80 that counts in its
/// own RAM.
fn counters() -> Vec<u8> {
    let mut rom = header();
    // LD HL,$1000, then loop: INC (HL) / JR NZ,loop / INC L /
    // INC (HL) / DEC L / JR loop. A 16-bit little-endian counter at $1000.
    sound_boot(
        &mut rom,
        &[
            0x21, 0x00, 0x10, 0x34, 0x20, 0xfd, 0x2c, 0x34, 0x2d, 0x18, 0xf8,
        ],
    );
    // ADDQ.L #1,D0 / BRA.S loop.
    emit(&mut rom, &[0x5280, 0x60fc]);
    image(&rom)
}

fn sound_count(md: &System<top_core::Md>) -> u32 {
    let ram = md.sound_ram();
    u32::from(ram[0x1001]) * 256 + u32::from(ram[0x1000])
}

#[test]
fn the_68000_alone_gains_the_selected_rate_over_equal_fields() {
    let rom = counters();
    for pal in [false, true] {
        // Without refresh waits every clock of the loop is the CPU's own work.
        let board = Board {
            pal,
            external_refresh: None,
            work_refresh: None,
            ..Board::EARLY_NTSC
        };
        let field = 3 * 3420 * if pal { 313 } else { 262 };
        let mut stock = None;
        for (clock, percent) in CLOCKS.into_iter().zip([100, 150, 200]) {
            let mut md = open(board, &rom, clock, false, 1);
            let (mut video, mut audio) = (Video::default(), Pcm::default());
            let mut to = |md: &mut System<top_core::Md>, fields: u64| {
                let at = Time::md(field * fields);
                assert_eq!(
                    md.run_with_sinks(&mut Play, at, &mut md.slot(), &mut video, &mut audio),
                    RunOutcome::Reached(at)
                );
                (md.main_registers().d[0], sound_count(md))
            };
            let from = to(&mut md, 1);
            let until = to(&mut md, 4);
            let main = u64::from(until.0 - from.0);
            let sound = until.1 - from.1;
            // The loop is 18 clocks of 21 ticks at the hardware rate.
            let expected = 3 * field * percent / 100 / (18 * 21);
            assert!(
                main.abs_diff(expected) <= 1,
                "{clock:?} pal {pal}: {main} loops, expected {expected}"
            );
            assert!(sound > 1_000, "the Z80 runs");
            assert!(!video.0.is_empty() && !audio.0.is_empty());
            if let Some((stock_sound, stock_video, stock_audio)) = &stock {
                assert!(
                    sound.abs_diff(*stock_sound) <= 1,
                    "{clock:?} pal {pal}: the Z80 rate changed"
                );
                assert!(video == *stock_video, "{clock:?} pal {pal}: VDP timing");
                assert!(audio == *stock_audio, "{clock:?} pal {pal}: sound timing");
            } else {
                stock = Some((sound, video, audio));
            }
        }
    }
}

#[test]
fn stock_and_strict_machines_keep_the_layout_identity_and_hash() {
    let rom = image(&interrupt_and_fifo_rom());
    let mut plain = System::load_image(
        Board::EARLY_NTSC,
        &rom,
        Format::Raw,
        Box::new([]),
        &[],
        MdOptions::default(),
        NonZeroU64::MIN,
    )
    .unwrap();
    run(&mut plain, 3_000_000);
    let bytes = file(&mut plain);
    let mut stock = open(Board::EARLY_NTSC, &rom, MainClock::Stock, false, 2);
    stock
        .load_file(&bytes, &mut stock.file_tools(0).unwrap())
        .unwrap();
    assert_eq!(file(&mut stock), bytes);
    assert_eq!(machine_hash(&mut stock), machine_hash(&mut plain));

    let mut strict = open(Board::EARLY_NTSC, &rom, MainClock::Stock, true, 3);
    let mut ignored = open(Board::EARLY_NTSC, &rom, MainClock::Double, true, 4);
    // Compare the power-on state before the fixture requests a disabled video hack.
    assert_eq!(file(&mut strict), file(&mut ignored));
    assert_eq!(machine_hash(&mut strict), machine_hash(&mut ignored));

    // The remainder is one more block, so the hash of an overclocked machine
    // covers it and the stock hash cannot.
    let mut double = open(Board::EARLY_NTSC, &rom, MainClock::Double, false, 5);
    let mut cold = open(Board::EARLY_NTSC, &rom, MainClock::Stock, false, 6);
    assert_ne!(machine_hash(&mut double), machine_hash(&mut cold));
}

/// FIFO stalls, interrupts, status reads and Z80 bus requests.
#[test]
fn cuts_restores_and_inspection_do_not_change_an_overclocked_run() {
    let rom = image(&interrupt_and_fifo_rom());
    let end = 3_000_000;
    let mut counts = Vec::new();
    for clock in CLOCKS {
        let mut whole = open(Board::EARLY_NTSC, &rom, clock, false, 1);
        run(&mut whole, end);
        let expected = machine_hash(&mut whole);
        let ram = whole.work_ram();
        counts.push(u16::from_be_bytes([ram[0], ram[1]]));
        assert_eq!(ram[2..4], [0, 1], "{clock:?}: one VINT per field");

        {
            let table = TableKind::Fast;
            let mut md = open(Board::EARLY_NTSC, &rom, clock, false, 2);
            assert_eq!(
                md.run_until(
                    &mut Inspect::trace(Silent, table),
                    Time::md(end),
                    &mut md.slot()
                ),
                RunOutcome::Reached(Time::md(end)),
                "{clock:?} {table:?}"
            );
            assert_eq!(machine_hash(&mut md), expected, "{clock:?} {table:?}");
        }

        let mut split = open(Board::EARLY_NTSC, &rom, clock, false, 3);
        let mut slot = split.slot();
        let mut rng = 0x9e37_79b9_u32;
        let mut cuts: Vec<u64> = (0..40)
            .map(|_| {
                rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                u64::from(rng) % end
            })
            .collect();
        cuts.sort_unstable();
        for (index, cut) in cuts.into_iter().enumerate() {
            run(&mut split, cut);
            if index % 8 == 0 {
                let bytes = file(&mut split);
                let mut restored = open(Board::EARLY_NTSC, &rom, clock, false, 4);
                restored
                    .load_file(&bytes, &mut restored.file_tools(0).unwrap())
                    .unwrap();
                assert_eq!(machine_hash(&mut restored), machine_hash(&mut split));
                split = restored;
                slot = split.slot();
            }
            split.save(&mut slot).unwrap();
            run(&mut split, cut + 4_096);
            split.load(&mut slot).unwrap();
        }
        run(&mut split, end);
        assert_eq!(machine_hash(&mut split), expected, "{clock:?}: cuts");
    }
    assert!(
        counts[0] < counts[1] && counts[1] < counts[2],
        "main loops at each rate: {counts:?}"
    );
}

#[test]
fn states_do_not_cross_between_rates_and_a_refusal_changes_nothing() {
    let rom = counters();
    for from in CLOCKS {
        let mut source = open(Board::EARLY_NTSC, &rom, from, false, 1);
        run(&mut source, 200_003);
        let mut snapshot = source.slot();
        source.save(&mut snapshot).unwrap();
        let bytes = file(&mut source);
        for to in CLOCKS.into_iter().filter(|&to| to != from) {
            let mut other = open(Board::EARLY_NTSC, &rom, to, false, 2);
            run(&mut other, 100_001);
            let before = (other.cut(), machine_hash(&mut other), file(&mut other));
            assert_eq!(other.load(&mut snapshot), Err(StateError::Identity));
            // Leave room for the optional remainder chunk so even a stock
            // reader reaches the identity check.
            let mut tools = other.file_tools(1).unwrap();
            assert!(matches!(
                other.load_file(&bytes, &mut tools),
                Err(FileError::Identity(_))
            ));
            let after = (other.cut(), machine_hash(&mut other), file(&mut other));
            assert!(before == after, "{from:?} into {to:?} changed the machine");
        }
    }
}

#[test]
fn exact_mode_refuses_an_overclocked_machine_at_the_entry() {
    let rom = counters();
    for clock in [MainClock::OneAndHalf, MainClock::Double] {
        let mut md = open(Board::EARLY_NTSC, &rom, clock, false, 1);
        for table in [TableKind::Exact, TableKind::Audit] {
            let mut exact = Inspect::trace(Silent, table);
            assert!(matches!(
                md.run_until(&mut exact, Time::md(10_000), &mut md.slot()),
                RunOutcome::DeviceStopped { cut, errors, .. } if cut == Time::md(0)
                    && errors.iter().any(|(_, error)| *error == top_core::RenderError::CpuClockMultiplier)
            ));
            assert_eq!(md.cut(), Time::md(0));
        }
    }
}
