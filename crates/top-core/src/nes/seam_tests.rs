// SPDX-License-Identifier: MPL-2.0
//! Synthetic pin-level witnesses for the board seam (ADR-0029 §6.1).

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;

use top_cart::nes::board::ciram_index;
use top_time::{NesTimingProfile, Time};

use super::{
    AudioStrobe, Core1Snapshot, CpuBusOp, CpuReadResult, Mirroring, Nes, NesBoard, NesBoardTrait,
    NesConfig, NesMachine,
};
use super::{prelude::*, tests::tamper};
use crate::{Play, RunOutcome, System};

const TIMING: NesTimingProfile = NesTimingProfile::Ntsc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StandInMmc3 {
    high: bool,
    low_since: u64,
    remaining: u8,
    irq: bool,
    address: u16,
    reads: u8,
}

impl NesBoardTrait for StandInMmc3 {
    fn observe_ppu_addr(&mut self, addr14: u16, m2_cycle: u64) {
        let high = addr14 & 0x1000 != 0;
        if self.high && !high {
            self.low_since = m2_cycle;
        } else if !self.high && high && m2_cycle.saturating_sub(self.low_since) >= 3 {
            self.remaining = self.remaining.saturating_sub(1);
            self.irq |= self.remaining == 0;
        }
        self.high = high;
        self.address = addr14;
    }

    fn read_ppu(&mut self, addr14: u16, ciram: &[u8; 2048], _m2_cycle: u64) -> u8 {
        self.reads += 1;
        self.peek_ppu(addr14, ciram)
    }

    fn write_ppu(&mut self, addr14: u16, value: u8, ciram: &mut [u8; 2048], _m2_cycle: u64) {
        ciram[ciram_index(addr14, self.mirroring()) & 0x07ff] = value;
    }

    fn peek_ppu(&self, addr14: u16, ciram: &[u8; 2048]) -> u8 {
        ciram[ciram_index(addr14, self.mirroring()) & 0x07ff]
    }

    fn irq_asserted(&self) -> bool {
        self.irq
    }

    fn mirroring(&self) -> Mirroring {
        Mirroring::Horizontal
    }
}

pub struct StandInMmc5 {
    cpu_accesses: Vec<(u16, CpuBusOp, u8, u64)>,
    ppu_regs: [Option<(CpuBusOp, u8)>; 3],
    ppu_reads: Vec<u16>,
    pending_audio: Option<AudioStrobe>,
}

impl NesBoardTrait for StandInMmc5 {
    fn observe_cpu(&mut self, addr: u16, op: CpuBusOp, data: u8, m2_cycle: u64) {
        self.cpu_accesses.push((addr, op, data, m2_cycle));
        if (0x2000..=0x3fff).contains(&addr)
            && let Some(reg) = self.ppu_regs.get_mut(usize::from(addr & 7))
        {
            *reg = Some((op, data));
        }
    }

    fn read_cpu(&mut self, addr: u16, open_bus: u8, _m2_cycle: u64) -> CpuReadResult {
        let result = self.peek_cpu(addr, open_bus);
        if (0x8000..=0xbfff).contains(&addr) {
            self.pending_audio = Some(AudioStrobe::Mmc5PcmRead {
                byte: result.resolve(open_bus),
            });
        }
        result
    }

    fn write_cpu(&mut self, addr: u16, value: u8, _m2_cycle: u64) -> Option<AudioStrobe> {
        (addr == 0x5000).then_some(AudioStrobe::WriteReg { addr, value })
    }

    fn read_ppu(&mut self, addr14: u16, ciram: &[u8; 2048], _m2_cycle: u64) -> u8 {
        self.ppu_reads.push(addr14);
        self.peek_ppu(addr14, ciram)
    }

    fn write_ppu(&mut self, addr14: u16, value: u8, ciram: &mut [u8; 2048], _m2_cycle: u64) {
        ciram[ciram_index(addr14, self.mirroring()) & 0x07ff] = value;
    }

    fn tick_m2(&mut self, m2_cycle: u64) {
        self.pending_audio = Some(AudioStrobe::TickM2 { m2_cycle });
    }

    fn audio_strobe(&mut self) -> Option<AudioStrobe> {
        self.pending_audio.take()
    }

