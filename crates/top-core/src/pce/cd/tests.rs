// SPDX-License-Identifier: MPL-2.0

use alloc::{boxed::Box, vec};
use core::num::NonZeroU64;

use top_bus::av::{FrameSink, PcmBatch, PixelCode, Span};
use top_huc6280::Read;
use top_state::{MemBlock, MemClass};
use top_time::{PceTimebase as Grid, Time};

use super::{BusPhase, CdBoard, CdBoot, CdUnit, Drive, FirmwareRole, PlayState, board::STAGED};
use crate::{
    CdMedia, CdSector, CdTrack, Play, System,
    pce::{Pce, PceProfile, prelude::*, tests::tamper},
};

fn disc() -> CdMedia {
    let tracks = Box::new([
        CdTrack {
            start: 0,
            index_one: 150,
            data: true,
        },
        CdTrack {
            start: 153,
            index_one: 153,
            data: false,
        },
        CdTrack {
            start: 155,
            index_one: 155,
            data: false,
        },
    ]);
    let mut sectors = vec![
        CdSector {
            raw: [0; 2352],
            subcode: [0x40; 96]
        };
        157
    ];
    sectors[150].raw[16..20].copy_from_slice(&[0x01, 0x7f, 0x80, 0xfe]);
    for (n, sector) in sectors[153..].iter_mut().enumerate() {
        let left = (2000 + i16::try_from(n).unwrap()).to_le_bytes();
        let right = (-3000 - i16::try_from(n).unwrap()).to_le_bytes();
        for sample in sector.raw.chunks_exact_mut(4) {
            sample.copy_from_slice(&[left[0], left[1], right[0], right[1]]);
        }
    }
    CdMedia::new(tracks, 157)
        .unwrap()
        .with_sectors(sectors.into_boxed_slice())
        .unwrap()
}

#[test]
fn read6_zero_count_transfers_all_256_sectors() {
    let tracks = Box::new([CdTrack {
        start: 0,
        index_one: 150,
        data: true,
    }]);
    let mut sectors = vec![
        CdSector {
            raw: [0; 2352],
            subcode: [0; 96]
        };
        406
    ];
    for (index, sector) in sectors[150..].iter_mut().enumerate() {
        sector.raw[16] = u8::try_from(index).unwrap();
    }
    // Ordinary licensed boot record in the second data sector.
    sectors[151].raw[16..20].copy_from_slice(&[2, 0, 0, 1]);
    sectors[151].raw[48..71].copy_from_slice(b"PC Engine CD-ROM SYSTEM");
    let disc = CdMedia::new(tracks, 406)
        .unwrap()
        .with_sectors(sectors.into_boxed_slice())
        .unwrap();
    let mut w = Witness::with_disc(disc);
    w.command(&[8, 0, 0, 0, 0, 0]);
    for index in 0..=u8::MAX {
        while w.port(0) & 0x40 == 0 {
            assert_eq!(w.phase(), BusPhase::DataIn);
            assert!(w.at < 5 * 1000 * Grid::MILLISECOND);
            w.next(w.drive.next_edge().unwrap());
        }
        let payload = w.read_payload::<2048>();
        if index == 1 {
            assert_eq!(&payload[..4], &[2, 0, 0, 1]);
            assert_eq!(&payload[32..55], b"PC Engine CD-ROM SYSTEM");
        } else {
            assert_eq!(payload[0], index);
        }
    }
    w.after(1000);
    w.finish(0);
}

struct Witness {
    drive: Drive,
    at: u64,
}

impl Witness {
    fn new() -> Self {
        Self::with_disc(disc())
    }

    fn with_disc(disc: CdMedia) -> Self {
        Self {
            drive: Drive::new(
                Box::new([disc]),
                MemBlock::new(STAGED, MemClass::Volatile, 2048),
            ),
            at: 0,
        }
    }

    fn next(&mut self, to: u64) {
        while let Some(edge) = self.drive.next_edge().filter(|&edge| edge <= to) {
            self.at = edge;
            self.drive.service(edge);
        }
        self.at = to;
    }

    fn after(&mut self, cycles: u64) {
        self.next(self.at + cycles * Grid::CD_SERVICE);
    }

    fn write(&mut self, port: u8, byte: u8) {
        self.drive.write(port, byte, self.at);
    }

    fn port(&self, port: u8) -> u8 {
        self.drive.peek(port)
    }

    fn phase(&self) -> BusPhase {
        self.drive.view(false).phase
    }

    fn command(&mut self, cdb: &[u8]) {
        self.write(0, 0);
        self.after(25_000);
        assert_eq!(self.phase(), BusPhase::Command);
        for (i, &byte) in cdb.iter().enumerate() {
            if i != 0 {
                self.after(999);
                assert_eq!(self.port(0) & 0x40, 0);
                self.after(1);
            }
            assert_eq!(self.port(0), 0xd0);
            self.write(1, byte);
            self.ack_byte();
        }
    }

    fn ack_byte(&mut self) {
        let mask = self.port(2) & 0x7f;
        self.write(2, 0x80 | mask);
        assert_eq!(self.port(0) & 0x40, 0);
        assert_eq!(self.port(2), mask | 0x80);
        self.write(2, mask);
    }

