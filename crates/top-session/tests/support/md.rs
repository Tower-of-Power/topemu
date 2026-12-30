// SPDX-License-Identifier: MPL-2.0
extern crate std;

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;
use std::{env, fs, path::PathBuf, println};

use crate::{
    DacProfile, DacTable, MEASURED, PLACEHOLDER,
    system::{DOTS, LINES},
};
use top_core::{
    Board, MdOptions, Play,
    av::{AudioSink, FieldWriter, PixelCode, SourceLine, SourceSpan, audio_digest},
    cartridge::Format,
};
use top_host_api::{DomainId, Effect, EffectSink, ExecutionPhase};

use super::*;

struct Sink {
    first: u64,
    frames: Vec<[i16; 2]>,
}

impl Sink {
    fn append(&mut self, first: u64, frames: &[[i16; 2]]) {
        assert_eq!(first, self.first + self.frames.len() as u64);
        self.frames.extend_from_slice(frames);
    }
}

impl AudioSink for Sink {
    fn push(&mut self, batch: top_core::av::PcmBatch<'_>) {
        self.append(batch.first, batch.frames);
    }
}

impl top_host_api::AudioSink for Sink {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, PCM_RATE);
        self.append(batch.first, batch.frames);
    }
}

struct Effects;

impl EffectSink for Effects {
    fn stage(&mut self, _: Effect) {
        unreachable!()
    }
}

const RUN: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};
const SYNTHETIC: DacProfile = DacProfile {
    id: "test/1",
    tables: &[DacTable {
        source: SourceId(0),
        colour_bits: 0,
        rgb: &[0x0011_2233],
    }],
};

fn load(rom: &[u8], pal: bool, id: u64) -> System<Md> {
    System::load_image(
        Board {
            pal,
            ..Board::EARLY_NTSC
        },
        rom,
        Format::Auto,
        Box::new([]),
        &[],
        MdOptions::default(),
        NonZeroU64::new(id).unwrap(),
    )
    .unwrap()
}

#[test]
fn rom_only_cheat_marks_session_integrity_even_after_removal() {
    let mut rom = fixture::header();
    fixture::emit(&mut rom, &[0x60fe]);
    let mut session = NativeSession::new(load(&rom, false, 1));
    assert_eq!(session.outside_writes(), 0);

    let patches = top_cheats::Patches::from_patches([top_cheats::Patch::RomWord {
        address: 0x100,
        value: 0x4e71,
    }]);
    assert_eq!(session.set_cheats(patches), top_cheats::Support::FULL);
    assert_eq!(session.outside_writes(), 1);
    assert!(session.cheats().ram_is_empty());

    session.set_cheats(top_cheats::Patches::new());
    assert_eq!(session.outside_writes(), 1);
    assert!(session.cheats().is_empty());
}

#[test]
fn svp_board_reports_rom_and_ram_cheats_supported() {
    let mut rom = idle();
    rom[0x1c8..0x1ca].copy_from_slice(b"SV");
    let irom = [0; 2048];
    let settings = MdSettings::default();
    let mut session = settings
        .load(&rom, Format::Auto, Box::new([]), &irom, NonZeroU64::MIN)
        .unwrap();

    let patches = top_cheats::Patches::from_patches([
        top_cheats::Patch::RomWord {
            address: 0x100,
            value: 0x4e71,
        },
        top_cheats::Patch::RamWord {
            address: 0xff_0010,
            value: 0xabcd,
        },
    ]);
    assert_eq!(session.set_cheats(patches), top_cheats::Support::FULL);
    // Both kinds stay installed: the SVP ROM window applies ROM patches.
    assert!(!session.cheats().rom_is_empty());
    assert!(!session.cheats().ram_is_empty());
}

fn run_check(rom: &[u8], pal: bool, fields: u64) {
    let mut system = load(rom, pal, 1);
    system.set_board_filter(top_core::MdBoardFilter::COMMON);
    let mut session = NativeSession::new(load(rom, pal, 2));
    session.set_dac_profile(SYNTHETIC);
    let mut split = NativeSession::new(load(rom, pal, 3));
    let mut recovery = system.slot();
    let mut lines = vec![SourceLine::default(); LINES];
    let mut spans = vec![SourceSpan::default(); DOTS];
    let mut codes = vec![PixelCode(0); DOTS];
    for index in 0..fields {
        let interval = system.predict_field().unwrap();
        let target = Time::md(interval.end);
        let mut video = FieldWriter::new(&mut lines, &mut spans, &mut codes);
        let mut reference = Sink {
            first: system.audio_position(),
            frames: Vec::new(),
        };
        assert_eq!(
            system.run_with_sinks(&mut Play, target, &mut recovery, &mut video, &mut reference),
            top_core::RunOutcome::Reached(target)
        );
        let field = video.finish(system.field_info(index, interval));
        let expected = FrameDigests {
            vid2: field.digest().unwrap(),
            aud1: audio_digest(reference.first, &reference.frames).unwrap(),
        };
        let mut got = Sink {
            first: reference.first,
            frames: Vec::new(),
        };
        let mut outputs = FrameOutputs {
            video: VideoOut::None,
            audio: &mut got,
            effects: &mut Effects,
        };
        assert_eq!(session.run_frame(RUN, &mut outputs), RunOutcome::FrameDone);
        let VideoOut::Software(frame) = outputs.video else {
            panic!("missing video")
        };
        assert_eq!(frame.field.unwrap().index, index);
        assert_eq!(frame.field.unwrap().end, target);
        assert_eq!(
            usize::try_from(frame.height * frame.pitch).unwrap(),
            frame.pixels.len()
        );
        assert_eq!(session.digests(), Some(expected), "direct field {index}");
        assert_eq!(got.frames, reference.frames);

        let mut got = Sink {
            first: reference.first,
            frames: Vec::new(),
        };
        let mut outputs = FrameOutputs {
            video: VideoOut::Duplicate,
            audio: &mut got,
            effects: &mut Effects,
        };
        let mut part = 0;
        assert_eq!(
            split.run_frame_parts(
                RunControl {
                    video: false,
                    audio: false,
                    audio_never_needed: true,
                    phase: ExecutionPhase::Speculative
                },
                &mut outputs,
                |now, end| {
                    let ticks = [1, 4553, 83_333, 607_733, 312_707][part % 5];
                    part += 1;
                    Time::md((now.edge + ticks).min(end.edge))
                },
            ),
            RunOutcome::FrameDone,
        );
        assert_eq!(outputs.video, VideoOut::None);
        assert!(got.frames.is_empty());
        assert_eq!(split.cut(), target);
        // A mode change can leave only a short interval before the next
        // cut. The first one-tick sub-run still splits any longer interval.
        assert!(target.edge - interval.start <= 1 || part > 1);
        assert_eq!(split.digests(), Some(expected), "split field {index}");
    }
}

fn idle() -> Vec<u8> {
    let mut rom = vec![0; 0x800];
    rom[..8].copy_from_slice(&[0x00, 0xff, 0x10, 0x00, 0, 0, 2, 0]);
    rom[0x100..0x104].copy_from_slice(b"SEGA");
    rom[0x200..0x206].copy_from_slice(&[0x4e, 0x72, 0x27, 0, 0x60, 0xfe]);
    rom
}

#[test]
fn play_matches_direct_and_split_with_delivery_off() {
    run_check(&idle(), false, 3);
}

#[test]
fn md_session_drains_a_retained_guest_diagnostic_once() {
    use top_host_api::guest::GuestDiagnosticKind;

    let mut rom = idle();
    // MOVE.W #$4200,$A00000.L with Z80 RESET still asserted; BRA.S *.
    rom[0x200..0x20a].copy_from_slice(&[0x33, 0xfc, 0x42, 0, 0, 0xa0, 0, 0, 0x60, 0xfe]);
    let mut session = NativeSession::new(load(&rom, false, 1));
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    assert_eq!(
        session.run_frame(
            RUN,
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: &mut audio,
                effects: &mut Effects,
            },
        ),
        RunOutcome::FrameDone,
    );
    let core: &mut dyn CoreSession = &mut session;
    let found = core.take_guest_diagnostics();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].kind, GuestDiagnosticKind::MdSoundBusDenied);
    assert_eq!(core.take_guest_diagnostics(), []);
}

#[test]
fn svp_boot_hypothesis_remains_in_session_integrity_report() {
    let mut rom = idle();
    rom[0x1c8..0x1ca].copy_from_slice(b"SV");
    let settings = MdSettings::default();
    let irom = [0; 2048];
    for firmware in [&[][..], &irom[..]] {
        let session = settings
            .load(&rom, Format::Auto, Box::new([]), firmware, NonZeroU64::MIN)
            .unwrap();
        assert_eq!(
            session
                .integrity()
                .hacks
                .iter()
                .any(|key| key == "HACK-0010"),
            firmware.is_empty()
        );
    }
}

/// Register-0 vectors across the CPU decoder, scheduler, and session fault adapter.
#[test]
fn debug_register_write_and_audio_boundaries() {
    for (selector, word, strict, expected_code) in [
        (0u16, 0x8015u16, true, Some(1)),
        (0, 0x803f, false, None),
        (3, 0x8015, false, Some(6)),
        (0, 0x0c00, true, None),
        (0, 0x0200, true, Some(6)),
        (0, 0x0600, true, Some(6)),
        (0, 0x0a00, true, Some(6)),
        (0, 0x0e00, true, Some(6)),
    ] {
        let mut rom = idle();
        let program = [
            0x33fc,
            0x8104,
            0xc0,
            4,
            0x33fc,
            selector << 8,
            0xc0,
            0x18,
            0x33fc,
            word,
            0xc0,
            0x1c,
            0x4e72,
            0x2700,
            0x60fe,
        ];
        for (dst, instruction) in rom[0x200..].chunks_exact_mut(2).zip(program) {
            dst.copy_from_slice(&instruction.to_be_bytes());
        }
        let mut md = System::load_image(
            Board::EARLY_NTSC,
            &rom,
            Format::Auto,
            Box::new([]),
            &[],
            MdOptions {
                strict_video: strict,
                ..MdOptions::default()
            },
            NonZeroU64::MIN,
        )
        .unwrap();
        let until = Time::md(12_000);
        let outcome = md.run_until(&mut Play, until, &mut md.slot());
        if let Some(code) = expected_code {
            let top_core::RunOutcome::DeviceStopped { cut, errors, .. } = outcome else {
                panic!("expected stop for {word:04x}: {outcome:?}")
            };
            let stop = device_stop(cut, until, errors);
            let fault = &stop.device_errors[0];
            assert_eq!(fault.code, code);
            assert!(fault.diagnostics.contains(&Diagnostic::Evidence("U-0003")));
            assert!(
                fault
                    .diagnostics
                    .contains(&Diagnostic::Value(u64::from(word)))
            );
            if word & 0x803f != 0 {
                assert!(
                    fault.diagnostics.contains(&Diagnostic::Address(0x210)),
                    "{fault:?}"
                );
                assert!(
                    fault
                        .diagnostics
                        .contains(&Diagnostic::Value(u64::from(selector)))
                );
            } else {
                assert_eq!(cut.edge % 720, 134, "first native PSG sample");
            }
        } else {
            assert_eq!(outcome, top_core::RunOutcome::Reached(until));
            assert_eq!(md.video_observations().hacks != 0, word & 0x803f != 0);
        }
    }
}

#[test]
fn hack_history_uses_retained_execution_and_resets_at_the_host_edge() {
    let mut rom = idle();
    // TST.B $FF0000.L; BNE.S stop; ST $FF0000.L. Soft reset retains RAM,
    // so the two debug writes run only on the first boot.
    let program: [u16; 18] = [
        0x4a39, 0x00ff, 0x0000, 0x6616, 0x50f9, 0x00ff, 0x0000, 0x33fc, 0x0040, 0x00c0, 0x001c,
        0x33fc, 0x0000, 0x00c0, 0x001c, 0x4e72, 0x2700, 0x60fe,
    ];
    for (dst, word) in rom[0x200..].chunks_exact_mut(2).zip(program) {
        dst.copy_from_slice(&word.to_be_bytes());
    }

    let mut session = NativeSession::new(load(&rom, false, 1));
    let mut initial = session.system.slot();
    session.system.save(&mut initial).unwrap();
    let run = |session: &mut NativeSession<Md>, phase| {
        let mut audio = Sink {
            first: 0,
            frames: Vec::new(),
        };
        assert_eq!(
            session.run_frame(
                RunControl {
                    audio: false,
                    phase,
                    ..RUN
                },
                &mut FrameOutputs {
                    video: VideoOut::None,
                    audio: &mut audio,
                    effects: &mut Effects,
                },
            ),
            RunOutcome::FrameDone
        );
    };
    let hacks = top_core::VideoHacks::STRICT
        .with(top_core::HackId::DebugForcing, true)
        .with(top_core::HackId::DisplayTransition, true)
        .legacy_bits();
    run(&mut session, ExecutionPhase::Speculative);
    assert_eq!(session.system.video_observations().hacks, hacks);
    assert_eq!(session.fired_video_hacks(), 0);
    session.system.load(&mut initial).unwrap();

    run(&mut session, ExecutionPhase::Retained);
    assert_eq!(session.fired_video_hacks(), u32::from(hacks));
    let state = session.save_slot("After firing").unwrap();
    let mut fresh = NativeSession::new(load(&rom, false, 2));
    fresh.load_slot(&state).unwrap();
    assert_eq!(fresh.fired_video_hacks(), 0);

    session.reset(ResetKind::Soft).unwrap();
    assert_eq!(session.fired_video_hacks(), u32::from(hacks));
    run(&mut session, ExecutionPhase::Retained);
    assert_eq!(session.fired_video_hacks(), 0);
    assert_eq!(session.system.video_observations().hacks, hacks);
}

