// SPDX-License-Identifier: MPL-2.0
use std::num::NonZeroU64;

use top_bus::av::{AudioSink, AvSink, FieldWriter, PcmBatch, SourceId, SourceLine, SourceSpan};
use top_core::{
    Apply, Event, Flow, Inspect, Observer, Play, ProbeEvent, Rewind, RuleMatch, RunOutcome,
    SubmitError, System, TableKind, Time,
    pcfx::{
        Pcfx, PcfxBios, PcfxHostEvent, PcfxOutput, PcfxProfile, PcfxSpace, PcfxWidth, debug,
        soundbox::AudioMix,
    },
};
use top_time::PcfxTimebase;

#[path = "../../../testroms/pcfx/v810.rs"]
mod fixture;

const Q: u64 = PcfxTimebase::CLOCK;

fn boot(fxbmp: bool) -> System<Pcfx> {
    let bios = PcfxBios::synthetic(fixture::mailbox_image().into_boxed_slice()).unwrap();
    System::pcfx_power_on(PcfxProfile::console(&bios, fxbmp), bios, NonZeroU64::MIN).unwrap()
}

struct StopAtFirstRaster;

impl Observer for StopAtFirstRaster {
    type Reason = Vec<RuleMatch<()>>;
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}

    fn pcfx_application(&mut self, resource: u16, effect: &Apply) -> Flow<Self::Reason> {
        if resource == debug::VIDEO_TIMING && effect.at == Time::pcfx(Q) {
            Flow::Stop(vec![RuleMatch {
                rule_id: 1,
                reason: (),
            }])
        } else {
            Flow::Continue
        }
    }

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        Flow::Continue
    }
}

impl Rewind for StopAtFirstRaster {
    type Mark = ();
    fn mark(&mut self) {}
    fn rewind(&mut self, (): &()) {}
}

#[derive(Default)]
struct Silence {
    frames: u64,
}

impl AudioSink for Silence {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.first, self.frames);
        assert_eq!(batch.rate, 48_000);
        assert!(batch.frames.iter().all(|&pair| pair == [0, 0]));
        self.frames += batch.frames.len() as u64;
    }
}

#[test]
fn raster_stop_during_bios_wait_keeps_mailbox_and_field_digest() {
    let mut baseline = boot(true);
    let mut split = boot(true);
    let field = baseline.pcfx_field();
    assert_eq!(field.target, Time::pcfx(357_631 * Q));
    let mut recovery = split.slot();
    let mut endpoint = split.slot();
    let mut inspect = Inspect::trace(StopAtFirstRaster, TableKind::Exact);
    inspect.stopping = true;
    let RunOutcome::Stopped { cut, stops } =
        split.run_pcfx_stoppable(&mut inspect, field.target, &mut recovery, &mut endpoint)
    else {
        panic!("expected raster stop during BIOS grant")
    };
    assert_eq!(cut, Time::pcfx(Q + 1));
    assert_eq!(stops.len(), 1);
    let Some((top_v810::BusState::Granted(grant), from, to)) = split.pcfx_bus_state() else {
        panic!("expected in-flight BIOS fetch");
    };
    assert_eq!(grant.beat.address, fixture::RESET_PC);
    assert_eq!((from, to), (Time::pcfx(0), Time::pcfx(2 * Q)));

    let mut scratch = split.state_scratch();
    let mut positional = vec![0; split.pcfx_positional_len()];
    split.pcfx_encode(&mut positional, &mut scratch).unwrap();
    let mut file_tools = split.pcfx_file_tools().unwrap();
    let mut file = vec![0; file_tools.bound];
    let len = split.pcfx_save_file(&mut file, &mut file_tools).unwrap();
    split.save(&mut endpoint).unwrap();

    let digest = |system: &mut System<Pcfx>| {
        let mut lines = vec![SourceLine::default(); 240];
        let mut spans = vec![SourceSpan::default(); 240];
        let mut codes = vec![top_bus::av::PixelCode(0); 240 * 256];
        let mut sink = FieldWriter::new(&mut lines, &mut spans, &mut codes);
        let mut audio = Silence::default();
        let mut av = AvSink {
            video: &mut sink,
            audio: &mut audio,
        };
        assert_eq!(
            system.run_pcfx_field(&mut Play, field, &mut av),
            RunOutcome::Reached(field.target)
        );
        assert_eq!(audio.frames, (field.target.edge - 1) / PcfxTimebase::SAMPLE);
        let info = system.pcfx_field_info(field).unwrap();
        let packet = sink.finish_source(info, SourceId::PcfxMixer, 0);
        assert_eq!(packet.lines.len(), 240);
        for (offset, expected) in [
            (0, fixture::MAILBOX_MAGIC),
            (4, fixture::MAILBOX_PASS),
            (8, fixture::MAILBOX_RESULT),
        ] {
            assert_eq!(
                system.pcfx_peek(
                    PcfxSpace::Memory,
                    fixture::MAILBOX_ADDR + offset,
                    PcfxWidth::Word
                ),
                expected
            );
        }
        let (mut scratch, mut cache) = system.hash_tools();
        let state = system.state_hash(&mut scratch, &mut cache).unwrap();
        (packet.digest().unwrap(), state)
    };
    let expected = digest(&mut baseline);
    assert_eq!(digest(&mut split), expected);
    split.load(&mut endpoint).unwrap();
    assert_eq!(digest(&mut split), expected);
    split.pcfx_decode(&positional, &mut scratch).unwrap();
    assert_eq!(digest(&mut split), expected);
    split.pcfx_load_file(&file[..len], &mut file_tools).unwrap();
    assert_eq!(digest(&mut split), expected);
}

