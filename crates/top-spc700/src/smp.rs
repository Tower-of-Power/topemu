// SPDX-License-Identifier: MPL-2.0

use alloc::{boxed::Box, vec};
use core::mem;
use top_state::{MemBlock, pod_struct};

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Timer {
    phase: u8,
    stage1: bool,
    divider: u8,
    output: u8,
    target: u8,
    enabled: bool,
}

impl Timer {
    /// Timer after a soft reset, stopped with every stage at zero. Cold
    /// power-on differs only in the output counter (timer note 4, U-1554).
    const RESET: Self = Self {
        phase: 0,
        stage1: false,
        divider: 0,
        output: 0,
        target: 0,
        enabled: false,
    };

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

pod_struct!(Timer {
    1 => phase: u8, 2 => stage1: bool, 3 => divider: u8, 4 => output: u8,
    5 => target: u8, 6 => enabled: bool,
});

/// Mutable S-SMP continuation. Physical ARAM and immutable IPL are separate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SmpState {
    cpu: Cpu,
    ipl_enabled: bool,
    test: u8,
    timers: [Timer; 3],
    dsp_address: u8,
    cpu_to_smp: [u8; 4],
    pending_cpu_to_smp: [Option<u8>; 4],
    smp_to_cpu: [u8; 4],
    aux: [u8; 2],
}

pod_struct!(SmpState {
    1 => cpu: Cpu, 2 => ipl_enabled: bool, 3 => test: u8, 4 => timers: [Timer; 3],
    5 => dsp_address: u8, 6 => cpu_to_smp: [u8; 4], 7 => pending_cpu_to_smp: [Option<u8>; 4],
    8 => smp_to_cpu: [u8; 4], 9 => aux: [u8; 2],
});

impl Default for SmpState {
    fn default() -> Self {
        Self {
            cpu: Cpu::new(Registers::ZERO),
            ipl_enabled: true,
            test: TEST_RESET,
            timers: [Timer {
                output: 0x0f,
                ..Timer::RESET
            }; 3],
            dsp_address: 0,
            cpu_to_smp: [0; 4],
            pending_cpu_to_smp: [None; 4],
            smp_to_cpu: [0; 4],
            aux: [0; 2],
        }
    }
}

impl SmpState {
    #[must_use]
    pub fn next_timing(&self) -> Timing {
        self.timing(self.cpu.request())
    }

    pub(crate) fn timing(&self, access: Option<Access>) -> Timing {
        let internal = match access {
            Some(Access::Read(address)) => {
                self.ipl_enabled && address >= IPL_BASE || is_io(address)
            }
            Some(Access::Write(address, _)) => is_io(address),
            None if self.cpu.halted() == Some(Halt::Stop) => {
                return Timing {
                    input_clocks: 2,
                    timer_clocks: 0,
                };
            }
            Some(Access::Internal) | None => true,
        };
        let code = if internal {
            self.test >> 6
        } else {
            (self.test >> 4) & 3
        };
        Timing::wait_code(code)
    }

    #[must_use]
    pub fn valid(&self) -> bool {
        self.cpu.valid_continuation()
            && self
                .timers
                .iter()
                .zip(PRESCALER_HALF_PERIOD)
                .all(|(timer, period)| timer.phase < period && timer.output <= 0x0f)
    }
}

/// Physical ARAM storage with byte-granular writes.
pub trait Aram {
    fn bytes(&self) -> &[u8];
    fn write_byte(&mut self, address: u16, value: u8);
}

impl Aram for Box<[u8]> {
    fn bytes(&self) -> &[u8] {
        self
    }

    fn write_byte(&mut self, address: u16, value: u8) {
        if let Some(byte) = self.get_mut(usize::from(address)) {
            *byte = value;
        }
    }
}

impl Aram for MemBlock {
    fn bytes(&self) -> &[u8] {
        self.bytes()
    }

    fn write_byte(&mut self, address: u16, value: u8) {
        let _ = self.write(usize::from(address), &[value]);
    }
}

/// S-SMP with shared ARAM and a caller-supplied IPL. The board owns the DSP
/// and exact time conversion. The standalone constructor owns a boxed array.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Smp<R = Box<[u8]>> {
    state: SmpState,
    aram: R,
    ipl: [u8; 64],
    ram_disable: RamDisable,
}

