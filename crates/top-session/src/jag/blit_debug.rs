// SPDX-License-Identifier: MPL-2.0
//! The blitter log: one entry per launched command, kept per video field.
//! Part of the video record, so it reaches neither the machine nor its saved
//! image.

use alloc::sync::Arc;

use top_core::jag::debug::{BlitSlot, DebugEvent};
use top_host_api::{JagBlit, JagBlitEnd, JagBlitFrame};

/// Commands kept per field. Later ones are counted.
const BLITS: usize = 4096;
/// Written ranges kept per command and per field.
const SPANS: usize = 1024;
const FIELD_SPANS: usize = 32_768;

#[derive(Default)]
struct Field {
    frame: JagBlitFrame,
    /// Ranges held by the finished commands.
    spans: usize,
}

#[derive(Default)]
pub(super) struct Log {
    live: Option<JagBlit>,
    open: Field,
    closed: JagBlitFrame,
}

impl Log {
    pub fn retain(&mut self, at: u64, event: DebugEvent) {
        match event {
            DebugEvent::FieldStart => {
                let open = core::mem::take(&mut self.open);
                self.closed = open.frame;
                self.open.frame.whole = true;
            }
            DebugEvent::BlitStart { vc, hc } => {
                self.live = Some(JagBlit {
                    at,
                    vc,
                    hc,
                    ..JagBlit::default()
                });
            }
            DebugEvent::BlitRegister { index, value } => {
                if let Some(register) = self
                    .live
                    .as_mut()
                    .and_then(|blit| blit.registers.get_mut(usize::from(index)))
                {
                    *register = value;
                }
            }
            DebugEvent::BlitTransfer {
                slot,
                address,
                width,
            } => self.transfer(slot, address, u32::from(width)),
            DebugEvent::BlitEnd { aborted } => {
                if let Some(mut blit) = self.live.take() {
                    blit.end = if aborted {
                        JagBlitEnd::Aborted
                    } else {
                        JagBlitEnd::Finished
                    };
                    blit.ticks = at.saturating_sub(blit.at);
                    if self.open.frame.blits.len() < BLITS {
                        self.open.spans += blit.spans.len();
                        self.open.frame.blits.push(Arc::new(blit));
                    } else {
                        self.open.frame.omitted = self.open.frame.omitted.saturating_add(1);
                    }
                }
            }
            _ => {}
        }
    }

    fn transfer(&mut self, slot: BlitSlot, address: u32, width: u32) {
        let Some(blit) = &mut self.live else {
            return;
        };
        match slot {
            BlitSlot::Colour | BlitSlot::DepthWrite => blit.writes = blit.writes.saturating_add(1),
            _ => blit.reads = blit.reads.saturating_add(1),
        }
        if slot != BlitSlot::Colour || blit.spans_cut {
            return;
        }
        if let Some((start, len)) = blit.spans.last_mut() {
            if address == *start + *len {
                *len += width;
                return;
            }
            // Packed pixels rewrite their byte.
            if address >= *start && address + width <= *start + *len {
                return;
            }
        }
        if blit.spans.len() == SPANS || self.open.spans + blit.spans.len() >= FIELD_SPANS {
            blit.spans_cut = true;
        } else {
            blit.spans.push((address, width));
        }
    }

    /// The last complete field and the one in progress, with the unfinished
    /// command in the latter.
    pub fn frames(&self, cut: u64) -> (JagBlitFrame, JagBlitFrame) {
        let mut open = self.open.frame.clone();
        if let Some(live) = &self.live {
            if open.blits.len() < BLITS {
                let mut blit = live.clone();
                blit.ticks = cut.saturating_sub(blit.at);
                open.blits.push(Arc::new(blit));
            } else {
                open.omitted = open.omitted.saturating_add(1);
            }
        }
        (self.closed.clone(), open)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(log: &mut Log, at: u64, address: u32) {
        log.retain(
            at,
            DebugEvent::BlitTransfer {
                slot: BlitSlot::Colour,
                address,
                width: 8,
            },
        );
    }

    #[test]
    fn a_field_edge_closes_the_log_and_keeps_the_live_command() {
        let mut log = Log::default();
        log.retain(10, DebugEvent::BlitStart { vc: 40, hc: 1 });
        log.retain(
            10,
            DebugEvent::BlitRegister {
                index: 14,
                value: 1,
            },
        );
        write(&mut log, 12, 0x100);
        write(&mut log, 14, 0x108);
        write(&mut log, 16, 0x200);
        log.retain(20, DebugEvent::BlitEnd { aborted: false });
        log.retain(30, DebugEvent::BlitStart { vc: 41, hc: 2 });
        log.retain(40, DebugEvent::FieldStart);
        let (closed, open) = log.frames(50);
        assert!(!closed.whole && open.whole);
        let done = &closed.blits[0];
        assert_eq!((done.command(), done.ticks, done.writes), (1, 10, 3));
        assert_eq!(done.spans, [(0x100, 16), (0x200, 8)]);
        assert_eq!(open.blits[0].end, JagBlitEnd::Running);
        assert_eq!(open.blits[0].ticks, 20);
    }

    #[test]
    fn a_full_field_counts_the_rest() {
        let mut log = Log::default();
        for at in 0..=BLITS as u64 {
            log.retain(at, DebugEvent::BlitStart { vc: 0, hc: 0 });
            log.retain(at, DebugEvent::BlitEnd { aborted: true });
        }
        let (_, open) = log.frames(0);
        assert_eq!((open.blits.len(), open.omitted), (BLITS, 1));
        assert_eq!(open.blits[0].end, JagBlitEnd::Aborted);
    }

    #[test]
    fn ranges_are_bounded_per_command() {
        let mut log = Log::default();
        log.retain(0, DebugEvent::BlitStart { vc: 0, hc: 0 });
        for index in 0..=u32::try_from(SPANS).unwrap() {
            write(&mut log, 1, index * 16);
        }
        let (_, open) = log.frames(2);
        assert_eq!(open.blits[0].spans.len(), SPANS);
        assert!(open.blits[0].spans_cut);
    }
}
