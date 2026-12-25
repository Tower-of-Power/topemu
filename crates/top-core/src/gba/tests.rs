// SPDX-License-Identifier: MPL-2.0
//! Synthetic traces for #484. Expected oscillator edges come from board
//! notes 6 and 8–10, DMA notes 2–3, and ADR-0034's 375-edge clock.
//! Each fixture has a fixed exclusive horizon and requires no stock media.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;

use sha2::{Digest, Sha256};
use top_bus::av::{FrameSink, PcmBatch, PixelCode, Span};
use top_bus::{CycleKind, ProbeEvent, Size};
use top_state::file::Directory;
use top_time::Time;

mod multiboot;
mod sound;

use super::{
    GBA_BEHAVIOR_EPOCH, Gba, GbaBoot, GbaCartConfig, GbaCheatExt, GbaConfig, GbaConfigError,
    GbaConsole, GbaContent, GbaCut, GbaDebugExt, GbaEvent, GbaExt, GbaFieldExt, GbaIdentity,
    GbaProbeSink, GbaRegion, GbaStateExt, GbaWriter, MediaId, OWNER, SaveHardware, System,
    board::{Machine, reference},
    cart::{CartError, FlashId},
    debug::GbaDebugView,
    layout_identity,
};

mod boot;
mod dma;
mod log_ports;
pub(super) mod quiet;
mod rtc;
mod uart;

pub(super) fn fixture_config(rom: Box<[u8]>, boot: GbaBoot, bios: Box<[u8]>) -> GbaConfig {
    let rom_hash = Sha256::digest(&rom).into();
    GbaConfig {
        identity: GbaIdentity {
            console: GbaConsole::Agb001,
            boot,
            content: GbaContent::Cartridge(MediaId {
                len: rom.len() as u64,
                sha256: rom_hash,
            }),
            wiring_sha256: [0; 32],
            save_hardware: SaveHardware::None,
            extensions_sha256: [0; 32],
            clock_rev: 1,
            tie_rev: 1,
            frame_cut_rev: 1,
            audio_rev: 1,
            behavior_epoch: GBA_BEHAVIOR_EPOCH,
            schema_sha256: layout_identity(),
        },
        instance: NonZeroU64::MIN,
        bios,
        rom,
        cartridge: GbaCartConfig::default(),
    }
}

/// Prepare a board fixture directly, without a debugger history entry.
fn setup<T>(system: &mut System<Gba>, op: impl FnOnce(&mut Machine) -> T) -> T {
    system.access(&OWNER).with_auxiliary(op)
}

fn synthetic(program: &[u16]) -> System<Gba> {
    mounted(program, SaveHardware::None, GbaCartConfig::default()).unwrap()
}

fn mounted(
    program: &[u16],
    save: SaveHardware,
    cartridge: GbaCartConfig,
) -> Result<System<Gba>, GbaConfigError> {
    let (boot, bios) =
        super::resolve_gba_firmware(super::GbaFirmwareSource::Open, super::GbaEntry::Intro, None)
            .unwrap();
    let rom = program.iter().flat_map(|x| x.to_le_bytes()).collect();
    let mut config = fixture_config(rom, boot, bios);
    config.identity.save_hardware = save;
    config.cartridge = cartridge;
    let mut system = System::new_gba(config)?;
    // These board fixtures exercise the startup grid with inert BIOS code.
    setup(&mut system, |m| m.bios.fill(0));
    Ok(system)
}

fn rom_cpu(program: &[u16], thumb: bool, prefetch: bool) -> System<Gba> {
    let mut system = synthetic(program);
    setup(&mut system, |m| m.seed_rom_fixture(thumb, prefetch));
    system
}

fn cut(cycle: u64) -> GbaCut {
    GbaCut::new(reference(cycle))
}

#[derive(Default)]
struct Trace {
    events: Vec<GbaEvent>,
    stop: Option<(GbaWriter, u32)>,
}