#[test]
fn timer_and_controller_ties_preserve_read_only_peeks() {
    let mut core = boot(false);
    let io = |address, data| PcfxHostEvent::Write {
        space: PcfxSpace::Io,
        address,
        width: PcfxWidth::Half,
        data,
    };
    core.submit_pcfx(
        Time::pcfx(0),
        PcfxHostEvent::Device {
            port: 0,
            device: top_core::pcfx::PcfxPortDevice::Pad,
        },
    )
    .unwrap();
    core.submit_pcfx(
        Time::pcfx(0),
        PcfxHostEvent::Pad {
            port: 0,
            buttons: 0x4801,
        },
    )
    .unwrap();
    for (address, value) in [
        (0xe40, 0x7f),
        (0xec0, 0x1c2),
        (0xe40, 0x2f),
        (0xf80, 1),
        (0xf00, 3),
        (0, 5),
    ] {
        core.submit_pcfx(Time::pcfx(0), io(address, value)).unwrap();
    }
    core.run_pcfx_with_output(&mut Play, Time::pcfx(15 * Q), &mut ());
    let peek =
        |core: &System<Pcfx>, address| core.pcfx_peek(PcfxSpace::Io, address, PcfxWidth::Half);
    assert_eq!(peek(&core, 0xe00), 0);
    core.run_pcfx_with_output(&mut Play, Time::pcfx(15 * Q + 1), &mut ());
    assert_eq!(peek(&core, 0xe00), 0x40);
    assert_eq!(core.pcfx_v810().interrupts().irq, Some(15));
    assert_eq!(peek(&core, 0xf00), 7);
    core.run_pcfx_with_output(&mut Play, Time::pcfx(1536 * Q + 1), &mut ());
    assert_eq!(peek(&core, 0xe00), 0x50);
    assert_eq!(peek(&core, 0x40), 0x4801);
    assert_eq!(peek(&core, 0x42), 0xf000);
    assert_eq!(peek(&core, 0x00), 8);
}

#[test]
fn foreign_and_horizon_input_are_refused_before_admission() {
    let mut core = boot(false);
    for time in [
        Time::jag(0),
        Time::pcfx(PcfxTimebase::HORIZON),
        Time::pcfx(u64::MAX),
    ] {
        assert_eq!(
            core.submit_pcfx(time, PcfxHostEvent::Reset),
            Err(SubmitError::Invalid)
        );
        assert_eq!(
            core.run_pcfx_with_output(&mut Play, time, &mut ()),
            RunOutcome::InvalidTarget
        );
        assert_eq!(core.cut(), Time::pcfx(0));
    }
}

#[test]
fn backup_gate_and_lane_wiring_are_visible_without_io_side_effects() {
    use top_core::pcfx::PcfxSaveStore;

    let mut system = boot(true);
    let at = Time::pcfx(0);
    for (space, address, width, data) in [
        (PcfxSpace::Memory, 0xe000_0000, PcfxWidth::Half, 0x12),
        (PcfxSpace::Io, 0xc81, PcfxWidth::Byte, 3),
        (PcfxSpace::Memory, 0xe000_0000, PcfxWidth::Half, 0x13),
        (PcfxSpace::Io, 0xc80, PcfxWidth::Half, 3),
        (PcfxSpace::Memory, 0xe000_0000, PcfxWidth::Word, 0x9922_8833),
        (PcfxSpace::Memory, 0xe800_0001, PcfxWidth::Byte, 0x45),
    ] {
        system
            .submit_pcfx(
                at,
                PcfxHostEvent::Write {
                    space,
                    address,
                    width,
                    data,
                },
            )
            .unwrap();
    }
    assert_eq!(
        system.run_pcfx_with_output(&mut Play, Time::pcfx(1), &mut ()),
        RunOutcome::Reached(Time::pcfx(1))
    );
    let (cells, generation) = system.pcfx_backup(PcfxSaveStore::Internal).unwrap();
    assert_eq!((&cells[..3], generation), (&[0x33, 0x22, 0xdf][..], 2));
    assert_eq!(
        system.pcfx_peek(PcfxSpace::Memory, 0xe000_0001, PcfxWidth::Byte),
        0xff
    );
    assert_eq!(
        system.pcfx_peek(PcfxSpace::Memory, 0xe800_0000, PcfxWidth::Half),
        0x45
    );
    assert_eq!(
        system.pcfx_peek(PcfxSpace::Memory, 0xe800_0001, PcfxWidth::Byte),
        0x45
    );
    assert_eq!(
        system.pcfx_peek(PcfxSpace::Memory, 0xe000_0000, PcfxWidth::Word),
        0x0022_0033
    );
}

#[test]
fn initial_fetch_charges_one_bios_wait_and_capture_reports_a_gap() {
    use top_core::pcfx::{PcfxTrace, PcfxTraceItem};

    let mut system = boot(false);
    let target = Time::pcfx(2 * Q + 1);
    let mut trace = Inspect::trace(PcfxTrace::new(3), TableKind::Exact);
    assert_eq!(
        system.run_pcfx_with_output(&mut trace, target, &mut ()),
        RunOutcome::Reached(target)
    );
    let items = trace.obs.items().collect::<Vec<_>>();
    assert_eq!(items.len(), 4);
    let PcfxTraceItem::Grant { space, grant } = items[2] else {
        panic!("initial instruction and fetch probes precede the ROM grant");
    };
    assert_eq!(space, debug::MEMORY);
    assert_eq!(
        (grant.grant, grant.end),
        (Time::pcfx(0), Some(Time::pcfx(2 * Q)))
    );
    assert!(
        matches!(items[3], PcfxTraceItem::Gap { first, dropped: 1.., .. } if first == Time::pcfx(Q))
    );
}

fn run_clock(core: &mut System<Pcfx>, clock: u64) {
    let cut = Time::pcfx(clock * Q + 1);
    assert_eq!(
        core.run_pcfx_with_output(&mut Play, cut, &mut ()),
        RunOutcome::Reached(cut)
    );
}

fn io_write(core: &mut System<Pcfx>, clock: u64, address: u32, data: u16) {
    let at = Time::pcfx(clock * Q);
    let event = PcfxHostEvent::Write {
        space: PcfxSpace::Io,
        address,
        width: PcfxWidth::Half,
        data: u32::from(data),
    };
    if core.submit_pcfx(at, event).is_err() {
        // The event queue is short: let the earlier clocks drain it.
        run_clock(core, clock - 1);
        core.submit_pcfx(at, event).unwrap();
    }
}

// Measure the CPU read once so this witness depends on the K-port timing,
// independently of the cost of the reset trampoline and instruction fetches.
fn controller_read_clock(core: &mut System<Pcfx>) -> u64 {
    use top_core::pcfx::{PcfxTrace, PcfxTraceItem};

    let mut trace = Inspect::trace(PcfxTrace::new(16_384), TableKind::Exact);
    let target = Time::pcfx(10_000 * Q);
    assert_eq!(
        core.run_pcfx_with_output(&mut trace, target, &mut ()),
        RunOutcome::Reached(target)
    );
    trace
        .obs
        .items()
        .find_map(|item| match item {
            PcfxTraceItem::Apply {
                space: debug::IO,
                effect,
            } if effect.addr == 0x40 => Some(effect.at.edge / Q),
            _ => None,
        })
        .expect("V810 read of the low controller half")
}

