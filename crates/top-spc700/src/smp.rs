// SPDX-License-Identifier: MPL-2.0

use alloc::{boxed::Box, vec};
use core::mem;

use crate::{Access, Cpu, Cycle, Halt, Registers, cpu::P};

const RAM_SIZE: usize = 0x1_0000;
const IPL_BASE: u16 = 0xffc0;
const TEST_RESET: u8 = 0x0a;
const PRESCALER_HALF_PERIOD: [u8; 3] = [128, 128, 16];

/// S-DSP register window and independent clock. A tick is two CPUK clocks,
/// including during slowed S-SMP cycles and while the SPC700 is dormant.
pub trait DspPort {
    fn read_register(&mut self, address: u8) -> u8;
    fn write_register(&mut self, address: u8, value: u8);
    fn tick(&mut self, aram: &mut [u8]);
}

/// Board policy for TEST bit 2 (U-1552).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RamDisable {
    /// Pinned reference behavior.
    #[default]
    Ignored,
    Read5a,
    ReadFf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    /// Elapsed S-SMP input clocks (multiply by 12 for resonator ticks).
    pub input_clocks: u8,
    /// Clocks applied to the timer prescalers in this cycle.
    pub timer_clocks: u8,
}

impl Timing {
    fn wait_code(code: u8) -> Self {
        let code = usize::from(code);
        Self {
            input_clocks: [2, 4, 10, 20][code],
            timer_clocks: [2, 4, 8, 16][code],
        }
    }

    #[must_use]
    pub const fn dsp_ticks(self) -> u8 {
        self.input_clocks / 2
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Timer {
    phase: u8,
    stage1: bool,
    divider: u8,
    output: u8,
    target: u8,
    enabled: bool,
}

impl Timer {
    fn enable(&mut self, enable: bool) {
        if enable && !self.enabled {
            self.divider = 0;
            self.output = 0;
        }
        self.enabled = enable;
    }

    fn clock(&mut self, clocks: u8, half_period: u8, gated_on: bool) {
        debug_assert!(
            u16::from(clocks) < u16::from(half_period) * 2,
            "timer clocks exceed two prescaler half-periods"
        );
        self.phase += clocks;
        if self.phase >= half_period {
            self.phase -= half_period;
            if self.stage1 && gated_on {
                self.falling_edge();
            }
            self.stage1 = !self.stage1;
        }
    }

    fn falling_edge(&mut self) {
        if self.enabled {
            self.divider = self.divider.wrapping_add(1);
            if self.divider == self.target {
                self.divider = 0;
                self.output = self.output.wrapping_add(1) & 0x0f;
            }
        }
    }
}

/// S-SMP state with shared ARAM and a caller-supplied IPL. S-DSP state and
/// S-CPU↔APU time conversion are kept by the composition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Smp {
    cpu: Cpu,
    aram: Box<[u8]>,
    ipl: [u8; 64],
    ram_disable: RamDisable,
    ipl_enabled: bool,
    test: u8,
    timers: [Timer; 3],
    dsp_address: u8,
    cpu_to_smp: [u8; 4],
    pending_cpu_to_smp: [Option<u8>; 4],
    smp_to_cpu: [u8; 4],
    aux: [u8; 2],
}

impl Smp {
    /// Cold power-on. ARAM starts zero-filled and the IPL supplies the reset
    /// vector. The image is supplied by the caller in full.
    #[must_use]
    pub fn new(ipl: [u8; 64], ram_disable: RamDisable) -> Self {
        Self {
            cpu: Self::reset_cpu(&ipl),
            aram: vec![0; RAM_SIZE].into_boxed_slice(),
            ipl,
            ram_disable,
            ipl_enabled: true,
            test: TEST_RESET,
            timers: [Timer {
                output: 0x0f,
                ..Timer::default()
            }; 3],
            dsp_address: 0,
            cpu_to_smp: [0; 4],
            pending_cpu_to_smp: [None; 4],
            smp_to_cpu: [0; 4],
            aux: [0; 2],
        }
    }