    fn read_payload<const N: usize>(&mut self) -> [u8; N] {
        assert_eq!(self.phase(), BusPhase::DataIn);
        core::array::from_fn(|_| {
            assert_eq!(self.port(0), 0xc8);
            let peek = self.port(1);
            assert_eq!(self.drive.read(8, self.at), peek);
            assert_eq!(self.port(0), 0x88);
            self.after(6);
            assert_ne!(self.port(2) & 0x80, 0);
            self.after(1);
            assert_eq!(self.port(2) & 0x80, 0);
            peek
        })
    }

    fn finish(&mut self, status: u8) {
        assert_eq!(self.phase(), BusPhase::Status);
        assert_eq!(self.port(0), 0xd8);
        assert_eq!(self.port(1), status);
        self.ack_byte();
        assert_eq!(self.phase(), BusPhase::MessageIn);
        assert_eq!(self.port(0), 0xf8);
        assert_eq!(self.port(1), 0);
        self.ack_byte();
        assert_eq!(self.phase(), BusPhase::BusFree);
        assert_eq!(self.port(3) & 0x60, 0);
    }
}

#[test]
fn read6_keeps_initial_data_irq_low_and_completes_after_the_last_ack() {
    // Primary reference timing and IRQ rules, CD spec §§1–4 (single-source).
    let mut w = Witness::new();
    w.write(2, 0x60);
    w.command(&[8, 0, 0, 0, 1, 0]);
    assert_eq!(w.port(0), 0x88);
    assert!(!w.drive.state.irq_level());
    let ready =
        super::transport::service_edge(w.at + super::playback::millis(150) + Grid::DATA_SECTOR);
    w.next(ready - 1);
    assert_eq!(w.port(0), 0x88);
    w.next(ready);
    assert!(!w.drive.state.irq_level());
    let reply: [u8; 2048] = w.read_payload();
    assert_eq!(&reply[..4], &[1, 0x7f, 0x80, 0xfe]);
    assert_eq!(w.phase(), BusPhase::DataIn);
    w.after(1000);
    assert!(w.drive.state.irq_level());
    w.finish(0);
    assert!(!w.drive.state.irq_level());
    assert_eq!(
        w.drive.commands().next().unwrap().bytes[..6],
        [8, 0, 0, 0, 1, 0]
    );
}

#[test]
fn directory_subq_reselection_and_reset() {
    let mut w = Witness::new();
    let mut cmd = [0; 10];
    cmd[0] = 0xde;
    w.command(&cmd);
    w.after(3000);
    assert_eq!(w.read_payload::<4>(), [1, 3, 0, 0]);
    w.after(1000);
    w.finish(0);

    cmd[1] = 1;
    w.command(&cmd);
    w.after(3000);
    assert_eq!(w.read_payload::<4>(), [0, 2, 7, 0]);
    w.after(1000);
    w.finish(0);

    cmd[1] = 2;
    cmd[2] = 0;
    w.command(&cmd);
    w.after(3000);
    assert_eq!(w.read_payload::<4>(), [0, 2, 0, 4]);
    w.after(1000);
    w.finish(0);

    cmd[0] = 0xdd;
    w.command(&cmd);
    w.after(1000);
    assert_ne!(w.port(3) & 0x40, 0);
    assert_eq!(w.read_payload::<10>(), [1, 0x41, 1, 1, 0, 0, 0, 0, 0, 0]);
    w.write(0, 0);
    for _ in 0..8 {
        assert_eq!(w.phase(), BusPhase::Status);
        assert_eq!(w.port(1), 0);
        w.ack_byte();
    }
    assert_eq!(w.phase(), BusPhase::MessageIn);
    w.write(2, 0x70);
    w.write(4, 2);
    assert_eq!(w.phase(), BusPhase::BusFree);
    assert_eq!(w.port(0), 0x80);
    assert_eq!(w.port(2), 0);
    assert_eq!(w.port(3) & 0x60, 0);
    w.after(300_000);
    assert_eq!(w.phase(), BusPhase::BusFree);
    w.drive.read(7, w.at);
    assert_eq!(w.port(3) & 0x10, 0);
    w.write(4, 0);
    w.command(&[0; 6]);
    w.after(150_000);
    w.finish(0);
}