impl Smp {
    /// Cold power-on with zero-filled ARAM.
    #[must_use]
    pub fn new(ipl: [u8; 64], ram_disable: RamDisable) -> Self {
        Self::with_aram(ipl, ram_disable, vec![0; RAM_SIZE].into_boxed_slice())
    }

    /// Unmapped ARAM for standalone DSP service, initialization or diagnostics.
    pub fn aram_mut(&mut self) -> &mut [u8] {
        &mut self.aram
    }

    /// Advance one SPC700 cycle. A dormant CPU still clocks the DSP.
    #[must_use]
    pub fn step_cycle(&mut self, dsp: &mut impl DspPort) -> Option<Cycle> {
        let timing = self.next_timing();
        self.clock_timers(timing);
        for _ in 0..timing.dsp_ticks() {
            dsp.tick(&mut self.aram);
        }
        let cycle = self.finish_cycle(dsp, None);
        self.commit_ports();
        cycle
    }
}

impl<R: Aram> Smp<R> {
    /// Cold power-on backed by caller-owned physical ARAM storage.
    #[must_use]
    pub fn with_aram(ipl: [u8; 64], ram_disable: RamDisable, aram: R) -> Self {
        Self {
            state: SmpState {
                cpu: Self::reset_cpu(&ipl),
                ..SmpState::default()
            },
            aram,
            ipl,
            ram_disable,
        }
    }

    #[must_use]
    pub const fn state(&self) -> SmpState {
        self.state
    }

    /// Install a continuation validated together with the board state.
    pub fn load_state(&mut self, state: SmpState) {
        self.state = state;
    }

    /// Initialize S-SMP control and I/O latches from the `$00F0..=$00FF` page
    /// of an `.spc` snapshot.
    ///
    /// Keeps `TEST` at its hardware default (`$0A`: RAM writable, timers
    /// enabled, normal wait states) and restores inbound `$F4..=$F7` CPU port
    /// latches without applying `CONTROL` port-clear strobes.
    ///
    /// # Panics
    /// Never panics by construction: every index and sub-slice falls within
    /// the fixed 16-byte `regs` array (`timers` has length `3`, so `0x0d + 2 < 16`).
    pub fn load_spc_io(&mut self, regs: &[u8; 16]) {
        self.state.test = TEST_RESET;
        let control = regs[1];
        self.state.ipl_enabled = control & 0x80 != 0;
        for (index, timer) in self.state.timers.iter_mut().enumerate() {
            timer.phase = 0;
            timer.stage1 = false;
            timer.divider = 0;
            timer.target = regs[0x0a + index];
            timer.enabled = control & (1 << index) != 0;
            timer.output = regs[0x0d + index] & 0x0f;
        }
        self.state.dsp_address = regs[2];
        self.state.cpu_to_smp.copy_from_slice(&regs[4..8]);
        self.state.pending_cpu_to_smp = [None; 4];
        self.state.smp_to_cpu = [0; 4];
        self.state.aux.copy_from_slice(&regs[8..10]);
    }

    #[must_use]
    pub const fn storage(&self) -> &R {
        &self.aram
    }

    pub fn storage_mut(&mut self) -> &mut R {
        &mut self.aram
    }

    /// Soft reset the S-SMP and its port latches, preserving ARAM and IPL.
    pub fn reset(&mut self) {
        self.state.cpu = Self::reset_cpu(&self.ipl);
        self.state.ipl_enabled = true;
        self.state.test = TEST_RESET;
        self.state.timers = [Timer::RESET; 3];
        self.state.dsp_address = 0;
        self.state.cpu_to_smp = [0; 4];
        self.state.pending_cpu_to_smp = [None; 4];
        self.state.smp_to_cpu = [0; 4];
        self.state.aux = [0; 2];
    }

    fn reset_cpu(ipl: &[u8; 64]) -> Cpu {
        Cpu::new(Registers {
            pc: u16::from_le_bytes([ipl[62], ipl[63]]),
            sp: 0xff,
            ..Registers::ZERO
        })
    }

    #[must_use]
    pub const fn cpu(&self) -> &Cpu {
        &self.state.cpu
    }

