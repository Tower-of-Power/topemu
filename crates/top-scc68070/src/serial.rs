// SPDX-License-Identifier: MPL-2.0
//! UART of the SCC68070.
//!
//! # Register map
//!
//! | Address | Register | Bits |
//! |---|---|---|
//! | `2011` | mode `UMR` | 7–6 operation (`00` normal, `01` auto echo, `10` local loopback, `11` remote loopback), 5 reads 1, 4 transmitter waits for `CTS`, 3 parity on, 2 even parity, 1 two stop bits, 0 eight data bits instead of seven |
//! | `2013` | status `USR` | 7 break, 6 framing error, 5 parity error, 4 overrun, 3 transmitter empty, 2 transmitter ready, 1 reads 1, 0 receiver ready |
//! | `2015` | clock select `UCSR` | 7 external clock pin, 6–4 receiver rate, 3 reads 1, 2–0 transmitter rate |
//! | `2017` | command `UCR` | 7 reads 1, 6–4 command, 3–2 transmitter control, 1–0 receiver control |
//! | `2019` | transmit holding `UTHR` | |
//! | `201B` | receive holding `URHR` | |
//!
//! Commands: `2` reset receiver, `3` reset transmitter, `4` clear the four
//! error flags, `6` start break, `7` stop break; the others do nothing.
//!
//! Official \[1] §11.
//!
//! # Behaviour and quirks
//!
//! 1. **Rates.** Select codes 0–7 divide by 65536, 32768, 16384, 4096, 2048,
//!    1024, 512 and 256. The divided clock is the external pin, or the
//!    oscillator divided by 4. With 4.9152 MHz that gives 75, 150, 300, 1200,
//!    2400, 4800, 9600 and 19200 baud. Official \[1] §11.2.2, Table 59. With
//!    the oscillator of a CD-i player the internal rates are about 1.53 times
//!    higher; what feeds the external pin there is [U-4606].
//! 2. **Character time.** One start bit, 7 or 8 data bits, a parity bit when
//!    enabled, one or two stop bits. Official \[1] Table 56.
//! 3. **Enable codes.** The specification lists control code `00` as enable
//!    and `01` as disable (Table 62). Its reset text contradicts that: reset
//!    clears the command register to `00` and the status register, transmitter
//!    ready included. MAME, which runs the players' software, enables on `01`
//!    \[2]. This model enables on `01` and disables on every other code
//!    (medium confidence, [U-4609]).
//! 4. **Transmitter flags.** Ready means enabled with a free holding
//!    register; empty means that the shift register is free as well. The
//!    specification names the flags only; the meaning is inferred
//!    ([U-4609]). A byte written while the transmitter is disabled waits.
//! 5. **Disable.** A character in the shift register is sent to its end and
//!    no other is started. Inferred.
//! 6. **Receiver flags.** A character with a wrong parity bit sets parity
//!    error, one with a low stop bit framing error, and one that is low
//!    throughout only break. The flags stay until command `4`. Break versus
//!    framing error is inferred.
//! 7. **Overrun.** A character that arrives while receiver ready is set is
//!    lost and sets overrun; the held one stays. From \[2] (medium).
//! 8. **Echo and loopback.** Auto echo sends every received character back
//!    and still receives it; local loopback joins the transmitter to the
//!    receiver inside the chip; remote loopback sends received characters
//!    back without receiving them. The names are official \[1] Table 57. That
//!    the transmitter starts nothing of its own in both echoing modes, and
//!    that remote loopback hides the character, is inferred.
//! 9. **Granularity.** Characters are atomic: the transmitter delivers one
//!    when its last stop bit ends, and the line side hands one over at the
//!    same point. Break is a level of its own.
//!
//! # Known unknowns
//!
//! - [U-4606]: external clock source on CD-i boards.
//! - [U-4609]: enable codes and transmitter flags.
//!
//! # References
//!
//! - \[1] Philips Semiconductors, *SCC68070 Product specification*, April
//!   1993, §11 (pages 67–72).
//! - \[2] MAME at commit `6d6de13e5f388ada44a7a1aa39e3ea1d6876563a`,
//!   `src/devices/machine/scc68070.cpp:647-717` (characters), `:1346-1397`
//!   (commands).
//!
//! [U-4606]: ../../../docs/unknowns/U-4606-cdi-scc68070-uart-external-clock.md
//! [U-4609]: ../../../docs/unknowns/U-4609-cdi-scc68070-uart-enable-codes.md

