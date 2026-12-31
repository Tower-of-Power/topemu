// SPDX-License-Identifier: MPL-2.0
//! Analog Devices ADSP-2104 / ADSP-2105 / ADSP-2115 fixed-point DSP.
//!
//! ## Used in
//! Midway DCS mono (2105 at 10 MHz), Seattle DCS2 (2115). Zeus uses
//! the smaller 2104 and a separate board controller. \[2]\[3]
//!
//! ## Overview
//! One 24-bit instruction issues per core clock absent bus contention.
//! Two independent 14-bit word buses carry program and data. Two banks
//! of arithmetic registers share address generators and a sequencer.
//! SPORT words are delivered at completion, independently of IDLE. \[1]
//!
//! ## Register / port map
//! ```text
//! PM 0000–03ff  internal 24-bit program RAM (ends at 01ff on 2104)
//! DM 3800–38ff  internal 16-bit data RAM (2104)
//! DM 3900–39ff  reserved on 2104, reads return zero and writes are ignored
//! DM 3800–39ff  internal 16-bit data RAM (2105/2115)
//! DM 3fe0–3fee  control storage only (U-6476)
//! DM 3fef–3ff2  SPORT1 autobuffer, frame divider, SCLK divider, control
//! DM 3ff3–3ff6  SPORT0 autobuffer, frame divider, SCLK divider, control
//! DM 3ff7–3ffa  SPORT0 multichannel enables (2115)
//! DM 3ffb–3ffd  timer scale, count, period
//! DM 3ffe       external DM waits, three bits per zone (quirk 17)
//! DM 3fff       system (12 SPORT0, 11:10 SPORT1, 9 reboot, 2:0 PM waits)
//! g0 AX0 AX1 MX0 MX1 AY0 AY1 MY0 MY1 SI SE AR MR0 MR1 MR2 SR0 SR1
//! g1 I0..3 M0..3 L0..3       g2 I4..7 M4..7 L4..7
//! g3 ASTAT MSTAT SSTAT IMASK ICNTL CNTR SB PX RX0 TX0 RX1 TX1
//!    IFC overwrite-CNTR reserved PC-stack
//! instruction high byte (hex)
//! 00 NOP    02 flags/IDLE   03 flag branch   04 stacks    05 SAT MR
//! 06/07 DIVS/Q   09 MODIFY   0a return   0b indirect   0c modes   0d move
//! 0e–13 shift (conditional, literal, move, PM, DM1, DM2)
//! 14–17 DO   18–1f branch/call   20–27 conditional compute
//! 28–2f compute+move   30–3f imm14   40–4f imm16
//! 50–7f compute+PM/DM1/DM2   80–9f direct DM   a0–bf indexed imm16 store
//! c0–ff compute+DM+PM. Compute bits 17 unit, 16:13 function, 12:11 Y,
//! 10:8 X. Low nibble selects condition or I:M pair. See [1].
//! ```
//!
//! ## Behaviour and quirks
//! 1. The PM data path exchanges the top pair with a register and the
//!    low byte with PX. Parallel stores see the pre-compute value. \[1]
//! 2. DAGs align a circular base to the next power of two, then correct
//!    by the actual length once. DAG1 reversal affects the bus only. \[1]
//! 3. DO saves the next PC. The last instruction tests the old flags
//!    before execution. CE decrements and restores the outer CNTR. \[1]
//! 4. Fractional multiply doubles the product. Rounding resolves exact
//!    halves toward even. MR2 is sign extended on register reads. \[1]
//! 5. Reset boot reads groups of four bytes. Byte three of the first
//!    group gives the count of eight-word blocks minus one. IRQ2, SPORT1
//!    TX and timer enter at 04, 10 and 18 hex. \[1]\[2] (DCS single-source)
//!
//! 6. ASTAT bits from low to high are AZ, AN, AV, AC, AS, AQ, MV and SS.
//!    MSTAT selects the bank, reverse addressing, sticky AV, saturation,
//!    integer product mode and timer in bits 0 through 5. The six interrupt
//!    enables from high to low are IRQ2, SPORT0 TX/RX, SPORT1 TX/RX and
//!    timer. Accepted interrupts save PC, ASTAT, MSTAT and IMASK. \[1]
//! 7. The decoder reports reserved major opcodes 01 and 08 to the caller
//!    as traps. It does not assign a guest interrupt vector to them.
//! 8. SPORT transmits the shift register while TX holds its successor.
//!    Bits leave on rising SCLK edges. TX is free, and its interrupt or
//!    autobuffer request falls due, on the falling edge inside the second
//!    bit: 3 * (SCLKDIV + 1) core clocks into a word on the internal
//!    clock. An autobuffer fetch replaces a word waiting in TX, and its
//!    wrap interrupt comes with the fetch of the last word, before that
//!    word is sent. \[1, §5.10.1, §5.11, §5.13.4]
//! 9. DO uses the loop and PC stacks together. \[1] On overflow the model
//!    sets the affected SSTAT bits and leaves both stacks intact.
//! 10. The 2104 has 256 internal data words. \[1] The model keeps its
//!     reserved upper window off the external bus and uses zero for
//!     reserved reads. All models retain the same checkpoint allocation.
//!
//! 11. RX raises its request once the last bit is in. TX and RX count
//!     their words apart. RFSDIV spaces internally generated receive
//!     frames alone (RFSR and IRFS set). Internal transmit framing follows
//!     the availability of TX data and leaves no gap. \[1, §5.7, §5.13.5]
//! 12. An autobuffer transfer takes one core clock from the program, plus
//!     the waits of the memory it uses, also during IDLE. \[1, §5.11]
//! 13. SYS bit 12 enables SPORT0. SPORT1 needs bit 11 and bit 10, which
//!     selects its serial function over flags and interrupts. The reset
//!     value of SYS is 041f. TX reads back. \[1, §5.4, §5.10.3, table 9.3]
//! 14. SYS bit 9 reboots without a reset. It clears the stacks, ASTAT,
//!     IMASK, latched interrupts and the autobuffer enables. Other
//!     registers survive, and the timer and ports run on during the
//!     boot. \[1, §9.4, table 9.3]
//! 15. The timer first expires after (TCOUNT + 1) * (TSCALE + 1) clocks,
//!     then every (TPERIOD + 1) * (TSCALE + 1). \[1, table 6.2]
//! 16. Each external PM access, instruction fetches included, adds the
//!     waits in SYS bits 2:0 (PWAIT). Reset sets seven and a software
//!     reboot keeps the value. The fields of 3ffe serve external DM
//!     alone. \[1, §10.2, fig. 10.3, §10.3.2, table 9.3]
//! 17. External DM has five wait zones, DWAIT0 in bits 2:0 of 3ffe up to
//!     DWAIT4 in bits 14:12. They start at 0000, 0400, 0800, 3000 and
//!     3400. Reset sets each to seven. DM from 3800 up is internal or
//!     reserved and adds none. \[1, §10.3.2, fig. 10.11, fig. 10.14]
//!     The manual predates the 2104, which is given the same zones.
//!
//! ## Known unknowns
//! * U-6474 / U-6331 — first serial word phase. The SPORT enable and
//!   TX-write synchronisers (§5.13.2, §5.13.3) are not modelled.
//! * U-6475 — external cycle timing, startup and concurrent transfers.
//!   The two-clock request synchroniser and the vector fetch clock
//!   (§5.13.6, §5.13.8) are not modelled.
//! * U-6476 — 2115 control-space transfers and multichannel wiring.
//!
//! ## References
//! 1. Analog Devices, ADSP-2100 Family User's Manual, 3rd ed. (1995),
//!    computational units, sequencer, DAGs, memory interface, serial
//!    ports (ch. 5), timer (ch. 6), booting (ch. 9) and instruction set
//!    reference (architectural model).
//! 2. docs/research/killer-instinct/README.md:239–326,443–444,
//!    MAME 7713cf7196a5f412c206117ce2c0d01320e5379f,
//!    src/devices/cpu/adsp2100/adsp2100.cpp:276–282,343–352,912–934,988–1021.
//! 3. docs/research/midway-mk/README.md:297–323 and
//!    docs/research/midway-zeus/README.md:562–595.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use top_state::{MemBlock, MemClass, MemId, Pod, StateError, Stateful};