    /// Mutable access to the SPC700 core for admitted debugger mutations.
    pub fn cpu_mut(&mut self) -> &mut Cpu {
        &mut self.state.cpu
    }

    /// Whether the `$FFC0..=$FFFF` IPL ROM overlay is currently mapped on reads.
    #[must_use]
    pub const fn ipl_enabled(&self) -> bool {
        self.state.ipl_enabled
    }

    /// The physical 64 KiB of ARAM, including bytes shadowed on the CPU bus.
    #[must_use]
    pub fn aram(&self) -> &[u8] {
        self.aram.bytes()
    }

    /// Live input, output and queued input latches for the four APU ports.
    #[must_use]
    pub const fn port_latches(&self) -> ([u8; 4], [u8; 4], [Option<u8>; 4]) {
        (
            self.state.cpu_to_smp,
            self.state.smp_to_cpu,
            self.state.pending_cpu_to_smp,
        )
    }

    /// Whether the memory-mapped S-SMP state fits a standalone SPC snapshot.
    #[must_use]
    pub fn spc_io_quiescent(&self) -> bool {
        !self.state.ipl_enabled
            && self.state.test == TEST_RESET
            && self.state.timers.iter().all(|timer| !timer.enabled)
            && self.state.cpu_to_smp == [0; 4]
            && self.state.smp_to_cpu == [0; 4]
            && self.state.pending_cpu_to_smp == [None; 4]
    }

    /// The I/O image used by standalone SPC players, with write-only and
    /// read-only timer registers supplied from the underlying latches.
    #[must_use]
    pub fn spc_io_image(&self) -> [u8; 16] {
        let [a, b] = self.state.aux;
        let [t0, t1, t2] = self.state.timers;
        [
            self.state.test,
            (u8::from(self.state.ipl_enabled) << 7)
                | u8::from(t0.enabled)
                | (u8::from(t1.enabled) << 1)
                | (u8::from(t2.enabled) << 2),
            self.state.dsp_address,
            0,
            0,
            0,
            0,
            0,
            a,
            b,
            t0.target,
            t1.target,
            t2.target,
            t0.output,
            t1.output,
            t2.output,
        ]
    }