use top_state::pod_struct;

use crate::map::UartRegister;

/// `UMR` bits.
pub const UMR_OPERATION: u8 = 0xc0;
pub const UMR_AUTO_ECHO: u8 = 0x40;
pub const UMR_LOCAL_LOOPBACK: u8 = 0x80;
pub const UMR_REMOTE_LOOPBACK: u8 = 0xc0;
pub const UMR_CTS: u8 = 0x10;
pub const UMR_PARITY: u8 = 0x08;
pub const UMR_EVEN: u8 = 0x04;
pub const UMR_TWO_STOP: u8 = 0x02;
pub const UMR_EIGHT_BITS: u8 = 0x01;

/// `USR` bits.
pub const USR_BREAK: u8 = 0x80;
pub const USR_FRAMING: u8 = 0x40;
pub const USR_PARITY: u8 = 0x20;
pub const USR_OVERRUN: u8 = 0x10;
pub const USR_TX_EMPTY: u8 = 0x08;
pub const USR_TX_READY: u8 = 0x04;
pub const USR_RX_READY: u8 = 0x01;
pub const USR_ERRORS: u8 = 0xf0;
/// Bits that read 1.
pub const UMR_ONES: u8 = 0x20;
pub const USR_ONES: u8 = 0x02;
pub const UCSR_ONES: u8 = 0x08;
pub const UCR_ONES: u8 = 0x80;
/// `UCSR` bit 7: external clock.
pub const UCSR_EXTERNAL: u8 = 0x80;
/// `UCR` control code that enables a direction (quirk 3).
pub const UCR_ENABLE: u8 = 1;

/// Divisors of the UART clock for select codes 0–7 (quirk 1).
pub const UART_DIVISORS: [u32; 8] = [65_536, 32_768, 16_384, 4096, 2048, 1024, 512, 256];
/// Processor clocks per internal UART clock: oscillator / 4 against
/// oscillator / 2.
pub const PROCESSOR_CLOCKS_PER_UART_CLOCK: u32 = 2;

const LINE_HOLDING: u8 = 0x01;
const LINE_SHIFTING: u8 = 0x02;
const LINE_BREAK: u8 = 0x04;
const LINE_CTS: u8 = 0x08;

/// One character on the line, as the levels of its bits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Character {
    /// Data bits, bit 0 first on the line.
    pub data: u8,
    /// Level of the parity bit. Not looked at when parity is off.
    pub parity: bool,
    /// Level of the stop bit; low is a framing error.
    pub stop: bool,
}

/// The UART.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Uart {
    mode: u8,
    /// Error flags and receiver ready. The transmitter flags are derived.
    status: u8,
    clock_select: u8,
    command: u8,
    transmit: u8,
    receive: u8,
    /// Character in the transmit shift register.
    shift: u8,
    /// `LINE_*` flags.
    line: u8,
    /// Clocks of the selected source until the character is out.
    remaining: u32,
}

pod_struct!(Uart {
    1 => mode: u8,
    2 => status: u8,
    3 => clock_select: u8,
    4 => command: u8,
    5 => transmit: u8,
    6 => receive: u8,
    7 => shift: u8,
    8 => line: u8,
    9 => remaining: u32,
});

impl Uart {
    /// Every register cleared, both directions off, `CTS` not asserted.
    #[must_use]
    pub const fn reset() -> Self {
        Self {
            mode: 0,
            status: 0,
            clock_select: 0,
            command: 0,
            transmit: 0,
            receive: 0,
            shift: 0,
            line: 0,
            remaining: 0,
        }
    }