// ADR-0037 §4.3, K-port data-low read vs completion. Transfer length and
// low-half-only acknowledge are single-source (Mednafen), board notes 13–14.
#[test]
fn controller_read_before_on_and_after_completion_survives_exclusive_cuts() {
    use top_core::pcfx::PcfxPortDevice;

    let mut asm = fixture::Asm::new();
    for _ in 0..1600 {
        asm.op16(0, 0, 0); // MOV r0, r0. Leave time for two transfers.
    }
    asm.op32(0x39, 0, 3, 0x40); // IN.H 0x40[r0], r3
    asm.op16(0x1a, 0, 0); // HALT
    let bios = PcfxBios::synthetic(fixture::boot_image(&asm.finish()).into_boxed_slice()).unwrap();
    let mut core =
        System::pcfx_power_on(PcfxProfile::console(&bios, false), bios, NonZeroU64::MIN).unwrap();
    let device = |device| PcfxHostEvent::Device { port: 0, device };
    core.submit_pcfx(Time::pcfx(0), device(PcfxPortDevice::Pad))
        .unwrap();
    core.submit_pcfx(
        Time::pcfx(0),
        PcfxHostEvent::Pad {
            port: 0,
            buttons: 0x4801,
        },
    )
    .unwrap();
    io_write(&mut core, 0, 0xe40, 0x6f); // Unmask K-port only.
    io_write(&mut core, 0, 0, 5);
    run_clock(&mut core, 1536);
    let mut initial = core.slot();
    core.save(&mut initial).unwrap();
    let read = controller_read_clock(&mut core);
    assert!(read > 2 * 1536 + 1);
    let mut start = core.slot();
    let mut split = core.slot();
    let (mut scratch, mut cache) = core.hash_tools();
    let peek =
        |core: &System<Pcfx>, address| core.pcfx_peek(PcfxSpace::Io, address, PcfxWidth::Half);

    for (completion, sampled, end) in [
        (read + 1, 0x4801, true),
        (read, 0x7f81, false),
        (read - 1, 0x7f81, false),
    ] {
        core.load(&mut initial).unwrap();
        io_write(&mut core, completion - 1536, 0, 5);
        // The pad word stays latched across a swap. Motion arriving on the
        // completion clock is admitted before sampling and leaves a residue.
        let t = completion * Q;
        core.submit_pcfx(Time::pcfx(t - Q), device(PcfxPortDevice::Mouse))
            .unwrap();
        core.submit_pcfx(
            Time::pcfx(t),
            PcfxHostEvent::Mouse {
                port: 0,
                buttons: 3,
                dx: 130,
                dy: -128,
            },
        )
        .unwrap();
        core.save(&mut start).unwrap();
        let finish = read + 32;
        run_clock(&mut core, finish);
        assert_eq!(core.pcfx_v810().registers()[3], sampled);
        assert_eq!(peek(&core, 0x40), 0x7f81);
        assert_eq!(peek(&core, 0x42), 0xd003);
        assert_eq!(peek(&core, 0), if end { 8 } else { 0 });
        assert_eq!(peek(&core, 0xe00) & 0x10, if end { 0x10 } else { 0 });
        assert_eq!(core.pcfx_v810().interrupts().irq, end.then_some(8));
        let expected = core.state_hash(&mut scratch, &mut cache).unwrap();

        for edge in [t - 1, t, t + 1] {
            core.load(&mut start).unwrap();
            let cut = Time::pcfx(edge);
            assert_eq!(
                core.run_pcfx_with_output(&mut Play, cut, &mut ()),
                RunOutcome::Reached(cut)
            );
            assert_eq!(peek(&core, 0x40), if edge <= t { 0x4801 } else { 0x7f81 });
            core.save(&mut split).unwrap();
            run_clock(&mut core, finish);
            assert_eq!(core.state_hash(&mut scratch, &mut cache).unwrap(), expected);
            core.load(&mut split).unwrap();
            run_clock(&mut core, finish);
            assert_eq!(core.state_hash(&mut scratch, &mut cache).unwrap(), expected);
        }
    }
}

// Single-source (Mednafen), board note 21. Reset drops the line, but both
// the unread word and the transfer started on its completion clock survive.
#[test]
fn controller_reset_keeps_mouse_residue_and_the_next_transfer() {
    use top_core::pcfx::PcfxPortDevice;

    let mut core = boot(false);
    for event in [
        PcfxHostEvent::Device {
            port: 1,
            device: PcfxPortDevice::Mouse,
        },
        PcfxHostEvent::Mouse {
            port: 1,
            buttons: 1,
            dx: -128,
            dy: 130,
        },
    ] {
        core.submit_pcfx(Time::pcfx(0), event).unwrap();
    }
    io_write(&mut core, 0, 0x80, 5);
    io_write(&mut core, 1536, 0x80, 5);
    core.submit_pcfx(Time::pcfx(1600 * Q), PcfxHostEvent::Reset)
        .unwrap();
    let irq = |core: &System<Pcfx>| core.pcfx_peek(PcfxSpace::Io, 0xe00, PcfxWidth::Half) & 0x10;
    let data =
        |core: &System<Pcfx>| core.pcfx_peek(PcfxSpace::Memory, 0x8000_00c0, PcfxWidth::Word);
    run_clock(&mut core, 1536);
    assert_eq!((irq(&core), data(&core)), (0x10, 0xd001_817f));
    run_clock(&mut core, 1610);
    assert_eq!((irq(&core), data(&core)), (0, 0xd001_817f));
    assert_eq!(core.pcfx_peek(PcfxSpace::Io, 0x80, PcfxWidth::Half), 8);

    let mut slot = core.slot();
    core.save(&mut slot).unwrap();
    for _ in 0..2 {
        run_clock(&mut core, 3071);
        assert_eq!((irq(&core), data(&core)), (0, 0xd001_817f));
        run_clock(&mut core, 3072);
        assert_eq!((irq(&core), data(&core)), (0x10, 0xd001_ff03));
        core.load(&mut slot).unwrap();
    }
}

fn king_reg(core: &mut System<Pcfx>, clock: u64, register: u16, data: u16) {
    io_write(core, clock, 0x600, register);
    io_write(core, clock, 0x604, data);
}

fn king_peek(core: &System<Pcfx>, port: u32) -> u32 {
    core.pcfx_peek(PcfxSpace::Io, port, PcfxWidth::Half)
}

fn kram_word(core: &System<Pcfx>, offset: u32) -> u16 {
    use top_huc6272::{KramAddress, KramBank, KramPage};
    core.pcfx_peek_kram(KramAddress::new(KramPage::Zero, KramBank::A, offset))
}

