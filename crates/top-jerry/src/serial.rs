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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct SerialInput {
    #[id(1)]
    pub clock: bool,
    #[id(2)]
    pub word_select: bool,
    #[id(3)]
    pub data: bool,
}

impl SerialInput {
    /// All pins low, held until the board publishes a sample. The levels of an
    /// unconnected port are provisional (U-3700).
    pub const RESET: Self = Self {
        clock: false,
        word_select: false,
        data: false,
    };
}

impl Default for SerialInput {
    fn default() -> Self {
        Self::RESET
    }
}

/// Consecutive half-edges inside a single 16-bit I²S word. Half-edge zero
/// drives the MSB and half-edge one clocks it in. Word-select never changes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SerialRun {
    word: u16,
    word_select: bool,
    first: u8,
    edges: u8,
}

impl SerialRun {
    #[must_use]
    pub const fn new(word: u16, word_select: bool, first: u8, edges: u8) -> Option<Self> {
        if edges == 0 || first >= 32 || edges > 32 - first {
            return None;
        }
        Some(Self {
            word,
            word_select,
            first,
            edges,
        })
    }

    #[must_use]
    pub const fn edges(self) -> u8 {
        self.edges
    }

    #[must_use]
    pub const fn prefix(self, edges: u8) -> Option<Self> {
        if edges > self.edges {
            return None;
        }
        Self::new(self.word, self.word_select, self.first, edges)
    }

    fn last(self) -> u8 {
        self.first + self.edges - 1
    }

    fn rises(self) -> u8 {
        self.last().div_ceil(2) - self.first / 2
    }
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
            input: SerialInput::RESET,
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

    pub(crate) fn can_advance_run(self, run: SerialRun) -> bool {
        !self.internal()
            && self.phase == ReceivePhase::Word
            && self.word_select == run.word_select
            && self.input.clock != (run.first & 1 != 0)
            && (self.mode & EVERYWORD == 0 || self.bits != 0 || run.rises() == 0)
    }

    pub(crate) fn advance_run(&mut self, run: SerialRun) -> bool {
        if !self.can_advance_run(run) {
            return false;
        }

        let last = run.last();
        let first_bit = run.first / 2;
        let accepted = run.rises().min(16 - self.bits);
        let last_fall = last & !1;
        if last_fall >= run.first {
            let bit = self.bits + (last_fall / 2 - first_bit).min(16 - self.bits);
            self.tx_pin = bit < 16 && (self.tx_word >> (15 - bit)) & 1 != 0;
        }
        if accepted != 0 {
            let bits = run.word >> (16 - first_bit - accepted);
            let mask = u16::MAX >> (16 - accepted);
            self.rx_shift =
                self.rx_shift.checked_shl(u32::from(accepted)).unwrap_or(0) | (bits & mask);
            self.bits += accepted;
        }

        self.input = SerialInput {
            clock: last & 1 != 0,
            word_select: run.word_select,
            data: (run.word >> (15 - last / 2)) & 1 != 0,
        };
        true
    }

    /// The first internal half-edge that can strobe a word or raise SSI.
    pub(crate) fn play_deadline(self, system: u64) -> Option<u64> {
        self.next.map(|at| {
            at.saturating_add(
                u64::from(self.quiet_internal()).saturating_mul(self.half_period(system)),
            )
        })
    }

    fn quiet_internal(self) -> u8 {
        if self.phase != ReceivePhase::Word || self.bits >= 15 {
            0
        } else if self.bits == 0 && self.mode & EVERYWORD != 0 {
            u8::from(self.clock)
        } else {
            2 * (15 - self.bits) - u8::from(!self.clock)
        }
    }