    /// Soft reset the S-SMP and its port latches, preserving ARAM and IPL.
    pub fn reset(&mut self) {
        self.cpu = Self::reset_cpu(&self.ipl);
        self.ipl_enabled = true;
        self.test = TEST_RESET;
        self.timers = [Timer::default(); 3];
        self.dsp_address = 0;
        self.cpu_to_smp = [0; 4];
        self.pending_cpu_to_smp = [None; 4];
        self.smp_to_cpu = [0; 4];
        self.aux = [0; 2];
    }

    fn reset_cpu(ipl: &[u8; 64]) -> Cpu {
        Cpu::new(Registers {
            pc: u16::from_le_bytes([ipl[62], ipl[63]]),
            sp: 0xff,
            ..Registers::default()
        })
    }

    #[must_use]
    pub const fn cpu(&self) -> &Cpu {
        &self.cpu
    }

    /// The physical 64 KiB of ARAM, including bytes shadowed on the CPU bus.
    #[must_use]
    pub fn aram(&self) -> &[u8] {
        &self.aram
    }

    /// Unmapped ARAM, for the DSP, initialization or diagnostics.
    pub fn aram_mut(&mut self) -> &mut [u8] {
        &mut self.aram
    }

    /// Sample a synchronized S-CPU B-Bus read of a port mirror.
    ///
    /// # Panics
    ///
    /// Never panics by construction; `address & 3` is always in `0..4`.
    #[must_use]
    pub fn cpu_port_read(&self, address: u16) -> u8 {
        self.smp_to_cpu[usize::from(address & 3)]
    }

    /// Queue a synchronized S-CPU B-Bus write. The composition supplies the
    /// input-clock offset from the pending SMP cycle's start. Offsets 0 and
    /// 1 are visible on that cycle; later writes commit after its bus effect
    /// (U-1551). Synchronization also applies before a port clear or reset.
    ///
    /// # Panics
    ///
    /// Never panics by construction; `address & 3` is always in `0..4`.
    pub fn cpu_port_write(&mut self, address: u16, value: u8, input_clock_offset: u8) {
        let port = usize::from(address & 3);
        if input_clock_offset <= 1 {
            self.cpu_to_smp[port] = value;
        } else {
            self.pending_cpu_to_smp[port] = Some(value);
        }
    }

    #[must_use]
    pub fn next_timing(&self) -> Timing {
        self.timing(self.cpu.request())
    }

    /// Advance one SPC700 cycle. Once dormant, it returns no CPU cycle but
    /// still clocks the DSP. SLEEP uses internal timing and runs the timers;
    /// STOP advances one DSP tick with frozen timers (U-1553).
    #[must_use]
    pub fn step_cycle(&mut self, dsp: &mut impl DspPort) -> Option<Cycle> {
        let access = self.cpu.request();
        let timing = self.timing(access);
        self.advance(timing, dsp);
        let cycle = match access {
            Some(Access::Read(address)) => {
                let value = self.read(address, dsp);
                let _ = self.cpu.complete_cycle(value);
                Some(Cycle::Read(address, value))
            }
            Some(Access::Write(address, value)) => {
                self.write(address, value, dsp);
                let _ = self.cpu.complete_cycle(0);
                Some(Cycle::Write(address, value))
            }
            Some(Access::Internal) => {
                let _ = self.cpu.complete_cycle(0);
                Some(Cycle::Internal)
            }
            None => None,
        };
        self.commit_ports();
        cycle
    }

    fn timing(&self, access: Option<Access>) -> Timing {
        let internal = match access {
            Some(Access::Read(address)) => {
                self.ipl_enabled && address >= IPL_BASE || is_io(address)
            }
            Some(Access::Write(address, _)) => is_io(address),
            Some(Access::Internal) => true,
            None if self.cpu.halted() == Some(Halt::Stop) => {
                return Timing {
                    input_clocks: 2,
                    timer_clocks: 0,
                };
            }
            None => true,
        };
        let code = if internal {
            self.test >> 6
        } else {
            (self.test >> 4) & 3
        };
        Timing::wait_code(code)
    }