#[test]
fn video_off_skips_surface_resolution() {
    let mut session = NativeSession::new(load(&idle(), false, 1));
    session.set_dac_profile(SYNTHETIC);
    let before = session.surface.digest();
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    let mut out = FrameOutputs {
        video: VideoOut::Duplicate,
        audio: &mut audio,
        effects: &mut Effects,
    };
    let muted = RunControl {
        video: false,
        audio: false,
        ..RUN
    };
    assert_eq!(session.run_frame(muted, &mut out), RunOutcome::FrameDone);
    assert_eq!(out.video, VideoOut::None);
    assert_eq!(session.surface.digest(), before);
    assert_eq!(session.surface_digest(), None);
    assert!(session.digests().is_some());

    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut audio,
        effects: &mut Effects,
    };
    assert_eq!(
        session.run_frame(
            RunControl {
                video: true,
                ..muted
            },
            &mut out
        ),
        RunOutcome::FrameDone
    );
    assert!(matches!(out.video, VideoOut::Software(_)));
    assert_eq!(session.surface_digest().unwrap().profile, SYNTHETIC.id);
}

/// Every grid spans the whole 3420-clock line here, and the active picture is
/// 2560 of those clocks wide.
fn full_raster_aspect(pal: bool, v30: bool) -> Ratio {
    let rows = match (pal, v30) {
        (true, _) => 313,
        (false, false) => 262,
        (false, true) => 512,
    };
    let active = if v30 { 240 } else { 224 };
    crate::video::raster_aspect(ASPECT, [3420, 2560], [rows, active])
}

#[test]
fn md_modes_advertise_the_resolved_field_geometry() {
    for (pal, v30, mode, width, heights) in [
        (false, false, 0x00, 342, [262; 2]),
        (false, false, 0x81, 1710, [262; 2]),
        (true, false, 0x00, 342, [313; 2]),
        (true, true, 0x81, 1710, [313; 2]),
        (true, false, 0x87, 1710, [313; 2]),
        (false, false, 0x87, 1710, [262, 263]),
        (false, true, 0x00, 342, [512; 2]),
    ] {
        let mut rom = idle();
        let reg1 = 0x8144 | (u16::from(v30) << 3);
        let reg12 = 0x8c00 | mode;
        // MOVE.W #value,$C00004.L, twice, then STOP.
        rom[0x200..0x214].copy_from_slice(
            &[
                0x33fc, reg1, 0x00c0, 4, 0x33fc, reg12, 0x00c0, 4, 0x4e72, 0x2700,
            ]
            .into_iter()
            .flat_map(u16::to_be_bytes)
            .collect::<Vec<_>>(),
        );
        let mut settings = MdSettings::new(
            Board {
                pal,
                ..Board::EARLY_NTSC
            },
            MdOptions::default(),
        );
        settings.select(APERTURE_KEY, "aperture").unwrap();
        let mut session = settings
            .load(&rom, Format::Auto, Box::new([]), &[], NonZeroU64::MIN)
            .unwrap();
        session.set_dac_profile(SYNTHETIC);
        let mut audio = Sink {
            first: 0,
            frames: Vec::new(),
        };
        // The power-on prediction uses the reset mode. Let the register
        // writes take effect and the cut align before checking geometry.
        for _ in 0..2 {
            let mut out = FrameOutputs {
                video: VideoOut::None,
                audio: &mut audio,
                effects: &mut Effects,
            };
            assert_eq!(
                session.run_frame(
                    RunControl {
                        video: false,
                        audio: false,
                        ..RUN
                    },
                    &mut out
                ),
                RunOutcome::FrameDone,
            );
        }
        let mut actual = [0; 2];
        for height in &mut actual {
            let mut out = FrameOutputs {
                video: VideoOut::None,
                audio: &mut audio,
                effects: &mut Effects,
            };
            assert_eq!(
                session.run_frame(
                    RunControl {
                        audio: false,
                        ..RUN
                    },
                    &mut out
                ),
                RunOutcome::FrameDone
            );
            let VideoOut::Software(frame) = out.video else {
                panic!("missing video")
            };
            assert_eq!(frame.width, width, "PAL={pal}, V30={v30}, mode={mode:#x}");
            assert_eq!(frame.pitch, width * 4);
            assert_eq!(frame.aspect, full_raster_aspect(pal, v30));
            assert!(frame.pixels.iter().any(|&byte| byte != 0));
            // VDP spec, Vertical counter: the jump target and the 13 lines
            // after it are blanked, as are the three lines before the jump.
            // Every other counter is emitted once, so the blank rows are the
            // first 16 (17 on an odd NTSC field) and the last 3. A row order
            // that is wrong or stale moves them. NTSC V30 has no jump
            // (U-0100) and is not checked.
            if pal || !v30 {
                let rows = usize::try_from(frame.height).unwrap();
                let top = if rows == 263 { 17 } else { 16 };
                let pitch = usize::try_from(frame.pitch).unwrap();
                for (y, row) in frame.pixels.chunks_exact(pitch).enumerate() {
                    assert_eq!(
                        row.iter().any(|&byte| byte != 0),
                        (top..rows - 3).contains(&y),
                        "row {y} of {rows}: PAL={pal}, V30={v30}, mode={mode:#x}"
                    );
                }
            }
            *height = frame.height;
            assert_eq!(session.av_info().height, *height);
        }
        actual.sort_unstable();
        assert_eq!(actual, heights, "PAL={pal}, V30={v30}, mode={mode:#x}");
    }
}

fn crop_fixture(reg1: u16, reg12: u16) -> Vec<u8> {
    let mut rom = idle();
    // MOVE.W #value,(A0) writes control, and MOVE.W #value,-4(A0)
    // writes data. The two planes and sprite table share the cleared $C000
    // table. Both scroll values are zero, so every plane cell uses tile zero.
    let mut program = vec![0x41f9, 0x00c0, 4]; // LEA $C00004.L,A0
    for register in [
        reg1 & !0x40,
        reg12,
        0x8230,
        0x8406,
        0x8560,
        0x8700,
        0x8d3c,
        0x8f02,
        0x9001,
    ] {
        program.extend([0x30bc, register]);
    }
    program.extend([0x20bc, 0x4000, 3]); // VRAM write at $C000
    program.extend([0x303c, 2047]); // MOVE.W #2047,D0 (64 x 32 name entries)
    program.extend([0x317c, 0, 0xfffc, 0x51c8, 0xfff8]); // Write zero and DBRA to the write
    for command in [[0x7000, 3], [0x4000, 0x0010]] {
        // VRAM $F000 (horizontal scroll), then VSRAM zero (vertical scroll).
        program.extend([0x20bc, command[0], command[1], 0x217c, 0, 0, 0xfffc]);
    }
    program.extend([0x20bc, 0x4000, 0]); // VRAM write at zero (tile zero)
    for _ in 0..8 {
        program.extend([0x317c, 0x2111, 0xfffc, 0x317c, 0x1113, 0xfffc]);
    }
    program.extend([0x20bc, 0xc000, 0]); // CRAM write at zero
    // Red backdrop, green centre, blue left marker, white right marker.
    for colour in [0x00e, 0x0e0, 0xe00, 0xeee] {
        program.extend([0x317c, colour, 0xfffc]);
    }
    program.extend([0x30bc, reg1, 0x4e72, 0x2700]); // Enable display, then STOP.
    for (dst, word) in rom[0x200..].chunks_exact_mut(2).zip(program) {
        dst.copy_from_slice(&u16::to_be_bytes(word));
    }
    rom
}

fn check_crop_pixels(
    frame: top_host_api::FrameRef<'_>,
    width: usize,
    height: usize,
    pitch: usize,
    cells_per_dot: usize,
) {
    let blue = 0x0000_00ffu32.to_ne_bytes();
    let green = 0x0000_ff00u32.to_ne_bytes();
    let white = 0x00ff_ffffu32.to_ne_bytes();
    let tile = [blue, green, green, green, green, green, green, white];
    assert_eq!(
        (frame.width as usize, frame.height as usize),
        (width, height)
    );
    assert_eq!(frame.pitch as usize, pitch);
    for (y, row) in frame.pixels.chunks_exact(pitch).take(height).enumerate() {
        for (x, pixel) in row[..width * 4].chunks_exact(4).enumerate() {
            assert_eq!(
                pixel,
                tile[(x / cells_per_dot) % tile.len()],
                "{width}×{height}, x={x}, y={y}"
            );
        }
    }
}

#[test]
fn md_active_crop_matches_picture_on_direct_and_desktop_delivery() {
    for (pal, height, top) in [(false, 224, 27), (true, 240, 46)] {
        // VDP spec, Horizontal sections: the captured line starts 23 dots
        // before H=0. Normal H40 stretches four of those sync dots and
        // the first back-porch dot from eight to ten master clocks.
        for (reg12, dots, cells_per_dot, pitch_cells, left, border) in [
            (0x8c00, 256, 1, 342, 49, 14),
            (0x8c81, 320, 4, 1710, 201, 13),
        ] {
            let rom = crop_fixture(if pal { 0x814c } else { 0x8144 }, reg12);
            let mut active = MdSettings::new(
                Board {
                    pal,
                    ..Board::EARLY_NTSC
                },
                MdOptions::default(),
            );
            active.select(APERTURE_KEY, "active").unwrap();
            let mut aperture = active.clone();
            aperture.select(APERTURE_KEY, "aperture").unwrap();
            let load = |settings: MdSettings| {
                settings
                    .load(&rom, Format::Auto, Box::new([]), &[], NonZeroU64::MIN)
                    .unwrap()
            };
            let mut direct = load(active.clone());
            let mut desktop = load(active);
            let mut aperture = load(aperture);
            desktop.defer_video(None);
            let mut surface = Surface::md();
            let mut audio = Sink {
                first: 0,
                frames: Vec::new(),
            };
            let mut effects = Effects;
            let ctl = RunControl {
                audio: false,
                ..RUN
            };
            let mut run = |session: &mut NativeSession<Md>| {
                let mut out = FrameOutputs {
                    video: VideoOut::None,
                    audio: &mut audio,
                    effects: &mut effects,
                };
                assert_eq!(session.run_frame(ctl, &mut out), RunOutcome::FrameDone);
            };
            // Let the boot-time mode writes and field alignment settle.
            for _ in 0..2 {
                for session in [&mut desktop, &mut direct, &mut aperture] {
                    run(session);
                }
            }
            run(&mut desktop);
            let mut out = FrameOutputs {
                video: VideoOut::None,
                audio: &mut audio,
                effects: &mut effects,
            };
            assert_eq!(aperture.run_frame(ctl, &mut out), RunOutcome::FrameDone);
            let VideoOut::Software(full) = out.video else {
                panic!("missing full aperture");
            };
            let pitch = pitch_cells * 4;
            let width = dots * cells_per_dot;
            let red = 0x00ff_0000u32.to_ne_bytes();
            assert_eq!(full.pitch as usize, pitch);
            for y in [top - 1, top + height] {
                let at = y * pitch + left * 4;
                assert_eq!(&full.pixels[at..at + 4], &red, "vertical border at row {y}");
            }
            let left_edge = top * pitch + left * 4;
            let right_edge = left_edge + width * 4;
            for border in [
                &full.pixels[left_edge - border * cells_per_dot * 4..left_edge],
                &full.pixels[right_edge..right_edge + 14 * cells_per_dot * 4],
            ] {
                assert!(border.chunks_exact(4).all(|pixel| pixel == red));
            }
            let full = (full.aspect, full.width, full.height);
            let packet = desktop.sealed_video().unwrap();
            let sealed = packet.resolve(&mut surface);
            assert_eq!(direct.run_frame(ctl, &mut out), RunOutcome::FrameDone);
            let VideoOut::Software(frame) = out.video else {
                panic!("missing direct picture");
            };
            for frame in [sealed, frame] {
                assert_eq!(frame.aspect, ASPECT);
                assert_eq!(
                    crate::video::tests::pixel_shape((frame.aspect, frame.width, frame.height)),
                    crate::video::tests::pixel_shape(full),
                    "PAL={pal}, {dots} dots"
                );
                check_crop_pixels(frame, width, height, pitch, cells_per_dot);
            }
            let digests = aperture.digests().expect("complete full-aperture field");
            assert_eq!(desktop.digests(), Some(digests));
            assert_eq!(direct.digests(), Some(digests));
        }
    }
}