#[test]
fn audio_seek_pause_meter_and_busy_completion() {
    let mut w = Witness::new();
    let mut cmd = [0; 10];
    cmd[0] = 0xd8;
    cmd[1] = 1;
    cmd[2] = 2;
    cmd[9] = 0x80;
    w.command(&cmd);
    assert_eq!(w.phase(), BusPhase::Busy);
    assert_eq!(w.drive.state.sample(), [0; 2]);
    while w.phase() == BusPhase::Busy {
        w.next(w.drive.next_edge().unwrap());
    }
    w.finish(0);
    w.next(w.drive.next_edge().unwrap());
    assert_eq!(w.drive.state.sample(), [2000, -3000]);
    w.write(5, 0);
    assert_eq!(w.port(3) & 2, 0);
    assert_eq!(i16::from_le_bytes([w.port(5), w.port(6)]), -3000);
    w.write(5, 0);
    assert_eq!(w.port(3) & 2, 0);
    w.after(235);
    w.write(5, 0);
    assert_eq!(w.port(3) & 2, 2);

    cmd[0] = 0xda;
    w.command(&cmd);
    w.finish(0);
    let pos = w.drive.view(false);
    w.after(1_000);
    let now = w.drive.view(false);
    assert_eq!(now.play_state, PlayState::Paused);
    assert_eq!((now.lba, now.frame), (pos.lba, pos.frame));
    assert_eq!(w.drive.state.sample(), [0; 2]);

    cmd[0] = 0xd9;
    cmd[1] = 2;
    cmd[2] = 3;
    w.command(&cmd);
    assert_eq!(w.phase(), BusPhase::Busy);
    w.next(w.at + 4 * Grid::CDDA_SECTOR);
    w.finish(0);
    assert_eq!(w.drive.view(false).play_state, PlayState::Stopped);
}

#[test]
fn tray_sense_and_raw_subcode_irq_are_independent() {
    let mut w = Witness::new();
    w.write(2, 0x10);
    w.next(Grid::CDDA_SECTOR * 2 + Grid::CDDA_PAIR * 3);
    assert!(w.drive.state.irq_level());
    assert_eq!(w.port(7), 0);
    assert_eq!(w.drive.read(7, w.at), 0);
    assert!(!w.drive.state.irq_level());
    w.next(Grid::CDDA_SECTOR * 2 + Grid::CDDA_PAIR * 6 + Grid::CD_SERVICE);
    assert_eq!(w.port(7), 0x80);

    w.drive.change_tray(true, Some(0));
    w.command(&[0; 6]);
    w.finish(1);
    w.command(&[3, 0, 0, 0, 0, 0]);
    let sense = w.read_payload::<18>();
    assert_eq!(
        [sense[0], sense[2], sense[7], sense[12]],
        [0x70, 2, 10, 0x0d]
    );
    w.after(1000);
    w.finish(0);
    w.drive.change_tray(false, Some(0));
    w.command(&[0; 6]);
    w.finish(1);
    w.command(&[3, 0, 0, 0, 0, 0]);
    let sense = w.read_payload::<18>();
    assert_eq!([sense[2], sense[12]], [6, 0x28]);
}

fn machine(bram: Option<&[u8; 2048]>) -> System<Pce> {
    let mut rom = [0; 8192];
    rom[..3].copy_from_slice(&[0x4c, 0, 0xe0]);
    rom[8190..].copy_from_slice(&0xe000u16.to_le_bytes());
    System::new_pce_cd(
        PceProfile::default(),
        CdBoot {
            board: CdBoard {
                unit: CdUnit::Ifu30,
                firmware: FirmwareRole::HuCard,
            },
            firmware: &rom,
            discs: Box::new([disc()]),
            bram,
        },
        NonZeroU64::MIN,
    )
    .unwrap()
}

#[test]
fn bram_gate_peeks_format_and_state_roundtrip_with_pending_tray() {
    let mut sys = machine(None);
    let opaque = [0x37; 2048];
    assert_eq!(machine(Some(&opaque)).pce_bram(), Some(opaque.as_slice()));
    assert_eq!(
        &sys.pce_bram().unwrap()[..10],
        &[b'H', b'U', b'B', b'M', 0, 0x88, 0x10, 0x80, 0, 0]
    );
    let ram = 0x1e_e000;
    let port = 0x1f_f800;
    assert_eq!(sys.pce_peek_physical(port + 3).value, Read::Driven(2));
    assert_eq!(sys.pce_peek_physical(ram).value, Read::Driven(b'H'));
    assert_eq!(sys.pce_peek_physical(ram + 2048).value, Read::OpenBus(0xff));
    tamper(&mut sys, |dev| {
        dev.read(port + 3, 0);
        dev.write(ram, 0xab, 0);
        dev.write(port + 7, 0x80, 0);
        dev.write(ram + 2047, 0x42, 0);
        dev.write(0x10_ffff, 0x9a, 0);
        dev.write(port + 7, 0, 0);
    });
    assert_eq!(sys.pce_bram().unwrap()[0], b'H');
    assert_eq!(sys.pce_bram().unwrap()[2047], 0x42);
    assert_eq!(sys.pce_cd_work_ram().unwrap()[65535], 0x9a);
    assert_eq!(sys.pce_peek_physical(ram).value, Read::OpenBus(0xff));
    sys.pce_set_cd_tray(Some(Time::pce(Grid::LINE)), true, Some(0))
        .unwrap();

    let mut pos = vec![0; sys.pce_positional_len()];
    let mut scratch = sys.state_scratch();
    sys.pce_encode(&mut pos, &mut scratch).unwrap();
    let mut tools = sys.pce_file_tools().unwrap();
    let mut file = vec![0; tools.bound];
    let len = sys.pce_save_file(&mut file, &mut tools).unwrap();
    let end = Time::pce(Grid::LINE + 1);
    let _ = sys.run_pce(&mut Play, end, &mut ());
    assert!(sys.pce_cd_view().unwrap().tray_open);
    sys.pce_load_file(&file[..len], &mut tools).unwrap();
    assert!(!sys.pce_cd_view().unwrap().tray_open);
    assert!(sys.pce_cd_view().unwrap().bram_locked);
    sys.pce_decode(&pos, &mut scratch).unwrap();
    let _ = sys.run_pce(&mut Play, end, &mut ());
    assert!(sys.pce_cd_view().unwrap().tray_open);
    assert_eq!(sys.pce_bram().unwrap()[2047], 0x42);
}

