// SPDX-License-Identifier: MPL-2.0
//! Authored 32X CD paths. No external firmware or game media.
extern crate std;
use super::{
    Power, Profile, S32xCdFirmware, S32xCdMode1Config, S32xFirmware,
    tests::{build, power},
};
use crate::{CdBios, CdBiosStatus, CdModel, CdRegion, CdToc, CdTrack, TableKind, Time, mcd::Boot};
use crate::{CdSector, Inspect, Rewind, RunOutcome, System};
use alloc::{boxed::Box, vec, vec::Vec};
use core::{convert::Infallible, num::NonZeroU64};
use sha2::{Digest, Sha256};
use top_bus::{Apply, Class, Event, Flow, Observer, ProbeEvent, SourceId};

#[derive(Default, Clone, Debug, Eq, PartialEq)]
struct Handoff {
    beats: Vec<Apply>,
    pins: Vec<(u64, bool)>,
    grants: Vec<u64>,
    high: bool,
    token: bool,
    pc: [u32; 10],
}

impl Observer for Handoff {
    type Reason = Infallible;
    const ENABLED: bool = true;
    fn event(&mut self, master: u8, event: &Event) {
        if master != 5 || self.beats.is_empty() {
            return;
        }
        match *event {
            Event::Adapter {
                observation:
                    top_bus::AdapterObservation::DreqPin {
                        channel: top_bus::DreqChannel::Dreq0,
                        level,
                    },
                at,
                ..
            } => self.pins.push((at, level)),
            Event::Cycle { grant, .. } => self.grants.push(grant),
            _ => {}
        }
    }
    fn apply(&mut self, storage: u16, e: &Apply) {
        // A Main operation also emits one Start and effect per MD resource.
        // Count only the actual storage strobe, once per endpoint.
        let stream = match (e.source, e.addr) {
            (SourceId::Master(0), 0xa1_5110 | 0xa1_5112) | (SourceId::Master(5), 0x2000_4012) => {
                storage == crate::Storage::X32AdapterControl as u16
                    || storage == crate::Storage::X32Dreq as u16
            }
            (SourceId::Master(5), 0x2600_2100..=0x2600_213f) => {
                storage == crate::Storage::X32Sdram as u16
            }
            (SourceId::Master(0), 0x20_0000..=0x20_003f) => {
                storage == crate::Storage::CdWordRam as u16
                    && e.class == Class::Sample
                    && !self.beats.is_empty()
            }
            _ => false,
        };
        if stream {
            self.beats.push(*e);
        }
        if storage == crate::Storage::X32Comm as u16
            && e.source == SourceId::Master(0)
            && e.class == Class::Change
        {
            match e.addr {
                0x00a1_5120 => self.high = e.written == 0x5f43,
                0x00a1_5122 => self.token |= self.high && e.written == 0x445f,
                _ => {}
            }
        }
    }
    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Infallible> {
        if let ProbeEvent::Insn { master, pc, .. } = *event {
            self.pc[usize::from(master)] = pc;
        }
        Flow::Continue
    }
}
impl Rewind for Handoff {
    type Mark = Self;
    fn mark(&mut self) -> Self {
        self.clone()
    }
    fn rewind(&mut self, mark: &Self) {
        self.clone_from(mark);
    }
}

fn fixture() -> Power<'static> {
    disc_fixture(
        "pure-disc.bin",
        ["doubles/sh-master.bin", "doubles/sh-slave.bin"],
    )
}

pub(super) fn disc_fixture(disc: &str, sh: [&str; 2]) -> Power<'static> {
    disc_fixture_in(&fixture_dir(), disc, sh)
}