#[test]
fn kram_posted_word_aperture_adpcm_and_raster_causes() {
    let mut core = boot(false);
    // Enable word auto-increment, then fan out a native BC write to the data port.
    king_reg(&mut core, 0, 0x0d, 0);
    io_write(&mut core, 0, 0x606, 4);
    io_write(&mut core, 0, 0x600, 0x0e);
    core.submit_pcfx(
        Time::pcfx(0),
        PcfxHostEvent::Write {
            space: PcfxSpace::Memory,
            address: 0xbc00_0000,
            width: PcfxWidth::Word,
            data: 0x3210_7654,
        },
    )
    .unwrap();
    run_clock(&mut core, 0);
    assert_eq!(kram_word(&core, 0), 0xffff);
    run_clock(&mut core, 2);
    assert_eq!((kram_word(&core, 0), kram_word(&core, 1)), (0x7654, 0xffff));
    run_clock(&mut core, 5);
    assert_eq!(kram_word(&core, 1), 0x3210);

    // Fetch the first word on ADPCM's next base tick. Inclusive end interrupts.
    king_reg(&mut core, 6, 0x59, 0);
    king_reg(&mut core, 6, 0x51, 2);
    king_reg(&mut core, 6, 0x50, 1);
    king_reg(&mut core, 6, 0x44, 2);
    king_reg(&mut core, 6, 0x40, 2);
    io_write(&mut core, 6, 0x600, 0x53);
    run_clock(&mut core, 684);
    assert_eq!(core.pcfx_soundbox().channels[0].word, Some(0x7654));
    assert_eq!(king_peek(&core, 0x604), 1);
    assert_eq!(king_peek(&core, 0x604), 1);
    assert_eq!(king_peek(&core, 0xe00) & 4, 4);
    run_clock(&mut core, 1366);
    assert_eq!(king_peek(&core, 0x600) & 0x800, 0x800);
    assert_eq!(king_peek(&core, 0x600) & 0x800, 0x800);
}

fn boot_mixed_disc() -> System<Pcfx> {
    use top_core::{CdMedia, CdSector, CdTrack};

    let mut sectors = vec![
        CdSector {
            raw: [0; 2352],
            subcode: [0; 96]
        };
        152
    ];
    let mut data = [0; 2048];
    data[..2].copy_from_slice(&[0x12, 0x34]);
    top_mmi_synth::digital::encode_mode1_sector(150, &data, &mut sectors[150].raw);
    for pair in sectors[151].raw.chunks_exact_mut(4) {
        pair.copy_from_slice(&[0x34, 0x12, 0xcc, 0xed]);
    }
    let disc = CdMedia::try_new(
        Box::new([
            CdTrack {
                start: 0,
                index_one: 150,
                data: true,
            },
            CdTrack {
                start: 151,
                index_one: 151,
                data: false,
            },
        ]),
        152,
    )
    .unwrap()
    .with_sectors(sectors.into_boxed_slice())
    .unwrap();
    let bios = PcfxBios::synthetic(fixture::mailbox_image().into_boxed_slice()).unwrap();
    System::pcfx_power_on_with_discs(
        PcfxProfile::console(&bios, false),
        bios,
        NonZeroU64::MIN,
        Box::new([disc]),
    )
    .unwrap()
}

fn scsi_command(core: &mut System<Pcfx>, start: u64, command: &[u8]) -> u64 {
    king_reg(core, start, 0, 4);
    king_reg(core, start, 1, 5);
    king_reg(core, start, 1, 1);
    let mut clock = start + 1;
    for &byte in command {
        king_reg(core, clock, 0, u16::from(byte));
        king_reg(core, clock, 1, 0x11);
        king_reg(core, clock, 1, 1);
        clock += 1;
    }
    run_clock(core, clock - 1);
    clock - 1
}