#[derive(Default)]
struct Pcm(alloc::vec::Vec<[i16; 2]>);

impl FrameSink for Pcm {
    fn span(&mut self, _: Span, _: &[PixelCode]) {}

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.0.extend_from_slice(batch.frames);
    }
}

#[test]
fn board_fader_write_restarts_selected_stem() {
    let mut sys = machine(None);
    tamper(&mut sys, |dev| {
        dev.sound.set_cdda(0, [10000, -10000]);
        // Use the physical write path and compare the selected CD-DA stem.
        dev.write(0x1f_f80f, 0x0c, 0);
        let mut pcm = Pcm::default();
        let later = 25 * Grid::MILLISECOND;
        // The test samples output through the board mixer, without spinning the drive.
        for at in (Grid::PCM..=later).step_by(usize::try_from(Grid::PCM).unwrap()) {
            dev.sound.close_output(at, &mut pcm);
        }
        assert_eq!(pcm.0.first(), Some(&[5000, -5000]));
        let before = dev.sound.mixer().cdda_stem();
        assert!(before[0] < 10000);
        dev.write(0x1f_f80f, 0x0c, later);
        let after = dev.sound.mixer().cdda_stem();
        assert_eq!(after, [10000, -10000]);
        assert_eq!(dev.expansion.peek(0x1f_f80f).value, Read::Driven(0x0c));
        dev.sound.set_adpcm(later, 2548);
        dev.write(0x1f_f80f, 0x0e, later);
        for at in (later + Grid::PCM..=2 * later).step_by(usize::try_from(Grid::PCM).unwrap()) {
            dev.sound.close_output(at, &mut pcm);
        }
        let mixer = dev.sound.mixer();
        assert!(mixer.adpcm_stem() < 5000);
        assert_eq!(mixer.cdda_stem(), [10000, -10000]);
    });
}

#[test]
fn file_and_positional_restore_the_latched_byte_fifo_and_auto_ack() {
    fn run(sys: &mut System<Pce>, at: u64) {
        let target = Time::pce(at);
        assert_eq!(
            sys.run_pce(&mut Play, target, &mut ()),
            crate::RunOutcome::Reached(target)
        );
    }
    let mut sys = machine(None);
    let port = 0x1f_f800;
    let mut at = Grid::CD_SERVICE;
    run(&mut sys, at);
    tamper(&mut sys, |dev| dev.write(port, 0, at));
    at += 25_001 * Grid::CD_SERVICE;
    run(&mut sys, at);
    for byte in [3, 0, 0, 0, 0, 0] {
        assert_eq!(sys.pce_cd_view().unwrap().phase, BusPhase::Command);
        tamper(&mut sys, |dev| {
            dev.write(port + 1, byte, at);
            dev.write(port + 2, 0x80, at);
            dev.write(port + 2, 0, at);
        });
        at += 1_001 * Grid::CD_SERVICE;
        run(&mut sys, at);
    }
    assert_eq!(
        tamper(&mut sys, |dev| dev.read(port + 8, at).value),
        Read::Driven(0x70)
    );
    run(&mut sys, at + 1);
    let view = sys.pce_cd_view().unwrap();
    assert_eq!(view.registers[2], 0x80);
    assert_eq!(sys.pce_cd_fifo().unwrap().len(), 17);

    let mut scratch = sys.state_scratch();
    let mut positional = vec![0; sys.pce_positional_len()];
    sys.pce_encode(&mut positional, &mut scratch).unwrap();
    let mut tools = sys.pce_file_tools().unwrap();
    let mut file = vec![0; tools.bound];
    let len = sys.pce_save_file(&mut file, &mut tools).unwrap();
    let after_ack = at + 7 * Grid::CD_SERVICE + 1;
    run(&mut sys, after_ack);
    assert_eq!(sys.pce_cd_fifo().unwrap().len(), 16);
    let next = sys.pce_cd_view().unwrap();
    assert_eq!(next.registers[0], 0xc8);
    assert_eq!(next.registers[2], 0);

    sys.pce_load_file(&file[..len], &mut tools).unwrap();
    assert_eq!(sys.pce_cd_view().unwrap(), view);
    assert_eq!(sys.pce_cd_commands().count(), 0);
    run(&mut sys, after_ack);
    assert_eq!(sys.pce_cd_view().unwrap(), next);
    sys.pce_decode(&positional, &mut scratch).unwrap();
    run(&mut sys, after_ack);
    assert_eq!(sys.pce_cd_view().unwrap(), next);
}

const PORT: u32 = 0x1f_f800;

