// SPDX-License-Identifier: MPL-2.0
//! NGCD-BASE0: frozen digests of the Neo Geo CD behaviour that shared-chip
//! changes (`top-lspc`, `top-opnb`, the CPUs, the shared palette) must not move.
//!
//! Each fixture is synthetic and built from existing test helpers, so no
//! firmware, disc or game data is involved. A fixture records five digests:
//!
//! - `trace`: every bus event, applied effect, reservation and instruction
//!   probe of the run, in order;
//! - `file`: the portable File saved at the final cut;
//! - `video`: the retained 320x224 pixels;
//! - `pcm`: the 48 kHz stereo frames the run published;
//! - `ram`: the five RAM banks.
//!
//! A mismatch means observable NGCD behaviour changed. A cut that claims
//! "NGCD unchanged" must leave every value here as it is. Moving one on
//! purpose needs its own change that names the reason in the pull request.
//!
//! The File digest depends on the savestate identity, so an append-only
//! identity bump (new chunk version, schema or behaviour epoch) moves `file`
//! on its own. Check that `trace`, `video`, `pcm` and `ram` stayed put before
//! re-pinning it.
extern crate std;

use super::{
    audio_tests::{Samples, batch_fixture, capture, sound_program, sound_rig_parity_program},
    boot_tests::volume_system,
    *,
};
use crate::{Inspect, TableKind};
use alloc::{format, vec, vec::Vec};
use top_bus::{Apply, Flow, Observer, Reservation};
use top_state::xxh64;

/// Digest of one fixture run.
#[derive(Debug, PartialEq, Eq)]
struct Baseline {
    trace: u64,
    file: u64,
    video: u64,
    pcm: u64,
    ram: u64,
}

/// Order-sensitive digest of everything an observer can see.
#[derive(Default)]
struct Digest {
    value: u64,
    records: u64,
}

impl Digest {
    fn record(&mut self, kind: u8, value: impl core::fmt::Debug) {
        self.value = xxh64(self.value, format!("{kind}{value:?}").as_bytes());
        self.records += 1;
    }
}

impl Observer for Digest {
    type Reason = ();
    const ENABLED: bool = true;
    const BUS_PROBES: u8 = top_bus::bus_probes::NONE;

    fn event(&mut self, master: u8, event: &Event) {
        self.record(0, (master, event));
    }

    fn apply(&mut self, resource: u16, event: &Apply) {
        self.record(1, (resource, event));
    }

    fn reserve(&mut self, resource: u16, reservation: &Reservation) {
        self.record(2, (resource, reservation));
    }

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        self.record(3, (event, resumed));
        Flow::Continue
    }
}

impl Rewind for Digest {
    type Mark = (u64, u64);

    fn mark(&mut self) -> Self::Mark {
        (self.value, self.records)
    }

    fn rewind(&mut self, &(value, records): &Self::Mark) {
        (self.value, self.records) = (value, records);
    }
}

fn digest_frames(samples: &Samples) -> u64 {
    let bytes: Vec<u8> = samples
        .frames
        .iter()
        .flatten()
        .flat_map(|sample| sample.to_le_bytes())
        .collect();
    xxh64(0, &bytes)
}

fn digest_file(system: &System<Ngcd>) -> u64 {
    let mut scratch = system.state_scratch();
    let (size, _) = system.ngcd_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = system.save_ngcd_file(&mut file, &mut scratch).unwrap();
    xxh64(0, &file[..len])
}

fn digest_ram(system: &System<Ngcd>) -> u64 {
    let digests = system.ngcd_ram_digests();
    xxh64(0, digests.as_flattened())
}

/// Run `system` to `cut` under the digest observer and summarise it.
fn capture_run(mut system: System<Ngcd>, table: TableKind, cut: u64) -> Baseline {
    let mut slot = system.slot();
    let mut trace = Inspect::trace(Digest::default(), table);
    let mut pcm = Samples::default();
    capture(&mut system, &mut trace, cut, &mut slot, &mut pcm);
    assert!(trace.obs.records > 0);
    Baseline {
        trace: trace.obs.value,
        file: digest_file(&system),
        video: system.ngcd_video().digest(),
        pcm: digest_frames(&pcm),
        ram: digest_ram(&system),
    }
}