    fn peek_cpu(&self, addr: u16, _open_bus: u8) -> CpuReadResult {
        match addr {
            0x5001 => CpuReadResult::Partial {
                value: 0xf3,
                mask: 0x0f,
            },
            0x8000..=0xbfff => CpuReadResult::Driven(0x5a),
            _ => CpuReadResult::OpenBus,
        }
    }

    fn peek_ppu(&self, addr14: u16, ciram: &[u8; 2048]) -> u8 {
        match addr14 {
            0x0000..=0x1fff => ciram[ciram_index(addr14, self.mirroring()) & 0x07ff],
            _ if addr14 & 0x03ff >= 0x03c0 => 0xe4,
            _ => 0x2a,
        }
    }

    fn mirroring(&self) -> Mirroring {
        Mirroring::Horizontal
    }
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "master enable, timer enable, repeat, and IRQ are independent signals"
)]
pub struct StandInFds {
    ram: Box<[u8]>,
    bios: Box<[u8]>,
    reload: u16,
    counter: u16,
    io_enabled: bool,
    enabled: bool,
    repeat: bool,
    irq: bool,
    last_tick: u64,
}

impl NesBoardTrait for StandInFds {
    fn read_cpu(&mut self, addr: u16, open_bus: u8, _m2_cycle: u64) -> CpuReadResult {
        let value = self.peek_cpu(addr, open_bus);
        if addr == 0x4030 {
            self.irq = false;
        }
        value
    }

    fn write_cpu(&mut self, addr: u16, value: u8, _m2_cycle: u64) -> Option<AudioStrobe> {
        match addr {
            0x4020 => self.reload = (self.reload & 0xff00) | u16::from(value),
            0x4021 => self.reload = (self.reload & 0x00ff) | (u16::from(value) << 8),
            0x4022 => {
                self.repeat = value & 1 != 0;
                self.enabled = self.io_enabled && value & 2 != 0;
                if self.enabled {
                    self.counter = self.reload;
                } else {
                    self.irq = false;
                }
            }
            0x4023 => {
                self.io_enabled = value & 1 != 0;
                if !self.io_enabled {
                    self.enabled = false;
                    self.irq = false;
                }
            }
            0x6000..=0xdfff => self.ram[usize::from(addr - 0x6000)] = value,
            _ => {}
        }
        None
    }

    fn write_ppu(&mut self, addr14: u16, value: u8, ciram: &mut [u8; 2048], _m2_cycle: u64) {
        ciram[ciram_index(addr14, self.mirroring()) & 0x07ff] = value;
    }

    fn tick_m2(&mut self, m2_cycle: u64) {
        assert!(m2_cycle > self.last_tick);
        self.last_tick = m2_cycle;
        if self.enabled {
            if self.counter == 0 {
                self.irq = true;
                self.counter = self.reload;
                self.enabled = self.repeat;
            } else {
                self.counter -= 1;
            }
        }
    }

    fn irq_asserted(&self) -> bool {
        self.irq
    }

    fn peek_cpu(&self, addr: u16, _open_bus: u8) -> CpuReadResult {
        match addr {
            0x4030 => CpuReadResult::Partial {
                value: u8::from(self.irq),
                mask: 1,
            },
            0x6000..=0xdfff => CpuReadResult::Driven(self.ram[usize::from(addr - 0x6000)]),
            0xe000..=0xffff => CpuReadResult::Driven(self.bios[usize::from(addr - 0xe000)]),
            _ => CpuReadResult::OpenBus,
        }
    }

    fn peek_ppu(&self, addr14: u16, ciram: &[u8; 2048]) -> u8 {
        ciram[ciram_index(addr14, self.mirroring()) & 0x07ff]
    }

    fn mirroring(&self) -> Mirroring {
        Mirroring::Horizontal
    }

    fn reset_m2_only(&mut self) {
        self.enabled = false;
        self.irq = false;
    }
}

fn cpu_read(machine: &mut NesMachine, addr: u16) -> u8 {
    machine.cpu_bus().1.read(addr, false)
}

fn cpu_write(machine: &mut NesMachine, addr: u16, value: u8) {
    machine.cpu_bus().1.write(addr, value);
}

fn write_ppu_addr(machine: &mut NesMachine, addr: u16) {
    let [high, low] = addr.to_be_bytes();
    cpu_write(machine, 0x2006, high);
    cpu_write(machine, 0x2006, low);
}