fn run_through(sys: &mut System<Pce>, at: u64) {
    let target = Time::pce(at + 1);
    assert_eq!(
        sys.run_pce(&mut Play, target, &mut ()),
        crate::RunOutcome::Reached(target)
    );
}

#[test]
fn adpcm_ports_latch_pointers_and_schedule_ram_accesses() {
    let mut sys = machine(None);
    run_through(&mut sys, 0);
    tamper(&mut sys, |dev| {
        dev.write(PORT + 13, 0x0a, 0); // Both strobes, with -1 bias.
    });
    let s = sys.pce_adpcm_view().unwrap();
    assert_eq!((s.read_pointer, s.write_pointer), (0xffff, 0xffff));
    tamper(&mut sys, |dev| {
        dev.write(PORT + 8, 2, 0);
        dev.write(PORT + 13, 0x0f, 0); // Strobes still high.
    });
    let s = sys.pce_adpcm_view().unwrap();
    assert_eq!((s.read_pointer, s.write_pointer), (0xffff, 0xffff));
    tamper(&mut sys, |dev| {
        dev.write(PORT + 10, 0x39, 0);
        dev.write(PORT + 10, 0x71, 0); // Replaces the pending write.
    });
    assert_eq!(sys.pce_peek_physical(PORT + 12).value, Read::Driven(4));
    let at = 18 * Grid::MASTER;
    run_through(&mut sys, at);
    assert_eq!(sys.pce_adpcm_ram().unwrap()[65535], 0x71);
    assert_eq!(sys.pce_adpcm_view().unwrap().write_pointer, 0);
    tamper(&mut sys, |dev| {
        assert_eq!(dev.read(PORT + 10, at).value, Read::Driven(0));
    });
    assert_eq!(sys.pce_peek_physical(PORT + 10).value, Read::Driven(0));
    assert_eq!(
        sys.pce_adpcm_view().unwrap().read_at,
        Some(54 * Grid::MASTER)
    );
    run_through(&mut sys, 54 * Grid::MASTER);
    assert_eq!(sys.pce_peek_physical(PORT + 10).value, Read::Driven(0x71));
    let s = sys.pce_adpcm_view().unwrap();
    assert_eq!(s.read_pointer, 0);
    assert_eq!(s.read_at, None);
    tamper(&mut sys, |dev| {
        dev.write(PORT + 13, 0x10, 54 * Grid::MASTER);
        dev.write(PORT + 9, 0x80, 54 * Grid::MASTER);
        dev.write(PORT + 13, 0x0f, 54 * Grid::MASTER);
    });
    let s = sys.pce_adpcm_view().unwrap();
    assert_eq!(
        (s.address, s.read_pointer, s.write_pointer, s.length),
        (0x8002, 0x8002, 0x8002, 0x8002)
    );
    assert_eq!(s.flags & 8, 0);
}

#[test]
fn adpcm_playback_changes_divider_decodes_high_first_and_drives_both_irqs() {
    // Primary profile's count threshold, decode and phase policy (CD spec §8).
    let mut sys = machine(None);
    run_through(&mut sys, 0);
    tamper(&mut sys, |dev| {
        dev.write(PORT + 13, 3, 0);
        dev.write(PORT + 10, 0x78, 0);
    });
    run_through(&mut sys, 18 * Grid::MASTER);
    let at = 21 * Grid::MASTER;
    tamper(&mut sys, |dev| {
        dev.write(PORT + 2, 4, at);
        dev.write(PORT + 13, 0x0c, at);
        dev.write(PORT + 8, 1, at);
        dev.write(PORT + 13, 0x10, at);
        dev.write(PORT + 14, 14, at); // Divider 2.
        dev.write(PORT + 13, 0x60, at);
    });
    let service = Grid::CD_SERVICE;
    let change = at + 300 * service;
    run_through(&mut sys, change);
    assert!(!sys.pce_adpcm_view().unwrap().playing);
    tamper(&mut sys, |dev| dev.write(PORT + 14, 0xaf, change));
    run_through(&mut sys, change + service);
    let s = sys.pce_adpcm_view().unwrap();
    assert_eq!(
        (s.predictor, s.step_index, s.read_pointer, s.low_nibble),
        (30, 8, 0, true)
    );
    assert_eq!(s.rate, 0xaf);
    assert_eq!(s.phase, 301 * service - 826_875);
    let mixer = sys.machine().devices.sound.mixer();
    assert_eq!(mixer.adpcm_stem(), 300);
    assert!(sys.pce_cpu().irq_pins.irq2);
    assert_eq!(sys.pce_peek_physical(PORT + 3).value, Read::Driven(6));

    let next = at + (2 * 826_875_u64).div_ceil(service) * service;
    tamper(&mut sys, |dev| {
        dev.write(PORT + 2, 8, change + service);
        assert!(!dev.lines().irq2);
    });
    run_through(&mut sys, next);
    let s = sys.pce_adpcm_view().unwrap();
    assert_eq!(
        (s.predictor, s.step_index, s.read_pointer, s.length),
        (26, 7, 1, 0)
    );
    assert!(sys.pce_cpu().irq_pins.irq2);
    assert_eq!(sys.pce_peek_physical(PORT + 12).value, Read::Driven(9));
    run_through(&mut sys, at + (3 * 826_875_u64).div_ceil(service) * service);
    assert!(!sys.pce_adpcm_view().unwrap().playing);
    assert!(sys.pce_cpu().irq_pins.irq2);
}