mod compute;
mod execute;
mod io;
mod registers;
#[cfg(test)]
mod tests;

/// External word buses. The family samples the host IRQ2 level before
/// each clock and routes complete serial words to its own DAC.
pub trait Adsp21xxBus {
    fn read_pm(&mut self, address: u16) -> u32;
    fn write_pm(&mut self, address: u16, value: u32);
    fn read_dm(&mut self, address: u16) -> u16;
    fn write_dm(&mut self, address: u16, value: u16);
    fn boot_rom_read(&mut self, offset: u16) -> u8;
    /// MSB-first output on each serial edge. Use either this or the
    /// completed-word event for a particular receiver.
    fn sport_tx_bit(&mut self, _port: u8, _data: bool, _last: bool) {}
    fn sport_tx(&mut self, _port: u8, _word: u16) {}
    fn sport_rx(&mut self, _port: u8) -> Option<u16> {
        None
    }
    /// External serial word period in DSP clocks, zero for no clock.
    fn external_period(&self, _port: u8) -> u32 {
        0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    Adsp2104,
    Adsp2105,
    Adsp2115,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cycle {
    Reset,
    Boot,
    Idle,
    Wait,
    Instruction(u16),
    /// Boot length exceeded the fitted program RAM.
    InvalidBoot,
    /// Unassigned instruction, with the original address and 24-bit word.
    Trap(u16, u32),
}

const MASK: u16 = 0x3fff;
const BANK: u16 = 1;
const REVERSE: u16 = 2;
const LATCH: u16 = 4;
const SAT: u16 = 8;
const INTEGER: u16 = 16;
const TIMER: u16 = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
struct Bank {
    #[id(1)]
    r: [u16; 16],
    #[id(2)]
    af: u16,
    #[id(3)]
    mf: u16,
    #[id(4)]
    sb: i16,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
struct Port {
    #[id(1)]
    phase: u64,
    #[id(2)]
    tx_shift: Option<u16>,
    #[id(3)]
    rx: u16,
    #[id(4)]
    tx_holding: Option<u16>,
    /// Last value loaded into TX, which reads back.
    #[id(5)]
    tx: u16,
    #[id(6)]
    rx_phase: u64,
    /// The word in the shifter has raised its transmit request.
    #[id(7)]
    asked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent reset, IDLE, IRQ2 and flag input latches"
)]
pub struct State {
    #[id(1)]
    banks: [Bank; 2],
    #[id(2)]
    index: [u16; 8],
    #[id(3)]
    modify: [i16; 8],
    #[id(4)]
    length: [u16; 8],
    #[id(5)]
    pc: u16,
    #[id(6)]
    pc_stack: [u16; 16],
    #[id(7)]
    loops: [u32; 4],
    #[id(8)]
    counters: [u16; 4],
    #[id(9)]
    status: [[u16; 3]; 4],
    #[id(10)]
    depth: [u8; 4],
    #[id(11)]
    overflow: u16,
    #[id(12)]
    cntr: u16,
    #[id(13)]
    astat: u16,
    #[id(14)]
    mstat: u16,
    #[id(15)]
    imask: u16,
    #[id(16)]
    icntl: u16,
    #[id(17)]
    pending: u16,
    #[id(18)]
    irq2: bool,
    #[id(19)]
    px: u8,
    #[id(20)]
    idle: bool,
    #[id(21)]
    flags: u8,
    #[id(22)]
    flag_in: bool,
    #[id(23)]
    control: [u16; 32],
    #[id(24)]
    prescale: u16,
    #[id(25)]
    ports: [Port; 2],
    #[id(26)]
    boot: Option<u16>,
    #[id(27)]
    boot_end: u16,
    #[id(28)]
    reset: bool,
    #[id(29)]
    wait: u16,
}

impl Port {
    const RESET: Self = Self {
        phase: 0,
        tx_shift: None,
        tx_holding: None,
        rx: 0,
        tx: 0,
        rx_phase: 0,
        asked: false,
    };

    fn start(&mut self, word: Option<u16>) {
        self.phase = 0;
        self.asked = false;
        self.tx_shift = word;
    }

    /// An idle transmitter takes the word at once. Otherwise it waits in
    /// TX, replacing a word that has not started.
    fn load_tx(&mut self, word: u16) {
        self.tx = word;
        if self.tx_shift.is_some() {
            self.tx_holding = Some(word);
        } else {
            self.start(Some(word));
        }
    }
}

impl State {
    /// Start boot at byte zero. Arithmetic data without a defined reset
    /// value starts at deterministic zero. The internal RAM survives reset.
    #[must_use]
    pub fn power_on() -> Self {
        let mut control = [0; 32];
        control[30] = 0xffff;
        control[31] = 0x041f;
        Self {
            banks: [Bank {
                r: [0; 16],
                af: 0,
                mf: 0,
                sb: 0,
            }; 2],
            index: [0; 8],
            modify: [0; 8],
            length: [0; 8],
            pc: 0,
            pc_stack: [0; 16],
            loops: [0; 4],
            counters: [0; 4],
            status: [[0; 3]; 4],
            depth: [0; 4],
            overflow: 0,
            cntr: 0,
            astat: 0,
            mstat: 0,
            imask: 0,
            icntl: 0,
            pending: 0,
            irq2: false,
            px: 0,
            idle: false,
            flags: 0,
            flag_in: false,
            control,
            prescale: 0,
            ports: [Port::RESET; 2],
            boot: Some(0),
            boot_end: 4096,
            reset: false,
            wait: 0,
        }
    }
}

pub struct Adsp21xx {
    model: Model,
    s: State,
    ram: MemBlock,
}

impl Model {
    const fn pm_words(self) -> u16 {
        match self {
            Self::Adsp2104 => 512,
            Self::Adsp2105 | Self::Adsp2115 => 1024,
        }
    }
}

impl Adsp21xx {
    /// Start a reset boot. The board supplies the memory identity and
    /// keeps external reset and ROM page selection in sync.
    #[must_use]
    pub fn new(model: Model, id: MemId) -> Self {
        Self {
            model,
            s: State {
                boot_end: model.pm_words() * 4,
                ..State::power_on()
            },
            ram: MemBlock::new(id, MemClass::Volatile, 4096),
        }
    }

    fn restart(&mut self) {
        self.s = State::power_on();
        self.s.boot_end = self.model.pm_words() * 4;
    }
    /// BFORCE. Data registers, modes, serial and timer control survive.
    fn reboot(&mut self) {
        let s = &mut self.s;
        s.pc = 0;
        s.depth = [0; 4];
        s.overflow = 0;
        s.astat = 0;
        s.imask = 0;
        s.pending = 0;
        s.idle = false;
        s.wait = 0;
        s.control[15] &= !3;
        s.control[19] &= !3;
        s.boot = Some(0);
        s.boot_end = self.model.pm_words() * 4;
    }
    pub fn reset_line(&mut self, asserted: bool) {
        if asserted && !self.s.reset {
            self.restart();
        }
        self.s.reset = asserted;
    }
    #[must_use]
    pub const fn pc(&self) -> u16 {
        self.s.pc
    }
    #[must_use]
    pub const fn flags(&self) -> u8 {
        self.s.flags
    }
    /// Architectural register read, including stack side effects.
    pub fn read_reg(&mut self, group: u8, reg: u8) -> u16 {
        self.s.read_reg(group, reg)
    }
    pub fn write_reg(&mut self, group: u8, reg: u8, value: u16) {
        self.s.write_reg(group, reg, value);
    }
    pub fn set_flag_in(&mut self, value: bool) {
        self.s.flag_in = value;
    }
    pub fn set_irq2(&mut self, level: bool) {
        if level && !self.s.irq2 && self.s.icntl & 4 != 0 {
            self.s.pending |= 32;
        }
        self.s.irq2 = level;
    }

    /// One core clock, including peripheral clocks during waits and IDLE.
    pub fn step(&mut self, bus: &mut impl Adsp21xxBus) -> Cycle {
        if self.s.reset {
            return Cycle::Reset;
        }
        let boot = self.s.boot;
        self.tick_timer();
        self.tick_ports(bus);
        if let Some(offset) = boot {
            return self.boot_byte(bus, offset);
        }
        // RX autobuffering can write SYS. Boot byte zero is due next clock.
        if self.s.boot.is_some() {
            return Cycle::Boot;
        }
        if self.s.wait != 0 {
            self.s.wait -= 1;
            return Cycle::Wait;
        }
        self.s.interrupt();
        if self.s.idle {
            return Cycle::Idle;
        }
        let pc = self.s.pc;
        let op = self.read_pm(bus, pc);
        self.s.sequence();
        if self.execute(bus, op) {
            Cycle::Instruction(pc)
        } else {
            Cycle::Trap(pc, op)
        }
    }
}

impl Stateful for Adsp21xx {
    type Scalars = State;
    type Config = Model;
    const CHUNK: [u8; 4] = *b"AD21";
    const VERSION: u16 = 2;
    fn config(&self) -> &Model {
        &self.model
    }
    fn save_scalars(&self, out: &mut State) {
        *out = self.s;
    }
    fn load_scalars(&mut self, src: &State) {
        self.s = *src;
    }
    fn validate(s: &State, model: &Model) -> Result<(), StateError> {
        if s.pc > MASK
            || s.cntr > MASK
            || s.depth.iter().zip([16, 4, 4, 4]).any(|(&n, max)| n > max)
            || s.index
                .iter()
                .chain(&s.length)
                .chain(&s.pc_stack)
                .chain(&s.counters)
                .any(|&v| v > MASK)
            || s.modify.iter().any(|&m| !(-8192..8192).contains(&m))
            || s.boot_end > model.pm_words() * 4
            || s.boot_end == 0
            || s.boot_end & 31 != 0
            || s.boot.is_some_and(|a| a >= s.boot_end)
            || s.mstat > 127
            || s.astat > 255
            || s.imask > 63
            || s.pending > 63
            || s.icntl > 31
            || s.loops.iter().any(|&v| v > 0x3_ffff)
            || s.status
                .iter()
                .any(|r| r[0] > 255 || r[1] > 127 || r[2] > 63)
            || s.overflow & !0xaa != 0
            || s.flags > 15
            || s.control[27] > 255
            || s.banks.iter().any(|b| {
                !(-16..16).contains(&b.sb)
                    || [b.r[9], b.r[13]]
                        .iter()
                        .any(|&v| v != u16::from_ne_bytes(registers::signed(v, 8).to_ne_bytes()))
            })
            || s.prescale > 255
            || s.ports.iter().any(|p| {
                p.phase > 1 << 36
                    || p.rx_phase > 1 << 36
                    || ((p.tx_holding.is_some() || p.asked) && p.tx_shift.is_none())
            })
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, mut visit: F) {
        visit(&self.ram);
    }
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut visit: F) {
        visit(&mut self.ram);
    }
}