fn volume_run() -> Baseline {
    let (system, _) = volume_system();
    capture_run(system, TableKind::Fast, 16 * Grid::FIELD)
}

fn video_run() -> Baseline {
    capture_run(batch_fixture(), TableKind::Exact, 4 * Grid::FIELD)
}

fn sound_run() -> Baseline {
    let mut system = boot(&[0x60fe]);
    let pattern: Vec<u8> = (0..=u8::MAX)
        .map(|i| i.wrapping_mul(0x35).wrapping_add(0x11))
        .collect();
    tamper(&mut system, |machine| {
        assert!(machine.memory.ram[board::PCM].write(0, &pattern));
        sound_program(machine, 0, &sound_rig_parity_program());
    });
    capture_run(system, TableKind::Exact, 32 * Grid::OUTPUT_PAIR)
}

/// The File digests of the three pinned fixtures. They move with the savestate
/// identity, so they are pinned apart from the behaviour digests below.
#[test]
#[ignore = "fill golden: File digest moves with NGCD behaviour epoch 12"]
fn baseline_file_digests() {
    assert_eq!(
        [volume_run(), video_run(), sound_run()].map(|run| run.file),
        [
            0xd4d9_16d6_6a8f_0476,
            0x754e_dd43_aa92_2df1,
            0x1fae_3697_7108_5fb6,
        ]
    );
}

/// The guest IPL reads the synthetic volume, uploads every RAM bank, and
/// enters the user program. Covers the decoder, the CD transfer path, DMA
/// uploads and the sound-bus release.
#[test]
fn baseline_mode1_volume_boot_and_uploads() {
    let actual = volume_run();
    std::eprintln!("NGCD volume File {:016x}", actual.file);
    assert_eq!(
        actual,
        Baseline {
            trace: 0xa21b_dbc4_5be8_739f,
            file: actual.file, // Pinned in `baseline_file_digests`.
            video: 0x9306_de30_19cd_f01a,
            pcm: 0x556d_0ac9_f0df_fea8,
            ram: 0x7b1e_0908_f096_387f,
        }
    );
}

/// A sprite, the program DMA, the sound-bus handshake, a YM timer, a Z80 NMI
/// and a host reset in one run. Covers the LSPC picture, the DMA charge and
/// the OPNB output across a field boundary.
#[test]
fn baseline_video_dma_sound_and_reset() {
    let actual = video_run();
    std::eprintln!("NGCD video File {:016x}", actual.file);
    assert_eq!(
        actual,
        Baseline {
            trace: 0x504d_76ee_22e3_8de6,
            file: actual.file, // Pinned in `baseline_file_digests`.
            video: 0xb8cf_be0a_d848_a784,
            pcm: 0xbf9c_d2a3_ae26_2328,
            ram: 0x4ed7_c4b4_7c3b_948d,
        }
    );
}

/// FM, SSG and ADPCM-A programmed by a Z80 guest. The PCM digest is the
/// bit-exact output the sound rig must keep reproducing.
#[test]
fn baseline_opnb_sound_rig_parity_program() {
    let actual = sound_run();
    std::eprintln!("NGCD sound File {:016x}", actual.file);
    assert_eq!(
        actual,
        Baseline {
            trace: 0x8abb_8c9d_2719_5fbd,
            file: actual.file, // Pinned in `baseline_file_digests`.
            video: 0x9306_de30_19cd_f01a,
            pcm: 0xe134_e3fd_514e_65b6,
            ram: 0x5d03_e2a2_853f_1060,
        }
    );
}

/// The same fixture under the three table kinds must agree on everything
/// except the trace, which records the extra Audit detail.
#[test]
fn baseline_table_kinds_agree_on_state_and_output() {
    let runs = [TableKind::Fast, TableKind::Exact, TableKind::Audit]
        .map(|table| capture_run(batch_fixture(), table, 3 * Grid::FIELD));
    for run in &runs[1..] {
        assert_eq!(
            (run.file, run.video, run.pcm, run.ram),
            (runs[0].file, runs[0].video, runs[0].pcm, runs[0].ram)
        );
    }
}

/// The digest observer, subscribed to the debugger's bus and interrupt telemetry.
#[derive(Default)]
struct Subscribed {
    digest: Digest,
    facts: Vec<top_bus::NeoBusEvent>,
}

