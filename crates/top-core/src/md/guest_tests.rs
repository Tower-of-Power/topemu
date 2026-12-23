// SPDX-License-Identifier: MPL-2.0
use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;

use super::{GuestAccess, GuestCpu, GuestDetail, Kind};
use crate::{
    Board, Inspect, Md, Play, RunOutcome, Silent, System, TableKind,
    av::{AudioSink, FieldWriter, PcmBatch, PixelCode, SourceLine, SourceSpan, audio_digest},
};
use top_time::Time;

const END: u64 = 120_000;
const CONTROL: u32 = 0xc0_0004;
const REQUEST: u32 = 0xa1_1100;
const RESET: u32 = 0xa1_1200;
const ZRAM: u32 = 0xa0_0000;
const YM: u32 = 0xa0_4000;
const EXPORT_TMSS: Board = Board {
    tmss: true,
    version: 1,
    ..Board::EARLY_NTSC
};

fn words(bytes: &mut [u8], at: usize, code: &[u16]) {
    for (pair, word) in bytes[at..].chunks_exact_mut(2).zip(code) {
        pair.copy_from_slice(&word.to_be_bytes());
    }
}

fn program(board: Board, code: &[u16], firmware: Box<[u8]>) -> System<Md> {
    let mut rom = vec![0; 0x4_0000];
    words(&mut rom, 0, &[0x00ff, 0xfc00, 0, 0x0200]);
    words(&mut rom, 0x200, code);
    words(&mut rom, 0x200 + code.len() * 2, &[0x60fe]); // BRA.S *
    words(&mut rom, 0x01_fffe, &[0x0222, 0x0444]);
    System::power_on(board, rom.into_boxed_slice(), firmware, NonZeroU64::MIN).unwrap()
}

fn cart(board: Board, code: &[u16]) -> System<Md> {
    program(board, code, Box::new([]))
}

fn write(code: &mut Vec<u16>, value: u16, address: u32) {
    let [a, b, c, d] = address.to_be_bytes();
    // MOVE.W #value,(address).L
    code.extend([
        0x33fc,
        value,
        u16::from_be_bytes([a, b]),
        u16::from_be_bytes([c, d]),
    ]);
}

fn regs(code: &mut Vec<u16>, values: &[u16]) {
    for &value in values {
        write(code, value, CONTROL);
    }
}

fn dma(code: &mut Vec<u16>, source: u32, length: u16, command: u16) {
    let [lo, hi] = length.to_le_bytes();
    let [s0, s1, s2, _] = (source >> 1).to_le_bytes();
    regs(
        code,
        &[
            0x8114,
            0x8f02,
            0x9300 | u16::from(lo),
            0x9400 | u16::from(hi),
            0x9500 | u16::from(s0),
            0x9600 | u16::from(s1),
            0x9700 | u16::from(s2),
            command,
            0x0080,
        ],
    );
}

fn copy(command: [u16; 2]) -> Vec<u16> {
    let mut code = Vec::new();
    // Seed VRAM byte 2, then copy 1 byte from there into address 0.
    regs(&mut code, &[0x8104, 0x8f01, 0x4002, 0]);
    write(&mut code, 0x5500, 0xc0_0000);
    regs(&mut code, &[0x8114, 0x9301, 0x9400, 0x9502, 0x9600, 0x97c0]);
    regs(&mut code, &command);
    code
}

fn run(machine: &mut System<Md>, to: u64) {
    let mut recovery = machine.slot();
    let target = Time::md(to);
    assert_eq!(
        machine.run_until(&mut Play, target, &mut recovery),
        RunOutcome::Reached(target)
    );
}

fn video_word(machine: &System<Md>, command: u16, offset: usize) -> u16 {
    let view = machine.debug_vdp();
    if command == 0xc000 {
        u16::from_be_bytes([view.cram[offset], view.cram[offset + 1]]) & 0x0eee
    } else {
        u16::from_le_bytes([view.vram[offset], view.vram[offset + 1]])
    }
}