#[test]
#[ignore = "release gate; requires assembled MD workloads in TOP_MD_TESTROM_DIR"]
fn parity_600_fields_per_workload() {
    let dir = PathBuf::from(env::var_os("TOP_MD_TESTROM_DIR").unwrap());
    for name in [
        "full-machine",
        "ordinary",
        "game",
        "dma",
        "game-h32",
        "game-pal",
        "game-nosram/game",
    ] {
        let rom = fs::read(dir.join(name).with_extension("bin")).unwrap();
        run_check(&rom, name == "game-pal", 600);
        println!("{name}: 600 fields, direct and split VID2/AUD1 match");
    }
}

#[test]
fn stamps_pad_events_and_reports_refusals() {
    let mut session = NativeSession::new(load(&idle(), false, 1));
    let mut explicit = NativeSession::new(load(&idle(), false, 2));
    let pad = |at, buttons| HostEvent {
        at,
        kind: HostEventKind::Pad { port: 0, buttons },
    };
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    let muted = RunControl {
        video: false,
        audio: false,
        ..RUN
    };
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut audio,
        effects: &mut Effects,
    };
    assert_eq!(session.run_frame(muted, &mut out), RunOutcome::FrameDone);
    assert_eq!(explicit.run_frame(muted, &mut out), RunOutcome::FrameDone);
    let cut = session.cut();
    assert_eq!(
        session.push_event(pad(Some(Time::md(cut.edge - 1)), 0)),
        Err(EventError::Past)
    );
    assert_eq!(
        session.push_event(pad(
            Some(Time {
                domain: DomainId::Cd,
                ..cut
            }),
            0
        )),
        Err(EventError::Unsupported)
    );
    // RetroPad Y is the MD's A button (frontend plan 3.1).
    session.push_event(pad(None, 1 << 1)).unwrap();
    explicit
        .system
        .submit_input(cut, PortId::One, InputEvent::Pad(buttons::A))
        .unwrap();
    input_state_matches(&mut session, &mut explicit);
    for i in 1..63 {
        let pressed = i % 2;
        session.push_event(pad(None, pressed)).unwrap();
        explicit
            .system
            .submit_input(cut, PortId::One, InputEvent::Pad(pressed * buttons::B))
            .unwrap();
    }
    assert_eq!(session.reset(ResetKind::Soft), Err(EventError::Full));
    input_state_matches(&mut session, &mut explicit);
    session.push_event(pad(None, 1)).unwrap();
    session.push_event(pad(None, 0xf001)).unwrap();
    assert_eq!(session.push_event(pad(None, 0)), Err(EventError::Full));
}

#[test]
fn pad_samples_see_attachments_queued_at_the_cut() {
    let mut session = NativeSession::new(load(&idle(), false, 1));
    let mut explicit = NativeSession::new(load(&idle(), false, 2));
    let pad = |buttons| HostEvent {
        at: None,
        kind: HostEventKind::Pad { port: 0, buttons },
    };
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    let muted = RunControl {
        video: false,
        audio: false,
        ..RUN
    };
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut audio,
        effects: &mut Effects,
    };
    assert_eq!(session.run_frame(muted, &mut out), RunOutcome::FrameDone);
    assert_eq!(explicit.run_frame(muted, &mut out), RunOutcome::FrameDone);
    let cut = session.cut();
    // Unplugging at the cut leaves nothing for a later sample to press.
    session.ports().set_device(0, 0).unwrap();
    explicit.ports().set_device(0, 0).unwrap();
    assert_eq!(session.pad_buttons(PortId::One), None);
    session.push_event(pad(1)).unwrap();
    input_state_matches(&mut session, &mut explicit);
    // A pad plugged in at the same cut starts released, so a held button
    // in that sample is a change and must reach the machine.
    session.ports().set_device(0, 513).unwrap();
    explicit.ports().set_device(0, 513).unwrap();
    assert_eq!(session.pad_buttons(PortId::One), Some(0));
    session.push_event(pad(1)).unwrap();
    explicit
        .system
        .submit_input(cut, PortId::One, InputEvent::Pad(buttons::B))
        .unwrap();
    assert_eq!(session.pad_buttons(PortId::One), Some(buttons::B));
    input_state_matches(&mut session, &mut explicit);
}

#[test]
fn retropad_ids_follow_the_plan_layout() {
    // Frontend plan 3.1: Y, B, A are A, B, C; L, X, R are X, Y, Z;
    // Select is Mode. Bit n is RETRO_DEVICE_ID_JOYPAD id n.
    let expected = [
        (0, buttons::B),
        (1, buttons::A),
        (2, buttons::MODE),
        (3, buttons::START),
        (4, buttons::UP),
        (5, buttons::DOWN),
        (6, buttons::LEFT),
        (7, buttons::RIGHT),
        (8, buttons::C),
        (9, buttons::Y),
        (10, buttons::X),
        (11, buttons::Z),
    ];
    for (id, button) in expected {
        assert_eq!(md_buttons(1 << id), button, "RetroPad id {id}");
    }
    assert_eq!(md_buttons(0xf000), 0);
}

fn input_state_matches(a: &mut NativeSession<Md>, b: &mut NativeSession<Md>) {
    fn hash(md: &mut System<Md>) -> top_core::StateHash {
        let (mut scratch, mut cache) = md.hash_tools();
        md.state_hash(&mut scratch, &mut cache).unwrap()
    }
    assert_eq!(hash(&mut a.system), hash(&mut b.system));
}

#[test]
fn port_selection_is_live_while_region_and_hardware_hacks_apply_on_load() {
    let mut settings = MdSettings::default();
    let mut session = settings
        .load(&idle(), Format::Auto, Box::new([]), &[], NonZeroU64::MIN)
        .unwrap();
    for (key, value) in [
        ("md_region", "europe"),
        ("md_pad_2", "6"),
        ("HACK-0009", "off"),
    ] {
        session
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: key.into(),
                    value: value.into(),
                },
            })
            .unwrap();
        assert_eq!(session.options().value(key), Some(value));
    }
    assert!(!session.system.md_board().pal);
    assert_eq!(session.ports().device(1), Some(513));
    settings = session.settings().clone();
    let mut next = settings
        .load(&idle(), Format::Auto, Box::new([]), &[], NonZeroU64::MIN)
        .unwrap();
    assert!(next.system.md_board().pal);
    assert_eq!(next.ports().device(1), Some(513));
    assert!(
        !next
            .system
            .video_hacks()
            .used(top_core::HackId::DebugForcing)
    );
}

#[test]
fn board_filter_follows_live_preferences_across_slot_load_and_integrity_mode() {
    use top_core::MdBoardFilter;

    let mut session = NativeSession::new(load(&idle(), false, 1));
    let edit = |key: &str, value: &str| HostEvent {
        at: None,
        kind: HostEventKind::Option {
            key: key.into(),
            value: value.into(),
        },
    };
    assert_eq!(session.system.board_filter(), MdBoardFilter::COMMON);
    session.push_event(edit("md_mix_profile", "cdx")).unwrap();
    assert_eq!(session.system.board_filter(), MdBoardFilter::Cdx);
    assert_eq!(
        run_battery_field(&mut session, ExecutionPhase::Retained, 0),
        RunOutcome::FrameDone
    );
    let slot = session.save_slot("CDX").unwrap();
    session.push_event(edit("md_board_filter", "off")).unwrap();
    session.load_slot(&slot).unwrap();
    assert_eq!(session.system.board_filter(), MdBoardFilter::Bypass);
    assert_eq!(session.settings().audio_mix().psg_percent, 59);
    // The host can restore an inherited Custom profile with a single
    // event. The model and gains already in that layer must survive.
    for (key, value) in [
        ("md_custom_board", "nomad"),
        ("md_fm_volume", "120"),
        ("md_psg_volume", "150"),
        ("md_mix_profile", "custom"),
        ("md_board_filter", "on"),
    ] {
        session.push_event(edit(key, value)).unwrap();
    }
    assert_eq!(session.system.board_filter(), MdBoardFilter::Nomad);
    let mix = session.settings().audio_mix();
    assert_eq!((mix.fm_percent, mix.psg_percent), (120, 150));
    session.set_integrity_mode(true).unwrap();
    assert_eq!(session.system.board_filter(), MdBoardFilter::COMMON);
    session.set_integrity_mode(false).unwrap();
    assert_eq!(session.system.board_filter(), MdBoardFilter::Nomad);
}

#[test]
fn dac_profile_is_a_live_video_option() {
    let mut session = NativeSession::new(load(&idle(), false, 1));
    assert_eq!(session.profile.id, "measured/1");
    assert_eq!(session.options().value(DAC_PROFILE_KEY), Some(MEASURED.id));
    let schema = session.options().schema();
    let option = schema
        .iter()
        .find(|option| option.key == DAC_PROFILE_KEY)
        .unwrap();
    assert_eq!(option.default, "measured/1");
    assert_eq!(option.category.as_deref(), Some("video"));
    assert!(!option.takes_effect_on_load);
    assert_eq!(
        option.enhancement,
        Some(top_host_api::EnhancementClass::FinalPresentation)
    );
    assert_eq!(option.values.len(), 2);
    assert_eq!(option.values[0].key, MEASURED.id);
    assert_eq!(option.values[1].key, PLACEHOLDER.id);

    session.set_dac_profile(SYNTHETIC);
    let select = |value: &str| HostEvent {
        at: None,
        kind: HostEventKind::Option {
            key: DAC_PROFILE_KEY.into(),
            value: value.into(),
        },
    };
    assert_eq!(
        session.push_event(select(SYNTHETIC.id)),
        Err(EventError::Unsupported)
    );
    session.push_event(select(PLACEHOLDER.id)).unwrap();
    assert_eq!(session.profile.id, PLACEHOLDER.id);
    assert_eq!(
        session.options().value(DAC_PROFILE_KEY),
        Some(PLACEHOLDER.id)
    );
    assert_eq!(
        session
            .integrity()
            .options
            .iter()
            .filter(|(key, _)| key == DAC_PROFILE_KEY)
            .map(|(_, value)| value.as_str())
            .collect::<Vec<_>>(),
        [PLACEHOLDER.id],
    );
    let load_with = |settings: &MdSettings| {
        settings
            .load(&idle(), Format::Auto, Box::new([]), &[], NonZeroU64::MIN)
            .unwrap()
    };
    assert_eq!(load_with(session.settings()).profile.id, PLACEHOLDER.id);
    session.push_event(select(MEASURED.id)).unwrap();
    assert_eq!(session.profile.id, MEASURED.id);
    assert_eq!(load_with(&MdSettings::default()).profile.id, MEASURED.id);
}

mod state_tests;

#[path = "../../../top-core/tests/support/mod.rs"]
mod fixture;

mod debug_tests;

mod md_mutation_tests;

mod md_register_freeze_tests;

mod md_memory_search_tests;

mod md_trace_tests;

mod md_cdl_tests;

mod md_dma_fifo_tests;

mod md_chain_tests;

mod md_bus_irq_tests;

mod md_vdp_raster_tests;

mod md_profiler_tests;

mod debug_differential;

#[path = "run_ahead_tests.rs"]
mod run_ahead_tests;

#[test]
fn tmss_settings_select_the_overlay_at_reset() {
    let mut settings = MdSettings::portable();
    let rom = vec![0x33; 0x2000];
    let load = |settings: &MdSettings, image| {
        settings
            .load(&rom, Format::Raw, image, &[], NonZeroU64::MIN)
            .unwrap()
            .system
    };
    let early = load(&settings, Box::default());
    assert!(!early.md_board().boot_tmss);
    settings.select(crate::TMSS_KEY, "on").unwrap();
    let builtin = load(&settings, Box::default());
    let custom = load(&settings, vec![0x5a; 2048].into_boxed_slice());
    let byte = |sys: &System<Md>| sys.debug_byte(top_core::MasterSlot::M68000, 0x100);
    assert_eq!(byte(&early), Some(0x33));
    assert_eq!(builtin.md_board().version, 1);
    assert_eq!(byte(&builtin), Some(b'T'));
    assert_eq!(byte(&custom), Some(0x5a));
}