fn ppu_dots(machine: &mut NesMachine, count: u8) {
    for _ in 0..count {
        let _ = machine
            .ppu
            .tick_dot_on_bus(TIMING, &mut machine.cart, machine.board.m2_cycle);
    }
}

fn mmc3(machine: &NesMachine) -> StandInMmc3 {
    let NesBoard::StandInMmc3(board) = &machine.cart else {
        panic!("MMC3 witness");
    };
    *board
}

fn mmc5(machine: &NesMachine) -> &StandInMmc5 {
    let NesBoard::StandInMmc5(board) = &machine.cart else {
        panic!("MMC5 witness");
    };
    board
}

fn nrom_system(flags: u8, chr_rom: bool) -> System<Nes> {
    let mut image = vec![0; 16 + 0x4000 + usize::from(chr_rom) * 0x2000];
    image[..4].copy_from_slice(b"NES\x1a");
    image[4] = 1;
    image[5] = u8::from(chr_rom);
    image[6] = flags;
    // JMP $C000, with reset/NMI/IRQ vectors at the same address.
    image[16..19].copy_from_slice(&[0x4c, 0, 0xc0]);
    image[16 + 0x3ffa..16 + 0x4000].copy_from_slice(&[0, 0xc0, 0, 0xc0, 0, 0xc0]);
    System::<Nes>::nes_power_on(NesConfig::ntsc(), &image, NonZeroU64::MIN).unwrap()
}

fn run_to(system: &mut System<Nes>, target: u64) {
    let mut slot = system.slot();
    assert_eq!(
        system.run_until(&mut Play, Time::nes(target), &mut slot),
        RunOutcome::Reached(Time::nes(target))
    );
}

#[test]
fn mmc3_address_only_edges_filter_m2_and_feed_irq() {
    let cart = NesBoard::StandInMmc3(StandInMmc3 {
        high: false,
        low_since: 0,
        remaining: 3,
        irq: false,
        address: 0,
        reads: 0,
    });
    let mut machine = NesMachine::cold_with_board(NesConfig::ntsc(), cart).unwrap();
    machine.ppu.state.flags = 0;
    machine.board.m2_cycle = 2;
    write_ppu_addr(&mut machine, 0x1000);
    ppu_dots(&mut machine, 2);
    assert_eq!(mmc3(&machine).address, 0);
    ppu_dots(&mut machine, 1);
    assert_eq!(mmc3(&machine).address, 0x1000);
    assert_eq!(mmc3(&machine).remaining, 3);

    write_ppu_addr(&mut machine, 0x0fff);
    ppu_dots(&mut machine, 3);
    machine.board.m2_cycle = 5;
    cpu_write(&mut machine, 0x2007, 0x99);
    assert_eq!(mmc3(&machine).address, 0x1000);
    assert_eq!(mmc3(&machine).remaining, 2);
    assert_eq!(mmc3(&machine).reads, 0);

    write_ppu_addr(&mut machine, 0x2fff);
    ppu_dots(&mut machine, 3);
    machine.board.m2_cycle = 8;
    let _ = cpu_read(&mut machine, 0x2007);
    assert_eq!(mmc3(&machine).address, 0x3000);
    assert_eq!(mmc3(&machine).remaining, 1);
    assert_eq!(mmc3(&machine).reads, 1);

    write_ppu_addr(&mut machine, 0x2000);
    ppu_dots(&mut machine, 3);
    machine.board.m2_cycle = 11;
    let before = mmc3(&machine);
    let _ = machine.peek_ppu(0x3000);
    let _ = machine.peek_cpu(0x8000);
    assert_eq!(mmc3(&machine), before);
    assert!(!machine.sample_lines().irq_low);

    write_ppu_addr(&mut machine, 0x3000);
    ppu_dots(&mut machine, 3);
    assert_eq!(mmc3(&machine).remaining, 0);
    assert_eq!(mmc3(&machine).reads, 1);
    assert!(machine.sample_lines().irq_low);
    let irq_latched = mmc3(&machine);
    let _ = machine.peek_ppu(0x2000);
    let _ = machine.peek_cpu(0xe000);
    assert_eq!(mmc3(&machine), irq_latched);

    // Rendering currently drives a low-A12 address. Mask-off reconnects v.
    machine.cart.observe_ppu_addr(0x2000, 11);
    machine.ppu.state.mask = 0x18;
    cpu_write(&mut machine, 0x2001, 0);
    assert_eq!(mmc3(&machine).address, 0x3000);
}

