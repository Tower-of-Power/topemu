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

/// The guest IPL reads the synthetic volume, uploads every RAM bank, and
/// enters the user program. Covers the decoder, the CD transfer path, DMA
/// uploads and the sound-bus release.
#[test]
fn baseline_mode1_volume_boot_and_uploads() {
    let (system, _) = volume_system();
    let actual = capture_run(system, TableKind::Fast, 16 * Grid::FIELD);
    assert_eq!(
        actual,
        Baseline {
            trace: 0xa21b_dbc4_5be8_739f,
            file: 0xd4d9_16d6_6a8f_0476,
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
    let actual = capture_run(batch_fixture(), TableKind::Exact, 4 * Grid::FIELD);
    assert_eq!(
        actual,
        Baseline {
            trace: 0x504d_76ee_22e3_8de6,
            file: 0x754e_dd43_aa92_2df1,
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
    let mut system = boot(&[0x60fe]);
    let pattern: Vec<u8> = (0..=u8::MAX)
        .map(|i| i.wrapping_mul(0x35).wrapping_add(0x11))
        .collect();
    let machine = &mut system.machine.sys;
    assert!(machine.memory.ram[board::PCM].write(0, &pattern));
    sound_program(machine, 0, &sound_rig_parity_program());
    let actual = capture_run(system, TableKind::Exact, 32 * Grid::OUTPUT_PAIR);
    assert_eq!(
        actual,
        Baseline {
            trace: 0x8abb_8c9d_2719_5fbd,
            file: 0x1fae_3697_7108_5fb6,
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