/// Synthetic program only: read the Menacer button nibble and HV latch into
/// RAM. The eighth receptive line is the requested Y, per crates/top-io/src/lib.rs (single-source
/// optical model); no game image is involved.
#[test]
fn menacer_host_sample_reaches_beam_and_trigger_and_survives_restore() {
    let mut rom = idle();
    let program: [u16; 30] = [
        0x33fc, 0x8144, 0x00c0, 0x0004, // display on, mode 5
        0x33fc, 0x8002, 0x00c0, 0x0004, // latch HV on /HL
        0x13fc, 0x00a0, 0x00a1, 0x000b, // port 2 /HL enabled, TR output
        0x13fc, 0x0020, 0x00a1, 0x0005, // TR high
        0x13f9, 0x00a1, 0x0005, 0x00ff, 0x0000, // buttons -> RAM
        0x33f9, 0x00c0, 0x0008, 0x00ff, 0x0002, // HV -> RAM
        0x60ea, 0x4e71, 0x4e71, 0x4e71, // loop over reads
    ];
    for (dst, word) in rom[0x200..].chunks_exact_mut(2).zip(program) {
        dst.copy_from_slice(&word.to_be_bytes());
    }
    let mut settings = MdSettings::default();
    settings.select("md_pad_2", "menacer").unwrap();
    let mut session = settings
        .load(&rom, Format::Auto, Box::new([]), &[], NonZeroU64::MIN)
        .unwrap();
    let sample = top_host_api::GunInput {
        x: 126,
        y: 10,
        offscreen: false,
        buttons: 2,
    };
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Gun {
                port: 1,
                secondary: false,
                input: sample,
            },
        })
        .unwrap();
    let mut slot = session.system.slot();
    session.system.save(&mut slot).unwrap();
    let run = |session: &mut NativeSession<Md>| {
        let target = Time::md(120_000);
        assert_eq!(
            session
                .system
                .run_until(&mut Play, target, &mut session.system.slot()),
            top_core::RunOutcome::Reached(target)
        );
        let ram = session.system.work_ram();
        assert_eq!(ram[0] & 15, 2, "Menacer A/trigger reaches I/O");
        assert_eq!(
            &ram[2..4],
            &[10, 0x4c],
            "requested beam dot reaches HV latch"
        );
    };
    run(&mut session);
    session.system.load(&mut slot).unwrap();
    run(&mut session);
}

#[test]
fn xband_keyboard_live_port_choice_and_file_round_trip() {
    use crate::MD_XBAND_KEYBOARD;

    let rom = idle();
    let mut session = MdSettings::default()
        .load(&rom, Format::Auto, Box::new([]), &[], NonZeroU64::MIN)
        .unwrap();
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    assert_eq!(
        session.run_frame(
            RUN,
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: &mut audio,
                effects: &mut Effects,
            },
        ),
        RunOutcome::FrameDone,
    );
    let cut = session.cut();
    assert!(session.devices(0).iter().all(|d| d.id != MD_XBAND_KEYBOARD));
    assert!(session.devices(1).iter().any(|d| d.id == MD_XBAND_KEYBOARD));
    assert_eq!(
        session.set_device(0, MD_XBAND_KEYBOARD),
        Err(top_host_api::ControlError::Unsupported)
    );
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: "md_pad_2".into(),
                value: "xband-keyboard".into(),
            },
        })
        .unwrap();
    assert_eq!(session.cut(), cut);
    assert_eq!(session.settings().value("md_pad_2"), Some("xband-keyboard"));
    assert_eq!(session.device(1), Some(MD_XBAND_KEYBOARD));
    assert_eq!(session.keyboard_capacity(1), 16);
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::XbandKey {
                port: 1,
                scan: [0xe0, 0xf0, 0x75, 0, 0, 0, 0, 0],
            },
        })
        .unwrap();
    assert_eq!(session.keyboard_capacity(1), 15);
    let bytes = session.save_slot("XBAND keyboard").unwrap();
    session.set_device(1, 257).unwrap();
    assert_eq!(session.device(1), Some(257));
    assert_eq!(session.keyboard_capacity(1), 0);
    session.load_slot(&bytes).unwrap();
    assert_eq!(session.device(1), Some(MD_XBAND_KEYBOARD));
    assert_eq!(session.keyboard_capacity(1), 15);
}

#[test]
fn loaded_accessory_wins_over_launch_configuration_in_both_directions() {
    for (from, to, wanted) in [("menacer", "3", 260), ("3", "menacer", 257)] {
        let rom = idle();
        let mut settings = MdSettings::default();
        settings.select("md_pad_2", from).unwrap();
        let mut source = settings
            .load(&rom, Format::Auto, Box::new([]), &[], NonZeroU64::MIN)
            .unwrap();
        let mut audio = Sink {
            first: 0,
            frames: Vec::new(),
        };
        assert_eq!(
            source.run_frame(
                RUN,
                &mut FrameOutputs {
                    video: VideoOut::None,
                    audio: &mut audio,
                    effects: &mut Effects
                }
            ),
            RunOutcome::FrameDone
        );
        let bytes = source.save_slot("controller").unwrap();
        settings.select("md_pad_2", to).unwrap();
        let mut target = settings
            .load(&rom, Format::Auto, Box::new([]), &[], NonZeroU64::MIN)
            .unwrap();
        target.load_slot(&bytes).unwrap();
        assert_eq!(target.device(1), Some(wanted));
        target
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Gun {
                    port: 1,
                    secondary: false,
                    input: top_host_api::GunInput::default(),
                },
            })
            .unwrap();
        target.sample_pad(1, 1).unwrap();
    }
}

const PBC_BATTERY_ROM: &[u8] = &[
    0x3e, 8, 0x32, 0xfc, 0xff, // Enable Sega SRAM.
    0xdb, 0xdc, 0x2f, 0xe6, 3, 0x28, 0xf9, // Poll Up/Down, active low.
    0x32, 0x00, 0x80, 0x76, // Store the input in SRAM and halt.
];
const PBC_BATTERY_BOARD: top_core::cartridge::sms::Board = top_core::cartridge::sms::Board::sega(
    top_core::cartridge::sms::SegaWiring::Pages3,
    Some(top_core::cartridge::sms::SramSize::KiB8),
);

fn pbc_settings() -> MdSettings {
    MdSettings::for_pbc(top_core::PbcHost::Md1, false)
}

fn pbc_battery() -> NativeSession<Md> {
    pbc_settings()
        .load_pbc(
            top_core::PbcHost::Md1,
            false,
            top_core::PbcMedia::cartridge(PBC_BATTERY_ROM.into(), PBC_BATTERY_BOARD),
            NonZeroU64::MIN,
        )
        .unwrap()
}

#[test]
fn pbc_pad_swaps_live_and_a_port_movie_replays_the_swap() {
    let choose = |value: &str| HostEvent {
        at: None,
        kind: HostEventKind::Option {
            key: crate::PbcLaunch::PAD.into(),
            value: value.into(),
        },
    };
    let mut session = pbc_battery();
    assert_eq!(session.settings().value(crate::PbcLaunch::PAD), Some("sms"));
    assert!(!session.pbc_uses_md_pad());
    session.begin_port_movie().unwrap();
    session.push_event(choose("md3")).unwrap();
    assert!(session.pbc_uses_md_pad());
    assert_eq!(session.settings().value(crate::PbcLaunch::PAD), Some("md3"));
    assert_eq!(
        [0, 1].map(|port| PortSet::device(&session, port)),
        [Some(257); 2]
    );
    // The converter reads two pad kinds. Anything else changes nothing.
    assert!(PortSet::set_device(&mut session, 0, 513).is_err());
    assert!(session.push_event(choose("6")).is_err());
    assert!(session.pbc_uses_md_pad());
    let movie = session.finish_port_movie().unwrap();
    assert_eq!(
        movie
            .events
            .iter()
            .map(|change| (change.port, change.device))
            .collect::<Vec<_>>(),
        [(0, 257), (1, 257)]
    );

    let mut replay = pbc_battery();
    movie.restore_start(&mut replay).unwrap();
    assert!(!replay.pbc_uses_md_pad());
    for &change in &movie.events {
        replay.replay_port_change(change).unwrap();
    }
    assert!(replay.pbc_uses_md_pad());
    assert_eq!(replay.settings().value(crate::PbcLaunch::PAD), Some("md3"));

    // A state holds its pad: loading it into a machine launched with the
    // other pad plugs the saved one, and the option names it.
    session.begin_port_movie().unwrap();
    let saved = session.finish_port_movie().unwrap();
    let mut loaded = pbc_battery();
    assert_eq!(loaded.settings().value(crate::PbcLaunch::PAD), Some("sms"));
    saved.restore_start(&mut loaded).unwrap();
    assert!(loaded.pbc_uses_md_pad());
    assert_eq!(loaded.settings().value(crate::PbcLaunch::PAD), Some("md3"));
}

fn run_battery_field(
    session: &mut dyn CoreSession,
    phase: ExecutionPhase,
    buttons: u16,
) -> RunOutcome {
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Pad { port: 0, buttons },
        })
        .unwrap();
    session.run_frame(
        RunControl {
            video: true,
            audio: false,
            phase,
            ..RUN
        },
        &mut FrameOutputs {
            video: VideoOut::None,
            audio: &mut Sink {
                first: 0,
                frames: Vec::new(),
            },
            effects: &mut Effects,
        },
    )
}

fn write_battery(path: &std::path::Path, base: &[u8], write: &crate::SaveWrite) {
    // Native runtime sends the complete acknowledged baseline plus the
    // confirmed replacement pages as one file image.
    let mut image = base.to_vec();
    for page in write.pages() {
        image[page.offset..page.offset + page.bytes.len()].copy_from_slice(&page.bytes);
    }
    fs::write(path, image).unwrap();
}