    /// As long as the input pin is constant, clock the rest of a word in
    /// one shift. The transition and its receive latch still use sample.
    pub(crate) fn advance_internal(&mut self, system: u64, until: u64) {
        let Some(at) = self.next else {
            return;
        };
        if until <= at {
            return;
        }
        let quiet = self.quiet_internal();
        if quiet == 0 {
            return;
        }
        let period = self.half_period(system);
        let edges = (until - at)
            .div_ceil(period)
            .min(u64::from(quiet))
            .to_le_bytes()[0];
        if edges == 0 {
            return;
        }
        let rises = u8::midpoint(edges, u8::from(!self.clock));
        let falls = edges - rises;
        if falls != 0 {
            let at_last_fall = self.bits + falls - u8::from(self.clock);
            self.tx_pin = (self.tx_word >> (15 - at_last_fall)) & 1 != 0;
        }
        self.rx_shift = self.rx_shift.checked_shl(u32::from(rises)).unwrap_or(0);
        if self.input.data && rises != 0 {
            self.rx_shift |= u16::MAX >> (16 - rises);
        }
        self.bits += rises;
        self.clock ^= edges & 1 != 0;
        self.next = Some(at.saturating_add(u64::from(edges).saturating_mul(period)));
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
    extern crate alloc;

    use alloc::vec::Vec;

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

    #[derive(Default)]
    struct Image(Vec<u8>);

    impl top_state::Put for Image {
        fn put(&mut self, data: &[u8]) {
            self.0.extend_from_slice(data);
        }
    }

    #[test]
    fn internal_word_bodies_match_each_exclusive_prefix() {
        for mode in [INTERNAL, INTERNAL | EVERYWORD] {
            for clock in [false, true] {
                for data in [false, true] {
                    for bits in 0..=15 {
                        let before = Serial {
                            mode,
                            clock,
                            bits,
                            phase: ReceivePhase::Word,
                            next: Some(50),
                            tx_word: 0x8ac7,
                            tx_pin: true,
                            rx_shift: 0x135,
                            input: SerialInput {
                                data,
                                ..SerialInput::default()
                            },
                            ..Serial::default()
                        };
                        for edges in 0..=before.quiet_internal() {
                            let mut batch = before;
                            let mut scalar = before;
                            let period = before.half_period(1);
                            for step in 0..edges {
                                let at = 50 + u64::from(step) * period;
                                assert_eq!(scalar.sample(at, 1, None), (false, None));
                            }
                            batch.advance_internal(1, 50 + u64::from(edges) * period);
                            let mut a = Image::default();
                            let mut b = Image::default();
                            batch.put_file(&mut a);
                            scalar.put_file(&mut b);
                            assert_eq!(
                                a.0, b.0,
                                "mode {mode}, clock {clock}, data {data}, bits {bits}, edges {edges}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn word_body_runs_match_every_partial_clock_and_latched_pin() {
        for mode in [0, INTERNAL, EVERYWORD] {
            for select in [false, true] {
                for bits in [0, 1, 10, 15, 16] {
                    for first in [0, 1, 4, 17, 26] {
                        for edges in 1..=32 - first {
                            let run = SerialRun::new(0x96a7, select, first, edges).unwrap();
                            let before = Serial {
                                mode,
                                bits,
                                phase: ReceivePhase::Word,
                                word_select: select,
                                tx_word: 0x819d,
                                tx_pin: true,
                                rx_shift: 0x1077,
                                next: (mode == INTERNAL).then_some(1000),
                                input: SerialInput {
                                    clock: first & 1 == 0,
                                    data: true,
                                    word_select: select,
                                },
                                ..Serial::default()
                            };
                            let refused = mode == INTERNAL
                                || (mode == EVERYWORD && bits == 0 && run.rises() != 0);
                            let mut batch = before;
                            assert_eq!(batch.advance_run(run), !refused);
                            let mut scalar = before;
                            if !refused {
                                for half in first..first + edges {
                                    let pins = SerialInput {
                                        clock: half & 1 != 0,
                                        data: run.word & (1 << (15 - half / 2)) != 0,
                                        word_select: select,
                                    };
                                    assert_eq!(
                                        scalar.sample(u64::from(half), 7, Some(pins)),
                                        (false, None)
                                    );
                                }
                            }
                            let mut a = Image::default();
                            let mut b = Image::default();
                            batch.put_file(&mut a);
                            scalar.put_file(&mut b);
                            assert_eq!(
                                a.0, b.0,
                                "mode {mode}, bits {bits}, first {first}, edges {edges}"
                            );
                        }
                    }
                }
            }
        }
    }
}