#[test]
fn scsi_sector_deadline_and_half_dma_beat_restore() {
    use top_core::pcfx::{PcfxTrace, PcfxTraceItem};

    let mut core = boot_mixed_disc();
    let command = scsi_command(&mut core, 1, &[8, 0, 0, 0, 1, 0]);
    let sector = command + u64::from(top_core::pcfx::CD_SECTOR_CLOCKS);
    for (register, value) in [(9, 0), (0x0a, 2), (3, 1), (2, 2), (0x0b, 3), (7, 0)] {
        king_reg(&mut core, command + 1, register, value);
        if register == 0x0a {
            // The count resets to 3FFFF, so its high half is written too.
            io_write(&mut core, command + 1, 0x606, 0);
        }
    }
    run_clock(&mut core, sector - 1);
    assert_eq!(kram_word(&core, 0), 0xffff);
    let mut mid_sector = core.slot();
    core.save(&mut mid_sector).unwrap();

    run_clock(&mut core, sector);
    assert_eq!(kram_word(&core, 0), 0xffff);
    assert_eq!(&core.pcfx_drive().1[..2], &[0x12, 0x34]);
    let mut scratch = core.state_scratch();
    let mut positional = vec![0; core.pcfx_positional_len()];
    core.pcfx_encode(&mut positional, &mut scratch).unwrap();
    let mut tools = core.pcfx_file_tools().unwrap();
    let mut file = vec![0; tools.bound];
    let len = core.pcfx_save_file(&mut file, &mut tools).unwrap();

    let end = Time::pcfx((sector + 12) * Q + 1);
    let finish = |core: &mut System<Pcfx>| {
        let mut exec = Inspect::trace(PcfxTrace::new(128), TableKind::Exact);
        assert_eq!(
            core.run_pcfx_with_output(&mut exec, end, &mut ()),
            RunOutcome::Reached(end)
        );
        assert_eq!(kram_word(core, 0), 0x3412);
        assert_eq!(king_peek(core, 0x600) & 0x2000, 0x2000);
        assert_eq!(king_peek(core, 0xe00) & 4, 4);
        exec.obs
            .items()
            .filter_map(|item| match item {
                PcfxTraceItem::Apply { space, effect }
                    if matches!(
                        space,
                        debug::SCSI_DMA_ACK_LOW | debug::SCSI_DMA_ACK_HIGH | debug::SCSI_DMA_KRAM
                    ) =>
                {
                    Some((space, effect.at, effect.written))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let expected = finish(&mut core);
    assert_eq!(
        expected
            .iter()
            .map(|(space, _, data)| (*space, *data))
            .collect::<Vec<_>>(),
        [
            (debug::SCSI_DMA_KRAM, 0x3412),
            (debug::SCSI_DMA_ACK_HIGH, 0x34)
        ]
    );
    core.pcfx_decode(&positional, &mut scratch).unwrap();
    assert_eq!(finish(&mut core), expected);
    core.pcfx_load_file(&file[..len], &mut tools).unwrap();
    assert_eq!(finish(&mut core), expected);
    core.load(&mut mid_sector).unwrap();
    let complete = finish(&mut core);
    assert_eq!(
        complete[0],
        (debug::SCSI_DMA_ACK_LOW, Time::pcfx(sector * Q), 0x12)
    );
    assert_eq!(&complete[1..], expected.as_slice());
}

#[test]
fn cdda_reaches_soundbox_and_eject_mutes() {
    #[derive(Default)]
    struct Capture(Vec<[i16; 2]>);
    impl AudioSink for Capture {
        fn push(&mut self, batch: PcmBatch<'_>) {
            self.0.extend_from_slice(batch.frames);
        }
    }

    let mut core = boot_mixed_disc();
    io_write(&mut core, 0, 0x12a, 63);
    io_write(&mut core, 0, 0x12c, 63);
    let command = scsi_command(&mut core, 1, &[0x45, 0, 0, 0, 0, 1, 0, 0, 1, 0]);
    run_clock(&mut core, command + 487);
    assert_eq!(core.pcfx_soundbox().line, [0; 2]);
    run_clock(&mut core, command + 488);
    assert_eq!(core.pcfx_soundbox().line, [0x1234, -0x1234]);

    let mut audio = Capture::default();
    let end = Time::pcfx((command + 1000) * Q + 1);
    let mut sink = AvSink {
        video: &mut (),
        audio: &mut audio,
    };
    assert_eq!(
        core.run_pcfx_with_output(&mut Play, end, &mut sink),
        RunOutcome::Reached(end)
    );
    assert!(audio.0.iter().any(|pair| pair[0] > 0 && pair[1] < 0));
    core.submit_pcfx(Time::pcfx((command + 1001) * Q), PcfxHostEvent::Disc(None))
        .unwrap();
    run_clock(&mut core, command + 1001);
    assert_eq!(core.pcfx_drive().0, None);
    assert_eq!(core.pcfx_soundbox().line, [0; 2]);
    core.submit_pcfx(
        Time::pcfx((command + 1002) * Q),
        PcfxHostEvent::Disc(Some(0)),
    )
    .unwrap();
    core.submit_pcfx(Time::pcfx((command + 1003) * Q), PcfxHostEvent::Reset)
        .unwrap();
    run_clock(&mut core, command + 1012);
    assert_eq!(core.pcfx_drive().0, Some(0));
    assert_eq!(core.pcfx_soundbox().line, [0; 2]);
}

#[test]
fn cpu_king_read_wait_keeps_one_receipt_and_steps_the_pointer_once() {
    let mut asm = fixture::Asm::new();
    asm.op32(0x2f, 0, 1, 0x8000); // MOVHI, I/O memory alias
    asm.op32(0x28, 0, 2, 0x0e); // MOVEA, select KRAM data
    asm.op32(0x35, 1, 2, 0x600); // ST.H
    asm.op32(0x31, 1, 3, 0x604); // LD.H
    asm.op32(0x31, 1, 4, 0x604); // LD.H
    asm.op16(0x1a, 0, 0); // HALT
    let image = fixture::boot_image(&asm.finish());
    let bios = PcfxBios::synthetic(image.into_boxed_slice()).unwrap();
    let mut core =
        System::pcfx_power_on(PcfxProfile::console(&bios, false), bios, NonZeroU64::MIN).unwrap();

    king_reg(&mut core, 0, 0x0c, 0);
    io_write(&mut core, 0, 0x606, 4); // Read pointer step +1.
    king_reg(&mut core, 0, 0x0d, 0);
    io_write(&mut core, 0, 0x606, 4);
    king_reg(&mut core, 0, 0x0e, 0x1234);
    io_write(&mut core, 0, 0x604, 0x5678);

    // Search clock cuts for the original grant still pending after the
    // external read wait. This avoids tying the witness to boot fetch cost.
    let mut slot = core.slot();
    let mut waited = false;
    for clock in 0..150 {
        run_clock(&mut core, clock);
        if matches!(core.pcfx_bus_state(), Some((top_v810::BusState::Granted(grant), from, to))
            if grant.beat.address == 0x8000_0604 && to.edge > from.edge + 4 * Q)
        {
            core.save(&mut slot).unwrap();
            waited = true;
            break;
        }
    }
    assert!(waited);
    for _ in 0..2 {
        run_clock(&mut core, 150);
        assert_eq!(core.pcfx_v810().registers()[3], 0x1234);
        assert_eq!(core.pcfx_v810().registers()[4], 0x5678);
        core.load(&mut slot).unwrap();
    }
}

#[test]
fn eject_recovers_at_the_faulting_sector_edge() {
    use top_core::{CdMedia, CdTrack};

    // The TOC is present but its sector provider is unavailable.
    let disc = CdMedia::try_new(
        Box::new([CdTrack {
            start: 0,
            index_one: 150,
            data: true,
        }]),
        151,
    )
    .unwrap();
    let bios = PcfxBios::synthetic(fixture::mailbox_image().into_boxed_slice()).unwrap();
    let mut core = System::pcfx_power_on_with_discs(
        PcfxProfile::console(&bios, false),
        bios,
        NonZeroU64::MIN,
        Box::new([disc]),
    )
    .unwrap();
    let cmd = scsi_command(&mut core, 1, &[8, 0, 0, 0, 1, 0]);
    let sector = cmd + u64::from(top_core::pcfx::CD_SECTOR_CLOCKS);
    let at = Time::pcfx(sector * Q);
    assert!(matches!(
        core.run_pcfx_with_output(&mut Play, Time::pcfx(at.edge + 1), &mut ()),
        RunOutcome::MediaFault { cut, fault } if cut == at && fault.frame == 150
    ));
    assert_eq!(core.cut(), at);
    core.submit_pcfx(at, PcfxHostEvent::Disc(None)).unwrap();
    run_clock(&mut core, sector);
    assert_eq!(core.pcfx_drive().0, None);
}

/// Canonical PCM, rewindable so a stop search can discard its overrun.
#[derive(Default)]
struct Pcm(Vec<[i16; 2]>);

impl top_bus::av::FrameSink for Pcm {
    fn span(&mut self, _: top_bus::av::Span, _: &[top_bus::av::PixelCode]) {}

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.0.extend_from_slice(batch.frames);
    }
}

impl PcfxOutput for Pcm {
    type Mark = usize;

    fn mark(&self) -> usize {
        self.0.len()
    }

    fn rewind(&mut self, mark: usize) {
        self.0.truncate(mark);
    }
}

/// Stops at the first video event at or after the tick it holds.
struct StopAtVideo(u64);

impl Observer for StopAtVideo {
    type Reason = Vec<RuleMatch<()>>;
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}

    fn pcfx_application(&mut self, resource: u16, effect: &Apply) -> Flow<Self::Reason> {
        if resource == debug::VIDEO_TIMING && effect.at.edge >= self.0 {
            Flow::Stop(vec![RuleMatch {
                rule_id: 1,
                reason: (),
            }])
        } else {
            Flow::Continue
        }
    }

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        Flow::Continue
    }
}

impl Rewind for StopAtVideo {
    type Mark = ();
    fn mark(&mut self) {}
    fn rewind(&mut self, (): &()) {}
}

/// A full-level PSG DDA voice over a looping one-word ADPCM stream.
fn boot_sounding() -> System<Pcfx> {
    let mut core = boot(false);
    for (port, value) in [
        (0x102, 0xff),
        (0x10a, 0xff),
        (0x108, 0xdf),
        (0x10c, 0x1f),
        (0x122, 0x3f),
        (0x124, 0x3f),
    ] {
        io_write(&mut core, 0, port, value);
    }
    king_reg(&mut core, 0, 0x0d, 0);
    io_write(&mut core, 0, 0x606, 4);
    io_write(&mut core, 0, 0x600, 0x0e);
    io_write(&mut core, 0, 0x604, 0x7777);
    king_reg(&mut core, 8, 0x59, 0);
    king_reg(&mut core, 8, 0x51, 1);
    king_reg(&mut core, 8, 0x50, 1);
    core
}

fn run_pcm(core: &mut System<Pcfx>, clock: u64, pcm: &mut Pcm) {
    let cut = Time::pcfx(clock * Q + 1);
    assert_eq!(
        core.run_pcfx_with_output(&mut Play, cut, pcm),
        RunOutcome::Reached(cut)
    );
}

#[test]
fn audio_restores_inside_a_partial_batch_and_continues_across_a_stop() {
    const CUT: u64 = 3_000;
    const END: u64 = 12_000;
    // The cut falls between two 48 kHz pairs.
    assert_ne!((CUT * Q) % PcfxTimebase::SAMPLE, 0);
    let mut whole = Pcm::default();
    let mut core = boot_sounding();
    run_pcm(&mut core, END, &mut whole);
    assert!(whole.0.iter().any(|&pair| pair != [0, 0]));
    assert!(core.pcfx_psg().channel(0).unwrap().enabled);

    let mut split = boot_sounding();
    let mut prefix = Pcm::default();
    run_pcm(&mut split, CUT, &mut prefix);
    let mut slot = split.slot();
    split.save(&mut slot).unwrap();
    let mut scratch = split.state_scratch();
    let mut positional = vec![0; split.pcfx_positional_len()];
    split.pcfx_encode(&mut positional, &mut scratch).unwrap();
    let mut tools = split.pcfx_file_tools().unwrap();
    let mut file = vec![0; tools.bound];
    let len = split.pcfx_save_file(&mut file, &mut tools).unwrap();

    let suffix = |core: &mut System<Pcfx>| {
        let mut pcm = Pcm::default();
        run_pcm(core, END, &mut pcm);
        pcm.0
    };
    let expected = whole.0[prefix.0.len()..].to_vec();
    assert_eq!(suffix(&mut split), expected);
    split.load(&mut slot).unwrap();
    assert_eq!(suffix(&mut split), expected);
    split.pcfx_decode(&positional, &mut scratch).unwrap();
    assert_eq!(suffix(&mut split), expected);
    split.pcfx_load_file(&file[..len], &mut tools).unwrap();
    assert_eq!(suffix(&mut split), expected);

    // A debugger stop keeps exactly the canonical prefix.
    split.load(&mut slot).unwrap();
    let mut recovery = split.slot();
    let mut endpoint = split.slot();
    let mut inspect = Inspect::trace(StopAtVideo(6_000 * Q), TableKind::Exact);
    inspect.stopping = true;
    let mut resumed = Pcm::default();
    let end = Time::pcfx(END * Q + 1);
    assert!(matches!(
        split.run_pcfx_stoppable_with_output(
            &mut inspect,
            end,
            &mut recovery,
            &mut endpoint,
            &mut resumed
        ),
        RunOutcome::Stopped { .. }
    ));
    run_pcm(&mut split, END, &mut resumed);
    assert_eq!(resumed.0, expected);
}

#[test]
fn muting_presents_silence_without_changing_state() {
    let state = |core: &mut System<Pcfx>| {
        let (mut scratch, mut cache) = core.hash_tools();
        core.state_hash(&mut scratch, &mut cache).unwrap()
    };
    let mut core = boot_sounding();
    let mut muted = boot_sounding();
    let mix = AudioMix {
        psg: 0,
        adpcm: 0,
        line: false,
    };
    muted.set_pcfx_audio_mix(mix);
    assert_eq!(muted.pcfx_audio_mix(), mix);
    let (mut audible, mut silent) = (Pcm::default(), Pcm::default());
    run_pcm(&mut core, 6_000, &mut audible);
    run_pcm(&mut muted, 6_000, &mut silent);
    assert_eq!(audible.0.len(), silent.0.len());
    assert!(silent.0.iter().all(|&pair| pair == [0, 0]));
    assert_eq!(state(&mut core), state(&mut muted));
}

#[test]
fn debugger_rollback_preserves_the_presentation_mix() {
    let mut baseline = boot_sounding();
    let mut split = boot_sounding();
    let mix = AudioMix {
        psg: 0,
        adpcm: 0,
        line: false,
    };
    baseline.set_pcfx_audio_mix(mix);
    split.set_pcfx_audio_mix(mix);
    let mut expected = Pcm::default();
    let mut actual = Pcm::default();
    run_pcm(&mut baseline, 12_000, &mut expected);
    run_pcm(&mut split, 3_000, &mut actual);

    let mut recovery = split.slot();
    let mut endpoint = split.slot();
    let mut inspect = Inspect::trace(StopAtVideo(6_000 * Q), TableKind::Exact);
    inspect.stopping = true;
    let end = Time::pcfx(12_000 * Q + 1);
    assert!(matches!(
        split.run_pcfx_stoppable_with_output(
            &mut inspect,
            end,
            &mut recovery,
            &mut endpoint,
            &mut actual
        ),
        RunOutcome::Stopped { .. }
    ));
    run_pcm(&mut split, 12_000, &mut actual);
    assert!(expected.0.iter().all(|&pair| pair == [0, 0]));
    assert_eq!(actual.0, expected.0);
}

#[test]
fn fxga_aliases_irq_and_mid_command_state() {
    const IO: u32 = 0x0050_0000;
    const MEM: u32 = 0x8050_0000;
    let bios = PcfxBios::synthetic(fixture::mailbox_image().into_boxed_slice()).unwrap();
    let mut card =
        System::pcfx_power_on(PcfxProfile::fxga(&bios, false), bios, NonZeroU64::MIN).unwrap();
    for (space, base) in [(PcfxSpace::Io, IO), (PcfxSpace::Memory, MEM)] {
        assert_eq!(card.pcfx_peek(space, base, PcfxWidth::Half), 32);
        assert_eq!(card.pcfx_peek(space, base + 0x2e, PcfxWidth::Half), 0x0100);
        assert_eq!(boot(false).pcfx_peek(space, base, PcfxWidth::Half), 0);
    }
    assert_eq!(card.pcfx_peek(PcfxSpace::Io, 0xe80, PcfxWidth::Half), 7);
    for (space, address, width, data) in [
        (PcfxSpace::Memory, MEM + 0x2_0000, PcfxWidth::Half, 0x01a5),
        (PcfxSpace::Io, IO + 0x0c, PcfxWidth::Half, 0x0200),
        (PcfxSpace::Io, 0xe40, PcfxWidth::Half, 0x7e),
        (PcfxSpace::Memory, MEM, PcfxWidth::Word, 0xbeef_a201),
        (PcfxSpace::Memory, 0xf800_0006, PcfxWidth::Half, 0x0008),
    ] {
        card.submit_pcfx(
            Time::pcfx(0),
            PcfxHostEvent::Write {
                space,
                address,
                width,
                data,
            },
        )
        .unwrap();
    }
    let pending = Time::pcfx(1);
    assert_eq!(
        card.run_pcfx_with_output(&mut Play, pending, &mut ()),
        RunOutcome::Reached(pending)
    );
    assert_eq!(card.pcfx_peek(PcfxSpace::Io, IO, PcfxWidth::Half), 30);
    assert_eq!(
        card.pcfx_peek(PcfxSpace::Io, IO + 0x1_0000, PcfxWidth::Half),
        0xa5
    );
    assert_eq!(
        card.pcfx_peek(PcfxSpace::Memory, 0xf800_0004, PcfxWidth::Half),
        8
    );

    let mut saved = card.slot();
    card.save(&mut saved).unwrap();
    let mut scratch = card.state_scratch();
    let mut positional = vec![0; card.pcfx_positional_len()];
    card.pcfx_encode(&mut positional, &mut scratch).unwrap();
    let mut tools = card.pcfx_file_tools().unwrap();
    let mut wire = vec![0; tools.bound];
    let len = card.pcfx_save_file(&mut wire, &mut tools).unwrap();

    let end = Time::pcfx(512 * Q + 1);
    let advance = |card: &mut System<Pcfx>| {
        assert_eq!(
            card.run_pcfx_with_output(&mut Play, end, &mut ()),
            RunOutcome::Reached(end)
        );
        assert_eq!(card.pcfx_peek(PcfxSpace::Io, 0xe00, PcfxWidth::Half) & 1, 1);
        assert_eq!(card.pcfx_v810().interrupts().irq, Some(15));
        assert_eq!(card.pcfx_peek(PcfxSpace::Io, IO, PcfxWidth::Half), 32);
    };
    advance(&mut card);
    card.load(&mut saved).unwrap();
    advance(&mut card);
    card.pcfx_decode(&positional, &mut scratch).unwrap();
    advance(&mut card);
    card.pcfx_load_file(&wire[..len], &mut tools).unwrap();
    advance(&mut card);
}

#[test]
fn fxga_upload_runs_the_last_image_and_fills_unbacked_ram() {
    use top_core::pcfx::{HuExeError, HuExeProgram};

    let data = fixture::huexe_image(0xe00, 4, &[0x21, 0x43, 0x65, 0x87]);
    let bss = fixture::huexe_image(0xe02, 2, &[]);
    let mut asm = fixture::Asm::new();
    asm.op32(0x35, 3, 3, 0); // Store the startup SP at [SP].
    asm.op16(0x1a, 0, 0);
    let executable = fixture::huexe_image(0x8000, 8, &asm.finish());
    let first = HuExeProgram::parse([&data, &bss, &executable]).unwrap();
    let second = HuExeProgram::parse([&bss, &data, &executable]).unwrap();
    let load = |program| {
        let bios = PcfxBios::synthetic(fixture::mailbox_image().into_boxed_slice()).unwrap();
        System::pcfx_power_on_with_program(
            PcfxProfile::fxga(&bios, false),
            bios,
            NonZeroU64::MIN,
            program,
        )
        .unwrap()
    };
    let mut core = load(&first);
    assert_eq!(core.pcfx_v810().pc(), 0x8000);
    assert_eq!(core.pcfx_v810().registers()[3], 0xe00);
    assert_eq!(&core.pcfx_dram()[0xe00..0xe04], &[0x21, 0x43, 0, 0]);
    assert_eq!(&core.pcfx_dram()[0x8006..0x8008], &[0, 0]);
    assert_ne!(
        core.pcfx_replay_fingerprint(),
        load(&second).pcfx_replay_fingerprint()
    );
    let end = Time::pcfx(100 * Q + 1);
    assert_eq!(
        core.run_pcfx_with_output(&mut Play, end, &mut ()),
        RunOutcome::Reached(end)
    );
    assert_eq!(&core.pcfx_dram()[0xe00..0xe04], &[0, 0xe, 0, 0]);

    let outside = fixture::huexe_image(0x1f_ffff, 2, &[]);
    assert_eq!(
        HuExeProgram::parse([outside]).err(),
        Some(HuExeError::SegmentRamRange)
    );
    assert_eq!(
        HuExeProgram::parse([&b"HuEXE001"[..]]).err(),
        Some(HuExeError::Header)
    );
    assert_eq!(
        HuExeProgram::parse::<&[u8]>([]).err(),
        Some(HuExeError::Empty)
    );
}

/// Observes without stopping, which keeps the board on its per-clock path.
struct Watcher {
    traps: u32,
}

impl Observer for Watcher {
    type Reason = ();
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, resource: u16, effect: &Apply) {
        if resource == debug::CPU_EXCEPTION && effect.written == 0xffc0 {
            self.traps += 1;
        }
    }

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<()> {
        Flow::Continue
    }
}