    /// Sample a synchronized S-CPU B-Bus read of a port mirror.
    ///
    /// # Panics
    ///
    /// Never panics by construction; `address & 3` is always in `0..4`.
    #[must_use]
    pub fn cpu_port_read(&self, address: u16) -> u8 {
        self.state.smp_to_cpu[usize::from(address & 3)]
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
            self.state.cpu_to_smp[port] = value;
        } else {
            self.state.pending_cpu_to_smp[port] = Some(value);
        }
    }

    #[must_use]
    pub fn next_timing(&self) -> Timing {
        self.state.next_timing()
    }

    #[cfg(test)]
    pub(crate) fn timing(&self, access: Option<Access>) -> Timing {
        self.state.timing(access)
    }

    /// Complete the bus phase after the board has applied the due DSP and
    /// timer work. A separately sampled input port byte may be supplied.
    #[must_use]
    pub fn finish_cycle(&mut self, dsp: &mut impl DspPort, input: Option<u8>) -> Option<Cycle> {
        let access = self.state.cpu.request();
        match access {
            Some(Access::Read(address)) => {
                let value = input.unwrap_or_else(|| self.read(address, dsp));
                let _ = self.state.cpu.complete_cycle(value);
                Some(Cycle::Read(address, value))
            }
            Some(Access::Write(address, value)) => {
                self.write(address, value, dsp);
                let _ = self.state.cpu.complete_cycle(0);
                Some(Cycle::Write(address, value))
            }
            Some(Access::Internal) => {
                let _ = self.state.cpu.complete_cycle(0);
                Some(Cycle::Internal)
            }
            None => None,
        }
    }

    /// Apply the timer clocks from the pending cycle before its bus effect.
    ///
    /// # Panics
    /// Supplying a fabricated timing with out-of-range timer clocks can panic.
    pub fn clock_timers(&mut self, timing: Timing) {
        let gated_on = self.timers_gated_on();
        for (timer, period) in self.state.timers.iter_mut().zip(PRESCALER_HALF_PERIOD) {
            timer.clock(timing.timer_clocks, period, gated_on);
        }
    }

    /// Mature staged main-bus writes at the port-window rollover.
    pub fn commit_ports(&mut self) {
        for (latch, pending) in self
            .state
            .cpu_to_smp
            .iter_mut()
            .zip(&mut self.state.pending_cpu_to_smp)
        {
            if let Some(value) = pending.take() {
                *latch = value;
            }
        }
    }

    fn timers_gated_on(&self) -> bool {
        self.state.test & 0x09 == 0x08
    }

    fn disabled_ram_value(&self) -> Option<u8> {
        if self.state.test & 4 == 0 {
            return None;
        }
        match self.ram_disable {
            RamDisable::Ignored => None,
            RamDisable::Read5a => Some(0x5a),
            RamDisable::ReadFf => Some(0xff),
        }
    }

    /// Side-effect-free logical memory view. DSP register reads use the
    /// caller's register snapshot, and timer reads leave their counters intact.
    ///
    /// # Panics
    ///
    /// Never panics by construction; the decoded address ranges bound every
    /// internal array index.
    #[must_use]
    pub fn peek(&self, address: u16, dsp: impl FnOnce(u8) -> u8) -> u8 {
        match address {
            0xf0 | 0xf1 | 0xfa..=0xfc => 0,
            0xf2 => self.state.dsp_address,
            0xf3 => dsp(self.state.dsp_address & 0x7f),
            0xf4..=0xf7 => self.state.cpu_to_smp[usize::from(address - 0xf4)],
            0xf8..=0xf9 => self.state.aux[usize::from(address - 0xf8)],
            0xfd..=0xff => self.state.timers[usize::from(address - 0xfd)].output,
            IPL_BASE..=0xffff if self.state.ipl_enabled => {
                self.ipl[usize::from(address - IPL_BASE)]
            }
            _ => self.disabled_ram_value().unwrap_or_else(|| {
                self.aram
                    .bytes()
                    .get(usize::from(address))
                    .copied()
                    .unwrap_or(0)
            }),
        }
    }

    fn read(&mut self, address: u16, dsp: &mut impl DspPort) -> u8 {
        match address {
            0xfd..=0xff => mem::take(&mut self.state.timers[usize::from(address - 0xfd)].output),
            _ => self.peek(address, |register| dsp.read_register(register)),
        }
    }

    /// Whether a write at the current SMP cut reaches the underlying ARAM.
    #[must_use]
    pub fn aram_writable(&self) -> bool {
        self.state.test & 2 != 0 && self.disabled_ram_value().is_none()
    }

    fn write(&mut self, address: u16, value: u8, dsp: &mut impl DspPort) {
        if self.aram_writable() {
            self.aram.write_byte(address, value);
        }
        match address {
            0xf0 if self.state.cpu.registers().psw & P == 0 => self.write_test(value),
            0xf1 => self.write_control(value),
            0xf2 => self.state.dsp_address = value,
            0xf3 if self.state.dsp_address < 0x80 => {
                dsp.write_register(self.state.dsp_address, value);
            }
            0xf4..=0xf7 => self.state.smp_to_cpu[usize::from(address - 0xf4)] = value,
            0xf8..=0xf9 => self.state.aux[usize::from(address - 0xf8)] = value,
            0xfa..=0xfc => self.state.timers[usize::from(address - 0xfa)].target = value,
            _ => {}
        }
    }

    fn write_test(&mut self, value: u8) {
        let was_gated_on = self.timers_gated_on();
        self.state.test = value;
        if was_gated_on && !self.timers_gated_on() {
            for timer in &mut self.state.timers {
                if timer.stage1 {
                    timer.falling_edge();
                }
            }
        }
    }

    fn write_control(&mut self, value: u8) {
        self.state.ipl_enabled = value & 0x80 != 0;
        for (index, timer) in self.state.timers.iter_mut().enumerate() {
            timer.enable(value & (1 << index) != 0);
        }
        if value & 0x10 != 0 {
            self.state.cpu_to_smp[..2].fill(0);
        }
        if value & 0x20 != 0 {
            self.state.cpu_to_smp[2..].fill(0);
        }
    }
}

const fn is_io(address: u16) -> bool {
    address >= 0xf0 && address <= 0xff
}

#[cfg(test)]
#[path = "smp_tests.rs"]
mod tests;