impl Trace {
    fn fetches(&self) -> Vec<(u32, u64)> {
        self.events
            .iter()
            .filter_map(|event| match event {
                GbaEvent::Arm {
                    event:
                        ProbeEvent::After {
                            kind: CycleKind::Fetch,
                            addr,
                            ..
                        },
                    at,
                    ..
                } => Some((*addr & 0x1ff_ffff, at.edge() / 375)),
                _ => None,
            })
            .collect()
    }
    fn physical(&self, writer: GbaWriter) -> Vec<(u32, u64, u32)> {
        self.events
            .iter()
            .filter_map(|event| match event {
                GbaEvent::Beat(beat) if beat.writer == writer => {
                    Some((beat.address, beat.at.edge() / 375, beat.data))
                }
                _ => None,
            })
            .collect()
    }
}

impl GbaProbeSink for Trace {
    fn should_stop(&mut self, event: GbaEvent) -> bool {
        matches!(event, GbaEvent::BeforeBeat(beat) if self.stop == Some((beat.writer, beat.address)))
    }

    fn committed(&mut self, event: GbaEvent) {
        self.events.push(event);
    }
}

fn traced(system: &mut System<Gba>, to: GbaCut) -> Trace {
    let mut trace = Trace::default();
    let mut output = ();
    let mut workspace = system.gba_workspace(&mut output);
    let result = system
        .run_stoppable(to, &mut workspace, &mut trace)
        .unwrap();
    assert_eq!(result.cut, to);
    assert!(result.reasons.is_empty());
    trace
}

#[test]
fn rom_fetches_with_and_without_prefetch() {
    // MUL r0,r1 takes four I clocks with the seeded old r0. The next
    // fetch begins at 15 with a buffered entry only when prefetch is on.
    let mut rom = [0x46c0; 16];
    rom[0] = 0x4348;
    let mut off = rom_cpu(&rom, true, false);
    let mut on = rom_cpu(&rom, true, true);
    assert_eq!(
        traced(&mut off, cut(21)).fetches(),
        [(0, 5), (2, 8), (4, 11), (6, 20)]
    );
    assert_eq!(
        &traced(&mut on, cut(21)).fetches()[..5],
        &[(0, 5), (2, 8), (4, 11), (6, 16), (8, 17)]
    );
}

#[test]
fn cpu_and_dma_compete_with_prefetch() {
    let rom = [0x46c0; 32];
    let mut internal = rom_cpu(&rom, true, true);
    let mut external = rom_cpu(&rom, true, true);
    internal.run_to(cut(4), &mut ()).unwrap();
    external.run_to(cut(4), &mut ()).unwrap();
    setup(&mut internal, |m| m.seed_dma_fixture(3, 0x0300_0000, 1));
    setup(&mut external, |m| m.seed_dma_fixture(3, 0x0800_0020, 1));

    // Enable t=3, arbitration at 5 after the CPU N beat, DMA starts at 6.
    // The internal DMA's read/write (7,8) keep prefetch alive, whereas
    // the external DMA's ROM read (11) invalidates it. Release at 9/13.
    let internal = traced(&mut internal, cut(19));
    assert_eq!(
        internal.physical(GbaWriter::Dma(3)),
        [(0x0300_0000, 7, 0), (0x0300_0100, 8, 0)]
    );
    assert_eq!(&internal.fetches()[..2], &[(0, 5), (2, 10)]);
    let external = traced(&mut external, cut(19));
    assert_eq!(
        external.physical(GbaWriter::Dma(3)),
        [(0x0800_0020, 11, 0x46c0), (0x0300_0100, 12, 0x46c0)]
    );
    assert_eq!(external.fetches(), [(0, 5), (2, 18)]);
}

#[test]
fn stopped_between_arm_prefetch_halfwords_retains_only_the_low_beat() {
    // ARM MOV r0,r0. ROM N+S ends at 8. The prefetched next word's
    // halves settle at 11 and 14 while the CPU waits on its refill.
    let rom = [
        0x0000, 0xe1a0, 0x0000, 0xe1a0, 0x0000, 0xe1a0, 0x0000, 0xe1a0,
    ];
    let mut system = rom_cpu(&rom, false, true);
    let mut trace = Trace {
        stop: Some((GbaWriter::Prefetch, 0x0800_0006)),
        ..Trace::default()
    };
    let mut out = ();
    let mut workspace = system.gba_workspace(&mut out);
    let result = system
        .run_stoppable(cut(17), &mut workspace, &mut trace)
        .unwrap();
    assert_eq!(result.cut, cut(14));
    assert_eq!(result.reasons.len(), 1);
    assert_eq!(trace.physical(GbaWriter::Prefetch), [(0x0800_0004, 11, 0)]);
    assert_eq!(trace.fetches(), [(0, 8)]);
    trace.events.clear();
    let target = GbaCut::new(cut(14).edge() + 1);
    let resumed = system
        .run_stoppable(target, &mut workspace, &mut trace)
        .unwrap();
    assert_eq!(resumed.cut, target);
    assert!(resumed.reasons.is_empty());
    assert_eq!(
        trace.physical(GbaWriter::Prefetch),
        [(0x0800_0006, 14, 0xe1a0)]
    );
    assert_eq!(trace.fetches(), [(4, 14)]);
}

