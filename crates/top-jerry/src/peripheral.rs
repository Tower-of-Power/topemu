// SPDX-License-Identifier: MPL-2.0
//! Jerry register effects, timer edges and IRQ delivery (spec notes 5–13,
//! 22 and 25–33).

use top_state::Pod;

use crate::{SerialInput, SerialOutput, SerialRun, serial::Serial};

const SOURCES: u8 = 0x3f;
const EXTERNAL: u8 = 1;
const TIM1: u8 = 1 << 2;
const ASI: u8 = 1 << 4;
const SSI: u8 = 1 << 5;

/// Selects seen by the controller port, cartridge and expansion adapters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipSelect {
    Joystick,
    Buttons,
    Gpio(u8),
}

#[must_use]
pub const fn chip_select(offset: u16) -> Option<ChipSelect> {
    Some(match offset {
        0x4000..=0x4001 => ChipSelect::Joystick,
        0x4002..=0x4003 => ChipSelect::Buttons,
        0x4800..=0x4fff => ChipSelect::Gpio(0),
        0x5000..=0x5fff => ChipSelect::Gpio(1),
        0x6000..=0x6fff => ChipSelect::Gpio(2),
        0x7000..=0x77ff => ChipSelect::Gpio(3),
        0x7800..=0x7bff => ChipSelect::Gpio(4),
        0x7c00..=0x7fff => ChipSelect::Gpio(5),
        _ => return None,
    })
}

#[derive(Clone, Copy, Pod)]
struct Timer {
    #[id(1)]
    regs: [u16; 2],
    #[id(2)]
    next: Option<u64>,
}

impl Timer {
    const RESET: Self = Self {
        regs: [u16::MAX; 2],
        next: None,
    };

    fn duration(self, system: u64) -> u64 {
        let [n, m] = self.regs.map(|r| u64::from(r) + 1);
        (n * m).saturating_mul(system)
    }

    fn read(self, at: u64, system: u64) -> [u16; 2] {
        let Some(next) = self.next else {
            return self.regs;
        };
        let left = next.saturating_sub(at).div_ceil(system).saturating_sub(1);
        let prescale = u64::from(self.regs[0]) + 1;
        [
            u16::try_from(left % prescale).unwrap_or(u16::MAX),
            u16::try_from(left / prescale).unwrap_or(u16::MAX),
        ]
    }
}

/// ASI with the receive pin disconnected. Transmission still occupies the
/// shifter and generates the holding-register-empty event.
#[derive(Clone, Copy, Pod)]
struct Uart {
    #[id(1)]
    control: u16,
    #[id(2)]
    baud: u16,
    #[id(3)]
    holding: Option<u8>,
    #[id(4)]
    next: Option<u64>,
    #[id(5)]
    busy: bool,
}

impl Uart {
    const RESET: Self = Self {
        // Provisional: the specification has no reset values for ASICTRL and
        // ASICLK (U-3700).
        control: 0,
        baud: 0,
        // Both transmit registers are empty, so TBE reads 1 and nothing is
        // due (note 26).
        holding: None,
        next: None,
        busy: false,
    };

    const TXBRK: u16 = 1 << 14;
    const CONTROL: u16 = Self::TXBRK | 0x3f;

    const fn status(self) -> u16 {
        self.control | 0x2000 | if self.holding.is_none() { 0x100 } else { 0 }
    }

    fn bit_period(self, system: u64) -> u64 {
        16 * (u64::from(self.baud) + 1) * system
    }

    fn write_data(&mut self, data: u8, at: u64, system: u64) {
        self.holding = Some(data);
        if self.next.is_none() {
            self.next = Some(at.saturating_add(self.bit_period(system)));
        }
    }

    fn sample(&mut self, at: u64, system: u64) -> bool {
        if self.next != Some(at) {
            return false;
        }
        self.busy = self.holding.take().is_some();
        self.next = self
            .busy
            .then(|| at.saturating_add(11 * self.bit_period(system)));
        self.busy && self.control & (1 << 4) != 0
    }
}

/// Phase-2 observations. The serial pair is ordered left, right, and takes
/// effect at the tick passed to `Jerry::sample`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sample {
    pub sources: u8,
    pub pair: Option<[i16; 2]>,
}

/// Jerry-side DSP interrupt input occurrences, independent of JINTCTRL.
#[derive(Clone, Copy, Debug, Default)]
pub struct DspIrqs(u8);

