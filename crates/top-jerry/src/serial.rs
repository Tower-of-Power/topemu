// SPDX-License-Identifier: MPL-2.0
//! Jerry's 16-bit I²S shifter (spec notes 14–21).

use top_state::Pod;

const INTERNAL: u8 = 1;
const WSEN: u8 = 4;
const RISING: u8 = 8;
const FALLING: u8 = 16;
const EVERYWORD: u8 = 32;

/// Receive data and, in slave mode, the external clock and word select.
/// Publish pin changes before Jerry samples the corresponding board tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub struct SerialInput {
    #[id(1)]
    pub clock: bool,
    #[id(2)]
    pub word_select: bool,
    #[id(3)]
    pub data: bool,
}

/// Transmit data and the clock pins driven when Jerry is master.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SerialOutput {
    pub clock: Option<bool>,
    pub word_select: Option<bool>,
    pub data: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Pod)]
#[repr(u8)]
enum ReceivePhase {
    Waiting = 0,
    Lead = 1,
    Word = 2,
    Tail = 3,
}

#[derive(Clone, Copy, Pod)]
pub(crate) struct Serial {
    #[id(1)]
    divider: u8,
    #[id(2)]
    mode: u8,
    #[id(3)]
    next: Option<u64>,
    #[id(4)]
    clock: bool,
    #[id(5)]
    word_select: bool,
    #[id(6)]
    input: SerialInput,
    #[id(7)]
    bits: u8,
    #[id(8)]
    phase: ReceivePhase,
    #[id(9)]
    tx: [u16; 2],
    #[id(10)]
    rx: [u16; 2],
    #[id(11)]
    tx_word: u16,
    #[id(12)]
    tx_pin: bool,
    #[id(13)]
    rx_shift: u16,
}

impl Default for Serial {
    fn default() -> Self {
        Self {
            divider: 8,
            mode: 0,
            next: None,
            clock: false,
            word_select: false,
            input: SerialInput::default(),
            bits: 0,
            phase: ReceivePhase::Waiting,
            tx: [0; 2],
            rx: [0; 2],
            tx_word: 0,
            tx_pin: false,
            rx_shift: 0,
        }
    }
}

impl Serial {
    pub(crate) const fn internal(&self) -> bool {
        self.mode & INTERNAL != 0
    }

    fn half_period(self, system: u64) -> u64 {
        (u64::from(self.divider) + 1).saturating_mul(system)
    }

    fn restart(&mut self, at: u64, system: u64) {
        self.next = self
            .internal()
            .then(|| at.saturating_add(self.half_period(system).saturating_mul(64)));
        self.clock = false;
        self.word_select = false;
        self.bits = 0;
        self.phase = ReceivePhase::Waiting;
        self.rx_shift = 0;
        self.tx_pin = false;
    }

    pub(crate) fn debug_config(self, system: u64) -> (u8, u8, Option<u64>) {
        (
            self.divider,
            self.mode,
            self.internal().then(|| self.half_period(system)),
        )
    }

    pub fn deadline(self) -> Option<u64> {
        self.next
    }

    pub fn write_clock(&mut self, value: u8, at: u64, system: u64) {
        self.divider = value;
        if self.internal() {
            self.restart(at, system);
        }
    }

    pub fn write_mode(&mut self, value: u8, at: u64, system: u64) {
        let was_internal = self.internal();
        self.mode = value & 63;
        if self.internal() != was_internal {
            self.restart(at, system);
        }
    }

    pub const fn status(self) -> u16 {
        (if self.internal() {
            self.word_select
        } else {
            self.input.word_select
        }) as u16
    }

    pub fn write_tx(&mut self, half: usize, value: u16, mask: u16) {
        self.tx[half] = (self.tx[half] & !mask) | value;
    }

    pub fn read_rx(self, half: usize) -> u16 {
        self.rx[half]
    }

    pub fn output(self) -> SerialOutput {
        SerialOutput {
            clock: self.internal().then_some(self.clock),
            word_select: (self.internal() && self.mode & WSEN != 0).then_some(self.word_select),
            data: self.tx_pin,
        }
    }