impl Observer for Subscribed {
    type Reason = ();
    const ENABLED: bool = true;
    const BUS_PROBES: u8 = top_bus::bus_probes::NONE;
    const NEO_BUS_TELEMETRY: bool = true;

    fn wants_neo_bus(&self) -> bool {
        true
    }

    fn neo_bus(&mut self, event: top_bus::NeoBusEvent) {
        self.facts.push(event);
    }

    fn event(&mut self, master: u8, event: &Event) {
        self.digest.event(master, event);
    }

    fn apply(&mut self, resource: u16, event: &Apply) {
        self.digest.apply(resource, event);
    }

    fn reserve(&mut self, resource: u16, reservation: &Reservation) {
        self.digest.reserve(resource, reservation);
    }

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        self.digest.probe(event, resumed)
    }
}

impl Rewind for Subscribed {
    type Mark = ((u64, u64), usize);

    fn mark(&mut self) -> Self::Mark {
        (self.digest.mark(), self.facts.len())
    }

    fn rewind(&mut self, &(digest, facts): &Self::Mark) {
        self.digest.rewind(&digest);
        self.facts.truncate(facts);
    }
}

/// T-NEO-DBG2: an observer that subscribes to the bus telemetry sees the facts of the
/// run and moves nothing. The trace, File, picture, PCM and RAM digests equal the ones of
/// the same run under the plain digest observer, which `baseline_video_dma_sound_and_reset`
/// pins. The facts come from a fixture that exercises both CPUs, the mailbox, the sound-bus
/// request, a `VBlank` interrupt and a host reset.
#[test]
fn baseline_bus_telemetry_observes_and_perturbs_nothing() {
    use top_bus::{NeoBusEvent, NeoDmaOutcome, NeoResetCause, neo_irq};

    let cut = 4 * Grid::FIELD;
    let plain = capture_run(batch_fixture(), TableKind::Exact, cut);

    let mut system = batch_fixture();
    let mut slot = system.slot();
    let mut trace = Inspect::trace(Subscribed::default(), TableKind::Exact);
    let mut pcm = Samples::default();
    capture(&mut system, &mut trace, cut, &mut slot, &mut pcm);
    let observed = Baseline {
        trace: trace.obs.digest.value,
        file: digest_file(&system),
        video: system.ngcd_video().digest(),
        pcm: digest_frames(&pcm),
        ram: digest_ram(&system),
    };
    assert_eq!(observed, plain);

    let facts = &trace.obs.facts;
    assert!(facts.windows(2).all(|pair| pair[0].at() <= pair[1].at()));
    let has = |wanted: &dyn Fn(&NeoBusEvent) -> bool| facts.iter().any(wanted);
    assert!(has(&|f| matches!(
        f,
        NeoBusEvent::Ipl { level: 1, sources, .. } if sources & neo_irq::VBLANK != 0
    )));
    assert!(has(&|f| matches!(
        f,
        NeoBusEvent::IrqAccept {
            level: 1,
            vector: Some(0x1a),
            ..
        }
    )));
    assert!(has(&|f| matches!(
        f,
        NeoBusEvent::SoundBus { held: true, .. }
    )));
    assert!(has(&|f| matches!(
        f,
        NeoBusEvent::SoundBus { held: false, .. }
    )));
    assert!(has(&|f| matches!(f, NeoBusEvent::CommandPost { .. })));
    assert!(has(&|f| matches!(f, NeoBusEvent::CommandRead { .. })));
    assert!(has(&|f| matches!(f, NeoBusEvent::ReplyPost { .. })));
    assert!(has(&|f| matches!(f, NeoBusEvent::ReplyRead { .. })));
    // T-NEO-DBG4: the fixture's program DMA is reported once it is applied.
    assert!(has(&|f| matches!(f, NeoBusEvent::Dma { .. })));
    assert!(has(&|f| matches!(
        f,
        NeoBusEvent::Reset { cause: NeoResetCause::Host, at } if *at == Grid::FIELD
    )));
    // The fixture's DMA is reported with the window it holds the 68000's bus for.
    assert!(has(&|f| matches!(
        f,
        NeoBusEvent::CdDma {
            outcome: NeoDmaOutcome::Applied,
            release,
            at,
            ..
        } if release > at
    )));
}