#[test]
fn sms_and_pbc_share_battery_files_and_the_last_confirmed_write_wins() {
    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
    let dir = env::temp_dir().join(std::format!("top-pbc-battery-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let dir = Scratch(dir);
    let load_sms = |board, save| {
        crate::SmsSettings::new(board)
            .load(
                PBC_BATTERY_ROM.into(),
                Some(PBC_BATTERY_BOARD),
                save,
                NonZeroU64::MIN,
            )
            .unwrap()
    };
    let mut sms = load_sms(crate::SmsBoard::Sms2ExportNtsc, None);
    let gg = load_sms(crate::SmsBoard::GameGear3155378Ntsc, None);
    let mut pbc = pbc_battery();
    let key = sms.battery_ram().unwrap().key;
    assert_eq!(key, pbc.battery_ram().unwrap().key);
    assert_eq!(key.system, top_core::cartridge::sms::System::MasterSystem);
    let name = sms.battery_save_filename().unwrap();
    assert_eq!(pbc.battery_save_filename().as_deref(), Some(name.as_str()));
    assert_ne!(gg.battery_save_filename().as_deref(), Some(name.as_str()));
    let file = dir.0.join(name);
    assert_eq!(
        run_battery_field(&mut sms, ExecutionPhase::Retained, 1 << 4),
        RunOutcome::FrameDone
    );
    let write = sms.save_write().unwrap().clone();
    write_battery(&file, sms.persisted_save(), &write);
    assert!(sms.acknowledge_save(write.id(), crate::WriteAck::Complete));

    let initial = fs::read(&file).unwrap();
    assert_eq!(initial[0], 1);
    for bytes in [&initial[1..], &[0; 8193][..]] {
        assert_eq!(
            pbc.import_save(bytes),
            Err(top_core::EditError::Rejected(
                top_core::cartridge::CartError::SaveLength
            ))
        );
    }
    pbc.import_save(&initial).unwrap();
    assert_eq!(pbc.battery_ram().unwrap().bytes, initial);
    assert!(pbc.save_write().is_none());

    let mut concurrent = pbc_battery();
    concurrent.import_save(&initial).unwrap();
    assert_eq!(
        run_battery_field(&mut pbc, ExecutionPhase::Retained, 1 << 5),
        RunOutcome::FrameDone
    );
    let write = pbc.save_write().unwrap().clone();
    write_battery(&file, pbc.persisted_save(), &write);
    assert!(pbc.acknowledge_save(write.id(), crate::WriteAck::Complete));
    let after_pbc = fs::read(&file).unwrap();
    assert_eq!(after_pbc[0], 2);
    let mut sms_reopened = load_sms(
        crate::SmsBoard::Sms2ExportNtsc,
        Some(crate::SmsBatterySave {
            key,
            bytes: &after_pbc,
        }),
    );
    assert_eq!(sms_reopened.battery_ram().unwrap().bytes, after_pbc);
    assert!(sms_reopened.save_write().is_none());

    // Confirm from the same initial battery file in the other live session.
    assert_eq!(
        run_battery_field(
            &mut concurrent,
            ExecutionPhase::Retained,
            (1 << 4) | (1 << 5)
        ),
        RunOutcome::FrameDone
    );
    let latest = concurrent.save_write().unwrap().clone();
    write_battery(&file, concurrent.persisted_save(), &latest);
    assert!(concurrent.acknowledge_save(latest.id(), crate::WriteAck::Complete));
    assert_eq!(fs::read(&file).unwrap(), concurrent.persisted_save());
    assert_eq!(concurrent.persisted_save()[0], 3);
    assert_eq!(pbc.persisted_save()[0], 2);
}

#[test]
fn pbc_states_cards_and_prediction_do_not_publish_sram() {
    let mut source = pbc_battery();
    let initial = source.persisted_save().to_vec();
    assert_eq!(
        run_battery_field(&mut source, ExecutionPhase::Speculative, 1 << 4),
        RunOutcome::FrameDone
    );
    assert_eq!(source.battery_ram().unwrap().bytes[0], 1);
    assert!(source.save_write().is_none());
    let saved = source.save_slot("prediction").unwrap();

    let mut restored = pbc_battery();
    restored.load_slot(&saved).unwrap();
    assert_eq!(restored.battery_ram().unwrap().bytes[0], 1);
    assert_eq!(restored.persisted_save(), initial);
    assert!(restored.save_write().is_none());
    assert_eq!(
        run_battery_field(&mut restored, ExecutionPhase::Retained, 0),
        RunOutcome::FrameDone
    );
    assert!(restored.save_write().is_none());
    restored.undo_load().unwrap();
    assert_eq!(restored.battery_ram().unwrap().bytes, initial);
    assert!(restored.save_write().is_none());

    let mut card = pbc_settings()
        .load_pbc(
            top_core::PbcHost::Md1,
            false,
            top_core::PbcMedia::card(Box::new([0x76])),
            NonZeroU64::MIN,
        )
        .unwrap();
    assert!(card.battery_ram().is_none());
    assert!(card.battery_save_filename().is_none());
    assert!(card.import_save(&[]).is_err());
    assert_eq!(
        run_battery_field(&mut card, ExecutionPhase::Retained, 0),
        RunOutcome::FrameDone
    );
    assert!(card.save_write().is_none());
}

#[test]
fn same_payload_sms_and_gg_states_are_incompatible_with_pbc() {
    #[derive(Default)]
    struct Image(Vec<u8>);
    impl StateSink for Image {
        fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
            self.0.extend_from_slice(bytes);
            Ok(())
        }
    }

    let save = |session: &mut dyn CoreSession, ctx| {
        let mut image = Image::default();
        session.save_state(ctx, &mut image).unwrap();
        image.0
    };
    let mut pbc = pbc_battery();
    assert_eq!(
        run_battery_field(&mut pbc, ExecutionPhase::Retained, 1 << 4),
        RunOutcome::FrameDone
    );
    for board in [
        crate::SmsBoard::Sms2ExportNtsc,
        crate::SmsBoard::GameGear3155378Ntsc,
    ] {
        let mut other = crate::SmsSettings::new(board)
            .load(
                PBC_BATTERY_ROM.into(),
                Some(PBC_BATTERY_BOARD),
                None,
                NonZeroU64::MIN,
            )
            .unwrap();
        for ctx in [StateContext::File, StateContext::SameBinary] {
            let from_pbc = save(&mut pbc, ctx);
            let from_other = save(&mut other, ctx);
            assert_eq!(
                pbc.load_state(ctx, StateSource::Bytes(&from_other)),
                Err(StateError::Incompatible)
            );
            assert_eq!(
                other.load_state(ctx, StateSource::Bytes(&from_pbc)),
                Err(StateError::Incompatible)
            );
            assert_eq!(save(&mut pbc, ctx), from_pbc);
            assert_eq!(save(&mut other, ctx), from_other);
        }
    }
}

#[test]
fn pbc_preserves_selections_from_native_settings() {
    let mut settings = MdSettings::default();
    settings.select("md_region", "europe").unwrap();
    let choices = [
        ("md_psg_volume", "150"),
        ("md_mix_profile", "custom"),
        ("md_aperture", "aperture"),
    ];
    for (key, value) in choices {
        settings.select(key, value).unwrap();
    }
    let session = settings
        .load_pbc(
            top_core::PbcHost::Md2,
            false,
            top_core::PbcMedia::card(Box::new([0x76])),
            NonZeroU64::MIN,
        )
        .unwrap();
    assert!(session.is_pal());
    for (key, value) in choices {
        assert_eq!(session.settings().value(key), Some(value));
    }
    assert_eq!(session.settings().value("md_region"), Some("pal"));
    assert_eq!(session.settings().audio_mix().psg_percent, 150);
    assert_eq!(session.settings().value("HACK-0012"), None);
}

#[test]
fn pbc_save_import_during_partial_field_is_not_a_battery_write() {
    use top_host_api::{Probe as _, Rule, RuleSelector};

    let mut session = pbc_battery();
    let rule = session
        .set_rule(Rule {
            source: crate::Z80,
            selector: RuleSelector::Instruction { pc: 5 },
        })
        .unwrap();
    assert!(matches!(
        run_battery_field(&mut session, ExecutionPhase::Retained, 0),
        RunOutcome::Stopped(_)
    ));
    assert!(session.staging.partial.is_some());
    session.import_save(&[0x4a; 8192]).unwrap();
    session.clear_rule(rule).unwrap();
    assert_eq!(
        run_battery_field(&mut session, ExecutionPhase::Retained, 0),
        RunOutcome::FrameDone
    );
    assert_eq!(session.battery_ram().unwrap().bytes, [0x4a; 8192]);
    assert!(session.save_write().is_none());
}

#[test]
fn pbc_mode4_needs_no_registered_hack() {
    let mut settings = pbc_settings();
    let rom = [0x3e, 4, 0xd3, 0xbf, 0x3e, 0x80, 0xd3, 0xbf, 0x76];
    assert_eq!(settings.value("HACK-0012"), None);
    assert_eq!(settings.value("HACK-0013"), None);
    assert_eq!(MdSettings::default().value("HACK-0013"), Some("off"));
    for strict in ["off", "on"] {
        settings.select("md_strict_video", strict).unwrap();
        let mut session = settings
            .load_pbc(
                top_core::PbcHost::Md1,
                false,
                top_core::PbcMedia::card(Box::new(rom)),
                NonZeroU64::MIN,
            )
            .unwrap();
        assert!(
            !session
                .integrity()
                .hacks
                .iter()
                .any(|key| key == "HACK-0012")
        );
        assert_eq!(
            run_battery_field(&mut session, ExecutionPhase::Retained, 0),
            RunOutcome::FrameDone
        );
        assert_eq!(session.fired_video_hacks(), 0);
    }
}

mod svp_clock_tests {
    use super::*;
    use crate::SVP_CLOCK_KEY;

    fn session(value: &str, strict: bool, id: u64) -> NativeSession<Md> {
        let mut rom = idle();
        rom[0x1c8..0x1ca].copy_from_slice(b"SV");
        let mut irom = [0; 2048];
        irom[2..6].copy_from_slice(&[0x4c, 0, 0xfc, 0]);
        irom[0x7f8..0x7fa].copy_from_slice(&0xfc00_u16.to_be_bytes());
        let mut settings = MdSettings::default();
        settings.select(SVP_CLOCK_KEY, value).unwrap();
        settings
            .select("md_strict_video", if strict { "on" } else { "off" })
            .unwrap();
        settings
            .load(
                &rom,
                Format::Auto,
                Box::new([]),
                &irom,
                NonZeroU64::new(id).unwrap(),
            )
            .unwrap()
    }

    fn hash(session: &mut NativeSession<Md>) -> u64 {
        let (mut scratch, mut cache) = session.system.hash_tools();
        session.system.state_hash(&mut scratch, &mut cache).unwrap()
    }

    #[test]
    fn ordinary_cartridges_exclude_svp_from_session_schema_and_integrity() {
        let rom = idle();
        let mut settings = MdSettings::default();
        // Pre-load catalogs retain the host registration and preference.
        settings.select(SVP_CLOCK_KEY, "4").unwrap();
        for direct in [false, true] {
            let mut active = if direct {
                NativeSession::new(load(&rom, false, 2))
            } else {
                settings
                    .load(&rom, Format::Auto, Box::new([]), &[], NonZeroU64::MIN)
                    .unwrap()
            };
            assert!(
                !active
                    .options()
                    .schema()
                    .iter()
                    .any(|option| option.key == SVP_CLOCK_KEY)
            );
            assert!(
                !active
                    .integrity()
                    .options
                    .iter()
                    .any(|(key, _)| key == SVP_CLOCK_KEY)
            );
            assert_eq!(active.settings().value(SVP_CLOCK_KEY), None);
            assert_eq!(
                active.push_event(HostEvent {
                    at: None,
                    kind: HostEventKind::Option {
                        key: SVP_CLOCK_KEY.into(),
                        value: "2".into(),
                    }
                }),
                Err(EventError::Unsupported)
            );
            // Removing the option must keep the remaining value vectors aligned.
            assert_eq!(active.options().value("md_pad_1"), Some("3"));
            assert_eq!(active.options().value(DAC_PROFILE_KEY), Some("measured/1"));
        }
    }

    #[test]
    fn settings_integrity_and_strict_hardware_clock() {
        let settings = MdSettings::default();
        assert_eq!(settings.value(SVP_CLOCK_KEY), Some("1"));
        let definition = settings
            .schema()
            .iter()
            .find(|def| def.key == SVP_CLOCK_KEY)
            .unwrap();
        assert!(!definition.allowed_in_integrity_mode());
        assert_eq!(
            definition
                .values
                .iter()
                .map(|value| value.key.as_str())
                .collect::<Vec<_>>(),
            ["1", "1.5", "2", "3", "4"]
        );
        for value in ["1", "1.5", "2", "3", "4"] {
            let mut active = session(value, false, 1);
            assert_eq!(active.settings().value(SVP_CLOCK_KEY), Some(value));
            assert!(
                active
                    .options()
                    .schema()
                    .iter()
                    .any(|option| option.key == SVP_CLOCK_KEY)
            );
            assert_eq!(
                active
                    .integrity()
                    .hacks
                    .iter()
                    .any(|key| key == SVP_CLOCK_KEY),
                value != "1"
            );
            assert_eq!(active.set_integrity_mode(true).is_ok(), value == "1");
            assert_eq!(active.integrity_mode(), value == "1");
            let mut strict = session(value, true, 2);
            assert_eq!(
                strict
                    .integrity()
                    .options
                    .iter()
                    .find(|(key, _)| key == SVP_CLOCK_KEY)
                    .unwrap()
                    .1,
                "1"
            );
            strict.set_integrity_mode(true).unwrap();
        }
    }

    #[test]
    fn rewind_replay_and_native_run_ahead_retain_each_clock() {
        for value in ["1", "1.5", "2", "3", "4"] {
            let (mut ahead, mut straight) = (session(value, false, 1), session(value, false, 2));
            ahead.defer_video(None);
            straight.defer_video(None);
            assert!(ahead.enable_rewind(8 * 1024 * 1024));
            ahead.capture_rewind().unwrap().unwrap();
            let mut journal = crate::EffectJournal::default();
            let mut audio = Sink {
                first: 0,
                frames: Vec::new(),
            };
            let ctl = RunControl {
                audio: false,
                ..RUN
            };
            for index in 0..2 {
                assert_eq!(
                    ahead.run_native_field(
                        core::num::NonZeroU8::new(1),
                        &mut journal,
                        index,
                        ctl,
                        &mut FrameOutputs {
                            video: VideoOut::None,
                            audio: &mut audio,
                            effects: &mut Effects
                        }
                    ),
                    RunOutcome::FrameDone
                );
                assert!(ahead.predicted_video().is_some());
                assert_eq!(
                    straight.run_frame(
                        ctl,
                        &mut FrameOutputs {
                            video: VideoOut::None,
                            audio: &mut audio,
                            effects: &mut Effects,
                        }
                    ),
                    RunOutcome::FrameDone
                );
                assert_eq!(hash(&mut ahead), hash(&mut straight));
                ahead.capture_rewind().unwrap().unwrap();
            }
            let expected = hash(&mut ahead);
            ahead.rewind(1).unwrap();
            assert_eq!(
                ahead.run_frame(
                    RunControl {
                        phase: ExecutionPhase::Replay,
                        ..ctl
                    },
                    &mut FrameOutputs {
                        video: VideoOut::None,
                        audio: &mut audio,
                        effects: &mut Effects
                    }
                ),
                RunOutcome::FrameDone
            );
            assert_eq!(hash(&mut ahead), expected);
            assert_eq!(ahead.settings().value(SVP_CLOCK_KEY), Some(value));
            assert_eq!(ahead.fired_video_hacks() & (1 << 20) != 0, value != "1");
        }
    }
}

mod m68k_clock_tests {
    use super::*;
    use crate::{IntegrityClaim, MD_M68K_CLOCK_KEY};
    use alloc::string::String;
    use top_host_api::{DebugError, EnhancementClass};

    /// ADDQ.W #1,$FF0000 / BRA.S: the count shows how far the 68000 ran.
    fn counter() -> Vec<u8> {
        let mut rom = idle();
        rom[0x200..0x208].copy_from_slice(&[0x52, 0x79, 0x00, 0xff, 0, 0, 0x60, 0xf8]);
        rom
    }

    fn session(value: &str, strict: bool, id: u64) -> NativeSession<Md> {
        let mut settings = MdSettings::default();
        settings.select(MD_M68K_CLOCK_KEY, value).unwrap();
        settings
            .select("md_strict_video", if strict { "on" } else { "off" })
            .unwrap();
        settings
            .load(
                &counter(),
                Format::Auto,
                Box::new([]),
                &[],
                NonZeroU64::new(id).unwrap(),
            )
            .unwrap()
    }

    fn hash(session: &mut NativeSession<Md>) -> u64 {
        let (mut scratch, mut cache) = session.system.hash_tools();
        session.system.state_hash(&mut scratch, &mut cache).unwrap()
    }

    fn reported(session: &NativeSession<Md>) -> String {
        let options = session.integrity().options;
        let (_, value) = options
            .into_iter()
            .find(|(key, _)| key == MD_M68K_CLOCK_KEY)
            .unwrap();
        value
    }

    #[test]
    fn the_option_is_machine_altering_and_applies_at_the_next_load() {
        let settings = MdSettings::default();
        assert_eq!(settings.value(MD_M68K_CLOCK_KEY), Some("100"));
        let definition = settings
            .schema()
            .iter()
            .find(|def| def.key == MD_M68K_CLOCK_KEY)
            .unwrap();
        assert_eq!(definition.default, "100");
        assert_eq!(
            definition.enhancement,
            Some(EnhancementClass::MachineAltering)
        );
        assert!(!definition.allowed_in_integrity_mode());
        assert!(definition.takes_effect_on_load);
        let keys: Vec<_> = definition.values.iter().map(|v| v.key.as_str()).collect();
        assert_eq!(keys, ["100", "150", "200"]);
        for value in keys {
            let active = session(value, false, 1);
            assert_eq!(active.settings().value(MD_M68K_CLOCK_KEY), Some(value));
            assert_eq!(reported(&active), value);
            assert_eq!(
                active
                    .integrity()
                    .enhancements
                    .contains(&EnhancementClass::MachineAltering),
                value != "100"
            );
        }
        // A converter session has no 68000 program to speed up.
        assert_eq!(
            MdSettings::for_pbc(top_core::PbcHost::Md1, false).value(MD_M68K_CLOCK_KEY),
            None
        );
    }

    #[test]
    fn every_claim_and_integrity_mode_refuse_an_overclocked_machine() {
        let claims = [
            IntegrityClaim::Hardcore,
            IntegrityClaim::Ranked,
            IntegrityClaim::Verify,
        ];
        for value in ["150", "200"] {
            for claim in claims {
                let mut active = session(value, false, 1);
                assert!(matches!(
                    active.enter_integrity_claim(claim),
                    Err(DebugError::IntegrityOption(text)) if text.contains("68000")
                ));
                assert_eq!(active.active_integrity_claim(), None);
            }
            let mut active = session(value, false, 1);
            assert!(matches!(
                active.set_integrity_mode(true),
                Err(DebugError::IntegrityOption(text)) if text.contains("68000")
            ));
            assert!(!active.integrity_mode());

            // Strict video runs the hardware clock, so nothing is altered.
            let mut strict = session(value, true, 2);
            assert_eq!(reported(&strict), "100");
            assert!(strict.integrity().enhancements.is_empty());
            strict.set_integrity_mode(true).unwrap();
        }
        let mut stock = session("100", false, 3);
        stock.set_integrity_mode(true).unwrap();
        assert!(stock.integrity_mode());
        assert!(
            stock
                .push_event(HostEvent {
                    at: None,
                    kind: HostEventKind::Option {
                        key: MD_M68K_CLOCK_KEY.into(),
                        value: "200".into(),
                    }
                })
                .is_err()
        );
    }

    #[test]
    fn rewind_replay_and_run_ahead_keep_the_rate_and_its_remainder() {
        let mut counts = Vec::new();
        for value in ["100", "150", "200"] {
            let (mut ahead, mut straight) = (session(value, false, 1), session(value, false, 2));
            ahead.defer_video(None);
            straight.defer_video(None);
            assert!(ahead.enable_rewind(8 * 1024 * 1024));
            ahead.capture_rewind().unwrap().unwrap();
            let mut journal = crate::EffectJournal::default();
            let mut audio = Sink {
                first: 0,
                frames: Vec::new(),
            };
            let ctl = RunControl {
                audio: false,
                ..RUN
            };
            for index in 0..2 {
                let mut outputs = FrameOutputs {
                    video: VideoOut::None,
                    audio: &mut audio,
                    effects: &mut Effects,
                };
                assert_eq!(
                    ahead.run_native_field(
                        core::num::NonZeroU8::new(1),
                        &mut journal,
                        index,
                        ctl,
                        &mut outputs
                    ),
                    RunOutcome::FrameDone
                );
                assert_eq!(straight.run_frame(ctl, &mut outputs), RunOutcome::FrameDone);
                assert_eq!(hash(&mut ahead), hash(&mut straight));
                ahead.capture_rewind().unwrap().unwrap();
            }
            let expected = hash(&mut ahead);
            ahead.rewind(1).unwrap();
            assert_eq!(
                ahead.run_frame(
                    RunControl {
                        phase: ExecutionPhase::Replay,
                        ..ctl
                    },
                    &mut FrameOutputs {
                        video: VideoOut::None,
                        audio: &mut audio,
                        effects: &mut Effects,
                    }
                ),
                RunOutcome::FrameDone
            );
            assert_eq!(hash(&mut ahead), expected);
            let ram = ahead.system.work_ram();
            counts.push(u32::from(u16::from_be_bytes([ram[0], ram[1]])));
        }
        // Refresh waits keep their length, so the gain is a little smaller.
        assert!(counts[1] * 100 > counts[0] * 140 && counts[1] * 100 <= counts[0] * 151);
        assert!(counts[2] * 100 > counts[0] * 180 && counts[2] * 100 <= counts[0] * 201);
    }
}

#[test]
fn svp_probe_observes_live_latches_without_port_effects() {
    use top_host_api::MdProbeExt;

    let mut rom = idle();
    rom[0x1c8..0x1ca].copy_from_slice(b"SV");
    rom[0x1ce..0x1d0].copy_from_slice(&0x0400_u16.to_be_bytes());
    fixture::emit(
        &mut rom,
        &[
            0x0810, 2, 0x0820, 0xfffd, 0x0037, // X=2, Y=-3, A=P
            0x0850, 0x1234, 0x08b0, 0xabcd, // push and post a mailbox message
            0x08e0, 3, 0x08e0, 0x0818, 0x00c0, // configure PM4 writes
            0x08c0, 0xcafe, 0x1942, // write DRAM[3], r1=$42
            0x4c00, 0x0411, // stay in the branch
        ],
    );
    let mut session = MdSettings::default()
        .load(&rom, Format::Auto, Box::default(), &[], NonZeroU64::MIN)
        .unwrap();
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    assert_eq!(
        session.run_frame(
            RUN,
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: &mut audio,
                effects: &mut Effects,
            }
        ),
        RunOutcome::FrameDone
    );
    let cut = session.cut();
    let probe: &dyn Probe = &session;
    assert_eq!(probe.cpus().last(), Some(&top_host_api::MD_SSP1601));
    let view = probe.md_ext().unwrap().md_svp().unwrap();
    assert_eq!(view.cut, cut);
    let r = view.registers;
    assert_eq!((r.x, r.y, r.a, r.p), (2, 0xfffd, 0xffff_fff4, 0xffff_fff4));
    assert_eq!((r.depth, r.stack[0], r.pointers[1]), (1, 0x1234, 0x42));
    assert_eq!((r.xst, r.status & 1), (0xabcd, 1));
    assert_eq!(r.reads[4], (0xe8, 0x0800));
    assert_eq!(r.writes[4], (0x18_0004, 0x0800));
    assert_eq!(&view.dram[6..8], &[0xca, 0xfe]);
    assert_eq!(
        (view.iram.len(), view.data.len(), view.dram.len()),
        (2048, 1024, 131_072)
    );
    assert_eq!(view.program_word(0x03fa), Some(0x0860));
    assert_eq!(view.program_word(0x0400), Some(0x0810));
    assert_eq!(view.program_word(0x0413), None);
    assert_eq!(view.program_word(0xfc00), None);
    assert!(view.irom.is_none());
    assert_eq!(session.md_svp().unwrap().registers, r);
    assert_eq!(session.cut(), cut);
}

