// SPDX-License-Identifier: MPL-2.0
//! `ComLynx` state machine for SERCTL ($FD8C), SERDAT ($FD8D) and MTEST0.4.
//!
//! The reference contract is Mikey §6 in the crate header. Pipeline delays,
//! parity, break detection and the echo window use the provisional U-2219
//! rules. Cable publication follows U-2264; the receive wire is resolved by
//! the board before either shifter advances (ADR-0027 §§4, 7).
use top_state::Pod;

pub const UART_CHUNK: [u8; 4] = *b"LXUA";
pub const UART_VERSION: u16 = 1;

pub(crate) const IRQ_BIT: u8 = 0x10;
const TXINTEN: u8 = 0x80;
const RXINTEN: u8 = 0x40;
const PAREN: u8 = 0x10;
const RESETERR: u8 = 0x08;
const TXOPEN: u8 = 0x04;
const TXBRK: u8 = 0x02;
const PAREVEN: u8 = 0x01;
const CONTROL: u8 = TXINTEN | RXINTEN | PAREN | TXOPEN | TXBRK | PAREVEN;

const TXRDY: u8 = 0x80;
const RXRDY: u8 = 0x40;
const TXEMPTY: u8 = 0x20;
const PARERR: u8 = 0x10;
const OVERRUN: u8 = 0x08;
const FRAMERR: u8 = 0x04;
const RXBRK: u8 = 0x02;
const PARBIT: u8 = 0x01;

const STOP_BIT: u8 = 10;
const ECHO_HOLD: u16 = 12_800;

#[derive(Clone, Copy, Default, Pod)]
struct TxFrame {
    #[id(1)]
    bits: u16,
    #[id(2)]
    next: u8,
    #[id(3)]
    delay: u8,
    #[id(4)]
    chained: bool,
}

#[derive(Clone, Copy, Pod)]
#[repr(u8)]
enum TxTail {
    Empty = 0,
    Bit = 1,
    Tick = 2,
}

#[derive(Clone, Copy, Pod)]
struct RxByte {
    #[id(1)]
    data: u8,
    #[id(2)]
    flags: u8,
    #[id(3)]
    echo_hold: u16,
}

impl RxByte {
    const COLD: Self = Self {
        data: 0,
        flags: 0,
        echo_hold: 0,
    };

    const fn valid(self) -> bool {
        self.flags & !(PARERR | FRAMERR | RXBRK | PARBIT) == 0
            && (self.flags & RXBRK == 0 || (self.data == 0 && self.flags & FRAMERR != 0))
            && self.echo_hold <= ECHO_HOLD
    }
}

/// `ComLynx` continuation at an exclusive master tick (LXUA v1).
#[derive(Clone, Copy, Pod)]
#[allow(clippy::struct_excessive_bools)] // Independent UART latches.
pub struct Uart {
    #[id(1)]
    control: u8,
    #[id(2)]
    turbo: bool,
    #[id(3)]
    divider: u8,
    #[id(4)]
    tx: Option<TxFrame>,
    #[id(5)]
    tx_hold: Option<u8>,
    #[id(6)]
    tx_ready_delay: u8,
    #[id(7)]
    tx_tail: TxTail,
    #[id(8)]
    staged_tx_high: bool,
    #[id(9)]
    rx_next: u8,
    #[id(10)]
    rx_bits: u16,
    #[id(11)]
    rx_local_echo: bool,
    #[id(12)]
    rx_len: u8,
    #[id(13)]
    rx_head: RxByte,
    #[id(14)]
    rx_hold: RxByte,
    #[id(15)]
    overrun: bool,
}

/// Side-effect-free `ComLynx` UART debug snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // Independent UART debug latches.
pub struct UartDebugView {
    pub control: u8,
    pub status: u8,
    pub turbo: bool,
    pub divider: u8,
    pub tx_busy: bool,
    pub tx_hold: Option<u8>,
    pub tx_ready_delay: u8,
    pub staged_tx_high: bool,
    pub rx_next: u8,
    pub rx_len: u8,
    pub rx_head_data: u8,
    pub rx_head_flags: u8,
    pub rx_head_echo_hold: u16,
    pub rx_hold_data: u8,
    pub rx_hold_flags: u8,
    pub overrun: bool,
    pub irq_level: bool,
}

