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
    pce::{Pce, PceProfile},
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

struct Witness {
    drive: Drive,
    at: u64,
}

impl Witness {
    fn new() -> Self {
        Self {
            drive: Drive::new(
                Box::new([disc()]),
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
    assert_eq!(w.drive.state.sample(), [2001, -3001]);
    w.write(5, 0);
    assert_eq!(w.port(3) & 2, 0);
    assert_eq!(i16::from_le_bytes([w.port(5), w.port(6)]), -3001);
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
    let dev = &mut sys.machine.sys.devices;
    dev.read(port + 3, 0);
    dev.write(ram, 0xab, 0);
    dev.write(port + 7, 0x80, 0);
    dev.write(ram + 2047, 0x42, 0);
    dev.write(0x10_ffff, 0x9a, 0);
    dev.write(port + 7, 0, 0);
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
    let dev = &mut sys.machine.sys.devices;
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
    let crate::pce::sound::Sound::Cd(mixer) = &dev.sound else {
        unreachable!();
    };
    let before = mixer.cdda_stem();
    assert!(before[0] < 10000);
    dev.write(0x1f_f80f, 0x0c, later);
    let crate::pce::sound::Sound::Cd(mixer) = &dev.sound else {
        unreachable!();
    };
    let after = mixer.cdda_stem();
    assert_eq!(after, [10000, -10000]);
    assert_eq!(dev.expansion.peek(0x1f_f80f).value, Read::Driven(0x0c));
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
    sys.machine.sys.devices.write(port, 0, at);
    at += 25_001 * Grid::CD_SERVICE;
    run(&mut sys, at);
    for byte in [3, 0, 0, 0, 0, 0] {
        assert_eq!(sys.pce_cd_view().unwrap().phase, BusPhase::Command);
        let dev = &mut sys.machine.sys.devices;
        dev.write(port + 1, byte, at);
        dev.write(port + 2, 0x80, at);
        dev.write(port + 2, 0, at);
        at += 1_001 * Grid::CD_SERVICE;
        run(&mut sys, at);
    }
    assert_eq!(
        sys.machine.sys.devices.read(port + 8, at).value,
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