#[test]
fn adpcm_half_irq_uses_the_inclusive_playback_boundary() {
    let mut sys = machine(None);
    run_through(&mut sys, 0);
    tamper(&mut sys, |dev| {
        dev.write(PORT + 2, 4, 0);
        dev.write(PORT + 8, 1, 0);
        dev.write(PORT + 9, 0x80, 0);
        dev.write(PORT + 13, 0x10, 0);
        dev.write(PORT + 13, 0x20, 0);
    });
    let service = Grid::CD_SERVICE;
    let first = Grid::ADPCM_UNIT.div_ceil(service) * service;
    let second = (2 * Grid::ADPCM_UNIT).div_ceil(service) * service;
    run_through(&mut sys, first);
    assert_eq!(sys.pce_adpcm_view().unwrap().length, 0x8001);
    assert!(!sys.pce_cpu().irq_pins.irq2);
    run_through(&mut sys, second);
    assert_eq!(sys.pce_adpcm_view().unwrap().length, 0x8000);
    assert!(sys.pce_cpu().irq_pins.irq2);
}

#[test]
fn adpcm_dma_restores_during_ack_and_before_the_ram_commit() {
    let mut sys = machine(None);
    run_through(&mut sys, 0);
    tamper(&mut sys, |dev| {
        dev.write(PORT + 13, 3, 0);
        dev.write(PORT + 11, 3, 0); // Block bit cannot arm on an empty queue.
    });
    assert_eq!(sys.pce_peek_physical(PORT + 11).value, Read::Driven(2));
    let service = Grid::CD_SERVICE;
    let mut at = service;
    run_through(&mut sys, at);
    tamper(&mut sys, |dev| dev.write(PORT, 0, at));
    at += 25_001 * service;
    for byte in [8, 0, 0, 0, 1, 0] {
        run_through(&mut sys, at);
        tamper(&mut sys, |dev| {
            dev.write(PORT + 1, byte, at);
            dev.write(PORT + 2, 0x80, at);
            dev.write(PORT + 2, 0, at);
        });
        at += 1_001 * service;
    }
    let ready = super::transport::service_edge(
        at - 1_001 * service + super::playback::millis(150) + Grid::DATA_SECTOR,
    );
    run_through(&mut sys, ready);
    assert_eq!(
        sys.pce_adpcm_view().unwrap().dma_at,
        Some(ready + 20 * service)
    );
    tamper(&mut sys, |dev| dev.write(PORT + 11, 3, ready));
    run_through(&mut sys, ready + 20 * service);
    let inflight = sys.pce_adpcm_view().unwrap();
    assert_eq!(inflight.write_buffer, 1);
    assert_eq!(sys.pce_adpcm_ram().unwrap()[0], 0);
    assert_eq!(sys.pce_cd_view().unwrap().registers[2], 0x80);

    let mut scratch = sys.state_scratch();
    let mut positional = vec![0; sys.pce_positional_len()];
    sys.pce_encode(&mut positional, &mut scratch).unwrap();
    let mut tools = sys.pce_file_tools().unwrap();
    let mut file = vec![0; tools.bound];
    let len = sys.pce_save_file(&mut file, &mut tools).unwrap();
    let end = ready + 120 * service;
    run_through(&mut sys, end);
    let finished = sys.pce_adpcm_view().unwrap();
    assert_eq!(&sys.pce_adpcm_ram().unwrap()[..4], &[1, 0x7f, 0x80, 0xfe]);
    let expected = sys.pce_cd_view().unwrap();
    sys.pce_decode(&positional, &mut scratch).unwrap();
    assert_eq!(sys.pce_adpcm_view().unwrap(), inflight);
    assert_eq!(sys.pce_adpcm_ram().unwrap()[0], 0);
    run_through(&mut sys, end);
    assert_eq!(sys.pce_adpcm_view().unwrap(), finished);
    assert_eq!(sys.pce_cd_view().unwrap(), expected);
    sys.pce_load_file(&file[..len], &mut tools).unwrap();
    assert_eq!(sys.pce_adpcm_view().unwrap(), inflight);
    run_through(&mut sys, end);
    assert_eq!(sys.pce_adpcm_view().unwrap(), finished);
    assert_eq!(sys.pce_cd_view().unwrap(), expected);
    assert_eq!(&sys.pce_adpcm_ram().unwrap()[..4], &[1, 0x7f, 0x80, 0xfe]);

    run_through(&mut sys, ready + 60_000 * service);
    assert_eq!(sys.pce_adpcm_view().unwrap().write_pointer, 2048);
    assert_eq!(sys.pce_adpcm_view().unwrap().dma_control, 2);
}