impl Uart {
    /// Read-only snapshot of `ComLynx` UART state without popping `SERDAT`.
    #[must_use]
    pub fn debug_view(&self) -> UartDebugView {
        UartDebugView {
            control: self.control,
            status: self.status(),
            turbo: self.turbo,
            divider: self.divider,
            tx_busy: self.tx.is_some(),
            tx_hold: self.tx_hold,
            tx_ready_delay: self.tx_ready_delay,
            staged_tx_high: self.staged_tx_high,
            rx_next: self.rx_next,
            rx_len: self.rx_len,
            rx_head_data: self.rx_head.data,
            rx_head_flags: self.rx_head.flags,
            rx_head_echo_hold: self.rx_head.echo_hold,
            rx_hold_data: self.rx_hold.data,
            rx_hold_flags: self.rx_hold.flags,
            overrun: self.overrun,
            irq_level: self.irq_level(),
        }
    }

    pub(crate) const COLD: Self = Self {
        control: 0,
        turbo: false,
        divider: 0,
        tx: None,
        tx_hold: None,
        tx_ready_delay: 0,
        tx_tail: TxTail::Empty,
        staged_tx_high: true,
        rx_next: 0,
        rx_bits: 0,
        rx_local_echo: false,
        rx_len: 0,
        rx_head: RxByte::COLD,
        rx_hold: RxByte::COLD,
        overrun: false,
    };

    const fn breaking(&self) -> bool {
        self.control & TXBRK != 0
    }

    fn parity(&self, data: u8) -> bool {
        let even = self.control & PAREVEN != 0;
        if self.control & PAREN == 0 {
            even
        } else {
            (data.count_ones() & 1 != 0) == even
        }
    }

    const fn tx_ready(&self) -> bool {
        !self.breaking() && self.tx_ready_delay == 0 && self.tx_hold.is_none()
    }

    const fn tx_empty(&self) -> bool {
        self.tx_ready() && self.tx.is_none() && matches!(self.tx_tail, TxTail::Empty)
    }

    pub(crate) fn status(&self) -> u8 {
        (u8::from(self.tx_ready()) * TXRDY)
            | (u8::from(self.rx_len != 0) * RXRDY)
            | (u8::from(self.tx_empty()) * TXEMPTY)
            | (u8::from(self.overrun) * OVERRUN)
            | self.rx_head.flags
    }

    pub(crate) const fn overrun(&self) -> bool {
        self.overrun
    }

    pub(crate) const fn irq_enabled(&self) -> bool {
        self.control & (TXINTEN | RXINTEN) != 0
    }

    pub(crate) const fn irq_level(&self) -> bool {
        (self.control & TXINTEN != 0 && self.tx_ready())
            || (self.control & RXINTEN != 0 && self.rx_len != 0)
    }

    pub(crate) const fn peek_data(&self) -> u8 {
        self.rx_head.data
    }

    pub(crate) fn read_data(&mut self) -> u8 {
        let data = self.peek_data();
        if self.rx_len == 2 {
            self.rx_head = core::mem::replace(&mut self.rx_hold, RxByte::COLD);
        } else {
            self.rx_head.echo_hold = 0;
        }
        self.rx_len = self.rx_len.saturating_sub(1);
        data
    }

    pub(crate) fn write_control(&mut self, data: u8) {
        let was_breaking = self.breaking();
        self.control = data & CONTROL;
        if data & RESETERR != 0 {
            self.rx_head.flags &= PARBIT;
            self.rx_hold.flags &= PARBIT;
            self.overrun = false;
        }
        if self.breaking() {
            self.tx = None;
            self.tx_tail = TxTail::Empty;
            self.tx_ready_delay = 0;
            self.staged_tx_high = false;
        } else if was_breaking {
            self.staged_tx_high = true;
            if let Some(held) = self.tx_hold.take() {
                self.tx = Some(self.frame(held, 2, false));
                self.tx_ready_delay = 3;
            }
        }
    }

    pub(crate) fn write_data(&mut self, data: u8) {
        if self.tx.is_none() && !self.breaking() {
            self.tx = Some(self.frame(data, 0, false));
            self.tx_tail = TxTail::Empty;
            self.tx_ready_delay = 2;
        } else {
            self.tx_hold = Some(data);
        }
    }

    pub(crate) const fn write_test(&mut self, data: u8) {
        self.turbo = data & 0x10 != 0;
    }

