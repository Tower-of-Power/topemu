// SPDX-License-Identifier: MPL-2.0
//! MCU §§10–11, 19. Disconnected ports have local TX timing but no peer
//! edges, received bytes or loopback. Provisionally CTS0 is high (U-1320).
use super::{Interrupts, Link, Pod, Source, Timers};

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
    // Units are scheduler ticks or T2 matches. The live peer holds payloads.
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
    pub fn write(&mut self, addr: u8, value: u8, mut link: Option<&mut Link>, timers: &Timers) {
        if addr == 0x50
            && let Some(peer) = &mut link
        {
            peer.wire.holding = Some(value);
        }
        match addr & 3 {
            0 => self.queued = true,
            1 => self.control = (self.control & 0x9c) | (value & 0x63),
            2 => self.mode = if addr == 0x52 { value } else { value & !0x40 },
            _ => self.baud = value & 63,
        }
        self.start(link, timers);
    }
    fn clock(self, timers: &Timers, paired: bool) -> Option<(u8, u32)> {
        let format = (self.mode >> 2) & 3;
        let sync = format == 0;
        if sync && self.control & 1 != 0 {
            return None;
        }
        let source = if sync { 1 } else { self.mode & 3 };
        // A cable start is a one-shot edge. Do not send it to the peer
        // or latch it locally until the selected clock can shift bits.
        // The standalone host endpoint can still queue a frozen frame.
        let period = match source {
            0 if paired && !timers.t2_clocked() => return None,
            1 if paired && !timers.prescaler() => return None,
            0 => 16, // T2 matches
            1 => {
                let divisor = match self.baud & 15 {
                    0 => 16,
                    1 => return None, // reserved
                    n => u32::from(n),
                };
                let divider = 4 << (2 * (self.baud >> 4));
                2 * divider * divisor * if sync { 2 } else { 16 }
            }
            2 => 64,
            _ => return None,
        };
        Some((source, period))
    }
    pub(super) fn start(&mut self, link: Option<&mut Link>, timers: &Timers) {
        if !self.queued
            || self.remaining != 0
            || (self.mode & 0x40 != 0 && link.as_ref().is_none_or(|peer| peer.inputs.cts_high))
        {
            return;
        }
        let Some((source, period)) =
            self.clock(timers, link.as_ref().is_some_and(|peer| peer.paired))
        else {
            return;
        };
        let format = (self.mode >> 2) & 3;
        let sync = format == 0;
        if let Some(peer) = link {
            let byte = peer.wire.holding.take();
            peer.wire.shifting = if format == 1 {
                byte.map(|b| b & 0x7f)
            } else {
                byte
            };
            if peer.paired && format == 2 && self.control & 0x20 == 0 {
                peer.started = byte;
            }
        }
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
    ) -> bool {
        if self.remaining == 0 || self.generator && !prescaler {
            return false;
        }
        self.remaining -= if self.timer {
            u32::from(t2)
        } else {
            u32::try_from(delta).expect("serial deadline")
        };
        if self.remaining != 0 {
            return false;
        }
        // Synchronous completion has no stop bit. A UART requests TX at
        // the start of its stop bit and can then buffer the next frame.
        if let Some(tail) = self.stop.take() {
            irq.request(tx);
            self.remaining = tail;
        }
        self.remaining == 0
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

/// A clean 8N1 frame clocked like the selected UART source. Count to
/// the stop sample, then the remaining half bit before another start.
#[derive(Clone, Copy, Default, Pod)]
pub(in crate::ngp) struct Receive {
    #[id(1)]
    byte: u8,
    #[id(2)]
    source: u8,
    #[id(3)]
    remaining: u32,
    #[id(4)]
    tail: u32,
}

impl Receive {
    pub(in crate::ngp) fn valid(self) -> bool {
        let period = match self.source {
            0 => 16,
            1 => 131_072,
            2 => 64,
            _ => return false,
        };
        self.remaining != 0
            && if self.tail == 0 {
                self.remaining <= period / 2
            } else {
                self.tail <= period / 2 && self.remaining <= 19 * self.tail
            }
    }

    pub(super) fn next(self, running: bool) -> u64 {
        if self.source == 0 || self.source == 1 && !running {
            u64::MAX
        } else {
            u64::from(self.remaining)
        }
    }
}

impl Serial {
    pub(super) fn begin_receive(self, link: &mut Link, start: Option<u8>, timers: &Timers) {
        // After the stop sample, an actual new start may precede the
        // final local T2 tap. Queued host data still waits the full bit.
        if link
            .wire
            .receiving
            .is_some_and(|rx| !link.paired || rx.tail != 0)
            || self.mode & 0x2c != 0x28
            || self.control & 0x20 != 0
        {
            return;
        }
        if let Some((source, period)) = self.clock(timers, link.paired)
            && let Some(byte) = start.or_else(|| link.take_byte())
        {
            link.wire.receiving = Some(Receive {
                byte,
                source,
                remaining: 9 * period + period / 2,
                tail: period / 2,
            });
        }
    }

    pub(super) fn receive(
        &mut self,
        link: &mut Link,
        irq: &mut Interrupts,
        delta: u64,
        running: bool,
        t2: bool,
    ) {
        let wire = &mut link.wire;
        let Some(rx) = &mut wire.receiving else {
            return;
        };
        if rx.source == 1 && !running {
            return;
        }
        rx.remaining -= if rx.source == 0 {
            u32::from(t2)
        } else {
            u32::try_from(delta).expect("receive deadline")
        };
        if rx.remaining != 0 {
            return;
        }
        if rx.tail == 0 {
            wire.receiving = None;
            return;
        }
        rx.remaining = core::mem::take(&mut rx.tail);
        if self.mode & 0x20 != 0 {
            if wire.unread {
                self.control |= 0x10;
            } else {
                wire.buffer = rx.byte;
                wire.unread = true;
            }
            irq.request(Source::Rx0);
        }
    }
}