#[test]
fn dma_warns_only_if_it_fetches_after_the_last_word_of_the_page() {
    for command in [0x4000, 0xc000] {
        // VRAM and CRAM, both still receive two words
        for (split, length, expected, warns) in [
            (false, 2, 0x00ff, true),
            (true, 1, 0x0444, false),
            (false, 1, 0, false),
        ] {
            let mut code = Vec::new();
            dma(&mut code, 0x01_fffe, length, command);
            if split {
                dma(&mut code, 0x02_0000, 1, command | 2);
            }
            let mut machine = cart(Board::EARLY_NTSC, &code);
            let before = video_word(&machine, command, 2);
            run(&mut machine, END);
            let found = machine.take_guest_diagnostics();
            if warns {
                let [d] = found.as_slice() else {
                    panic!("{found:?}")
                };
                assert_eq!(
                    (d.kind, d.cpu, d.access, d.address),
                    (
                        Kind::MdDmaSourceWrap,
                        GuestCpu::VdpDma,
                        GuestAccess::Read,
                        0x01_fffe
                    )
                );
            } else {
                assert!(found.is_empty(), "{found:?}");
            }
            assert_eq!(video_word(&machine, command, 0), 0x0222);
            assert_eq!(
                video_word(&machine, command, 2),
                if !split && length == 1 {
                    before
                } else if command == 0xc000 {
                    expected & 0x0eee
                } else {
                    expected
                }
            );
        }
    }
    // A raw zero is a full 65,536-word transfer. Only a page-aligned source fits.
    for (source, warns) in [(0, false), (2, true)] {
        let mut code = Vec::new();
        dma(&mut code, source, 0, 0x4000);
        let mut machine = cart(Board::EARLY_NTSC, &code);
        run(&mut machine, END);
        assert_eq!(!machine.take_guest_diagnostics().is_empty(), warns);
    }
}

#[test]
fn sound_data_access_uses_the_grant_and_reset_at_the_bus_attempt() {
    let mut code = Vec::new();
    write(&mut code, 0x0100, REQUEST);
    write(&mut code, 0x0100, RESET);
    // BTST #0,$A11100; BNE.S back to BTST (BUSACK on the upper byte).
    code.extend([0x0839, 0, 0x00a1, 0x1100, 0x66f6]);
    write(&mut code, 0x4200, ZRAM);
    code.extend([0x1039, 0x00a0, 0x4000]); // MOVE.B $A04000,D0
    write(&mut code, 0, REQUEST);
    let mut legal = cart(Board::EARLY_NTSC, &code);
    run(&mut legal, END);
    assert_eq!(legal.sound_ram()[0], 0x42);
    assert_eq!(legal.take_guest_diagnostics(), []);

    for (reset, address, detail) in [
        (false, ZRAM, GuestDetail::None),
        (true, YM, GuestDetail::SoundResetAsserted),
    ] {
        let mut code = Vec::new();
        write(&mut code, u16::from(reset) << 8, REQUEST);
        write(&mut code, u16::from(!reset) << 8, RESET);
        code.extend([0x3039, 0x00a1, 0x1100]); // BUSACK poll is harmless
        write(&mut code, 0xffff, 0xa0_6000); // bank port is outside the detector
        if address == YM {
            code.extend([0x1039, 0x00a0, 0x4000]);
        } else {
            write(&mut code, 0x4200, address);
        }
        let mut machine = cart(Board::EARLY_NTSC, &code);
        run(&mut machine, END);
        let found = machine.take_guest_diagnostics();
        let [d] = found.as_slice() else {
            panic!("{found:?}")
        };
        assert_eq!(
            (d.kind, d.address, d.detail),
            (Kind::MdSoundBusDenied, address, detail)
        );
        assert_eq!(d.cpu, GuestCpu::M68000);
        assert_eq!(
            d.access,
            if address == YM {
                GuestAccess::Read
            } else {
                GuestAccess::Write
            }
        );
    }

    // Issue the next access without polling, at several phases of the Z80 clock.
    for nops in 0..5 {
        let mut code = Vec::new();
        write(&mut code, 0x0100, RESET);
        code.extend(core::iter::repeat_n(0x4e71, nops));
        write(&mut code, 0x0100, REQUEST);
        write(&mut code, 0x4200, ZRAM);
        let mut race = cart(Board::EARLY_NTSC, &code);
        run(&mut race, END);
        let found = race.take_guest_diagnostics();
        assert_eq!(found.is_empty(), race.sound_ram()[0] == 0x42, "{found:?}");
        assert!(
            found
                .iter()
                .all(|d| d.kind == Kind::MdSoundBusDenied && d.detail == GuestDetail::None)
        );
    }
}

#[test]
fn dma_source_read_in_denied_sound_aperture_is_attributed_to_vdp_dma() {
    // No BUSREQ grant is taken, so the sound aperture floats for main-bus
    // masters. The 68000 only programs the DMA; the denied source read at
    // the YM2612 select belongs to the VDP DMA, not to the 68000.
    let mut code = Vec::new();
    dma(&mut code, YM, 1, 0x4000);
    let mut machine = cart(Board::EARLY_NTSC, &code);
    run(&mut machine, END);
    let found = machine.take_guest_diagnostics();
    let [d] = found.as_slice() else {
        panic!("{found:?}")
    };
    assert_eq!(
        (d.kind, d.cpu, d.access, d.address),
        (
            Kind::MdSoundBusDenied,
            GuestCpu::VdpDma,
            GuestAccess::Read,
            YM
        )
    );
}