pub(super) fn disc_fixture_in(dir: &std::path::Path, disc: &str, sh: [&str; 2]) -> Power<'static> {
    let image = |name| fixture_image(dir, name);
    let mut p = power(Boot::Disc, Profile::Exact);
    p.firmware = S32xCdFirmware {
        cd: CdBios::new(
            image("doubles/cd-bios.bin"),
            CdRegion::Usa,
            CdModel::Model1,
            CdBiosStatus::Candidate,
        )
        .unwrap(),
        adapter: S32xFirmware {
            overlay: image("doubles/x32-vectors.bin").try_into().unwrap(),
            master: image(sh[0]).try_into().unwrap(),
            slave: image(sh[1]).try_into().unwrap(),
        },
    };
    let bin = image(disc);
    let mut sectors = vec![
        CdSector {
            raw: [0; 2352],
            subcode: [0; 96]
        };
        150
    ];
    sectors.extend(bin.chunks_exact(2352).map(|raw| CdSector {
        raw: raw.try_into().unwrap(),
        subcode: [0; 96],
    }));
    p.discs[0] = CdToc::new(
        Box::new([CdTrack {
            start: 0,
            index_one: 150,
            data: true,
        }]),
        166,
    )
    .unwrap()
    .with_sectors(sectors.into())
    .unwrap()
    .with_fingerprint(Sha256::digest(&bin).into());
    p
}

fn fixture_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(
        std::env::var_os("TOP_32XCD_FIXTURE_DIR").expect("build testroms/32xcd first"),
    )
}

fn fixture_image(dir: &std::path::Path, name: &str) -> Box<[u8]> {
    let bytes = std::fs::read(dir.join(name)).unwrap();
    let line = alloc::format!("{:x}  {name}", sha1::Sha1::digest(&bytes));
    assert!(
        include_str!("../../../../testroms/32xcd/SHA1SUMS")
            .lines()
            .any(|entry| entry == line)
    );
    bytes.into_boxed_slice()
}

#[test]
#[ignore = "build testroms/32xcd and set TOP_32XCD_FIXTURE_DIR"]
fn pure_disc_handoff_and_sh_sentinels() {
    let mut system = build(fixture()).unwrap();
    let mut inspect = Inspect::trace(Handoff::default(), TableKind::Exact);
    let mut recovery = system.slot();
    let mut before = system.slot();
    for field in 1..=90 {
        let target = Time::md(field * 262 * 10_260);
        if inspect.obs.beats.is_empty() {
            system.save(&mut before).unwrap();
        }
        assert_eq!(
            system.run_until(&mut inspect, target, &mut recovery),
            RunOutcome::Reached(target)
        );
        let m = &system.machine.sys;
        let main = &m.md.work_ram()[..20];
        assert_ne!(&main[..4], b"FAIL", "{:x?}", inspect.obs);
        if &main[..4] == b"PASS" {
            assert!(inspect.obs.token);
            verify_handoff(m);
            verify_stream(&inspect.obs);
            std::eprintln!("C2 PASS by field {field}, 32 DMA words, checksum 0x13e7a550");
            let mut hash = system.hash_tools();
            let expected = system.state_hash(&mut hash.0, &mut hash.1).unwrap();
            let trace = inspect.obs;
            system.load(&mut before).unwrap();
            let mut replay = Inspect::trace(Handoff::default(), TableKind::Exact);
            let mut cuts: Vec<_> = trace
                .beats
                .iter()
                .map(|b| b.at.edge)
                .chain(trace.pins.iter().map(|&(at, _)| at))
                .chain(trace.grants.iter().copied())
                .filter(|&t| t > system.cut().edge)
                .flat_map(|at| [at - 1, at, at + 1])
                .collect();
            cuts.sort_unstable();
            cuts.dedup();
            let file_cut = cuts[cuts.len() / 2];
            let mut file_tools = system.x32cd_file_tools(0).unwrap();
            let mut file = vec![0; file_tools.size_bound()];
            let mut saved = system.slot();
            for at in cuts {
                let t = Time::md(at);
                assert_eq!(
                    system.run_until(&mut replay, t, &mut recovery),
                    RunOutcome::Reached(t)
                );
                if at == file_cut {
                    let len = system.save_x32cd_file(&mut file, &mut file_tools).unwrap();
                    system
                        .load_x32cd_file(&file[..len], &mut file_tools)
                        .unwrap_or_else(|e| panic!("File restore at {at}: {e:?}"));
                } else {
                    system.save(&mut saved).unwrap();
                    system
                        .load(&mut saved)
                        .unwrap_or_else(|e| panic!("Slot restore at {at}: {e:?}"));
                }
            }
            assert_eq!(
                system.run_until(&mut replay, target, &mut recovery),
                RunOutcome::Reached(target)
            );
            assert_eq!(replay.obs.beats, trace.beats);
            assert_eq!(replay.obs.grants, trace.grants);
            assert_eq!(replay.obs.pins, trace.pins);
            assert_eq!(
                system.state_hash(&mut hash.0, &mut hash.1).unwrap(),
                expected
            );
            return;
        }
    }
    panic!("C2 timeout: {:x?}", inspect.obs);
}