    fn frame(&self, data: u8, delay: u8, chained: bool) -> TxFrame {
        TxFrame {
            bits: (1 << STOP_BIT) | (u16::from(self.parity(data)) << 9) | (u16::from(data) << 1),
            next: 0,
            delay,
            chained,
        }
    }

    /// The external open-collector intent for Phase 0 of the next tick.
    pub(crate) const fn pin_drive(&self) -> bool {
        self.control & TXOPEN == 0 || self.staged_tx_high
    }

    pub(crate) const fn local_tx_high(&self) -> bool {
        self.staged_tx_high
    }

    pub(crate) const fn turbo(&self) -> bool {
        self.turbo
    }

    pub(crate) const fn borrows_until_bit(&self) -> u8 {
        8 - self.divider
    }

    pub(crate) const fn has_tick_tail(&self) -> bool {
        matches!(self.tx_tail, TxTail::Tick)
    }

    pub(crate) const fn tx_active(&self) -> bool {
        self.tx.is_some() || self.tx_hold.is_some() || !matches!(self.tx_tail, TxTail::Empty)
    }

    pub(crate) fn fast_forward(&mut self, ticks: u64) {
        if self.rx_head.echo_hold != 0 || self.rx_hold.echo_hold != 0 {
            let sub = u16::try_from(ticks.min(u64::from(u16::MAX))).unwrap_or(u16::MAX);
            self.rx_head.echo_hold = self.rx_head.echo_hold.saturating_sub(sub);
            self.rx_hold.echo_hold = self.rx_hold.echo_hold.saturating_sub(sub);
        }
    }

    pub(crate) fn tick(&mut self, wire_high: bool, timer4_borrow: bool, us_tap: bool) {
        if self.rx_head.echo_hold == 0
            && self.rx_hold.echo_hold == 0
            && matches!(self.tx_tail, TxTail::Empty)
            && !(self.turbo && us_tap)
            && (self.turbo || !timer4_borrow)
        {
            return;
        }
        self.rx_head.echo_hold = self.rx_head.echo_hold.saturating_sub(1);
        self.rx_hold.echo_hold = self.rx_hold.echo_hold.saturating_sub(1);
        if matches!(self.tx_tail, TxTail::Tick) {
            self.tx_tail = TxTail::Empty;
        }
        if self.turbo {
            if us_tap {
                self.clock_bit(wire_high);
            }
        } else if timer4_borrow {
            self.timer4_borrow(wire_high);
        }
    }

    // Software borrow-in can also produce a Timer 4 terminal edge in Phase 7.
    pub(crate) fn timer4_borrow(&mut self, wire_high: bool) {
        self.timer4_borrow_with_local(wire_high, self.staged_tx_high);
    }

    pub(crate) fn timer4_borrow_with_local(&mut self, wire_high: bool, local_high: bool) {
        if !self.turbo {
            self.divider = (self.divider + 1) & 7;
            if self.divider == 0 {
                self.clock_bit_with_local(wire_high, local_high);
            }
        }
    }

    fn clock_bit(&mut self, wire_high: bool) {
        self.clock_bit_with_local(wire_high, self.staged_tx_high);
    }

    fn clock_bit_with_local(&mut self, wire_high: bool, local_high: bool) {
        // TTL mode still feeds the local receiver even though it releases the cable.
        self.sample_rx(wire_high && local_high, local_high);
        self.advance_tx();
    }

    fn sample_rx(&mut self, high: bool, local_high: bool) {
        match self.rx_next {
            0 if !high => {
                self.rx_next = 1;
                self.rx_local_echo = !local_high;
            }
            0 => {}
            STOP_BIT => {
                let data = (self.rx_bits >> 1).to_le_bytes()[0];
                let parity = self.rx_bits & (1 << 9) != 0;
                let flags = (u8::from(parity) * PARBIT)
                    | (u8::from(parity != self.parity(data)) * PARERR)
                    | (u8::from(!high) * FRAMERR)
                    | (u8::from(!high && data == 0) * RXBRK);
                self.receive(RxByte {
                    data,
                    flags,
                    echo_hold: if self.rx_local_echo { ECHO_HOLD } else { 0 },
                });
                self.rx_next = 0;
                self.rx_bits = 0;
                self.rx_local_echo = false;
            }
            bit => {
                self.rx_bits |= u16::from(high) << bit;
                self.rx_next += 1;
            }
        }
    }