#[test]
fn tmss_warns_on_an_export_cartridge_vdp_grant_without_completion() {
    let mut locked = Vec::new();
    write(&mut locked, 0x8104, CONTROL);
    let mut unlocked = Vec::new();
    write(&mut unlocked, 0x5345, 0xa1_4000);
    write(&mut unlocked, 0x4741, 0xa1_4002);
    unlocked.extend(&locked);
    let mut alias = Vec::new();
    write(&mut alias, 0x8104, 0xc0_0024);
    for (board, code, warns) in [
        (EXPORT_TMSS, &locked, true),
        (EXPORT_TMSS, &unlocked, false),
        (EXPORT_TMSS, &alias, false),
        (Board::EARLY_NTSC, &locked, false),
        (
            Board {
                overseas: false,
                ..EXPORT_TMSS
            },
            &locked,
            false,
        ),
    ] {
        let mut machine = cart(board, code);
        run(&mut machine, END);
        let found = machine.take_guest_diagnostics();
        if warns {
            let [d] = found.as_slice() else {
                panic!("{found:?}")
            };
            assert_eq!(
                (d.kind, d.address, d.access),
                (Kind::MdTmssVdpLocked, CONTROL, GuestAccess::Write)
            );
            assert_eq!(machine.debug_vdp().registers[1], 0);
        } else {
            assert!(found.is_empty(), "{found:?}");
        }
    }

    let mut firmware = vec![0; 2048];
    words(&mut firmware, 0, &[0x00ff, 0xfc00, 0, 0x0200]);
    words(&mut firmware, 0x200, &locked);
    let mut boot = program(
        Board {
            boot_tmss: true,
            ..EXPORT_TMSS
        },
        &locked,
        firmware.into_boxed_slice(),
    );
    run(&mut boot, END);
    assert_eq!(boot.take_guest_diagnostics(), []);
    assert_eq!(boot.debug_vdp().registers[1], 0);

    // Unlock on the cold boot. Work RAM survives reset, so the second boot
    // relies on retention and takes the branch straight to the VDP write.
    let mut warm_code = vec![
        0x4a39, 0x00ff, 0,      // TST.B $FF0000.L
        0x6616, // BNE.S past the marker and the two signature writes
        0x50f9, 0x00ff, 0, // ST $FF0000.L
    ];
    warm_code.extend(&unlocked);
    let mut warm = cart(EXPORT_TMSS, &warm_code);
    run(&mut warm, END);
    assert_eq!(warm.debug_vdp().registers[1], 4);
    warm.submit_soft_reset(Time::md(END)).unwrap();
    run(&mut warm, END * 2);
    assert_eq!(warm.take_guest_diagnostics(), []);
    let board = &warm.machine.sys.island.board;
    let record = &board.state.transactions[0];
    assert!(record.granted(0, record.req().seq));
    assert!(record.timing().end.is_none());
}

#[test]
fn tmss_attributes_the_lock_to_the_cartridge_after_firmware_handoff() {
    let mut locked = Vec::new();
    write(&mut locked, 0x8104, CONTROL);
    let board = Board {
        boot_tmss: true,
        ..EXPORT_TMSS
    };
    for (tail, warns) in [
        (&locked[..], false),
        (&[0x4ef9, 0, 0x0200][..], true), // JMP $000200.L
    ] {
        let mut trampoline = Vec::new();
        write(&mut trampoline, 1, 0xa1_4100); // Select the cartridge.
        trampoline.extend(tail);
        let mut loader = Vec::new();
        for (i, word) in (0xff_0000..).step_by(2).zip(trampoline) {
            write(&mut loader, word, i);
        }
        loader.extend([0x4ef9, 0x00ff, 0]); // JMP $FF0000.L
        let mut firmware = vec![0; 2048];
        words(&mut firmware, 0, &[0x00ff, 0xfc00, 0, 0x0200]);
        words(&mut firmware, 0x200, &loader);
        let mut machine = program(board, &locked, firmware.into_boxed_slice());
        run(&mut machine, END);
        assert_eq!(!machine.take_guest_diagnostics().is_empty(), warns);
    }
}

#[test]
fn vram_copy_checks_cd4_independently_of_the_low_command_bits() {
    for (command, warns) in [
        ([0, 0xc0], false),
        ([0, 0x80], true),
        ([0x4000, 0xc0], false),
    ] {
        let mut machine = cart(Board::EARLY_NTSC, &copy(command));
        let before = machine.debug_vdp().vram[1];
        run(&mut machine, END);
        let found = machine.take_guest_diagnostics();
        if warns {
            let [d] = found.as_slice() else {
                panic!("{found:?}")
            };
            assert_eq!(
                (d.kind, d.access, d.address),
                (Kind::MdVramCopyWithoutCd4, GuestAccess::Write, CONTROL)
            );
        } else {
            assert!(found.is_empty(), "{found:?}");
        }
        assert_eq!(
            machine.debug_vdp().vram[1],
            if warns { before } else { 0x55 }
        );
    }
}

