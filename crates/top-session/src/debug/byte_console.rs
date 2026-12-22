// SPDX-License-Identifier: MPL-2.0
//! Bounded guest console shared by native CPU write adapters.

use alloc::{collections::VecDeque, string::String, sync::Arc, vec::Vec};
use top_core::Time;
use top_host_api::{ConsoleLine, ConsoleView};

const LINES: usize = 128;
const CHARS: usize = 512;

#[derive(Default)]
pub(crate) struct ByteConsole {
    lines: VecDeque<ConsoleLine>,
    partial: String,
    partial_at: Option<Time>,
    dropped: u64,
}

impl ByteConsole {
    pub fn byte(&mut self, at: Time, data: u8) {
        if data == b'\r' {
            return;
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
                return;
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