    fn drive_data(&mut self) {
        self.tx_pin = self.phase != ReceivePhase::Waiting
            && self.bits < 16
            && (self.tx_word >> (15 - self.bits)) & 1 != 0;
    }

    /// The word-select transition occupies the previous word's last bit
    /// time. The MSB of the new word is sampled one bit clock later.
    fn rise(&mut self, data: bool) -> bool {
        let irq = self.phase == ReceivePhase::Word && self.bits == 0 && self.mode & EVERYWORD != 0;
        if matches!(self.phase, ReceivePhase::Word | ReceivePhase::Tail) && self.bits < 16 {
            self.rx_shift = (self.rx_shift << 1) | u16::from(data);
            self.bits += 1;
        }
        if matches!(self.phase, ReceivePhase::Lead | ReceivePhase::Tail) {
            if self.phase == ReceivePhase::Tail {
                self.rx[usize::from(self.word_select)] = self
                    .rx_shift
                    .checked_shl(u32::from(16 - self.bits))
                    .unwrap_or(0);
            }
            self.bits = 0;
            self.rx_shift = 0;
            self.phase = ReceivePhase::Word;
        }
        irq
    }

    fn boundary(&mut self, word_select: bool) -> (bool, Option<[i16; 2]>) {
        if word_select == self.word_select {
            return (false, None);
        }
        self.phase = match self.phase {
            ReceivePhase::Waiting | ReceivePhase::Lead => ReceivePhase::Lead,
            ReceivePhase::Word | ReceivePhase::Tail => ReceivePhase::Tail,
        };
        self.word_select = word_select;
        self.tx_word = self.tx[usize::from(word_select)];
        let irq = self.mode & if word_select { RISING } else { FALLING } != 0;
        let frame = word_select
            .then(|| [self.tx[1], self.tx[0]].map(|v| i16::from_be_bytes(v.to_be_bytes())));
        (irq, frame)
    }

    pub(crate) fn sample_internal_data(&mut self, at: u64, read: impl FnOnce() -> Option<bool>) {
        if self.next == Some(at)
            && let Some(data) = read()
        {
            self.input.data = data;
        }
    }

    pub fn sample(
        &mut self,
        at: u64,
        system: u64,
        input: Option<SerialInput>,
    ) -> (bool, Option<[i16; 2]>) {
        let old_input = self.input;
        if let Some(input) = input {
            self.input = input;
        }
        if !self.internal() {
            if input.is_none() {
                return (false, None);
            }
            if old_input.clock && !self.input.clock {
                self.drive_data();
            }
            let (mut irq, frame) = self.boundary(self.input.word_select);
            if !old_input.clock && self.input.clock {
                irq |= self.rise(self.input.data);
            }
            return (irq, frame);
        }
        if self.next != Some(at) {
            return (false, None);
        }
        self.next = Some(at.saturating_add(self.half_period(system)));
        if self.phase == ReceivePhase::Waiting {
            self.boundary(true)
        } else if self.clock {
            self.clock = false;
            self.drive_data();
            if self.bits == 15 {
                self.boundary(!self.word_select)
            } else {
                (false, None)
            }
        } else {
            self.clock = true;
            (self.rise(self.input.data), None)
        }
    }

    pub fn valid_at(self, cut: u64, system: u64) -> bool {
        self.mode <= 63
            && self.bits <= 16
            && (self.phase != ReceivePhase::Waiting
                || self.bits == 0 && !self.word_select && !self.clock)
            && self.next.is_some() == self.internal()
            && self.next.is_none_or(|next| {
                next >= cut && next - cut <= self.half_period(system).saturating_mul(64)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn internal_serial_samples_data_without_replacing_external_clock_pins() {
        let input = SerialInput {
            clock: true,
            word_select: true,
            data: false,
        };
        let mut serial = Serial {
            mode: INTERNAL,
            next: Some(12),
            input,
            phase: ReceivePhase::Word,
            ..Serial::default()
        };
        serial.sample_internal_data(11, || panic!("data sampled before the serial edge"));
        serial.sample_internal_data(12, || Some(true));
        assert_eq!(
            serial.input,
            SerialInput {
                data: true,
                ..input
            }
        );
        assert_eq!(serial.sample(12, 1, None), (false, None));
        assert_eq!(serial.rx_shift, 1);
    }
}