fn verify_stream(trace: &Handoff) {
    let mut counts = [0_u32; 4];
    let mut exhausted = false;
    for beat in &trace.beats {
        let (phase, first, stride, class) = match beat.addr {
            0xa1_5110 => {
                if beat.class == Class::Change {
                    assert_eq!(beat.written, 32);
                } else {
                    assert_eq!(counts[1], 32);
                    assert_eq!(beat.sampled, 0);
                    exhausted = true;
                }
                continue;
            }
            0xa1_5112 => (1, 0xa1_5112, 0, Class::Change),
            0x2000_4012 => (2, 0x2000_4012, 0, Class::Sample),
            0x2600_2100..=0x2600_213f => (3, 0x2600_2100, 2, Class::Change),
            _ => (0, 0x20_0000, 2, Class::Sample),
        };
        let index = counts[phase];
        assert_eq!(beat.addr, first + stride * index);
        assert_eq!(beat.class, class);
        let value = if class == Class::Sample {
            beat.sampled
        } else {
            beat.written
        };
        assert_eq!(value, 0x8123 + index * 0x101);
        counts[phase] += 1;
        assert!(counts.windows(2).all(|p| p[0] >= p[1]));
    }
    assert!(exhausted);
    assert_eq!(counts, [32; 4]);
    assert_eq!(trace.grants.len(), 64);
    assert!(trace.pins.iter().any(|&(_, level)| level));
}

pub(super) fn verify_handoff(m: &super::Machine) {
    verify_transfer(m);
    assert_eq!(&m.md.work_ram()[16..20], b"RVRV");
}

fn verify_transfer(m: &super::Machine) {
    let main = &m.md.work_ram()[..16];
    let mut results = [0; 0x140];
    m.slot.island.blocks(|b| {
        if b.id().path == *b"X32 " {
            results.copy_from_slice(&b.bytes()[0x2000..0x2140]);
        }
    });
    assert_eq!(&main[4..12], b"M_OKS_OK");
    assert_eq!(&results[..8], b"MASTSLAV");
    assert_eq!(&results[8..16], &[6, 0, 0, 0, 6, 0, 4, 0]);
    assert_eq!(&results[16..20], &0x13e7_a550_u32.to_be_bytes());
    assert_eq!(&main[12..16], &results[16..20]);
    for (i, word) in results[0x100..].chunks_exact(2).enumerate() {
        assert_eq!(
            word,
            (0x8123 + u16::try_from(i).unwrap() * 0x101).to_be_bytes()
        );
    }
}