    fn receive(&mut self, byte: RxByte) {
        match self.rx_len {
            0 => {
                self.rx_head = byte;
                self.rx_len = 1;
            }
            1 if self.rx_local_echo && self.rx_head.echo_hold != 0 => {
                self.rx_head = byte;
                self.overrun = true;
            }
            1 => {
                self.rx_hold = byte;
                self.rx_len = 2;
            }
            _ => self.overrun = true,
        }
    }

    fn advance_tx(&mut self) {
        self.tx_ready_delay = self.tx_ready_delay.saturating_sub(1);
        if matches!(self.tx_tail, TxTail::Bit) {
            self.tx_tail = TxTail::Empty;
        }
        let Some(mut frame) = self.tx else {
            return;
        };
        if frame.next > STOP_BIT {
            let Some(held) = self.tx_hold.take() else {
                self.tx = None;
                self.tx_tail = if frame.chained {
                    TxTail::Tick
                } else {
                    TxTail::Bit
                };
                return;
            };
            // The held byte starts on this edge, immediately after the stop bit.
            frame = self.frame(held, 0, true);
        }
        if frame.delay == 0 {
            self.staged_tx_high = frame.bits & (1 << frame.next) != 0;
            frame.next += 1;
        } else {
            frame.delay -= 1;
        }
        self.tx = Some(frame);
    }