#[test]
fn half_full_prefetch_restores_in_all_forms() {
    let rom = [0x46c0; 32];
    let mut system = rom_cpu(&rom, true, true);
    system.run_to(cut(4), &mut ()).unwrap();
    setup(&mut system, |m| m.seed_dma_fixture(3, 0x0300_0000, 8));
    let entry = GbaCut::new(cut(17).edge() + 1);
    let prefix = traced(&mut system, entry);
    assert_eq!(
        prefix.physical(GbaWriter::Prefetch),
        [
            (0x0800_0002, 8, 0x46c0),
            (0x0800_0004, 11, 0x46c0),
            (0x0800_0006, 14, 0x46c0),
            (0x0800_0008, 17, 0x46c0),
        ]
    );
    let mut slot = system.gba_slot();
    system.save_gba_slot(&mut slot).unwrap();
    let mut scratch = system.gba_state_scratch();
    let mut positional = vec![0; system.gba_positional_size()];
    system
        .save_gba_positional(&mut positional, &mut scratch)
        .unwrap();
    let (len, chunks) = system.gba_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; len];
    let len = system.save_gba_file(&mut file, &mut scratch).unwrap();

    // Last DMA write at 22, drain releases at 23. The two next CPU
    // fetches consume buffered entries with one clock per request.
    let expected = [(2, 24), (4, 25)];
    assert_eq!(traced(&mut system, cut(26)).fetches(), expected);
    system.load_gba_slot(&mut slot).unwrap();
    assert_eq!(traced(&mut system, cut(26)).fetches(), expected);
    system
        .load_gba_positional(&positional, &mut scratch)
        .unwrap();
    assert_eq!(traced(&mut system, cut(26)).fetches(), expected);
    system
        .load_gba_file(&file[..len], &mut scratch, &mut Directory::new(chunks))
        .unwrap();
    assert_eq!(traced(&mut system, cut(26)).fetches(), expected);
}

#[test]
fn split_ewram_word_is_visible_one_half_at_a_time() {
    let mut system = synthetic(&[0x46c0; 16]);
    system.run_to(cut(1), &mut ()).unwrap();
    setup(&mut system, Machine::seed_split_fixture);
    // DMA3 activates at 2, reads IWRAM at 4 and spends two 3-clock
    // EWRAM beats. The upper half remains pending at cut 10.
    let mut trace = Trace {
        stop: Some((GbaWriter::Dma(3), 0x0200_0002)),
        ..Trace::default()
    };
    let mut out = ();
    let mut workspace = system.gba_workspace(&mut out);
    assert_eq!(
        system
            .run_stoppable(cut(12), &mut workspace, &mut trace)
            .unwrap()
            .cut,
        cut(10)
    );
    assert_eq!(
        trace.physical(GbaWriter::Dma(3)),
        [(0x0300_0000, 4, 0x89ab_cdef), (0x0200_0000, 7, 0xcdef)]
    );
    let GbaDebugView::Raw(ewram) = system.debug_view(GbaRegion::Ewram) else {
        panic!("raw EWRAM")
    };
    assert_eq!(&ewram[..4], &[0xef, 0xcd, 0, 0]);
    system
        .run_to(GbaCut::new(cut(10).edge() + 1), &mut out)
        .unwrap();
    assert_eq!(
        system.debug_peek(system.gba_cut(), 0x0200_0000, Size::Long),
        Ok(0x89ab_cdef)
    );
}

#[derive(Default)]
struct Samples(Vec<(u64, [i16; 2])>);

