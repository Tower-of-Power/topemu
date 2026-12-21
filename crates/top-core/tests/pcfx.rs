// SPDX-License-Identifier: MPL-2.0
use std::num::NonZeroU64;

use top_bus::av::{AudioSink, AvSink, FieldWriter, PcmBatch, SourceId, SourceLine, SourceSpan};
use top_core::{
    Apply, Event, Flow, Inspect, Observer, Play, ProbeEvent, Rewind, RuleMatch, RunOutcome,
    SubmitError, System, TableKind, Time,
    pcfx::{Pcfx, PcfxBios, PcfxHostEvent, PcfxProfile, PcfxSpace, PcfxWidth, debug},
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