#[test]
fn mmc5_snoops_cpu_mirrors_routes_ppu_and_forwards_audio() {
    let mut system = nrom_system(0, true);
    tamper(&mut system, |m| {
        m.cart = NesBoard::StandInMmc5(StandInMmc5 {
            cpu_accesses: Vec::new(),
            ppu_regs: [None; 3],
            ppu_reads: Vec::new(),
            pending_audio: None,
        });
    });
    run_to(&mut system, 25);
    tamper(&mut system, |machine| {
        assert_eq!(
            machine.last_audio_strobe(),
            Some(AudioStrobe::TickM2 { m2_cycle: 1 })
        );
        machine.ppu.state.flags = 0;
        let initial_accesses = mmc5(machine).cpu_accesses.len();
        assert!(initial_accesses > 0);
        cpu_write(machine, 0x0000, 0x12);
        cpu_write(machine, 0x2000, 0x80);
        cpu_write(machine, 0x3ff9, 0x01);
        let _ = cpu_read(machine, 0x3ffa);
        assert_eq!(
            mmc5(machine).ppu_regs,
            [
                Some((CpuBusOp::Write, 0x80)),
                Some((CpuBusOp::Write, 0x01)),
                Some((CpuBusOp::Read, 0x01)),
            ]
        );
        let latch = machine.board.open_bus;
        let _ = cpu_read(machine, 0x4015);
        assert_eq!(machine.board.open_bus, latch);
        assert_eq!(mmc5(machine).cpu_accesses.len(), initial_accesses + 4);
        cpu_write(machine, 0x4015, 0);
        assert_eq!(
            mmc5(machine).cpu_accesses.last(),
            Some(&(0x4015, CpuBusOp::Write, 0, 1))
        );

        write_ppu_addr(machine, 0x2000);
        ppu_dots(machine, 3);
        assert_eq!(cpu_read(machine, 0x2007), 0);
        assert_eq!(machine.ppu.state.read_buffer, 0x2a);
        write_ppu_addr(machine, 0x23c0);
        ppu_dots(machine, 6);
        assert_eq!(cpu_read(machine, 0x2007), 0x2a);
        assert_eq!(machine.ppu.state.read_buffer, 0xe4);
        assert_eq!(mmc5(machine).ppu_reads, [0x2000, 0x23c0]);

        cpu_write(machine, 0x5000, 0xa5);
        assert_eq!(
            machine.last_audio_strobe(),
            Some(AudioStrobe::WriteReg {
                addr: 0x5000,
                value: 0xa5
            })
        );
        assert_eq!(machine.peek_cpu(0x5001), 0xa3);
        assert_eq!(machine.board.open_bus, 0xa5);
        assert_eq!(cpu_read(machine, 0x5001), 0xa3);
        assert_eq!(cpu_read(machine, 0x5002), 0xa3);
        let accesses = mmc5(machine).cpu_accesses.len();
        assert_eq!(machine.peek_cpu(0x8000), 0x5a);
        assert_eq!(machine.peek_ppu(0x23c0), 0xe4);
        assert_eq!(mmc5(machine).cpu_accesses.len(), accesses);
        assert_eq!(mmc5(machine).ppu_reads, [0x2000, 0x23c0]);
        assert_eq!(mmc5(machine).pending_audio, None);
        assert_eq!(machine.board.open_bus, 0xa3);
        assert_eq!(cpu_read(machine, 0x8000), 0x5a);
        assert_eq!(
            machine.last_audio_strobe(),
            Some(AudioStrobe::Mmc5PcmRead { byte: 0x5a })
        );
    });
}

