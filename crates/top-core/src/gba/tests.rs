// SPDX-License-Identifier: MPL-2.0
//! Synthetic traces for #484. Expected oscillator edges come from board
//! notes 6 and 8–10, DMA notes 2–3, and ADR-0034's 375-edge clock.
//! Each fixture has a fixed exclusive horizon and requires no stock media.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use sha2::{Digest, Sha256};
use top_bus::av::{FrameSink, PcmBatch, PixelCode, Span};
use top_bus::{CycleKind, ProbeEvent, Size};
use top_state::file::Directory;
use top_time::Time;

use super::{
    Gba, GbaBoot, GbaCartConfig, GbaConfig, GbaConfigError, GbaConsole, GbaContent, GbaCut,
    GbaEvent, GbaIdentity, GbaProbeSink, GbaRegion, GbaWriter, MediaId, SaveHardware, System,
    board::reference,
    cart::{CartError, FlashId},
    debug::GbaDebugView,
    layout_identity,
};

fn synthetic(program: &[u16]) -> System<Gba> {
    mounted(program, SaveHardware::None, GbaCartConfig::default()).unwrap()
}

fn mounted(
    program: &[u16],
    save: SaveHardware,
    cartridge: GbaCartConfig,
) -> Result<System<Gba>, GbaConfigError> {
    let bios = vec![0; 0x4000].into_boxed_slice();
    let rom = program
        .iter()
        .flat_map(|x| x.to_le_bytes())
        .collect::<Vec<_>>()
        .into_boxed_slice();
    let bios_hash = Sha256::digest(&bios).into();
    let rom_hash = Sha256::digest(&rom).into();
    System::new_gba(GbaConfig {
        identity: GbaIdentity {
            console: GbaConsole::Agb001,
            boot: GbaBoot::OpenIntro(bios_hash),
            content: GbaContent::Cartridge(MediaId {
                len: rom.len() as u64,
                sha256: rom_hash,
            }),
            wiring_sha256: [0; 32],
            save_hardware: save,
            extensions_sha256: [0; 32],
            clock_rev: 1,
            tie_rev: 1,
            frame_cut_rev: 1,
            audio_rev: 1,
            behavior_epoch: 1,
            schema_sha256: layout_identity(),
        },
        instance: NonZeroU64::MIN,
        bios,
        rom,
        cartridge,
    })
}

fn rom_cpu(program: &[u16], thumb: bool, prefetch: bool) -> System<Gba> {
    let mut system = synthetic(program);
    system.machine.sys.seed_rom_fixture(thumb, prefetch);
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
    internal.machine.sys.seed_dma_fixture(3, 0x0300_0000, 1);
    external.machine.sys.seed_dma_fixture(3, 0x0800_0020, 1);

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
    system.machine.sys.seed_dma_fixture(3, 0x0300_0000, 8);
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
    system.machine.sys.seed_split_fixture();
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
    system.machine.sys.seed_rom_fixture(true, false);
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