impl FrameSink for Samples {
    fn span(&mut self, _: Span, _: &[PixelCode]) {}

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        self.0.extend(
            batch
                .frames
                .iter()
                .copied()
                .enumerate()
                .map(|(i, pair)| (batch.first + i as u64, pair)),
        );
    }
}

#[test]
fn sample_boundary_and_foreign_time_are_exclusive() {
    let mut system = synthetic(&[0x46c0; 16]);
    let mut out = Samples::default();
    for edge in [130_874, 130_875, 130_876, 131_071, 131_072] {
        system.run_to(GbaCut::new(edge), &mut out).unwrap();
        assert!(out.0.is_empty());
    }
    let entry = system.gba_cut();
    assert!(system.run_to_time(Time::gb(131_073), &mut out).is_err());
    assert_eq!(system.gba_cut(), entry);
    assert!(out.0.is_empty());

    let mut slot = system.gba_slot();
    system.save_gba_slot(&mut slot).unwrap();
    system.run_to(GbaCut::new(131_073), &mut out).unwrap();
    assert_eq!(out.0, [(0, [0, 0])]);
    system.load_gba_slot(&mut slot).unwrap();
    let mut exact = Samples::default();
    let mut workspace = system.gba_workspace(&mut exact);
    system
        .run_stoppable(GbaCut::new(131_073), &mut workspace, &mut Trace::default())
        .unwrap();
    assert_eq!(exact.0, [(0, [0, 0])]);
}

#[test]
fn post_effect_stop_retains_the_sample_prefix_and_admits_one_mutation() {
    struct StopAfterSample;
    impl GbaProbeSink for StopAfterSample {
        fn should_stop(&mut self, event: GbaEvent) -> bool {
            matches!(
                event,
                GbaEvent::Arm { event: ProbeEvent::After { .. }, at, .. }
                    if at == cut(350)
            )
        }
    }

    let mut exact = synthetic(&[0x46c0; 16]);
    let mut play = synthetic(&[0x46c0; 16]);
    let mut exact_pcm = Samples::default();
    let mut play_pcm = Samples::default();
    // The sample at 131072 is accepted. The effect at 131250 is included
    // by the strict successor even though the next oscillator edge is 131625.
    let stop = exact
        .run_stoppable(
            cut(351),
            &mut exact.gba_workspace(&mut exact_pcm),
            &mut StopAfterSample,
        )
        .unwrap();
    let expected = GbaCut::new(131_251);
    assert_eq!(stop.cut, expected);
    assert_eq!(stop.reasons.len(), 1);
    play.run_to(expected, &mut play_pcm).unwrap();
    assert_eq!(play_pcm.0, [(0, [0, 0])]);
    assert_eq!(exact_pcm.0, play_pcm.0);
    assert_eq!(exact.gba_cpu(), play.gba_cpu());
    assert_eq!(exact.gba_pending_grant(), play.gba_pending_grant());

    let wram = 0x0200_0000;
    exact
        .debug_write(
            expected,
            super::GbaDebugWrite {
                address: wram,
                size: Size::Word,
                value: 0x4567,
            },
        )
        .unwrap();
    assert_eq!(exact.debug_peek(expected, wram, Size::Word), Ok(0));
    let after = GbaCut::new(expected.edge() + 1);
    exact.run_to(after, &mut exact_pcm).unwrap();
    assert_eq!(exact.debug_peek(after, wram, Size::Word), Ok(0x4567));
}