#[test]
fn fds_memory_and_timer_irq_through_scheduler() {
    let mut system = nrom_system(0, true);
    let mut bios = vec![0xea; 0x2000].into_boxed_slice();
    bios[0x1ffc..0x1ffe].copy_from_slice(&[0, 0xe0]);
    tamper(&mut system, |m| {
        m.cart = NesBoard::StandInFds(StandInFds {
            ram: vec![0; 0x8000].into_boxed_slice(),
            bios,
            reload: 0,
            counter: 0,
            io_enabled: false,
            enabled: false,
            repeat: false,
            irq: false,
            last_tick: 0,
        });
    });
    tamper(&mut system, |machine| {
        cpu_write(machine, 0x6000, 0x6a);
        cpu_write(machine, 0xdfff, 0xdf);
        cpu_write(machine, 0xe000, 0);
        assert_eq!(cpu_read(machine, 0x6000), 0x6a);
        assert_eq!(cpu_read(machine, 0xdfff), 0xdf);
        assert_eq!(cpu_read(machine, 0xe000), 0xea);
        assert_eq!(machine.peek_cpu(0xffff), 0xea);

        cpu_write(machine, 0x4023, 1);
        cpu_write(machine, 0x4020, 1);
        cpu_write(machine, 0x4021, 0);
        cpu_write(machine, 0x4022, 2);
    });
    run_to(&mut system, 48);
    assert!(!system.machine().sample_lines().irq_low);
    run_to(&mut system, 49);
    tamper(&mut system, |machine| {
        assert_eq!(machine.m2_cycle(), 2);
        assert!(machine.sample_lines().irq_low);
        assert_eq!(machine.peek_cpu(0x4030) & 1, 1);
        assert!(machine.sample_lines().irq_low);
        assert_eq!(cpu_read(machine, 0x4030) & 1, 1);
        assert!(!machine.sample_lines().irq_low);
    });
}

#[test]
fn nrom_seam_preserves_four_screen_chr_and_core1_snapshot_digest() {
    fn initialize(machine: &mut NesMachine) {
        machine.ppu.state.flags = 0;
        cpu_write(machine, 0x6000, 0x67);
        for (addr, value) in [(0x0010, 0xa0), (0x2000, 0xb0), (0x2800, 0xc0)] {
            write_ppu_addr(machine, addr);
            ppu_dots(machine, 3);
            cpu_write(machine, 0x2007, value);
        }
    }

    let mut uninterrupted = nrom_system(0x0a, false);
    tamper(&mut uninterrupted, initialize);
    tamper(&mut uninterrupted, |machine| {
        assert_eq!(machine.peek_ppu(0x0010), 0xa0);
        assert_eq!(machine.peek_ppu(0x2000), 0xb0);
        assert_eq!(machine.peek_ppu(0x2800), 0xc0);
        assert_eq!(machine.peek_ppu(0x3800), 0xc0);
        assert!(machine.cart.nvram_dirty());
        machine.cart.clear_nvram_dirty();
        assert!(!machine.cart.nvram_dirty());
        cpu_write(machine, 0x6000, 0x67);
        assert!(!machine.cart.nvram_dirty());
    });

    let mut split = nrom_system(0x0a, false);
    tamper(&mut split, initialize);
    run_to(&mut split, 1003);
    let encoded = split.nes_capture_core1_snapshot().unwrap().encode();
    let snapshot = Core1Snapshot::decode(&encoded).unwrap();
    assert_eq!(snapshot.ciram.len(), 4096);
    assert_eq!(snapshot.ciram[0x000], 0xb0);
    assert_eq!(snapshot.ciram[0x800], 0xc0);
    assert_eq!(snapshot.chr_ram[0x010], 0xa0);
    assert_eq!(snapshot.prg_ram[0], 0x67);
    assert_eq!(snapshot.encode(), encoded);

    let mut resumed = nrom_system(0x0a, false);
    resumed.nes_restore_core1_snapshot(&snapshot).unwrap();
    run_to(&mut resumed, 2003);
    run_to(&mut uninterrupted, 2003);
    assert_eq!(
        uninterrupted.nes_capture_core1_snapshot().unwrap().digest(),
        resumed.nes_capture_core1_snapshot().unwrap().digest(),
    );
}

#[test]
fn nametable_wiring_uses_raw_3000_aliases() {
    for (mode, expected) in [
        (Mirroring::Horizontal, 0x455),
        (Mirroring::Vertical, 0x455),
        (Mirroring::FourScreen, 0xc55),
        (Mirroring::OneScreenLow, 0x055),
        (Mirroring::OneScreenHigh, 0x455),
    ] {
        assert_eq!(ciram_index(0x2c55, mode), expected);
        assert_eq!(ciram_index(0x3c55, mode), expected);
    }
    assert_eq!(ciram_index(0x2455, Mirroring::Horizontal), 0x055);
    assert_eq!(ciram_index(0x2455, Mirroring::Vertical), 0x455);
}