/// How the program of [`boot_busy`] sets the CPU up.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Setup {
    Uncached,
    Cached,
    /// The address trap is on and never matches.
    TrapArmed,
    /// The loop's branch traps, and the handler starts the program again.
    TrapTaken,
}

/// A loop over DRAM and KRAM that reads the KING and VDC-A status ports on each
/// turn, with both VDCs, the timer, the PSG and an ADPCM stream running.
fn boot_busy(cpu: Setup) -> System<Pcfx> {
    let mut asm = fixture::Asm::new();
    asm.op32(0x28, 0, 6, if cpu == Setup::Uncached { 0 } else { 2 }); // MOVEA: ICE.
    asm.op16(0x1c, 24, 6); // LDSR: CHCW.
    if matches!(cpu, Setup::TrapArmed | Setup::TrapTaken) {
        // The loop's branch, or the reset value that nothing here runs.
        let branch = if cpu == Setup::TrapTaken { 64 } else { 0 };
        asm.op32(0x2f, 0, 7, 0xfff0); // MOVHI: the BIOS.
        asm.op32(0x28, 7, 7, branch); // MOVEA
        asm.op16(0x1c, 25, 7); // LDSR: ADTRE.
        asm.op32(0x28, 0, 7, 0x3000); // MOVEA: AE and ID.
        asm.op16(0x1c, 5, 7); // LDSR: PSW.
    }
    asm.op32(0x28, 0, 1, 0x1000); // MOVEA: DRAM pointer.
    asm.op32(0x28, 0, 8, 0x0e); // MOVEA: the KRAM data port.
    let top = asm.offset();
    asm.op16(0x11, 1, 2); // ADD
    asm.op32(0x37, 1, 2, 0); // ST.W
    asm.op32(0x33, 1, 3, 0); // LD.W
    asm.op32(0x39, 0, 4, 0x600); // IN.H: KING.
    asm.op32(0x3d, 0, 8, 0x600); // OUT.H
    asm.op32(0x3d, 0, 2, 0x604); // OUT.H: a posted KRAM write.
    asm.op32(0x39, 0, 9, 0x604); // IN.H: a KRAM read that waits for both.
    asm.op32(0x37, 1, 3, 0x0ff8); // ST.W in the next DRAM page.
    asm.op32(0x39, 0, 5, 0x400); // IN.H: VDC-A, which drops its IRQ.
    assert!(cpu != Setup::TrapTaken || asm.offset() == 64);
    asm.branch(
        5,
        i16::try_from(top).unwrap() - i16::try_from(asm.offset()).unwrap(),
    );
    let bios = fixture::boot_image(&asm.finish()).into_boxed_slice();
    let bios = PcfxBios::synthetic(bios).unwrap();
    let mut core =
        System::pcfx_power_on(PcfxProfile::console(&bios, false), bios, NonZeroU64::MIN).unwrap();
    let mut clock = 0;
    for base in [0x400, 0x500] {
        let mut vdc = |register, data| {
            clock += 24; // Longer than a posted VRAM word waits.
            io_write(&mut core, clock, base, register);
            io_write(&mut core, clock, base + 4, data);
        };
        for (register, data) in [
            (0x09, 0x0010),
            (0x0a, 0x0202),
            (0x0b, 0x041f),
            (0x0c, 0x0302),
            (0x0d, 0x00ef),
            (0x0e, 0x0002),
            (0x06, 0x0050),
            (0x13, 0x0100),
            (0x0f, 0x0011),
            (0x00, 0x0100),
        ] {
            vdc(register, data);
        }
        // One sprite on relative line 40, then a tile row to copy.
        for word in [104, 64, 0x20, 0x0181] {
            vdc(2, word);
        }
        vdc(0x05, 0x00ce);
    }
    for (port, value) in [
        (0x102, 0xff),
        (0x106, 1),
        (0x108, 0xdf),
        (0x10a, 0xff),
        (0x104, 0x31),
        (0x122, 0x3f),
        (0x124, 0x3f),
        (0xf80, 500),
        (0xf00, 3),
    ] {
        clock += 1;
        io_write(&mut core, clock, port, value);
    }
    king_reg(&mut core, clock + 1, 0x59, 0);
    king_reg(&mut core, clock + 1, 0x51, 1);
    king_reg(&mut core, clock + 1, 0x50, 1);
    run_clock(&mut core, clock + 2);
    core
}