#[test]
fn startup_field_publishes_pairs_and_keeps_vblank_exclusive() {
    let mut system = synthetic(&[0x46c0; 16]);
    let field = system.gba_field();
    let mut arena = super::GbaVideoArena::default();
    let mut writer = arena.writer();
    let first_pair = cut(2690 + 53);
    system.run_to(first_pair, &mut writer).unwrap();
    assert_eq!(writer.prefix().codes(), 0);
    system
        .run_to(GbaCut::new(first_pair.edge() + 1), &mut writer)
        .unwrap();
    assert_eq!(writer.prefix().codes(), 2);

    let mut slot = system.gba_slot();
    system.save_gba_slot(&mut slot).unwrap();
    assert_eq!(
        system.run_gba_field(field, &mut writer).unwrap(),
        cut(199_810)
    );
    let frame = system.finish_gba_field(field, writer).unwrap();
    assert!(frame.info.complete);
    assert!(frame.info.aligned);
    assert_eq!(frame.codes.len(), 240 * 160);
    assert_eq!(frame.lines[0].origin, first_pair.edge());
    assert_eq!((frame.spans[0].period, frame.spans[0].count), (0, 2));
    assert_eq!(frame.spans[1].start, reference(8));
    assert_eq!(
        frame.codes[0],
        PixelCode(super::GBA_VIDEO_SOURCE.pixel_tag())
    );
    assert!(frame.digest().is_some());

    // The line-160 transition is still pending at the accepted cut.
    assert_eq!(
        system.debug_peek(system.gba_cut(), 0x0400_0006, Size::Word),
        Ok(159)
    );
    system
        .run_to(GbaCut::new(cut(199_810).edge() + 1), &mut ())
        .unwrap();
    assert_eq!(
        system.debug_peek(system.gba_cut(), 0x0400_0006, Size::Word),
        Ok(160)
    );

    // A restore into a fresh sink has no matching picture prefix.
    system.load_gba_slot(&mut slot).unwrap();
    let mut suffix = arena.writer();
    system.run_gba_field(field, &mut suffix).unwrap();
    let frame = system.finish_gba_field(field, suffix).unwrap();
    assert_eq!(frame.codes.len(), 240 * 160 - 2);
    assert!(!frame.info.complete);
    assert!(frame.digest().is_none());
}

#[test]
fn system_reset_retimes_the_field_and_ceiling_publishes_only_the_prefix() {
    let mut system = synthetic(&[0x46c0; 16]);
    let field = system.gba_field();
    let reset = cut(150_000);
    system
        .queue_input(super::GbaInputEvent {
            at: reset,
            seat: super::SeatId(0),
            seq: 0,
            input: super::GbaInput::Reset,
        })
        .unwrap();
    let mut arena = super::GbaVideoArena::default();
    let mut writer = arena.writer();
    assert_eq!(
        system.run_gba_field(field, &mut writer).unwrap(),
        cut(280_896)
    );
    let frame = system.finish_gba_field(field, writer).unwrap();
    assert!(!frame.info.aligned);
    assert!(frame.digest().is_none());
    assert_eq!(system.gba_field_target(system.gba_field()), cut(349_810));
}

#[test]
fn dma_video_retry_is_visible_and_restorable_before_the_effect() {
    use top_agb_ppu::ports::{Mmio, PortOp, VideoBeat, VideoSpace};

    let mut system = synthetic(&[0x46c0; 16]);
    setup(&mut system, |m| {
        let ppu = &mut m.devices.ppu;
        let at = super::MasterCycle(0);
        for (offset, value) in [(0, 0x0100), (8, 0x0800)] {
            ppu.mmio(
                at,
                Mmio::Write {
                    offset,
                    size: Size::Word,
                    value,
                },
            );
        }
        ppu.apply_port(
            at,
            VideoBeat {
                addr: 4,
                space: VideoSpace::Vram,
                lanes: 3,
                size: Size::Word,
            },
            PortOp::Write(0x1111),
        );
    });

    let line = 2690 + 1232;
    system.run_to(cut(line + 33), &mut ()).unwrap();
    // Enable at c=32. The two-clock request and the one-clock DMA startup
    // place the first video attempt at c=36, on the BG0 pattern fetch.
    setup(&mut system, |m| {
        m.seed_dma_fixture(line + 32, 0x0600_0004, 1);
    });
    let at_retry = GbaCut::new(cut(line + 36).edge() + 1);
    let trace = traced(&mut system, at_retry);
    assert!(trace.events.iter().any(|event| matches!(event,
        GbaEvent::VideoRetry(beat) if beat.writer == GbaWriter::Dma(3)
            && beat.at == cut(line + 36) && beat.address == 0x0600_0004)));
    assert!(trace.physical(GbaWriter::Dma(3)).is_empty());

    let mut slot = system.gba_slot();
    system.save_gba_slot(&mut slot).unwrap();
    let expected = [
        (0x0600_0004, line + 37, 0x1111),
        (0x0300_0100, line + 38, 0x1111),
    ];
    assert_eq!(
        traced(&mut system, cut(line + 39)).physical(GbaWriter::Dma(3)),
        expected
    );
    system.load_gba_slot(&mut slot).unwrap();
    assert_eq!(
        traced(&mut system, cut(line + 39)).physical(GbaWriter::Dma(3)),
        expected
    );
}

