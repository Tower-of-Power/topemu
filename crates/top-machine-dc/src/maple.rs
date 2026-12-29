// SPDX-License-Identifier: MPL-2.0
//! The exchange between the Maple host and a controller port (crate quirk 7).

use top_bus::av::AuxPart;
use top_dc::traffic::{MapleEvent, MapleTransfer};
use top_holly::maple::{NO_RESPONSE, Pattern, Step};
use top_maple::frame::{Address, Header, MAX_PAYLOAD_WORDS};
use top_maple::{Command, Device};
use top_state::Pod;

use crate::console::{Console, SOCKETS};
use crate::schedule::{maple_delay, maple_frame, maple_pattern, maple_timeout};

/// What the time in the schedule is spent on.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum Exchange {
    #[default]
    None = 0,
    /// The delay after vertical blanking.
    Delay = 1,
    /// The host sends a frame.
    Request = 2,
    /// The device sends its reply, which is already in memory.
    Reply = 3,
    /// Nobody answers.
    Silence = 4,
    /// The host sends a pattern.
    Pattern = 5,
}

impl Console {
    /// Looks at the host after something may have changed it.
    pub fn arm_maple(&mut self, at: u64) {
        let (busy, active) = (self.board.maple.busy(), self.board.maple.active());
        if !busy {
            self.set_exchange(Exchange::None, None);
        } else if self.schedule.exchange != Exchange::None {
            // The exchange goes on.
        } else if active {
            self.next_exchange(at);
        } else {
            let delay = maple_delay(self.board.maple.delay());
            self.set_exchange(Exchange::Delay, Some(at + delay));
        }
    }

    const fn set_exchange(&mut self, exchange: Exchange, end: Option<u64>) {
        self.schedule.exchange = exchange;
        self.schedule.maple = end;
    }

    fn next_exchange(&mut self, at: u64) {
        let (exchange, time) = match self.board.maple_step(&mut self.memory.lend()) {
            Some(Step::Frame { words, .. }) => (Exchange::Request, self.frame(words)),
            Some(Step::Line { pattern, .. }) => (Exchange::Pattern, maple_pattern(pattern)),
            Some(Step::Word { .. }) | None => return,
        };
        self.set_exchange(exchange, Some(at + time));
    }

    fn frame(&self, words: u32) -> u64 {
        maple_frame(words, self.board.maple.bit_rate())
    }

    /// The time in the schedule is over.
    pub fn maple_event(&mut self, at: u64) {
        let _ = self.maple_event_notifying(at);
    }

    /// Like [`Self::maple_event`], returning `(phys_addr, byte_len)` when a
    /// Maple reply or timeout wrote into main memory so transient Play block
    /// caches can invalidate surgically.
    pub(crate) fn maple_event_notifying(&mut self, at: u64) -> Option<(u32, u32)> {
        let exchange = self.schedule.exchange;
        self.set_exchange(Exchange::None, None);
        let step = self.board.maple.step();
        match (exchange, step) {
            (Exchange::None, _) => None,
            (Exchange::Delay, _) => {
                self.board.maple_delay_over();
                None
            }
            (
                Exchange::Request,
                Some(Step::Frame {
                    port,
                    address,
                    words,
                    reply,
                }),
            ) => {
                let answered = self.request(port, address, words, reply, at);
                let written = match (reply, answered) {
                    (Some(dest), Some(reply_words)) => Some((dest, reply_words.saturating_mul(4))),
                    _ => None,
                };
                let (exchange, time) = if let Some(words) = answered {
                    (Exchange::Reply, self.frame(words))
                } else {
                    let timeout = maple_timeout(self.board.maple.timeout());
                    let left = timeout.saturating_sub(self.frame(words));
                    (Exchange::Silence, left.max(1))
                };
                self.set_exchange(exchange, Some(at + time));
                written
            }
            (
                Exchange::Silence,
                Some(Step::Frame {
                    port,
                    address,
                    reply,
                    ..
                }),
            ) => {
                self.board.traffic.maple.record(|| MapleEvent {
                    tick: at,
                    port,
                    address,
                    reply,
                    transfer: MapleTransfer::Timeout,
                });
                self.store(reply, 0, NO_RESPONSE);
                self.board.maple_done();
                reply.map(|dest| (dest, 4))
            }
            (Exchange::Pattern, Some(Step::Line { port, pattern })) => {
                if pattern == Pattern::Reset {
                    let port_idx = usize::from(port & 3);
                    if let Some(controller) = &mut self.ports[port_idx] {
                        controller.port_reset();
                        for (socket, slot) in self.vmus[port_idx].iter_mut().enumerate() {
                            if let Some(vmu) = slot {
                                let path = Self::vmu_path(port_idx, socket);
                                if self.aux_collect {
                                    vmu.advance_to(path, at, &mut self.aux_audio);
                                } else {
                                    vmu.advance_to(path, at, &mut ());
                                }
                                vmu.port_reset();
                            }
                        }
                    }
                }
                self.board.maple_done();
                None
            }
            (Exchange::Request | Exchange::Reply | Exchange::Silence | Exchange::Pattern, _) => {
                self.board.maple_done();
                None
            }
        }
    }