#[test]
#[ignore = "build testroms/32xcd and set TOP_32XCD_FIXTURE_DIR"]
fn pure_disc_handoff_and_sh_sentinels_play() {
    let mut p = fixture();
    p.profile = Profile::Play;
    let mut system = build(p).unwrap();
    let mut recovery = system.slot();
    let mut before = system.slot();
    for field in 1..=90 {
        let target = Time::md(field * 262 * 10_260);
        system.save(&mut before).unwrap();
        assert_eq!(
            system.run_until(&mut crate::Play, target, &mut recovery),
            RunOutcome::Reached(target)
        );
        let m = &system.machine.sys;
        let main = &m.md.work_ram()[..20];
        assert_ne!(&main[..4], b"FAIL");
        if &main[..4] != b"PASS" {
            continue;
        }
        // The slave writes SLAVE_SEEN only after both halves of _CD_
        // matched. This survives the master replacing the token with M_OK.
        assert_eq!(&m.slot.island.cd_comm()[12..14], b"SC");
        verify_handoff(m);
        let fifo = m.slot.island.cd_fifo();
        assert!(fifo.programmed && !fifo.armed && !fifo.pin);
        assert_eq!(fifo.count, 0);
        std::eprintln!("C2 Play PASS by field {field}, 32 DMA words, checksum 0x13e7a550");
        let mut hash = system.hash_tools();
        let expected = system.state_hash(&mut hash.0, &mut hash.1).unwrap();
        system.load(&mut before).unwrap();
        assert_eq!(
            system.run_until(&mut crate::Play, target, &mut recovery),
            RunOutcome::Reached(target)
        );
        assert_eq!(
            system.state_hash(&mut hash.0, &mut hash.1).unwrap(),
            expected
        );

        // Probe natural slice boundaries so the extra cuts do not change
        // Play visibility. Replay from both sides of the FIFO drain.
        system.load(&mut before).unwrap();
        let mut tools = system.x32cd_file_tools(0).unwrap();
        let mut file = vec![0; tools.size_bound()];
        for armed in [true, false] {
            loop {
                let next = Time::md(system.cut().edge + 10_260);
                assert!(next.edge < target.edge, "missing DREQ armed={armed}");
                assert_eq!(
                    system.run_until(&mut crate::Play, next, &mut recovery),
                    RunOutcome::Reached(next)
                );
                let fifo = system.machine.sys.slot.island.cd_fifo();
                if fifo.programmed && fifo.armed == armed {
                    break;
                }
            }
            let at = system.cut();
            let len = system.save_x32cd_file(&mut file, &mut tools).unwrap();
            assert_eq!(
                system.run_until(&mut crate::Play, target, &mut recovery),
                RunOutcome::Reached(target)
            );
            assert_eq!(
                system.state_hash(&mut hash.0, &mut hash.1).unwrap(),
                expected
            );
            system.load_x32cd_file(&file[..len], &mut tools).unwrap();
            assert_eq!(system.cut(), at);
        }
        assert_eq!(
            system.run_until(&mut crate::Play, target, &mut recovery),
            RunOutcome::Reached(target)
        );
        assert_eq!(
            system.state_hash(&mut hash.0, &mut hash.1).unwrap(),
            expected
        );
        return;
    }
    panic!(
        "Play C2 timeout, COMM {:x?}",
        system.machine.sys.slot.island.cd_comm()
    );
}