impl DspIrqs {
    #[must_use]
    pub const fn contains(self, line: u8) -> bool {
        line < 6 && self.0 & (1 << line) != 0
    }
}

/// Scalar continuation of the Jerry peripherals. The board owns immutable
/// wave backing, DSP execution, and the canonical audio projection.
#[derive(Clone, Copy, Pod)]
pub struct Jerry {
    #[id(1)]
    timers: [Timer; 2],
    #[id(2)]
    clocks: [u16; 3],
    #[id(3)]
    enables: u8,
    #[id(4)]
    pending: u8,
    #[id(5)]
    serial: Serial,
    #[id(6)]
    uart: Uart,
    #[id(7)]
    pwm: [u16; 2],
}

impl Default for Jerry {
    fn default() -> Self {
        Self {
            timers: [Timer::RESET; 2],
            clocks: [1, 0, 0x3f],
            enables: 0,
            pending: 0,
            serial: Serial::default(),
            uart: Uart::RESET,
            pwm: [0; 2],
        }
    }
}

impl Jerry {
    #[must_use]
    pub fn deadline(self) -> Option<u64> {
        [
            self.timers[0].next,
            self.timers[1].next,
            self.serial.deadline(),
            self.uart.next,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// The first timer, UART or internal word-boundary event in Play.
    #[must_use]
    pub fn play_deadline(self, system: u64, constant_serial_input: bool) -> Option<u64> {
        let serial = if constant_serial_input {
            self.serial.play_deadline(system)
        } else {
            self.serial.deadline()
        };
        [
            self.timers[0].next,
            self.timers[1].next,
            serial,
            self.uart.next,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// Advance the quiet portion of an internally clocked word.
    /// The caller bounds this run at any change to the input pin.
    pub fn advance_play_internal(&mut self, system: u64, until: u64) {
        self.serial.advance_internal(system, until);
    }

    /// Raw SCLK divider, SMODE and internal half-period in board ticks.
    #[must_use]
    pub fn serial_debug(&self, system: u64) -> (u8, u8, Option<u64>) {
        self.serial.debug_config(system)
    }

    /// Programmed `CLK1`, `CLK2` and `CLK3` registers for read-only observation.
    #[must_use]
    pub const fn clocks(&self) -> [u16; 3] {
        self.clocks
    }

    /// Latched `JINTCTRL` `(pending, enabled)` source masks for read-only observation.
    #[must_use]
    pub const fn int_ctrl(&self) -> (u8, u8) {
        (self.pending, self.enables)
    }

    /// Whether Jerry supplies the serial bit clock.
    #[must_use]
    pub const fn serial_clock_internal(&self) -> bool {
        self.serial.internal()
    }

    /// Read the external data pin at an internally clocked serial edge.
    /// Call before sampling the edge. External clock and word select stay latched.
    pub fn sample_internal_serial_data(&mut self, at: u64, read: impl FnOnce() -> Option<bool>) {
        self.serial.sample_internal_data(at, read);
    }

    #[must_use]
    pub fn serial_output(self) -> SerialOutput {
        self.serial.output()
    }

    /// True if these external pin changes cannot deliver an interrupt or
    /// frame. The board must still fence timer, internal SSI and MMIO edges.
    #[must_use]
    pub fn can_advance_serial_run(&self, run: SerialRun) -> bool {
        self.serial.can_advance_run(run)
    }

    /// Apply a quiet external wire run. Return false at an ordinary sample
    /// boundary without consuming the run.
    #[must_use]
    pub fn advance_serial_run(&mut self, run: SerialRun) -> bool {
        self.serial.advance_run(run)
    }

    #[must_use]
    pub fn sample(&mut self, at: u64, system: u64, input: Option<SerialInput>) -> Sample {
        let mut sources = 0;
        for (index, timer) in self.timers.iter_mut().enumerate() {
            if timer.next == Some(at) {
                timer.next = Some(at.saturating_add(timer.duration(system)));
                sources |= TIM1 << index;
            }
        }
        let (ssi, pair) = self.serial.sample(at, system, input);
        sources |= u8::from(ssi) * SSI;
        sources |= u8::from(self.uart.sample(at, system)) * ASI;
        Sample { sources, pair }
    }

    /// Merge source occurrences with one tied write to JINTCTRL. Latch
    /// against the old enables and apply the write's W1C last.
    #[must_use]
    pub fn settle(&mut self, sources: u8, control: Option<(u16, u16)>) -> DspIrqs {
        self.pending |= sources & (self.enables | EXTERNAL);
        if let Some((value, lanes)) = control {
            let [clear, enable] = (value & lanes).to_be_bytes();
            if lanes & 0x00ff != 0 {
                self.enables = enable & SOURCES;
            }
            self.pending &= !clear;
        }
        DspIrqs(
            (sources & (TIM1 | (TIM1 << 1))) | ((sources & SSI) >> 4) | ((sources & EXTERNAL) << 4),
        )
    }

    #[must_use]
    pub const fn dint(self) -> bool {
        self.pending & self.enables != 0
    }

    #[must_use]
    pub fn valid_at(self, cut: u64, system: u64) -> bool {
        self.enables <= SOURCES
            && self.pending <= SOURCES
            && self.clocks[0] <= 0x3ff
            && self.clocks[1] <= 0x3ff
            && self.clocks[2] & !0x803f == 0
            && self.pwm.iter().all(|value| value.trailing_zeros() >= 2)
            && self.serial.valid_at(cut, system)
            && self.timers.iter().all(|timer| {
                timer.next.map_or(
                    matches!(timer.regs, [0, 0] | [u16::MAX, u16::MAX]),
                    |next| {
                        next >= cut && next - cut <= timer.duration(system) && timer.regs != [0; 2]
                    },
                )
            })
            && self.uart.control & !Uart::CONTROL == 0
            && self.uart.next.is_some() == (self.uart.busy || self.uart.holding.is_some())
            && self
                .uart
                .next
                .is_none_or(|next| next >= cut && next - cut <= 11 * 16 * 65_536 * system)
    }

    /// Read the 16-bit register containing the byte offset. None means
    /// Jerry does not drive the data bus for this address.
    #[must_use]
    pub fn read(&self, offset: u16, at: u64, system: u64) -> Option<u16> {
        Some(match offset & !1 {
            0x0020 => u16::from(self.pending),
            0x0030 | 0xa148 | 0xa14c | 0xa150 => 0,
            0x0032 => self.uart.status(),
            0x0034 => self.uart.baud,
            reg @ 0x0036..=0x003c => {
                let index = usize::from((reg - 0x0036) / 2);
                self.timers[index / 2].read(at, system)[index % 2]
            }
            0xa14a => self.serial.read_rx(0),
            0xa14e => self.serial.read_rx(1),
            0xa152 => self.serial.status(),
            _ => return None,
        })
    }

    /// Store the enabled byte lanes. The board passes JINTCTRL writes to
    /// `settle` so they can be resolved together with tied source events.
    pub fn write(&mut self, offset: u16, data: u16, lanes: u16, at: u64, system: u64) {
        let data = data & lanes;
        let [_, low] = data.to_be_bytes();
        let merge = |old: u16| (old & !lanes) | data;
        match offset & !1 {
            reg @ 0x0000..=0x0006 if lanes == u16::MAX => {
                let index = usize::from(reg / 2);
                let timer = &mut self.timers[index / 2];
                timer.regs[index % 2] = data;
                timer.next =
                    (timer.regs != [0; 2]).then(|| at.saturating_add(timer.duration(system)));
            }
            0x0010 => self.clocks[0] = merge(self.clocks[0]) & 0x03ff,
            0x0012 => self.clocks[1] = merge(self.clocks[1]) & 0x03ff,
            0x0014 => self.clocks[2] = merge(self.clocks[2]) & 0x803f,
            0x0030 if lanes & 0xff != 0 => self.uart.write_data(low, at, system),
            0x0032 => self.uart.control = merge(self.uart.control) & Uart::CONTROL,
            0x0034 => self.uart.baud = merge(self.uart.baud),
            0xa142 => self.pwm[0] = merge(self.pwm[0]) & !3,
            0xa146 => self.pwm[1] = merge(self.pwm[1]) & !3,
            0xa148 | 0xa14a => self.serial.write_tx(0, data, lanes),
            0xa14c | 0xa14e => self.serial.write_tx(1, data, lanes),
            0xa152 if lanes & 0xff != 0 => self.serial.write_clock(low, at, system),
            0xa156 if lanes & 0xff != 0 => self.serial.write_mode(low, at, system),
            _ => {}
        }
    }
}
