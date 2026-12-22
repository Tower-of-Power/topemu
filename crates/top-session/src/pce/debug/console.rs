// SPDX-License-Identifier: MPL-2.0
//! Opt-in byte output from retired CPU writes. Capture is host-only and shares
//! the existing observer journal, including exclusive-stop rewind and replay.

use alloc::{collections::VecDeque, string::String, sync::Arc, vec::Vec};
use top_core::{
    Time,
    pce::{PceAddress, PceFact, PceObservation, TransferPhase},
};
use top_host_api::{ConsoleLine, ConsoleView, PceCodeAddress};

const LINES: usize = 128;
const CHARS: usize = 512;

pub(super) struct Console {
    pub address: PceCodeAddress,
    pending: Vec<(Time, u8)>,
    lines: VecDeque<ConsoleLine>,
    partial: String,
    partial_at: Option<Time>,
    dropped: u64,
}

impl Console {
    pub fn new(address: PceCodeAddress) -> Self {
        Self {
            address,
            pending: Vec::new(),
            lines: VecDeque::new(),
            partial: String::new(),
            partial_at: None,
            dropped: 0,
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
            if data == b'\r' {
                continue;
            }
            if data != b'\n' {
                self.partial_at.get_or_insert(at);
                self.partial
                    .push(if data.is_ascii_graphic() || matches!(data, b' ' | b'\t') {
                        char::from(data)
                    } else {
                        '�'
                    });
                if self.partial.len() < CHARS {
                    continue;
                }
            }
            if self.lines.len() == LINES {
                self.lines.pop_front();
                self.dropped = self.dropped.saturating_add(1);
            }
            self.lines.push_back(ConsoleLine {
                at: self.partial_at.take().unwrap_or(at),
                text: Arc::from(self.partial.as_str()),
            });
            self.partial.clear();
        }
    }

    pub fn clear(&mut self) {
        *self = Self::new(self.address);
    }

    pub fn view(&self) -> ConsoleView {
        let mut lines: Vec<_> = self.lines.iter().cloned().collect();
        if let Some(at) = self.partial_at {
            lines.push(ConsoleLine {
                at,
                text: Arc::from(self.partial.as_str()),
            });
        }
        ConsoleView {
            enabled: true,
            dropped: self.dropped,
            lines: lines.into(),
        }
    }
}