#[test]
fn coasting_equals_visiting_every_clock_uncached() {
    coast_against_every_clock(Setup::Uncached);
}

#[test]
fn coasting_equals_visiting_every_clock_cached() {
    coast_against_every_clock(Setup::Cached);
}

#[test]
fn coasting_equals_visiting_every_clock_with_the_trap_armed() {
    coast_against_every_clock(Setup::TrapArmed);
}

#[test]
fn coasting_equals_visiting_every_clock_with_the_trap_taken() {
    coast_against_every_clock(Setup::TrapTaken);
}

fn coast_against_every_clock(cpu: Setup) {
    let saved = |core: &System<Pcfx>| {
        let mut tools = core.pcfx_file_tools().unwrap();
        let mut image = vec![0; tools.bound];
        let len = core.pcfx_save_file(&mut image, &mut tools).unwrap();
        image.truncate(len);
        image
    };
    let (mut fast, mut exact) = (boot_busy(cpu), boot_busy(cpu));
    assert_eq!(saved(&fast), saved(&exact));
    let (mut heard, mut expected) = (Pcm::default(), Pcm::default());
    let mut watch = Inspect::trace(Watcher { traps: 0 }, TableKind::Exact);
    let mut edge = fast.cut().edge;
    // Cuts off the clock grid, from a few clocks to several lines apart.
    for step in [1, 7, 97, 1009, 4099, 20_011, 65_537]
        .into_iter()
        .cycle()
        .take(84)
    {
        edge += step * 1237;
        let cut = Time::pcfx(edge);
        assert_eq!(
            fast.run_pcfx_with_output(&mut Play, cut, &mut heard),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_pcfx_with_output(&mut watch, cut, &mut expected),
            RunOutcome::Reached(cut)
        );
        assert!(
            saved(&fast) == saved(&exact),
            "{cpu:?}, state at edge {edge}"
        );
    }
    assert_eq!(watch.obs.traps > 0, cpu == Setup::TrapTaken);
    assert_eq!(heard.0, expected.0);
    assert!(heard.0.iter().any(|&pair| pair != [0; 2]));
}