    /// Reads a register without side effects.
    #[must_use]
    pub const fn peek(&self, register: UartRegister) -> u8 {
        match register {
            UartRegister::Mode => self.mode | UMR_ONES,
            UartRegister::Status => self.status(),
            UartRegister::ClockSelect => self.clock_select | UCSR_ONES,
            UartRegister::Command => self.command | UCR_ONES,
            UartRegister::TransmitHolding => self.transmit,
            UartRegister::ReceiveHolding => self.receive,
        }
    }

    /// Bus read: taking the received byte clears receiver ready.
    pub const fn read(&mut self, register: UartRegister) -> u8 {
        let value = self.peek(register);
        if matches!(register, UartRegister::ReceiveHolding) {
            self.status &= !USR_RX_READY;
        }
        value
    }

    /// Bus write. The status register is read-only.
    pub const fn write(&mut self, register: UartRegister, value: u8) {
        match register {
            UartRegister::Mode => self.mode = value,
            UartRegister::Status | UartRegister::ReceiveHolding => {}
            UartRegister::ClockSelect => self.clock_select = value,
            UartRegister::Command => self.command(value),
            UartRegister::TransmitHolding => {
                self.transmit = value;
                self.line |= LINE_HOLDING;
            }
        }
    }

    const fn command(&mut self, value: u8) {
        self.command = value;
        match (value >> 4) & 7 {
            2 => {
                self.status = 0;
                self.receive = 0;
                self.command &= !0x03;
            }
            3 => {
                self.line &= !(LINE_HOLDING | LINE_SHIFTING);
                self.transmit = 0;
                self.command &= !0x0c;
            }
            4 => self.status &= !USR_ERRORS,
            6 => self.line |= LINE_BREAK,
            7 => self.line &= !LINE_BREAK,
            _ => {}
        }
    }

    const fn status(&self) -> u8 {
        let mut status = self.status | USR_ONES;
        if self.transmitter_enabled() && self.line & LINE_HOLDING == 0 {
            status |= USR_TX_READY;
            if self.line & LINE_SHIFTING == 0 {
                status |= USR_TX_EMPTY;
            }
        }
        status
    }

    const fn transmitter_enabled(&self) -> bool {
        (self.command >> 2) & 3 == UCR_ENABLE
    }

    const fn receiver_enabled(&self) -> bool {
        self.command & 3 == UCR_ENABLE
    }

    /// Clocks of the selected source for one bit at rate code `code`.
    const fn bit_clocks(&self, code: u8) -> u32 {
        let divisor = UART_DIVISORS[(code & 7) as usize];
        if self.external_clock() {
            divisor
        } else {
            divisor * PROCESSOR_CLOCKS_PER_UART_CLOCK
        }
    }

    const fn character_bits(&self) -> u32 {
        let data = if self.mode & UMR_EIGHT_BITS != 0 {
            8
        } else {
            7
        };
        let parity = (self.mode & UMR_PARITY != 0) as u32;
        let stop = if self.mode & UMR_TWO_STOP != 0 { 2 } else { 1 };
        1 + data + parity + stop
    }

    /// Time a received character takes, in clocks of the selected source
    /// (processor clocks or edges of the external pin). For the line side.
    #[must_use]
    pub const fn receive_clocks(&self) -> u32 {
        self.bit_clocks(self.clock_select >> 4) * self.character_bits()
    }

    /// The character for `data` in the current format.
    #[must_use]
    pub const fn frame(&self, data: u8) -> Character {
        let data = if self.mode & UMR_EIGHT_BITS != 0 {
            data
        } else {
            data & 0x7f
        };
        let odd = data.count_ones() % 2 == 1;
        Character {
            data,
            parity: odd == (self.mode & UMR_EVEN != 0),
            stop: true,
        }
    }

    const fn operation(&self) -> u8 {
        self.mode & UMR_OPERATION
    }