#[test]
fn svp_probe_checks_attachment_integrity_and_program_overlays() {
    use top_host_api::MdProbeExt;

    let mut plain = NativeSession::new(load(&idle(), false, 1));
    assert!(matches!(plain.md_svp(), Err(DebugError::Unsupported)));
    assert_eq!(plain.set_rule(svp_break(0)), Err(DebugError::Unsupported));
    assert_eq!(plain.step(SVP_STEP), Err(DebugError::Unsupported));
    let mut rom = idle();
    rom.resize(0x20_000, 0);
    rom[0x1c8..0x1ca].copy_from_slice(b"SV");
    rom[0x1f7fe..0x1f802].copy_from_slice(&[0x08, 0x10, 0xaa, 0xbb]);
    let mut irom = [0; 2048];
    irom[..2].copy_from_slice(&[0x12, 0x34]);
    irom[2046..].copy_from_slice(&[0x00, 0x65]);
    let mut session = MdSettings::default()
        .load(&rom, Format::Auto, Box::default(), &irom, NonZeroU64::MIN)
        .unwrap();
    let view = session.md_svp().unwrap();
    assert_eq!(&view.cart[0x1f800..0x1f802], &[0xaa, 0xbb]);
    assert_eq!(view.program_word(0xffff), Some(0x0065));
    let row = top_probe::listing::ssp1601::listing(0xfbff, 1, |pc| view.program_word(pc))
        .next()
        .unwrap();
    assert_eq!(row.instruction, "ldi x,#$1234");
    session.set_integrity_mode(true).unwrap();
    assert!(matches!(session.md_svp(), Err(DebugError::Refused)));
    assert_eq!(session.step(SVP_STEP), Err(DebugError::Refused));
    assert_eq!(session.set_rule(svp_break(0)), Err(DebugError::Refused));
}

#[test]
fn svp_probe_uses_the_cartridge_slot_with_mega_cd_attached() {
    use top_core::{CdBios, CdBiosStatus, CdModel, CdRegion};
    use top_host_api::MdProbeExt;

    let mut rom = idle();
    for attached in [false, true] {
        if attached {
            rom = svp_program();
            // After the first DSP stop, replace and restore the host word.
            rom.truncate(0x809 * 2);
            for value in [0x1234, 0x55aa] {
                fixture::emit(
                    &mut rom,
                    &[0x08e0, 4, 0x08e0, 0x0818, 0x00c0, 0x08c0, value],
                );
            }
            fixture::emit(&mut rom, &[0x4c00, 0x817]);
            // The main 68000 writes a different DRAM word through a mirror.
            rom[0x200..0x20c]
                .copy_from_slice(&[0x33, 0xfc, 0x55, 0xaa, 0, 0x32, 0, 8, 0x4e, 0x72, 0x27, 0]);
        }
        let load = || {
            MdSettings::default()
                .load_mode1(crate::Mode1Content {
                    bytes: &rom,
                    format: Format::Auto,
                    tmss: Box::default(),
                    irom: &[],
                    bios: CdBios::new(
                        vec![0; top_core::CD_BIOS_LEN].into(),
                        CdRegion::Usa,
                        CdModel::Model1,
                        CdBiosStatus::Candidate,
                    )
                    .unwrap(),
                    toc: top_core::CdToc::try_new(
                        Box::new([top_core::CdTrack {
                            start: 0,
                            index_one: 150,
                            data: true,
                        }]),
                        151,
                    )
                    .unwrap()
                    .with_fingerprint([7; 32]),
                    instance: NonZeroU64::MIN,
                    save: None,
                })
                .unwrap()
        };
        let mut session = load();
        if attached {
            assert_eq!(session.md_svp().unwrap().cut, session.cut());
            let mut plain = load();
            svp_resume(&mut session, &mut plain);
            assert!(plain.digests().is_some());
            assert_eq!(session.digests(), plain.digests());
            assert_eq!(session.state_hash().unwrap(), plain.state_hash().unwrap());
            svp_mixed_mode1(&mut load());
            svp_excluded_writer(&mut load(), true);
            let mut md = MdSettings::default()
                .load(&rom, Format::Auto, Box::default(), &[], NonZeroU64::MIN)
                .unwrap();
            svp_excluded_writer(&mut md, false);
        } else {
            assert_eq!(session.set_rule(svp_break(0)), Err(DebugError::Unsupported));
            assert_eq!(session.step(SVP_STEP), Err(DebugError::Unsupported));
            assert!(matches!(session.md_svp(), Err(DebugError::Unsupported)));
        }
    }
}

