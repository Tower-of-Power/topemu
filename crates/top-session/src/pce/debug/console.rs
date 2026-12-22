// SPDX-License-Identifier: MPL-2.0
//! Opt-in byte output from retired CPU writes. Capture is host-only and shares
//! the existing observer journal, including exclusive-stop rewind and replay.

use crate::debug::byte_console::ByteConsole;
use alloc::vec::Vec;
use top_core::{
    Time,
    pce::{PceAddress, PceFact, PceObservation, TransferPhase},
};
use top_host_api::{ConsoleView, PceCodeAddress};

pub(super) struct Console {
    pub address: PceCodeAddress,
    pending: Vec<(Time, u8)>,
    output: ByteConsole,
}

impl Console {
    pub fn new(address: PceCodeAddress) -> Self {
        Self {
            address,
            pending: Vec::new(),
            output: ByteConsole::default(),
        }
    }

    pub fn event(&mut self, observation: PceObservation) {
        let PceFact::Transfer {
            write: true,
            address: PceAddress::Mapped { logical, physical },
            phase: TransferPhase::Strobe { data, .. },
            ..
        } = observation.fact
        else {
            return;
        };
        let matched = match self.address {
            PceCodeAddress::Logical(address) => address == logical,
            PceCodeAddress::Physical(address) => address.physical() == physical,
            PceCodeAddress::Rom(_) => false,
        };
        if matched {
            self.pending.push((observation.at, data));
        }
    }

    pub fn mark(&self) -> usize {
        self.pending.len()
    }

    pub fn rewind(&mut self, mark: usize) {
        self.pending.truncate(mark);
    }

    pub fn retain(&mut self) {
        for (at, data) in self.pending.drain(..) {
            self.output.byte(at, data);
        }
    }

    pub fn clear(&mut self) {
        *self = Self::new(self.address);
    }

    pub fn view(&self) -> ConsoleView {
        self.output.view()
    }
}