#[test]
fn each_super_provider_boots_and_maps_192_kib_with_its_own_signature() {
    for (unit, firmware, signature_offset, signature) in [
        (
            CdUnit::Ifu30,
            FirmwareRole::System30Jp,
            4,
            [0, 0xaa, 0x55, 3],
        ),
        (
            CdUnit::TurboGrafxCd,
            FirmwareRole::System30Us,
            4,
            [0, 0x55, 0xaa, 3],
        ),
        (
            CdUnit::SuperCd,
            FirmwareRole::IntegratedSystem3,
            0,
            [0, 0xaa, 0x55, 3],
        ),
        (
            CdUnit::Duo,
            FirmwareRole::IntegratedSystem3,
            0,
            [0, 0xaa, 0x55, 3],
        ),
    ] {
        let mut rom = vec![0; 0x4_0000];
        // Map WRAM into MPR1, write a sentinel, and loop in firmware.
        rom[..12].copy_from_slice(&[
            0xa9, 0xf8, 0x53, 2, 0xa9, 0x42, 0x8d, 0x00, 0x20, 0x4c, 9, 0xe0,
        ]);
        rom[8190..8192].copy_from_slice(&0xe000u16.to_le_bytes());
        let mut sys = System::new_pce_cd(
            PceProfile::default(),
            CdBoot {
                board: CdBoard { unit, firmware },
                firmware: &rom,
                discs: Box::new([disc()]),
                bram: None,
            },
            NonZeroU64::MIN,
        )
        .unwrap();
        run_through(&mut sys, 400 * Grid::MASTER);
        assert_eq!(sys.pce_peek_physical(0x1f_0000).value, Read::Driven(0x42));
        let base = 0x1f_f8c0;
        for i in 0..8 {
            let expected = if (signature_offset..signature_offset + 4).contains(&i) {
                Read::Driven(signature[(i - signature_offset) as usize])
            } else {
                Read::OpenBus(0xff)
            };
            assert_eq!(sys.pce_peek_physical(base + i).value, expected);
        }
        let start = 0x0d_0000;
        let at = 400 * Grid::MASTER;
        if signature_offset == 0 {
            tamper(&mut sys, |dev| {
                assert_eq!(dev.read(start, at).value, Read::OpenBus(0xff));
                dev.write(base, 0x55, at);
                dev.write(start, 0xff, at);
                assert_eq!(dev.read(start, at).value, Read::OpenBus(0xff));
                dev.write(base, 0xaa, at);
            });

            // The first half of the onboard key is part of PCSR.
            let mut tools = sys.pce_file_tools().unwrap();
            let mut file = vec![0; tools.bound];
            let len = sys.pce_save_file(&mut file, &mut tools).unwrap();
            tamper(&mut sys, |dev| dev.write(base, 0, at));
            sys.pce_load_file(&file[..len], &mut tools).unwrap();
            tamper(&mut sys, |dev| dev.write(base, 0x55, at));
        }
        assert_eq!(sys.pce_super_ram().unwrap().len(), 192 * 1024);
        tamper(&mut sys, |dev| {
            for bank in 0..24u8 {
                let addr = start + u32::from(bank) * 0x2000;
                dev.write(addr, bank + 1, at);
                dev.write(addr + 0x1fff, bank + 25, at);
            }
        });
        let ram = sys.pce_super_ram().unwrap();
        for (bank, bytes) in (0..24u8).zip(ram.chunks_exact(0x2000)) {
            assert_eq!((bytes[0], bytes[0x1fff]), (bank + 1, bank + 25));
        }
        assert_eq!(sys.pce_peek_physical(0x10_0000).value, Read::Driven(0));
        assert_eq!(sys.pce_peek_physical(0x0f_ffff).value, Read::Driven(48));
        let mut scratch = sys.state_scratch();
        let mut positional = vec![0; sys.pce_positional_len()];
        sys.pce_encode(&mut positional, &mut scratch).unwrap();
        tamper(&mut sys, |dev| dev.write(0x0f_ffff, 0, at));
        sys.pce_decode(&positional, &mut scratch).unwrap();
        assert_eq!(sys.pce_peek_physical(0x0f_ffff).value, Read::Driven(48));
    }
}