// crates/top-core/src/x32cd/mod.rs register map and note 8 (single-source, ares; CART polarity official).
// The guest probes BIOS and PRG before ADEN, after ADEN and with RV set.
// PASS also requires the fixed gate, CART=0 boot and relocated Word RAM.
#[test]
#[ignore = "build testroms/32xcd and set TOP_32XCD_FIXTURE_DIR"]
fn mode1_cart_handoff_and_checksum() {
    for profile in [Profile::Exact, Profile::Play] {
        let p = fixture();
        let mut system = System::power_on_32xcd_mode1(
            S32xCdMode1Config::new(p.board, p.options, profile, p.firmware, p.discs, p.inserted),
            top_cart::Image::from_raw(fixture_image(&fixture_dir(), "mode1.32x")),
            Box::default(),
            &[],
            None,
            NonZeroU64::MIN,
        )
        .unwrap();
        let mut recovery = system.slot();
        let mut inspect = Inspect::trace(Handoff::default(), TableKind::Exact);
        for field in 1..=90 {
            let target = Time::md(field * 262 * 10_260);
            let outcome = match profile {
                Profile::Exact => system.run_until(&mut inspect, target, &mut recovery),
                Profile::Play => system.run_until(&mut crate::Play, target, &mut recovery),
            };
            assert_eq!(outcome, RunOutcome::Reached(target));
            let m = &system.machine.sys;
            let main = &m.md.work_ram()[..16];
            assert_ne!(&main[..4], b"FAIL", "{profile:?}, field {field}");
            if &main[..4] == b"PASS" {
                if profile == Profile::Exact {
                    assert!(!inspect.obs.token);
                }
                assert_ne!(&m.slot.island.cd_comm()[12..14], b"SC");
                verify_transfer(m);
                let fifo = m.slot.island.cd_fifo();
                assert!(fifo.programmed && !fifo.armed && !fifo.pin);
                assert_eq!(fifo.count, 0);
                std::eprintln!("C2 Mode 1 {profile:?} PASS by field {field}, checksum 0x13e7a550");
                break;
            }
            assert!(field < 90, "{profile:?} timed out with mailbox {main:02x?}");
        }
    }
}

// Single-source F, crates/top-cart/src/x32cd/ram_cart.rs. The guest checks both SH
// responses after RV releases and checks that neither read completes early.
#[test]
#[ignore = "build testroms/32xcd and set TOP_32XCD_FIXTURE_DIR"]
fn pcb_boot_stack() {
    for profile in [Profile::Play, Profile::Exact] {
        let mut p = disc_fixture(
            "pcb-boot-stack.bin",
            ["doubles/pcb-master.bin", "doubles/pcb-slave.bin"],
        );
        p.profile = profile;
        p.pcb = Some((
            crate::PcbConfig {
                capacity: crate::PcbCapacity::Mib16,
                slot: crate::PcbSlot::FIRST,
                write_protected: false,
            },
            Box::default(),
        ));
        let mut system = build(p).unwrap();
        let mut recovery = system.slot();
        let mut trace = Inspect::trace(crate::Silent, TableKind::Exact);
        for field in 1..=35 {
            let target = Time::md(field * 262 * 10_260);
            let outcome = match profile {
                Profile::Play => system.run_until(&mut crate::Play, target, &mut recovery),
                Profile::Exact => system.run_until(&mut trace, target, &mut recovery),
            };
            assert_eq!(outcome, RunOutcome::Reached(target));
            let machine = &system.machine.sys;
            let main = &machine.md.work_ram()[..12];
            assert_ne!(&main[..4], b"FAIL", "{profile:?} at field {field}");
            if &main[..4] == b"PASS" {
                assert_eq!(&main[4..12], b"CARTHOLD");
                let cart = machine.md.pcb_ram_cart().unwrap();
                assert_eq!(cart.pages, [7, 6]);
                assert_eq!(&cart.sram.bytes()[..2], &[0x63, 0x11]);
                assert_eq!(&cart.sram.bytes()[0xe0_0040..0xe0_0042], &[0x7a, 0x11]);
                std::eprintln!("C9a {profile:?} boot stack PASS by field {field}");
                // Reset restores the two latches alone, before the loader
                // can read more disc data or stage another program.
                system.submit_soft_reset().unwrap();
                let after_reset = Time::md(target.edge + 350);
                let outcome = match profile {
                    Profile::Play => system.run_until(&mut crate::Play, after_reset, &mut recovery),
                    Profile::Exact => system.run_until(&mut trace, after_reset, &mut recovery),
                };
                assert_eq!(outcome, RunOutcome::Reached(after_reset));
                let cart = system.machine.sys.md.pcb_ram_cart().unwrap();
                assert_eq!(cart.pages, [0, 1]);
                assert_eq!(&cart.sram.bytes()[0xe0_0040..0xe0_0042], &[0x7a, 0x11]);
                break;
            }
            assert!(field < 35, "{profile:?} timed out with mailbox {main:02x?}");
        }
    }
}
