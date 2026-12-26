// SPDX-License-Identifier: MPL-2.0
//! The Pocket's one external serial peer (MCU §§10–11, 19, SYS §5).
//!
//! 1. The host drives CTS0 and $B1.2 at an exclusive cut. The guest drives
//!    RTS on $B2.0. High inhibits the *next* frame in either direction.
//!    The empty connector reads high on CTS and sense. An attached peer
//!    explicitly supplies sense because the cable polarity is unknown (U-1320).
//! 2. A byte peer supplies clean 8N1 frames at the programmed SIO0 rate.
//!    The peer waits for RTS low and RX enabled. RX samples the stop midpoint,
//!    and the next frame may start at the stop end. TX leaves at the stop end,
//!    after the guest's earlier TX interrupt. No packet boundaries are implied.
//! 3. External traffic belongs to a live session. Private run recovery rewinds
//!    both directions. Standalone states have no peer or payload fields.
//!
//! References: SNK serial manual (official, MCU ref. 9), Toshiba (official,
//! MCU ref. 1), docs/research/ngp-dreamcast-link.md:60–70,103–116 (scope).
//! Modelling a matched peer and waiting for RX enable are host interface choices.

use super::{KEY, Ngp, System, Time, mcu::Receive};
use alloc::{boxed::Box, collections::VecDeque, vec::Vec};
use top_state::StateError;

/// Physical levels driven by the peer. Neither signal is inverted here.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LinkInputs {
    pub cts_high: bool,
    pub sense_high: bool,
}

/// Changes visible at the peer, in scheduler order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LinkEvent {
    Tx { at: Time, byte: u8 },
    Rts { at: Time, high: bool },
}

/// Host access to the single SIO0 connector, between runs.
pub trait NgpLinkExt {
    /// Attach or update the peer at this cut. Passing `None` disconnects it,
    /// discarding peer traffic and releasing CTS and sense high. Attach before
    /// writing SC0BUF, since detached writes have no captured payload.
    /// Save, load and state hashing require a disconnected peer.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn ngp_set_link(&mut self, inputs: Option<LinkInputs>) -> Result<(), StateError>;

    /// Current (RTS high, peer inputs), or `None` for the empty connector.
    #[must_use]
    fn ngp_link_pins(&self) -> Option<(bool, LinkInputs)>;

    /// Offer bytes in wire order at this cut. The peer holds them across RTS
    /// pauses. The receiver can overrun if the guest leaves a byte unread.
    ///
    /// # Errors
    /// Refuses a provisional machine or an empty connector.
    fn ngp_link_receive(&mut self, bytes: &[u8]) -> Result<(), StateError>;

    /// Take all retained output since the last drain. Empty when disconnected.
    #[must_use]
    fn ngp_link_drain(&mut self) -> Vec<LinkEvent>;
}

impl NgpLinkExt for System<Ngp> {
    fn ngp_set_link(&mut self, inputs: Option<LinkInputs>) -> Result<(), StateError> {
        let at = self.cut().edge;
        self.access(&KEY).admit(|m| {
            if let Some(inputs) = inputs {
                let link = m.link.get_or_insert_with(|| Box::new(Link::new(inputs)));
                link.inputs = inputs;
                link.wire.poll = Some(at);
            } else if m.link.take().is_some() {
                m.mcu.commit_read(0x50);
            }
            Ok(())
        })
    }

    fn ngp_link_pins(&self) -> Option<(bool, LinkInputs)> {
        let m = self.machine();
        m.link
            .as_ref()
            .map(|link| (m.board.io[0] != 0, link.inputs))
    }

    fn ngp_link_receive(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        let at = self.cut().edge;
        self.access(&KEY).admit(|m| {
            let link = m
                .link
                .as_mut()
                .ok_or(StateError::IncompatibleOption("NGP link disconnected"))?;
            link.input.extend(bytes);
            link.wire.poll = Some(at);
            Ok(())
        })
    }

    fn ngp_link_drain(&mut self) -> Vec<LinkEvent> {
        self.access(&KEY).with_auxiliary(|m| {
            m.link
                .as_mut()
                .map_or_else(Vec::new, |link| core::mem::take(&mut link.output))
        })
    }
}

/// Only the cursor and in-flight frames change during a run. Keep both
/// queues in place so recovery never copies a host backlog.
#[derive(Clone, Copy, Default)]
pub(super) struct Wire {
    pub poll: Option<u64>,
    pub holding: Option<u8>,
    pub shifting: Option<u8>,
    pub receiving: Option<Receive>,
    pub buffer: u8,
    pub unread: bool,
    consumed: usize,
}

pub(super) struct Link {
    pub inputs: LinkInputs,
    pub wire: Wire,
    input: VecDeque<u8>,
    output: Vec<LinkEvent>,
    mark: (Wire, usize),
}

impl Link {
    fn new(inputs: LinkInputs) -> Self {
        Self {
            inputs,
            wire: Wire::default(),
            input: VecDeque::new(),
            output: Vec::new(),
            mark: (Wire::default(), 0),
        }
    }

    pub(super) fn mark(&mut self) {
        self.input.drain(..self.wire.consumed);
        self.wire.consumed = 0;
        self.mark = (self.wire, self.output.len());
    }

    pub(super) fn rewind(&mut self) {
        self.wire = self.mark.0;
        self.output.truncate(self.mark.1);
    }

    pub(super) fn reset(&mut self) {
        self.wire = Wire {
            consumed: self.wire.consumed,
            ..Wire::default()
        };
    }

    pub(super) fn take_byte(&mut self) -> Option<u8> {
        let byte = *self.input.get(self.wire.consumed)?;
        self.wire.consumed += 1;
        Some(byte)
    }

    pub(super) fn transmitted(&mut self, tick: u64) {
        if let Some(byte) = self.wire.shifting.take() {
            self.output.push(LinkEvent::Tx {
                at: Time::ngp(tick),
                byte,
            });
        }
    }

    pub(super) fn rts(&mut self, tick: u64, high: bool) {
        self.output.push(LinkEvent::Rts {
            at: Time::ngp(tick),
            high,
        });
    }
}