/// `movs r2,#14; lsls r2,r2,#24; strb r0,[r2]; b .` with r0 = 12345678h.
const STORE_TO_BACKUP: [u16; 8] = [
    0x220e, 0x0612, 0x7010, 0xe7fe, 0x46c0, 0x46c0, 0x46c0, 0x46c0,
];

#[test]
fn cpu_store_reaches_sram_and_restores_in_all_forms() {
    let mut system = mounted(
        &STORE_TO_BACKUP,
        SaveHardware::Sram32K,
        GbaCartConfig::default(),
    )
    .unwrap();
    setup(&mut system, |m| m.seed_rom_fixture(true, false));
    let mut slot = system.gba_slot();
    system.save_gba_slot(&mut slot).unwrap();
    assert_eq!(system.gba_backup_bytes().len(), 0x8000);
    assert_eq!(system.gba_backup_bytes()[0], 0xff);

    system.run_to(cut(100), &mut ()).unwrap();
    assert_eq!(system.gba_backup_bytes()[0], 0x78);
    // The eight-bit bus repeats one byte in every lane.
    assert_eq!(
        system.debug_peek(system.gba_cut(), 0x0e00_0000, Size::Long),
        Ok(0x7878_7878)
    );
    assert_eq!(
        system.debug_peek(system.gba_cut(), 0x0800_0000, Size::Long),
        Ok(0x0612_220e)
    );

    let mut scratch = system.gba_state_scratch();
    let mut positional = vec![0; system.gba_positional_size()];
    system
        .save_gba_positional(&mut positional, &mut scratch)
        .unwrap();
    let (len, chunks) = system.gba_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; len];
    let len = system.save_gba_file(&mut file, &mut scratch).unwrap();

    system.load_gba_slot(&mut slot).unwrap();
    assert_eq!(system.gba_backup_bytes()[0], 0xff);
    system
        .load_gba_positional(&positional, &mut scratch)
        .unwrap();
    assert_eq!(system.gba_backup_bytes()[0], 0x78);
    system.load_gba_slot(&mut slot).unwrap();
    system
        .load_gba_file(&file[..len], &mut scratch, &mut Directory::new(chunks))
        .unwrap();
    assert_eq!(system.gba_backup_bytes()[0], 0x78);

    // The same media on another board is another machine.
    let mirrored = GbaCartConfig {
        mirroring: true,
        ..GbaCartConfig::default()
    };
    let mut other = mounted(&STORE_TO_BACKUP, SaveHardware::Sram32K, mirrored).unwrap();
    assert!(
        other
            .load_gba_file(&file[..len], &mut scratch, &mut Directory::new(chunks))
            .is_err()
    );
}

/// Thumb code that maps physical 1200h over window offset 1A00h.
const REMAP: [u16; 14] = [
    0x2088, 0x0500, 0x30ff, 0x3001, // r0 = 08800100h
    0x2112, 0x0209, 0x6041, // source = 1200h
    0x211a, 0x0209, 0x6081, // destination = 1A00h
    0x2101, 0x60c1, 0x6001, // one page, apply
    0xe7fe, // b .
];

