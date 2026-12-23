// SPDX-License-Identifier: MPL-2.0
//! MCU §§10–11, 19. Disconnected ports have local TX timing but no peer
//! edges, received bytes or loopback. Provisionally CTS0 is high (U-1320).
use super::{Interrupts, Pod, Source};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(super) struct Serial {
    #[id(1)]
    control: u8,
    #[id(2)]
    mode: u8,
    #[id(3)]
    baud: u8,
    #[id(4)]
    queued: bool,
    // Time to the next TX request, then the end of the UART stop bit.
    // Units are scheduler ticks or T2 matches. No payload leaves the board.
    #[id(5)]
    remaining: u32,
    #[id(6)]
    stop: Option<u32>,
    #[id(7)]
    timer: bool,
    #[id(8)]
    generator: bool,
}

impl Serial {
    /// The register map resets the defined bits of `SCnCR`, `SCnMOD` and `BRnCR`
    /// to zero. RB8 and TB8, bit 7 of the first two, are indeterminate (U-3695).
    pub const RESET: Self = Self {
        control: 0,
        mode: 0,
        baud: 0,
        // The transmitter is idle and no byte waits.
        queued: false,
        remaining: 0,
        stop: None,
        timer: false,
        generator: false,
    };

    pub fn valid(self) -> bool {
        self.baud <= 63
            && self.remaining <= 10 * 131_072
            && self.stop.is_none_or(|t| t <= 131_072)
            && !(self.timer && self.generator)
            && (self.remaining != 0 || self.stop.is_none())
    }
    pub fn read(self, addr: u8) -> u8 {
        match addr & 3 {
            0 => 0,
            1 => self.control,
            2 => self.mode,
            _ => self.baud,
        }
    }
    pub fn commit_read(&mut self, irq: &mut Interrupts, addr: u8) {
        match addr & 3 {
            0 => irq.clear(if addr == 0x50 {
                Source::Rx0
            } else {
                Source::Rx1
            }),
            1 => self.control &= !0x1c,
            _ => {}
        }
    }
    pub fn write(&mut self, addr: u8, value: u8) {
        match addr & 3 {
            0 => self.queued = true,
            1 => self.control = (self.control & 0x9c) | (value & 0x63),
            2 => self.mode = if addr == 0x52 { value } else { value & !0x40 },
            _ => self.baud = value & 63,
        }
        self.start();
    }
    fn start(&mut self) {
        if !self.queued || self.remaining != 0 || self.mode & 0x40 != 0 {
            return;
        }
        let format = (self.mode >> 2) & 3;
        let sync = format == 0;
        if sync && self.control & 1 != 0 {
            return;
        }
        let source = if sync { 1 } else { self.mode & 3 };
        let period = match source {
            0 => 16, // T2 matches
            1 => {
                let divisor = match self.baud & 15 {
                    0 => 16,
                    1 => return, // reserved
                    n => u32::from(n),
                };
                let divider = 4 << (2 * (self.baud >> 4));
                2 * divider * divisor * if sync { 2 } else { 16 }
            }
            2 => 64,
            _ => return,
        };
        self.queued = false;
        self.timer = source == 0;
        self.generator = source == 1;
        if sync {
            self.remaining = 8 * period;
            self.stop = Some(0);
        } else {
            let parity = u32::from(format != 3 && self.control & 32 != 0);
            self.remaining = (1 + 6 + u32::from(format) + parity) * period;
            self.stop = Some(period);
        }
    }
    pub fn next(self, prescaler: bool) -> u64 {
        if self.remaining == 0 || self.timer || self.generator && !prescaler {
            u64::MAX
        } else {
            u64::from(self.remaining)
        }
    }
    pub fn elapse(
        &mut self,
        irq: &mut Interrupts,
        tx: Source,
        delta: u64,
        prescaler: bool,
        t2: bool,
    ) {
        if self.remaining == 0 || self.generator && !prescaler {
            return;
        }
        self.remaining -= if self.timer {
            u32::from(t2)
        } else {
            u32::try_from(delta).expect("serial deadline")
        };
        if self.remaining != 0 {
            return;
        }
        // Synchronous completion has no stop bit. A UART requests TX at
        // the start of its stop bit and can then buffer the next frame.
        if let Some(tail) = self.stop.take() {
            irq.request(tx);
            self.remaining = tail;
        }
        self.start();
    }
}

impl Serial {
    /// A read-only copy for the debugger's viewers.
    pub(super) fn view(self) -> super::view::SerialView {
        super::view::SerialView {
            control: self.control,
            mode: self.mode,
            baud: self.baud,
            queued: self.queued,
            remaining: self.remaining,
            stop: self.stop,
        }
    }
}