    /// Gives the frame at `address` (`words` transmitted words including the
    /// header) to the main device or expansion socket of `port` and stores the
    /// reply. Returns its words, or `None` when nobody answers or the header's
    /// payload word count disagrees with the transmitted descriptor length.
    fn request(
        &mut self,
        port: u8,
        address: u32,
        words: u32,
        reply: Option<u32>,
        at: u64,
    ) -> Option<u32> {
        let port_idx = usize::from(port & 3);
        let header = Header::from_word(self.load(address, 0));
        let transmitted = usize::try_from(words.saturating_sub(1))
            .unwrap_or(0)
            .min(MAX_PAYLOAD_WORDS);
        let valid = header.recipient.port() == port
            && self.ports[port_idx].is_some()
            && transmitted == usize::from(header.words);
        let mut payload = [0; MAX_PAYLOAD_WORDS];
        let payload = &mut payload[..transmitted];
        if valid {
            for (at, word) in (address + 4..).step_by(4).zip(&mut *payload) {
                *word = self.board.read32(at, &mut self.memory.lend());
            }
        }
        let payload = &*payload;
        self.board.traffic.maple.record(|| MapleEvent {
            tick: at,
            port,
            address,
            reply,
            transfer: MapleTransfer::Request {
                header: header.to_word(),
                words,
                payload: valid.then(|| payload.into()),
            },
        });
        if !valid {
            return None;
        }
        let mut data = [0; MAX_PAYLOAD_WORDS];
        let (answer, sender_mask) = if header.recipient.is_main() && header.recipient.sockets() == 0
        {
            let mut occupied = 0u8;
            for (socket, slot) in self.vmus[port_idx].iter().enumerate() {
                if slot.is_some() {
                    occupied |= 1 << socket;
                }
            }
            let controller = self.ports[port_idx].as_mut()?;
            (
                controller.request(header.command, payload, &mut data),
                occupied,
            )
        } else {
            let socket = header.recipient.socket_index()?;
            let socket_idx = usize::from(socket);
            if socket_idx >= SOCKETS {
                return None;
            }
            let path = Self::vmu_path(port_idx, socket_idx);
            let collect = self.aux_collect;
            let vmu = self.vmus[port_idx][socket_idx].as_mut()?;
            if collect {
                vmu.advance_to(path, at, &mut self.aux_audio);
            } else {
                vmu.advance_to(path, at, &mut ());
            }
            let flash = &mut self.memory.vmu_flash[port_idx][socket_idx];
            (
                vmu.request_with_flash(header.command, payload, &mut data, flash),
                0,
            )
        };
        if answer.command == Command::NoResponse {
            return None;
        }
        let mut reply_header = header.reply(answer.command, answer.words);
        reply_header.sender = Address(reply_header.sender.0 | sender_mask);
        let data = &data[..usize::from(answer.words)];
        self.board.traffic.maple.record(|| MapleEvent {
            tick: at,
            port,
            address,
            reply,
            transfer: MapleTransfer::Reply {
                header: reply_header.to_word(),
                payload: data.into(),
            },
        });
        self.store(reply, 0, reply_header.to_word());
        for (n, &word) in (1..).zip(data) {
            self.store(reply, n, word);
        }
        Some(u32::from(answer.words) + 1)
    }

    fn load(&mut self, address: u32, word: u32) -> u32 {
        self.board
            .read32(address + 4 * word, &mut self.memory.lend())
    }

    fn store(&mut self, address: Option<u32>, word: u32, value: u32) {
        if let Some(address) = address {
            self.board
                .write32(address + 4 * word, value, &mut self.memory.lend());
        }
    }
}