    fn advance(&mut self, timing: Timing, dsp: &mut impl DspPort) {
        let gated_on = self.timers_gated_on();
        for (timer, period) in self.timers.iter_mut().zip(PRESCALER_HALF_PERIOD) {
            timer.clock(timing.timer_clocks, period, gated_on);
        }
        for _ in 0..timing.dsp_ticks() {
            dsp.tick(&mut self.aram);
        }
    }

    fn commit_ports(&mut self) {
        for (latch, pending) in self.cpu_to_smp.iter_mut().zip(&mut self.pending_cpu_to_smp) {
            if let Some(value) = pending.take() {
                *latch = value;
            }
        }
    }

    fn timers_gated_on(&self) -> bool {
        self.test & 0x09 == 0x08
    }

    fn disabled_ram_value(&self) -> Option<u8> {
        if self.test & 4 == 0 {
            return None;
        }
        match self.ram_disable {
            RamDisable::Ignored => None,
            RamDisable::Read5a => Some(0x5a),
            RamDisable::ReadFf => Some(0xff),
        }
    }

    fn read(&mut self, address: u16, dsp: &mut impl DspPort) -> u8 {
        match address {
            0xf0 | 0xf1 | 0xfa..=0xfc => 0,
            0xf2 => self.dsp_address,
            0xf3 => dsp.read_register(self.dsp_address & 0x7f),
            0xf4..=0xf7 => self.cpu_to_smp[usize::from(address - 0xf4)],
            0xf8..=0xf9 => self.aux[usize::from(address - 0xf8)],
            0xfd..=0xff => mem::take(&mut self.timers[usize::from(address - 0xfd)].output),
            IPL_BASE..=0xffff if self.ipl_enabled => self.ipl[usize::from(address - IPL_BASE)],
            _ => self
                .disabled_ram_value()
                .unwrap_or(self.aram[usize::from(address)]),
        }
    }

    fn write(&mut self, address: u16, value: u8, dsp: &mut impl DspPort) {
        if self.test & 2 != 0 && self.disabled_ram_value().is_none() {
            self.aram[usize::from(address)] = value;
        }
        match address {
            0xf0 if self.cpu.registers().psw & P == 0 => self.write_test(value),
            0xf1 => self.write_control(value),
            0xf2 => self.dsp_address = value,
            0xf3 if self.dsp_address < 0x80 => dsp.write_register(self.dsp_address, value),
            0xf4..=0xf7 => self.smp_to_cpu[usize::from(address - 0xf4)] = value,
            0xf8..=0xf9 => self.aux[usize::from(address - 0xf8)] = value,
            0xfa..=0xfc => self.timers[usize::from(address - 0xfa)].target = value,
            _ => {}
        }
    }

    fn write_test(&mut self, value: u8) {
        let was_gated_on = self.timers_gated_on();
        self.test = value;
        if was_gated_on && !self.timers_gated_on() {
            for timer in &mut self.timers {
                if timer.stage1 {
                    timer.falling_edge();
                }
            }
        }
    }

    fn write_control(&mut self, value: u8) {
        self.ipl_enabled = value & 0x80 != 0;
        for (index, timer) in self.timers.iter_mut().enumerate() {
            timer.enable(value & (1 << index) != 0);
        }
        if value & 0x10 != 0 {
            self.cpu_to_smp[..2].fill(0);
        }
        if value & 0x20 != 0 {
            self.cpu_to_smp[2..].fill(0);
        }
    }
}

const fn is_io(address: u16) -> bool {
    address >= 0xf0 && address <= 0xff
}

#[cfg(test)]
#[path = "smp_tests.rs"]
mod tests;