#[test]
fn video_pak_remap_restores_in_all_forms() {
    let mut program = vec![0; 0x0a00];
    program[..REMAP.len()].copy_from_slice(&REMAP);
    program[0x0c00 / 2] = 0x1111;
    program[0x1200 / 2] = 0x2222;
    let video_pak = GbaCartConfig {
        video_pak: true,
        ..GbaCartConfig::default()
    };
    let mut system = mounted(&program, SaveHardware::None, video_pak).unwrap();
    setup(&mut system, |m| m.seed_rom_fixture(true, false));
    let mapped =
        |system: &System<Gba>| system.debug_peek(system.gba_cut(), 0x0800_1a00, Size::Word);
    assert_eq!(mapped(&system), Ok(0x1111));

    let mut slot = system.gba_slot();
    system.save_gba_slot(&mut slot).unwrap();
    let mut scratch = system.gba_state_scratch();
    let mut positional = vec![0; system.gba_positional_size()];
    system
        .save_gba_positional(&mut positional, &mut scratch)
        .unwrap();
    let (len, chunks) = system.gba_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; len];
    let len = system.save_gba_file(&mut file, &mut scratch).unwrap();

    system.run_to(cut(500), &mut ()).unwrap();
    assert_eq!(mapped(&system), Ok(0x2222));
    system.load_gba_slot(&mut slot).unwrap();
    assert_eq!(mapped(&system), Ok(0x1111));
    system.run_to(cut(500), &mut ()).unwrap();
    system
        .load_gba_positional(&positional, &mut scratch)
        .unwrap();
    assert_eq!(mapped(&system), Ok(0x1111));
    system.run_to(cut(500), &mut ()).unwrap();
    system
        .load_gba_file(&file[..len], &mut scratch, &mut Directory::new(chunks))
        .unwrap();
    assert_eq!(mapped(&system), Ok(0x1111));

    // The same image on a plain board is another machine.
    let mut plain = mounted(&program, SaveHardware::None, GbaCartConfig::default()).unwrap();
    assert!(
        plain
            .load_gba_file(&file[..len], &mut scratch, &mut Directory::new(chunks))
            .is_err()
    );
}

#[test]
fn unusable_cartridge_boards_are_rejected_before_mounting() {
    let short = GbaCartConfig {
        save: Some(vec![0; 512].into_boxed_slice()),
        ..GbaCartConfig::default()
    };
    assert_eq!(
        mounted(&STORE_TO_BACKUP, SaveHardware::Sram32K, short).err(),
        Some(GbaConfigError::Cartridge(CartError::SaveLength {
            expected: 0x8000,
            found: 512,
        }))
    );
    assert_eq!(
        mounted(
            &STORE_TO_BACKUP,
            SaveHardware::Flash64K(FlashId::ATMEL_512K),
            GbaCartConfig::default(),
        )
        .err(),
        Some(GbaConfigError::Cartridge(CartError::UnsupportedFlashChip(
            FlashId::ATMEL_512K
        )))
    );
    // An EEPROM of unknown size mounts without writable backing.
    let unresolved = mounted(
        &STORE_TO_BACKUP,
        SaveHardware::EepromUnresolved,
        GbaCartConfig::default(),
    )
    .unwrap();
    assert!(unresolved.gba_backup_bytes().is_empty());
}

#[test]
fn raw_rom_overlay_refreshes_an_uncommitted_prefetch_and_dma_reads() {
    use top_cheats::{Kind, gba::decode_raw};
    let rom = [
        0x0000, 0xe1a0, 0x0000, 0xe1a0, 0x0000, 0xe1a0, 0x0000, 0xe1a0,
    ];
    let mut system = rom_cpu(&rom, false, true);
    // The second fetch is held awaiting the second half of prefetch.
    let mutation = cut(14);
    system.run_to(mutation, &mut ()).unwrap();
    let replacement = decode_raw(Kind::Rom, "0A000004:E3A00007").unwrap();
    system.queue_gba_cheats(mutation, &[replacement]).unwrap();
    let end = GbaCut::new(mutation.edge() + 1);
    let trace = traced(&mut system, end);
    assert!(trace.events.iter().any(|event| matches!(
        event,
        GbaEvent::Arm {
            event: ProbeEvent::After {
                addr: 0x0800_0004,
                data: 0xe3a0_0007,
                kind: CycleKind::Fetch,
                ..
            },
            ..
        }
    )));
    for address in [0x0800_0004, 0x0a00_0004, 0x0c00_0004] {
        assert_eq!(
            system.debug_peek(end, address, Size::Long).unwrap(),
            0xe3a0_0007
        );
    }

    let mut dma = rom_cpu(&rom, false, false);
    dma.queue_gba_cheats(dma.gba_cut(), &[replacement]).unwrap();
    dma.run_to(cut(4), &mut ()).unwrap();
    setup(&mut dma, |m| m.seed_dma_fixture(3, 0x0c00_0004, 1));
    let trace = traced(&mut dma, cut(100));
    assert!(
        trace
            .physical(GbaWriter::Dma(3))
            .iter()
            .any(|&(address, _, value)| address == 0x0c00_0004 && value == 7)
    );
}