fn faults() -> [(Board, Vec<u16>, Kind); 4] {
    let mut wrapping = Vec::new();
    dma(&mut wrapping, 0x01_fffe, 2, 0x4000);
    let mut sound = Vec::new();
    write(&mut sound, 0x4200, ZRAM);
    let mut locked = Vec::new();
    write(&mut locked, 0x8104, CONTROL);
    [
        (Board::EARLY_NTSC, wrapping, Kind::MdDmaSourceWrap),
        (Board::EARLY_NTSC, sound, Kind::MdSoundBusDenied),
        (EXPORT_TMSS, locked, Kind::MdTmssVdpLocked),
        (
            Board::EARLY_NTSC,
            copy([0, 0x80]),
            Kind::MdVramCopyWithoutCd4,
        ),
    ]
}

#[test]
fn every_discarded_hit_releases_its_kind_before_the_next_run() {
    for (board, code, kind) in faults() {
        let mut machine = cart(board, &code);
        let mut saved = machine.slot();
        machine.save(&mut saved).unwrap();
        run(&mut machine, END);
        assert_eq!(machine.machine.sys.chips.console.guest.staged[0].kind, kind);
        machine.load(&mut saved).unwrap();

        // Run without draining at the restored cut. Ensure entry released the
        // first hit before the same program reaches it again.
        run(&mut machine, 1);
        assert!(machine.machine.sys.chips.console.guest.wants(kind));
        assert!(machine.machine.sys.chips.console.guest.staged.is_empty());
        let mut recovery = machine.slot();
        let mut inspect = Inspect::trace(Silent, TableKind::Exact);
        let target = Time::md(END);
        assert_eq!(
            machine.run_until(&mut inspect, target, &mut recovery),
            RunOutcome::Reached(target)
        );
        let found = machine.take_guest_diagnostics();
        assert_eq!(found.len(), 1, "{kind:?}: {found:?}");
        assert_eq!(found[0].kind, kind);
        run(&mut machine, END * 2);
        assert_eq!(machine.take_guest_diagnostics(), []);
    }
}

#[derive(Default)]
struct Pcm(Vec<[i16; 2]>);

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.0.extend_from_slice(batch.frames);
    }
}

fn field(machine: &mut System<Md>) -> (u64, u64, u64) {
    field_in(machine, 1)
}

/// The field after startup, captured by `runs` consecutive runs of equal
/// length that lend their pixels and PCM to one writer and one sink.
fn field_in(machine: &mut System<Md>, runs: u64) -> (u64, u64, u64) {
    // At most one span per dot, with 24 ticks per dot in H40.
    const DOTS: usize = 314 * 3420 * 3 / 24 + 1;
    // Let startup settle the display mode before capturing a canonical field.
    let boot = machine.predict_field().unwrap();
    run(machine, boot.end);
    let mut recovery = machine.slot();
    let interval = machine.predict_field().unwrap();
    let mut lines = vec![SourceLine::default(); 322];
    let mut spans = vec![SourceSpan::default(); DOTS];
    let mut codes = vec![PixelCode(0); DOTS];
    let mut video = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    let mut audio = Pcm::default();
    let first = machine.audio_position();
    for piece in 1..=runs {
        let target = Time::md(boot.end + (interval.end - boot.end) * piece / runs);
        assert_eq!(
            machine.run_with_sinks(&mut Play, target, &mut recovery, &mut video, &mut audio),
            RunOutcome::Reached(target)
        );
    }
    let (mut scratch, mut cache) = machine.hash_tools();
    (
        machine.state_hash(&mut scratch, &mut cache).unwrap(),
        video
            .finish(machine.field_info(1, interval))
            .digest()
            .unwrap(),
        audio_digest(first, &audio.0).unwrap(),
    )
}

/// A run that ends inside a field lends what it produced, and the next run
/// continues the same field: the capture is not restarted. A stopped run
/// publishes through the same path as one that reaches its target.
#[test]
fn a_field_cut_into_several_runs_keeps_its_state_hash_and_digests() {
    let [(board, code, _), ..] = faults();
    let expected = field(&mut cart(board, &code));
    for runs in [2, 3, 7] {
        assert_eq!(
            field_in(&mut cart(board, &code), runs),
            expected,
            "{runs} runs"
        );
    }
}

#[test]
fn every_detector_preserves_the_state_hash_and_field_digests() {
    for (board, code, kind) in faults() {
        let mut observed = cart(board, &code);
        let mut silent = cart(board, &code);
        silent.set_guest_diagnostics(false);
        assert_eq!(field(&mut observed), field(&mut silent), "{kind:?}");
        assert_eq!(silent.take_guest_diagnostics(), []);
        let found = observed.take_guest_diagnostics();
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].kind, kind);
    }
}