#[test]
fn games_express_cards_boot_on_ifu_super_cd_and_duo() {
    const APERTURE: u32 = 0x0d_0000;
    const SIGNATURE: u32 = 0x1f_f8c0;
    const HACKER: &[u8] = b"HACKER CD ROM SYSTEM";
    for (firmware, len, sentinel) in [
        (FirmwareRole::GamesExpressBlue, 0x8000, 0x42),
        (FirmwareRole::GamesExpressGreen, 0x4000, 0x65),
    ] {
        let mut rom = vec![0; len];
        // Read a mirrored ROM byte through bank $67, write it to CD work
        // RAM through bank $80, then loop in the boot ROM.
        rom[..19].copy_from_slice(&[
            0xa9, 0x67, 0x53, 4, 0xad, 0x00, 0x40, 0xaa, 0xa9, 0x80, 0x53, 4, 0x8a, 0x8d, 0x00,
            0x40, 0x4c, 0x10, 0xe0,
        ]);
        rom[0x1ffe..0x2000].copy_from_slice(&0xe000u16.to_le_bytes());
        rom[len - 0x2000] = sentinel;
        let tracks = Box::new([CdTrack {
            start: 0,
            index_one: 150,
            data: true,
        }]);
        let mut sectors = vec![
            CdSector {
                raw: [0; 2352],
                subcode: [0; 96]
            };
            167
        ];
        sectors[166].raw[24..44].copy_from_slice(HACKER);
        let media = CdMedia::new(tracks, 167)
            .unwrap()
            .with_sectors(sectors.into_boxed_slice())
            .unwrap();
        for unit in [CdUnit::Ifu30, CdUnit::SuperCd, CdUnit::Duo] {
            let board = CdBoard { unit, firmware };
            let mut sys = System::new_pce_cd(
                PceProfile::default(),
                CdBoot {
                    board,
                    firmware: &rom,
                    discs: Box::new([media.clone()]),
                    bram: None,
                },
                NonZeroU64::MIN,
            )
            .unwrap();
            let at = 1_000 * Grid::MASTER;
            run_through(&mut sys, at);
            assert_eq!(sys.pce_cd_board(), Some(board));
            assert_eq!(sys.pce_cd_work_ram().unwrap()[0], sentinel, "{board:?}");
            let mut sector = crate::Frame::default();
            assert!(sys.pce_cd_peek_sector(16, &mut sector));
            assert_eq!(&sector.raw[24..44], HACKER);
            assert_eq!(sys.pce_peek_physical(APERTURE).value, Read::OpenBus(0xff));
            assert_eq!(
                sys.pce_peek_physical(SIGNATURE + 4).value,
                Read::OpenBus(0xff)
            );
            assert_eq!(sys.pce_peek_physical(0x1f_fa00).value, Read::OpenBus(0xff));
            if unit == CdUnit::Ifu30 {
                assert!(sys.pce_super_ram().is_none());
                assert_eq!(sys.pce_peek_physical(SIGNATURE).value, Read::OpenBus(0xff));
            } else {
                assert_eq!(sys.pce_super_ram().unwrap().len(), 192 * 1024);
                assert_eq!(sys.pce_peek_physical(SIGNATURE + 3).value, Read::Driven(3));
                tamper(&mut sys, |dev| {
                    dev.write(SIGNATURE, 0xaa, at);
                    dev.write(SIGNATURE, 0x55, at);
                    dev.write(APERTURE, 0x71, at);
                });
                assert_eq!(sys.pce_peek_physical(APERTURE).value, Read::Driven(0x71));
                assert_eq!(sys.pce_cd_work_ram().unwrap()[0], sentinel);
            }
        }
    }
}

#[test]
fn games_express_constructor_rejects_unsupported_parts() {
    use super::GamesExpressHardwareError::{
        JapanesePcEngineRequired, LinearMapperRequired, TurboGrafxCd,
    };
    use crate::pce::{PceBase, PceError, PceMapper, PceRegion};

    let default = PceProfile::default();
    let rom = vec![0; 0x4000];
    let boot = |profile, unit, firmware| {
        System::new_pce_cd(
            profile,
            CdBoot {
                board: CdBoard { unit, firmware },
                firmware: &rom,
                discs: Box::new([]),
                bram: None,
            },
            NonZeroU64::MIN,
        )
        .err()
    };
    for (profile, unit, error) in [
        (default, CdUnit::TurboGrafxCd, TurboGrafxCd),
        (
            PceProfile {
                base: PceBase::TurboGrafx16,
                ..default
            },
            CdUnit::SuperCd,
            JapanesePcEngineRequired,
        ),
        (
            PceProfile {
                region: PceRegion::UnitedStates,
                ..default
            },
            CdUnit::Duo,
            JapanesePcEngineRequired,
        ),
        (
            PceProfile {
                mapper: PceMapper::Sf2,
                ..default
            },
            CdUnit::Ifu30,
            LinearMapperRequired,
        ),
    ] {
        assert_eq!(
            boot(profile, unit, FirmwareRole::GamesExpressGreen),
            Some(PceError::GamesExpressHardware(error))
        );
    }
    assert_eq!(
        boot(default, CdUnit::Ifu30, FirmwareRole::GamesExpressBlue),
        Some(PceError::RomSize)
    );
}

#[test]
fn debugger_data_sector_timestamp_matches_the_read_deadline() {
    let mut w = Witness::new();
    assert!(w.drive.debug.trace.is_none());
    w.drive.debug.trace = Some(Box::default());
    w.drive.trace_phase(w.at);
    w.command(&[8, 0, 0, 0, 1, 0]);
    let scheduled = w.drive.transfer();
    assert_eq!(scheduled.next_lba, 0);
    assert_eq!(scheduled.remaining, 1);
    let at = scheduled.deadline.unwrap();
    w.next(at);
    let trace = w.drive.debug.trace.as_ref().unwrap();
    let sector = trace.sectors.back().unwrap();
    assert_eq!((sector.at, sector.lba, sector.readable), (at, 0, true));
    assert_eq!(
        trace
            .phases
            .iter()
            .map(|row| row.phase)
            .collect::<alloc::vec::Vec<_>>(),
        [BusPhase::BusFree, BusPhase::Command, BusPhase::DataIn]
    );
    assert_eq!(w.drive.transfer().fifo_bytes, 2047);
    assert_eq!(w.drive.transfer().deadline, None);
}