fn svp_excluded_writer(session: &mut dyn CoreSession, cd: bool) {
    use top_core::observe::svp::DRAM;
    use top_host_api::{
        CdlConfig, CdlFlags, TraceCpuMask,
        evidence::{EvidenceBacking, ProducerId},
    };
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    let probe = session.probe().unwrap();
    probe
        .set_cdl_logging(Some(CdlConfig {
            cpus: TraceCpuMask::M68K,
        }))
        .unwrap();
    for (pc, current) in [(0x809, true), (0x817, false)] {
        let id = session.probe().unwrap().set_rule(svp_break(pc)).unwrap();
        assert!(matches!(
            svp_run(session, &mut audio),
            RunOutcome::Stopped(_)
        ));
        let probe = session.probe().unwrap();
        probe.clear_rule(id).unwrap();
        let md = probe.md_ext().unwrap();
        assert_eq!(&md.md_svp().unwrap().dram[8..10], &[0x55, 0xaa]);
        let mut flags = [CdlFlags::NONE; 2];
        md.md_cartridge_cdl(DRAM, Some(ProducerId(7)), 8, &mut flags)
            .unwrap();
        assert_eq!(flags, [CdlFlags::NONE; 2]);
        let view = probe.physical_evidence().unwrap().read().unwrap();
        assert!(
            view.records()
                .iter()
                .all(|row| row.part.event.producer == ProducerId(1))
        );
        let at = view.records().iter().position(|row| matches!(row.backing, EvidenceBacking::Physical(span) if span.store == DRAM && span.start == 8)).unwrap();
        let origin = if cd {
            probe.physical_evidence().unwrap().freeze().unwrap().origins[at]
        } else {
            md.md_edge_cut().unwrap().origins[at]
        };
        assert_eq!(origin.generation.is_some(), current);
    }
}

fn svp_mixed_mode1(session: &mut dyn CoreSession) {
    use top_core::observe::svp::DRAM;
    use top_host_api::{CdlConfig, CdlFlags, MD_SSP1601, TraceConfig, evidence::ProducerId};

    let probe = session.probe().unwrap();
    let cpus = probe.trace_cpus();
    probe
        .md_ext_mut()
        .unwrap()
        .md_start_edges(CdlConfig { cpus })
        .unwrap();
    probe
        .set_trace_logging(Some(TraceConfig::for_cpus(cpus)))
        .unwrap();
    probe.set_rule(svp_break(0x809)).unwrap();
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    assert!(matches!(
        svp_run(session, &mut audio),
        RunOutcome::Stopped(_)
    ));
    let probe = session.probe().unwrap();
    let entries = probe.trace_log().unwrap().entries;
    assert!(
        entries
            .windows(2)
            .all(|pair| pair[0].cut.edge <= pair[1].cut.edge)
    );
    for source in [crate::M68K, MD_SSP1601.source] {
        assert!(entries.iter().any(|e| e.source == source));
    }
    let md = probe.md_ext().unwrap();
    for (producer, offset) in [(1, 8), (7, 6)] {
        let mut flags = [CdlFlags::NONE; 2];
        md.md_cartridge_cdl(DRAM, Some(ProducerId(producer)), offset, &mut flags)
            .unwrap();
        assert_eq!(flags, [CdlFlags::DATA_WRITE; 2]);
    }
    assert_eq!(&md.md_svp().unwrap().dram[6..10], &[0xca, 0xfe, 0x55, 0xaa]);
    let cut = probe.physical_evidence().unwrap().freeze().unwrap();
    assert_eq!(cut.view.dropped, 0);
    // Edge replay must leave DSP words in the same physical journal.
    let edges = md.md_edge_cut().unwrap();
    assert_eq!(edges.expansion_revision, Some(cut.mapping_revision));
    assert_eq!(edges.view.records(), cut.view.records());
    assert_eq!(edges.origins, cut.origins);
    // Three CPUs, CDC DMA, the stamp ASIC and the cartridge DSP coexist.
    let producers = cut.view.producers();
    assert_eq!(producers.len(), 6);
    assert_eq!(producers[5].source, Some(MD_SSP1601.source));
    for id in [ProducerId(4), ProducerId(5)] {
        assert!(
            cut.view.planes().iter().any(|plane| {
                plane.producer == id && plane.store == top_core::observe::mcd::WORD
            })
        );
    }
    // A write to the same offset in SVP DRAM cannot claim a Word RAM lane.
    assert_eq!(
        md.md_word_writers(crate::WORD_RAM_SPACE, 8).unwrap(),
        [None; 2]
    );
}

const SVP_STEP: top_host_api::StepUnit = top_host_api::StepUnit::Instruction {
    master: top_host_api::MD_SSP1601.source,
};

fn svp_break(pc: u32) -> top_host_api::Rule {
    top_host_api::Rule {
        source: top_host_api::MD_SSP1601.source,
        selector: top_host_api::RuleSelector::Instruction { pc },
    }
}

fn svp_program() -> Vec<u8> {
    let mut rom = idle();
    rom[0x1c8..0x1ca].copy_from_slice(b"SV");
    rom[0x1ce..0x1d0].copy_from_slice(&0x0400_u16.to_be_bytes());
    // NOPs until a field prefix with both pixels and samples exists.
    rom.resize(0x1000, 0);
    fixture::emit(
        &mut rom,
        &[
            0x0810, 0x4321, 0x08e0, 3, 0x08e0, 0x0818, 0x00c0, 0x08c0,
            0xcafe, // PM4 writes DRAM[3]
            0x4c00, 0x0809,
        ],
    );
    rom
}

fn svp_resume(debug: &mut dyn CoreSession, plain: &mut dyn CoreSession) {
    use top_host_api::{MD_SSP1601, StopDetail};
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    let probe = debug.probe().unwrap();
    assert!(probe.cpus().contains(&MD_SSP1601));
    svp_capture(probe);
    assert_eq!(
        probe.set_rule(svp_break(0x1_0000)),
        Err(DebugError::InvalidTarget)
    );
    let id = probe.set_rule(svp_break(0x0800)).unwrap();
    let RunOutcome::Stopped(first) = svp_run(debug, &mut audio) else {
        panic!("missing DSP stop")
    };
    assert!(first.cut.edge > 30_000 && !first.field_finalized);
    assert_eq!(first.stops.len(), 1);
    let hit = &first.stops[0];
    assert_eq!(
        (hit.source, hit.at, hit.rule_id),
        (MD_SSP1601.source, first.cut, id)
    );
    assert!(hit.pending);
    assert_eq!(
        hit.location.as_ref().unwrap().bytes,
        [0x08, 0x10, 0x43, 0x21]
    );
    let probe = debug.probe().unwrap();
    assert_eq!(probe.md_ext().unwrap().md_svp().unwrap().registers.x, 0);
    // A newly installed rule at the same cut is still eligible. The first
    // rule's one-use waiver must survive this zero-length stop.
    let before = probe.trace_log().unwrap();
    assert_eq!(before.entries.len(), 0x400);
    assert_eq!(before.entries[0].instruction_bytes(), &[0, 0]);
    assert!(
        before
            .entries
            .iter()
            .all(|e| e.source == MD_SSP1601.source && e.cut.edge < first.cut.edge)
    );
    let rows = probe
        .physical_evidence()
        .unwrap()
        .read()
        .unwrap()
        .records()
        .to_vec();
    assert!(rows.iter().all(|r| r.part.event.at.edge < first.cut.edge));
    let second = probe.set_rule(svp_break(0x0800)).unwrap();
    let RunOutcome::Stopped(again) = svp_run(debug, &mut audio) else {
        panic!()
    };
    assert_eq!(again.cut, first.cut);
    assert_eq!(again.stops.len(), 1);
    assert_eq!(again.stops[0].rule_id, second);
    let probe = debug.probe().unwrap();
    assert_eq!(probe.trace_log().unwrap(), before);
    assert_eq!(
        probe.physical_evidence().unwrap().read().unwrap().records(),
        rows
    );
    let step = probe.step(SVP_STEP).unwrap();
    let RunOutcome::Stopped(done) = svp_run(debug, &mut audio) else {
        panic!()
    };
    assert_eq!(done.stops.len(), 1);
    let hit = &done.stops[0];
    assert_eq!(
        (hit.rule_id, &hit.detail),
        (step, &StopDetail::Step(SVP_STEP))
    );
    assert!(!done.step_pending && !hit.pending);
    assert_eq!(done.cut.edge, hit.at.edge + 1);
    let probe = debug.probe().unwrap();
    let r = probe.md_ext().unwrap().md_svp().unwrap().registers;
    assert_eq!((r.pc, r.x, r.pipeline), (0x0802, 0x4321, "boundary"));
    let trace = probe.trace_log().unwrap();
    assert_eq!(trace.entries.len(), 0x401);
    let entry = trace.entries.last().unwrap();
    assert_eq!((entry.pc, entry.cut), (0x800, first.cut));
    assert_eq!(entry.instruction_bytes(), &[0x08, 0x10, 0x43, 0x21]);
    let view = probe.physical_evidence().unwrap().read().unwrap();
    assert_eq!(view.records().len(), rows.len() + 4);
    assert_eq!(&view.records()[..rows.len()], rows);
    assert!(
        view.records()
            .iter()
            .all(|r| r.part.event.at.edge < done.cut.edge)
    );
    probe.clear_rule(id).unwrap();
    svp_resume_write(debug, plain, audio, second);
}

fn svp_resume_write(
    debug: &mut dyn CoreSession,
    plain: &mut dyn CoreSession,
    mut audio: Sink,
    second: top_host_api::RuleId,
) {
    let mut expected = Sink {
        first: 0,
        frames: Vec::new(),
    };
    let probe = debug.probe().unwrap();
    let last = probe.replace_rule(second, svp_break(0x0807)).unwrap();
    let RunOutcome::Stopped(write) = svp_run(debug, &mut audio) else {
        panic!()
    };
    assert_eq!(write.stops[0].rule_id, last);
    let probe = debug.probe().unwrap();
    assert_eq!(
        &probe.md_ext().unwrap().md_svp().unwrap().dram[6..8],
        &[0, 0]
    );
    let mut flags = [top_host_api::CdlFlags::NONE; 2];
    let dram = top_core::observe::svp::DRAM;
    probe
        .md_ext()
        .unwrap()
        .md_cartridge_cdl(dram, None, 6, &mut flags)
        .unwrap();
    assert_eq!(flags, [top_host_api::CdlFlags::NONE; 2]);
    probe.clear_rule(last).unwrap();
    assert!(!probe.armed());
    assert_eq!(svp_run(debug, &mut audio), RunOutcome::FrameDone);
    assert_eq!(svp_run(plain, &mut expected), RunOutcome::FrameDone);
    assert!(!expected.frames.is_empty());
    assert_eq!(audio.frames, expected.frames);
    let a = debug.probe().unwrap().md_ext().unwrap().md_svp().unwrap();
    let b = plain.probe().unwrap().md_ext().unwrap().md_svp().unwrap();
    assert_eq!(&a.dram[6..8], &[0xca, 0xfe]);
    assert_eq!((a.cut, a.registers), (b.cut, b.registers));
    assert!(a.data == b.data && a.iram == b.iram && a.dram == b.dram);
    let probe = debug.probe().unwrap();
    probe
        .md_ext()
        .unwrap()
        .md_cartridge_cdl(dram, None, 6, &mut flags)
        .unwrap();
    assert_eq!(flags, [top_host_api::CdlFlags::DATA_WRITE; 2]);
    assert!(probe.trace_log().unwrap().total_recorded > 0x410);
}