    /// Moves the held byte into the shift register when nothing holds it.
    const fn start_character(&mut self) {
        let echoing = self.operation() & UMR_AUTO_ECHO != 0;
        let blocked = self.mode & UMR_CTS != 0 && self.line & LINE_CTS == 0;
        let ready = self.line & (LINE_HOLDING | LINE_SHIFTING | LINE_BREAK) == LINE_HOLDING;
        if ready && self.transmitter_enabled() && !blocked && !echoing {
            self.shift = self.transmit;
            self.line = (self.line & !LINE_HOLDING) | LINE_SHIFTING;
            self.remaining = self.bit_clocks(self.clock_select) * self.character_bits();
        }
    }

    /// Lets time pass: `processor_clocks`, and the edges of the external
    /// clock pin over the same time. `sent` takes each character that
    /// finishes on the line.
    pub fn advance(
        &mut self,
        processor_clocks: u32,
        external_clocks: u32,
        mut sent: impl FnMut(Character),
    ) {
        let mut left = if self.external_clock() {
            external_clocks
        } else {
            processor_clocks
        };
        self.start_character();
        while self.line & LINE_SHIFTING != 0 {
            if left < self.remaining {
                self.remaining -= left;
                return;
            }
            left -= self.remaining;
            self.line &= !LINE_SHIFTING;
            let character = self.frame(self.shift);
            if self.operation() == UMR_LOCAL_LOOPBACK {
                self.take(character);
            } else {
                sent(character);
            }
            self.start_character();
        }
    }

    /// Clocks of the selected source until the character on the line ends,
    /// `None` while the transmitter shifts nothing.
    #[must_use]
    pub const fn clocks_to_event(&self) -> Option<u32> {
        if self.line & LINE_SHIFTING != 0 {
            Some(self.remaining)
        } else {
            None
        }
    }

    /// A character has arrived on the line. Returns the character that the
    /// echoing modes send back (quirk 8).
    pub const fn receive(&mut self, character: Character) -> Option<Character> {
        match self.operation() {
            UMR_AUTO_ECHO => {
                self.take(character);
                Some(character)
            }
            UMR_REMOTE_LOOPBACK => Some(character),
            UMR_LOCAL_LOOPBACK => None,
            _ => {
                self.take(character);
                None
            }
        }
    }

    /// Quirks 6 and 7.
    const fn take(&mut self, character: Character) {
        if !self.receiver_enabled() {
            return;
        }
        let expected = self.frame(character.data);
        let parity_on = self.mode & UMR_PARITY != 0;
        let low_parity = !parity_on || !character.parity;
        if !character.stop && expected.data == 0 && low_parity {
            self.status |= USR_BREAK;
        } else {
            if !character.stop {
                self.status |= USR_FRAMING;
            }
            if parity_on && character.parity != expected.parity {
                self.status |= USR_PARITY;
            }
        }
        if self.receiver_ready() {
            self.status |= USR_OVERRUN;
        } else {
            self.receive = expected.data;
            self.status |= USR_RX_READY;
        }
    }

    /// Level of the `CTS` pin; `asserted` is the active state.
    pub const fn set_clear_to_send(&mut self, asserted: bool) {
        if asserted {
            self.line |= LINE_CTS;
        } else {
            self.line &= !LINE_CTS;
        }
    }

    /// True while a break command holds the output low.
    #[must_use]
    pub const fn sending_break(&self) -> bool {
        self.line & LINE_BREAK != 0
    }

    /// True when the clock comes from the external pin.
    #[must_use]
    pub const fn external_clock(&self) -> bool {
        self.clock_select & UCSR_EXTERNAL != 0
    }

    #[must_use]
    pub const fn receiver_ready(&self) -> bool {
        self.status & USR_RX_READY != 0
    }

    #[must_use]
    pub const fn transmitter_ready(&self) -> bool {
        self.status() & USR_TX_READY != 0
    }
}