    #[must_use]
    pub(crate) fn valid(&self) -> bool {
        self.control & !CONTROL == 0
            && self.divider < 8
            && self.tx_ready_delay <= 3
            && self.tx.is_none_or(|frame| {
                !self.breaking()
                    && ((1 << STOP_BIT)..(1 << (STOP_BIT + 1))).contains(&frame.bits)
                    && frame.bits & 1 == 0
                    && frame.next <= STOP_BIT + 1
                    && (frame.delay == 0 || (frame.next == 0 && frame.delay <= 2 && !frame.chained))
                    && matches!(self.tx_tail, TxTail::Empty)
                    && self.staged_tx_high
                        == (frame.next == 0 || frame.bits & (1 << (frame.next - 1)) != 0)
            })
            && (self.tx.is_some() || self.staged_tx_high != self.breaking())
            && (self.tx.is_some() || self.tx_ready_delay == 0)
            && (self.tx.is_some() || self.tx_hold.is_none() || self.breaking())
            && self.rx_next <= STOP_BIT
            && (self.rx_next != 0 || (self.rx_bits == 0 && !self.rx_local_echo))
            && self.rx_bits & 1 == 0
            && self.rx_bits < 1 << self.rx_next
            && self.rx_len <= 2
            && self.rx_head.valid()
            && self.rx_hold.valid()
            && (self.rx_len == 2
                || (self.rx_hold.data == 0
                    && self.rx_hold.flags == 0
                    && self.rx_hold.echo_hold == 0))
            && (self.rx_len != 0 || self.rx_head.echo_hold == 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Mikey;

    fn peer_byte(uart: &mut Uart, data: u8, ninth: bool, stop: bool) {
        uart.clock_bit(false);
        for bit in 0..8 {
            uart.clock_bit(data & (1 << bit) != 0);
        }
        uart.clock_bit(ninth);
        uart.clock_bit(stop);
    }

    // Provisional reference timing and parity rules (U-2219).
    #[test]
    fn loopback_parity_and_txopen() {
        for (parity, parity_bit) in [
            (0, 0),
            (PAREVEN, PARBIT),
            (PAREN, 0),
            (PAREN | PAREVEN, PARBIT),
        ] {
            for mode in [0, TXOPEN] {
                let mut uart = Uart::COLD;
                uart.write_control(parity | mode);
                uart.write_data(0x01);
                assert_eq!(uart.status(), 0);
                assert!(uart.pin_drive());
                uart.clock_bit(uart.pin_drive());
                assert_eq!(uart.pin_drive(), mode == 0);
                assert_eq!(uart.status(), 0);
                uart.clock_bit(uart.pin_drive());
                assert_eq!(uart.status(), TXRDY);
                for _ in 2..11 {
                    uart.clock_bit(uart.pin_drive());
                }
                assert_eq!(uart.status(), TXRDY);
                uart.clock_bit(uart.pin_drive());
                assert_eq!(uart.status(), TXRDY | RXRDY | parity_bit);
                uart.clock_bit(uart.pin_drive());
                assert_eq!(uart.status(), TXRDY | TXEMPTY | RXRDY | parity_bit);
                assert_eq!(uart.read_data(), 1);
                assert_eq!(uart.status(), TXRDY | TXEMPTY | parity_bit);
            }
        }
    }

    #[test]
    fn queued_status_framing_break_and_reseterr() {
        let mut uart = Uart::COLD;
        uart.write_control(PAREN | PAREVEN);
        peer_byte(&mut uart, 0x80, false, false);
        peer_byte(&mut uart, 0, true, false);
        peer_byte(&mut uart, 0xab, false, true);
        let idle = TXRDY | TXEMPTY;
        assert_eq!(uart.status(), idle | RXRDY | PARERR | OVERRUN | FRAMERR);
        assert_eq!(uart.read_data(), 0x80);
        assert_eq!(
            uart.status(),
            idle | RXRDY | PARERR | OVERRUN | FRAMERR | RXBRK | PARBIT
        );
        uart.write_control(RESETERR);
        assert_eq!(uart.status(), idle | RXRDY | PARBIT);
        assert_eq!(uart.read_data(), 0);
        peer_byte(&mut uart, 0x42, true, true);
        assert_eq!(uart.status(), idle | RXRDY | PARERR | PARBIT);
    }

    #[test]
    fn self_echo_hold_window_in_master_ticks() {
        for age in [ECHO_HOLD - 1, ECHO_HOLD] {
            let mut uart = Uart::COLD;
            uart.write_control(TXOPEN);
            uart.write_data(0xaa);
            for _ in 0..13 {
                uart.clock_bit(uart.pin_drive());
            }
            assert_eq!(uart.peek_data(), 0xaa);
            for _ in 0..age {
                uart.tick(true, false, false);
            }
            uart.write_data(0x55);
            for _ in 0..12 {
                uart.clock_bit(uart.pin_drive());
            }
            if age < ECHO_HOLD {
                assert_ne!(uart.status() & OVERRUN, 0);
                assert_eq!(uart.read_data(), 0x55);
            } else {
                assert_eq!(uart.status() & OVERRUN, 0);
                assert_eq!(uart.read_data(), 0xaa);
                assert_eq!(uart.read_data(), 0x55);
            }
            assert_eq!(uart.status() & RXRDY, 0);
        }
    }

    #[test]
    fn transmit_break_release_and_holding_overwrite() {
        let mut uart = Uart::COLD;
        uart.write_control(TXOPEN | TXBRK);
        assert!(!uart.pin_drive());
        assert_eq!(uart.status(), 0);
        for _ in 0..11 {
            uart.clock_bit(uart.pin_drive());
        }
        assert_eq!(uart.status(), RXRDY | FRAMERR | RXBRK);
        assert_eq!(uart.read_data(), 0);
        uart.write_data(0x33);
        uart.write_data(0x55);
        uart.write_control(TXOPEN | PAREVEN | RESETERR);
        for _ in 0..2 {
            uart.clock_bit(uart.pin_drive());
            assert!(uart.pin_drive());
            assert_eq!(uart.status(), 0);
        }
        uart.clock_bit(uart.pin_drive());
        assert!(!uart.pin_drive());
        assert_eq!(uart.status(), TXRDY);
        uart.write_data(0x66);
        uart.write_data(0x77);
        for _ in 0..11 {
            uart.clock_bit(uart.pin_drive());
        }
        assert!(!uart.pin_drive());
        assert_eq!(uart.status(), TXRDY | RXRDY | PARBIT);
        assert_eq!(uart.read_data(), 0x55);
        for _ in 0..11 {
            uart.clock_bit(uart.pin_drive());
        }
        assert_eq!(uart.status(), TXRDY | RXRDY | PARBIT);
        uart.tick(true, false, false);
        assert_eq!(uart.status(), TXRDY | RXRDY | TXEMPTY | PARBIT);
        assert_eq!(uart.read_data(), 0x77);
        uart.write_control(TXBRK);
        uart.write_control(0);
        assert_eq!(uart.status(), TXRDY | TXEMPTY | PARBIT);
    }

    #[test]
    fn lxua_file_payload_roundtrip_mid_frame() {
        struct Buffer {
            bytes: [u8; Uart::FILE_LEN],
            len: usize,
        }

        impl top_state::Put for Buffer {
            fn put(&mut self, bytes: &[u8]) {
                let end = self.len + bytes.len();
                self.bytes[self.len..end].copy_from_slice(bytes);
                self.len = end;
            }
        }

        let mut uart = Uart::COLD;
        peer_byte(&mut uart, 0x11, false, true);
        peer_byte(&mut uart, 0x22, true, true);
        uart.write_control(TXOPEN | PAREVEN);
        uart.write_test(0x10);
        uart.write_data(0xcc);
        uart.write_data(0xff);
        for _ in 0..5 {
            uart.tick(uart.pin_drive(), false, true);
        }
        assert!(uart.valid());
        let mut buffer = Buffer {
            bytes: [0; Uart::FILE_LEN],
            len: 0,
        };
        uart.put_file(&mut buffer);
        assert_eq!(buffer.len, Uart::FILE_LEN);

        let mut restored = Uart::COLD;
        let mut input = buffer.bytes.as_slice();
        restored.get_file(&mut input).unwrap();
        assert!(input.is_empty());
        assert!(restored.valid());
        let mut copy = Buffer {
            bytes: [0; Uart::FILE_LEN],
            len: 0,
        };
        restored.put_file(&mut copy);
        assert_eq!(copy.bytes, buffer.bytes);

        let mut truncated = &buffer.bytes[..buffer.len - 1];
        assert!(restored.get_file(&mut truncated).is_err());
        copy.len = 0;
        restored.put_file(&mut copy);
        assert_eq!(copy.bytes, buffer.bytes);
    }

    fn step(chip: &mut Mikey) {
        let wire = chip.tx_pin_drive();
        let edges = chip.tick_timers();
        chip.tick_uart(wire, edges.timer4);
    }

    #[test]
    fn timer4_divider_turbo_and_noexp() {
        for turbo in [false, true] {
            let mut chip = Mikey::power_on(true, 0);
            chip.write(0x10, 1, false);
            chip.write(0x12, 1, false);
            chip.write(0x11, if turbo { 0x80 } else { 0x98 }, false);
            chip.write(0x9c, u8::from(turbo) << 4, false);
            chip.write(0x8c, TXOPEN, false);
            chip.write(0x8d, 0x96, false);
            let period = if turbo { 16 } else { 256 };
            for _ in 1..period {
                step(&mut chip);
            }
            assert!(chip.tx_pin_drive());
            step(&mut chip);
            assert!(!chip.tx_pin_drive());
            for _ in 1..11 * period {
                step(&mut chip);
            }
            assert_eq!(chip.read(0x8c, true, true) & RXRDY, 0);
            step(&mut chip);
            assert_eq!(chip.read_bus(0x8d, true, true), 0x96);
            assert_eq!(chip.read(0x80, true, true) & IRQ_BIT, 0);
            assert_eq!(chip.read(0x8b, true, true) & 4, 4);
            assert_eq!(chip.read(0x8b, false, true) & 4, 0);
            chip.write(0x8a, 4, false);
            assert_eq!(chip.read(0x8b, true, true) & 4, 0);
            chip.write(0x8b, 4, false);
            assert_eq!(chip.read(0x8b, false, true) & 4, 4);
        }
    }

    #[test]
    fn level_irq_relatches_until_acknowledged_with_source_inactive() {
        let mut chip = Mikey::power_on(true, 0);
        chip.write(0x8c, TXINTEN, false);
        assert!(chip.irq());
        chip.write(0x80, IRQ_BIT, false);
        assert!(chip.irq());
        chip.write(0x8d, 0x12, false);
        assert!(chip.irq());
        chip.write(0x80, IRQ_BIT, false);
        assert!(!chip.irq());
        chip.write(0x8c, RXINTEN, false);
        chip.write(0x9c, 0x10, false);
        for _ in 0..192 {
            step(&mut chip);
        }
        assert!(chip.irq());
        chip.write(0x80, IRQ_BIT, false);
        assert!(chip.irq());
        assert_eq!(chip.read(0x8d, true, true), 0x12);
        assert_eq!(chip.read_bus(0x8d, true, true), 0x12);
        assert!(chip.irq());
        chip.write(0x80, IRQ_BIT, false);
        assert!(!chip.irq());
        chip.write(0x81, IRQ_BIT, false);
        chip.write(0x8c, 0, false);
        assert!(!chip.irq());
        assert_eq!(chip.read(0x81, true, true), IRQ_BIT);
    }
}