#[test]
fn svp_stops_steps_and_clear_preserve_the_entire_md_field() {
    let rom = svp_program();
    let load = || {
        MdSettings::default()
            .load(&rom, Format::Auto, Box::default(), &[], NonZeroU64::MIN)
            .unwrap()
    };
    let mut debug = load();
    let mut plain = load();
    assert!(debug.enable_rewind(8 * 1024 * 1024));
    debug.capture_rewind().unwrap().unwrap();
    svp_resume(&mut debug, &mut plain);
    assert!(plain.digests().is_some());
    assert_eq!(debug.digests(), plain.digests());
    let state = |md: &mut System<Md>| {
        let (mut scratch, mut cache) = md.hash_tools();
        let hash = md.state_hash(&mut scratch, &mut cache).unwrap();
        let mut bytes = vec![0; md.positional_len()];
        md.encode(&mut bytes, &mut scratch).unwrap();
        (hash, bytes)
    };
    let (actual_hash, actual) = state(&mut debug.system);
    let (expected_hash, expected) = state(&mut plain.system);
    assert_eq!(actual_hash, expected_hash);
    assert_eq!(actual.len(), expected.len());
    assert_eq!(
        actual.iter().zip(&expected).position(|(a, b)| a != b),
        None,
        "first differing MD/SVP byte"
    );

    // Replay the whole field without stops on a new timeline. Sequence
    // numbers and context epochs advance, but the executed prefix is exact.
    let samples = |session: &NativeSession<Md>| {
        let trace = session.trace_log().unwrap();
        let instructions = trace
            .entries
            .iter()
            .map(|entry| (entry.cut, entry.pc, entry.len, entry.bytes))
            .collect::<Vec<_>>();
        let view = session.physical_evidence().unwrap().read().unwrap();
        (instructions, view.records().to_vec(), view.dropped)
    };
    let retained = samples(&debug);
    let access = top_host_api::MdProbeExt::md_edge_cut(&debug)
        .unwrap()
        .access;
    debug.capture_rewind().unwrap().unwrap();
    debug.rewind(1).unwrap();
    assert_eq!(access.strong_count(), 0);
    assert_eq!(samples(&debug), (Vec::new(), Vec::new(), 0));
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    assert_eq!(svp_run(&mut debug, &mut audio), RunOutcome::FrameDone);
    assert_eq!(samples(&debug), retained);
}

fn svp_capture(probe: &mut dyn Probe) {
    use top_host_api::{CdlConfig, MD_SSP1601_TRACE, TraceConfig};
    assert!(probe.trace_cpus().contains(MD_SSP1601_TRACE));
    probe
        .set_trace_logging(Some(TraceConfig::for_cpus(MD_SSP1601_TRACE)))
        .unwrap();
    probe
        .set_cdl_logging(Some(CdlConfig {
            cpus: MD_SSP1601_TRACE,
        }))
        .unwrap();
}

fn svp_run(session: &mut dyn CoreSession, audio: &mut Sink) -> RunOutcome {
    session.run_frame(
        RUN,
        &mut FrameOutputs {
            video: VideoOut::None,
            audio,
            effects: &mut Effects,
        },
    )
}

#[test]
fn svp_host_patch_does_not_claim_rom_backing() {
    use top_host_api::{CdlConfig, evidence::EvidenceBacking};
    let mut session = NativeSession::new(load(&svp_program(), false, 1));
    session.set_cheats(top_cheats::Patches::from_patches([
        top_cheats::Patch::RomWord {
            address: 0x202,
            value: 0x2701,
        },
    ]));
    session
        .set_cdl_logging(Some(CdlConfig {
            cpus: session.trace_cpus(),
        }))
        .unwrap();
    session.set_rule(svp_break(0x800)).unwrap();
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    assert!(matches!(
        svp_run(&mut session, &mut audio),
        RunOutcome::Stopped(_)
    ));
    let view = session.physical_evidence().unwrap().read().unwrap();
    let patched = view
        .records()
        .iter()
        .find(|row| row.logical == 0x202 && row.part.event.producer.0 == 1)
        .unwrap();
    assert_eq!(patched.backing, EvidenceBacking::Unknown);
}

#[test]
fn svp_mid_extension_68000_stop_and_step_match_direct_evidence() {
    use top_host_api::{MD_SSP1601, MdProbeExt, Rule, RuleSelector};
    // The main CPU reaches MOVEQ at tick 1050, one DSP clock after the LDI.
    let mut rom = idle();
    rom[0x1c8..0x1ca].copy_from_slice(b"SV");
    rom[0x200..0x208].copy_from_slice(&[0x08, 0, 0, 8, 0x70, 1, 0x60, 0xf8]);
    let mut irom = [0; 2048];
    irom[0x7f8..0x7fa].copy_from_slice(&0xfc00_u16.to_be_bytes());
    irom[0x126..0x12e].copy_from_slice(&[0x08, 0x10, 0xbe, 0xef, 0x4c, 0, 0xfc, 0x95]);
    let make = || {
        let mut session = NativeSession::new(
            System::load_image(
                Board::EARLY_NTSC,
                &rom,
                Format::Raw,
                Box::default(),
                &irom,
                MdOptions::default(),
                NonZeroU64::MIN,
            )
            .unwrap(),
        );
        svp_capture(&mut session);
        session.set_rule(svp_break(0xfc95)).unwrap();
        session
    };
    let mut direct = make();
    let mut split = make();
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    assert!(matches!(
        svp_run(&mut direct, &mut audio),
        RunOutcome::Stopped(_)
    ));
    let id = split
        .set_rule(Rule {
            source: crate::M68K,
            selector: RuleSelector::Instruction { pc: 0x204 },
        })
        .unwrap();
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    let RunOutcome::Stopped(stop) = svp_run(&mut split, &mut audio) else {
        panic!()
    };
    let r = split.md_svp().unwrap().registers;
    assert_eq!((r.pipeline, r.pc), ("extension", 0xfc94));
    assert_eq!(split.location(MD_SSP1601.source).unwrap().pc, 0xfc93);
    let trace = split.trace_log().unwrap();
    let last = trace.entries.last().unwrap();
    assert_eq!(last.instruction_bytes(), &[8, 16]);
    assert_eq!(last.cut.edge + 7, stop.cut.edge);
    let rows = direct.physical_evidence().unwrap().read().unwrap();
    let end = rows
        .records()
        .partition_point(|r| r.part.event.at.edge < stop.cut.edge);
    assert_eq!(
        split.physical_evidence().unwrap().read().unwrap().records(),
        &rows.records()[..end]
    );
    split.clear_rule(id).unwrap();
    split.step(SVP_STEP).unwrap();
    assert!(matches!(
        svp_run(&mut split, &mut audio),
        RunOutcome::Stopped(_)
    ));
    assert_eq!(split.trace_log().unwrap(), direct.trace_log().unwrap());
    assert_eq!(
        split.physical_evidence().unwrap().read().unwrap().records(),
        rows.records()
    );
    assert_eq!(
        direct
            .trace_log()
            .unwrap()
            .entries
            .last()
            .unwrap()
            .instruction_bytes(),
        &[8, 16, 0xbe, 0xef]
    );
}

#[test]
fn svp_cdl_tracks_internal_banks_shared_dram_and_replaced_iram() {
    use top_core::observe::svp::{DRAM, IRAM, PROGRAM, RAM0, RAM1};
    use top_host_api::{CdlConfig, CdlFlags as F, MdProbeExt, evidence::ProducerId};
    let mut rom = idle();
    rom[0x1c8..0x1ca].copy_from_slice(b"SV");
    rom[0x1ce..0x1d0].copy_from_slice(&0x400_u16.to_be_bytes());
    // Host writes a DRAM mirror and reads the same physical word.
    rom[0x200..0x212].copy_from_slice(&[
        0x33, 0xfc, 0x55, 0xaa, 0, 0x32, 0, 6, 0x30, 0x39, 0, 0x30, 0, 6, 0x4e, 0x72, 0x27, 0,
    ]);
    fixture::emit(
        &mut rom,
        &[
            0x0830, 0x4321, 0x0e01, 0x0f02, 0x0601, 0x0702, // both banks
            0x001c, // read PM4's cart cursor
            0x08e0, 3, 0x08e0, 0x0818, 0x00c0, 0x08c0, 0xcafe, 0x08e0, 3, 0x08e0, 0x0818, 0x000c,
            0x001c, // DRAM read
            0x08e0, 0x8000, 0x08e0, 0x081c, 0x00c0, 0x08c0, 0x1801, 0x08c0,
            0x0065, // IRAM subroutine
            0x08e0, 0x8000, 0x08e0, 0x081c, 0x000c, 0x001c, // read before execution
            0x4800, 0, 0x08e0, 0x8000, 0x08e0, 0x081c, 0x00c0, 0x08c0, 0x1802, 0x4800, 0,
        ],
    );
    let end = u32::try_from(rom.len() / 2).unwrap();
    fixture::emit(&mut rom, &[0x4c00, u16::try_from(end).unwrap()]);
    let mut session = NativeSession::new(load(&rom, false, 1));
    svp_capture(&mut session);
    session
        .set_cdl_logging(Some(CdlConfig {
            cpus: session.trace_cpus(),
        }))
        .unwrap();
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    session.set_rule(svp_break(end)).unwrap();
    assert!(matches!(
        svp_run(&mut session, &mut audio),
        RunOutcome::Stopped(_)
    ));
    let flags = |store, producer, offset| {
        let mut flags = [F::NONE; 2];
        session
            .md_cartridge_cdl(store, Some(ProducerId(producer)), offset, &mut flags)
            .unwrap();
        flags[0]
    };
    for (store, offset) in [(RAM0, 2), (RAM1, 4), (DRAM, 6)] {
        assert_eq!(flags(store, 7, offset), F::DATA_READ | F::DATA_WRITE);
    }
    assert_eq!(flags(DRAM, 1, 6), F::DATA_READ | F::DATA_WRITE);
    assert_eq!(flags(PROGRAM, 7, 0x800), F::CODE);
    assert_eq!(flags(PROGRAM, 7, 0x802), F::OPERAND);
    assert_eq!(flags(PROGRAM, 7, 0x1d0), F::DATA_READ);
    assert_eq!(
        flags(IRAM, 7, 0),
        F::CODE | F::DATA_READ | F::DATA_WRITE | F::MODIFIED_CODE
    );
    let trace = session.trace_log().unwrap();
    let calls: Vec<_> = trace.entries.iter().filter(|e| e.pc == 0).collect();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].instruction_bytes(), &[0x18, 1]);
    assert_eq!(calls[1].instruction_bytes(), &[0x18, 2]);
    assert_ne!(calls[0].context, calls[1].context);
    let frozen = session.md_edge_cut().unwrap();
    let read = frozen
        .view
        .records()
        .iter()
        .position(|row| {
            row.logical == 0x1c_8000
                && row.data == 0x0118
                && matches!(
                    row.kind,
                    top_host_api::evidence::EvidenceKind::Cycle {
                        kind: top_core::CycleKind::Read,
                        ..
                    }
                )
        })
        .unwrap();
    assert_eq!(frozen.origins[read].generation, None);
    let images: Vec<_> = frozen
        .images
        .iter()
        .filter(|image| image.store == IRAM)
        .map(|image| image.bytes[1])
        .collect();
    assert!(images.contains(&1) && images.contains(&2));
}

#[test]
fn svp_extension_crosses_cart_to_irom_with_edge_capture() {
    use top_core::observe::svp::{IROM, PROGRAM};
    use top_host_api::{CdlConfig, CdlFlags as F, MdProbeExt, evidence::ProducerId};
    let mut rom = idle();
    rom[0x1c8..0x1ca].copy_from_slice(b"SV");
    rom.resize(0x20000, 0);
    rom[0x1f7fe..0x1f802].copy_from_slice(&[0x08, 0x10, 0x99, 0x99]);
    let mut irom = [0; 2048];
    irom[0x7f8..0x7fa].copy_from_slice(&0xfbff_u16.to_be_bytes());
    irom[..2].copy_from_slice(&0x1234_u16.to_be_bytes());
    let mut session = NativeSession::new(
        System::load_image(
            Board::EARLY_NTSC,
            &rom,
            Format::Raw,
            Box::default(),
            &irom,
            MdOptions::default(),
            NonZeroU64::MIN,
        )
        .unwrap(),
    );
    svp_capture(&mut session);
    session
        .md_start_edges(CdlConfig {
            cpus: session.trace_cpus(),
        })
        .unwrap();
    session.set_rule(svp_break(0xfc01)).unwrap();
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    assert!(matches!(
        svp_run(&mut session, &mut audio),
        RunOutcome::Stopped(_)
    ));
    let trace = session.trace_log().unwrap();
    assert_eq!(trace.entries.len(), 1);
    let entry = &trace.entries[0];
    assert_eq!(entry.pc, 0xfbff);
    assert_eq!(entry.instruction_bytes(), &[0x08, 0x10, 0x12, 0x34]);
    assert_eq!(
        trace
            .contexts
            .get(entry.context.unwrap())
            .unwrap()
            .scope
            .plane()
            .store,
        PROGRAM
    );
    let mut flags = [F::NONE; 4];
    session
        .md_cartridge_cdl(PROGRAM, Some(ProducerId(7)), 0x1f7fe, &mut flags)
        .unwrap();
    assert_eq!(flags, [F::CODE, F::OPERAND, F::NONE, F::NONE]);
    session.md_cartridge_cdl(IROM, None, 0, &mut flags).unwrap();
    assert_eq!(flags, [F::OPERAND, F::OPERAND, F::NONE, F::NONE]);
    let cut = session.md_edge_cut().unwrap();
    assert!(cut.view.stores().iter().any(|s| s.id == IROM));
}
