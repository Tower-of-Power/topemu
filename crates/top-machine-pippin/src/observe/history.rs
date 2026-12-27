// SPDX-License-Identifier: MPL-2.0
//! # Pippin exception and interrupt history (P-8)
//!
//! ## Overview and register map
//!
//! Observe the 603's exception entry image and the I/O controller's input
//! lines, MASK (0x24) and CLEAR (0x28). All values are in register order.
//! This is an observation of the existing model, with no new bus transfers.
//!
//! ## Behaviour and quirks
//!
//! 1. Exception entry is stamped at the start of the part taking it, as
//!    for a bus event. Both ordinary entry and a completed instruction
//!    followed by trace have already written the save registers \[1].
//! 2. A masked pulse still has two edges. Acknowledging a DMA source can
//!    lower its line even if the controller immediately relatches it \[2].
//! 3. Independent devices run to their own deadlines in batches \[3].
//!    Merge by tick, keeping observation order on ties. The board stages
//!    one bounded pass. Recovery discards it and rebuilds the shorter
//!    prefix before the session publishes it \[4] (debugger policy).
//!
//! ## Known unknowns
//!
//! U-5023 and U-5026 cover the video source and the controller's latches.
//!
//! ## References
//!
//! - \[1] `crates/top-ppc/src/exec.rs:305-323,430-438`,
//!   `crates/top-ppc/src/exception.rs:2-28,268-297`.
//! - \[2] `crates/top-pippin/src/interrupt.rs:2-25,83-134`.
//! - \[3] `crates/top-machine-pippin/src/board.rs:275-319`, `docs/adr/0058-pippin-family.md:156-192`.
//! - \[4] `crates/top-core/src/exec.rs:3564-3619`.

use alloc::collections::VecDeque;

use top_pippin::interrupt::InterruptController;
use top_ppc::{Exception, Registers};
use top_time::Time;

use super::interrupt;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Event {
    pub at: Time,
    pub kind: EventKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EventKind {
    Exception {
        cause: Exception,
        handler: u32,
        srr0: u32,
        srr1: u32,
    },
    Level {
        source: u8,
        active: bool,
    },
    Mask {
        before: u32,
        after: u32,
    },
    Clear {
        value: u32,
    },
}

/// Auxiliary storage only. Neither ring is part of the machine's scalars.
#[derive(Default)]
pub struct History {
    events: VecDeque<Event>,
    dropped: u64,
    reset: bool,
}

impl History {
    pub const CAPACITY: usize = 256;

    #[must_use]
    pub fn events(&self) -> impl ExactSizeIterator<Item = &Event> {
        self.events.iter()
    }

    #[must_use]
    pub const fn dropped(&self) -> u64 {
        self.dropped
    }

    pub fn clear(&mut self) {
        self.events.clear();
        self.dropped = 0;
        self.reset = false;
    }

    pub(crate) fn reset(&mut self) {
        self.clear();
        self.reset = true;
    }

    pub(crate) fn finish(&mut self, retained: Option<&mut Self>) {
        if let Some(history) = retained {
            if self.reset {
                history.clear();
            }
            history.dropped = history.dropped.saturating_add(self.dropped);
            for event in self.events.drain(..) {
                history.push(event);
            }
        }
        self.clear();
    }

    fn push(&mut self, event: Event) {
        if self.events.len() == Self::CAPACITY {
            self.dropped = self.dropped.saturating_add(1);
            if event.at.edge < self.events[0].at.edge {
                return;
            }
            self.events.pop_front();
        }
        if self
            .events
            .back()
            .is_some_and(|e| e.at.edge > event.at.edge)
        {
            let index = self.events.partition_point(|e| e.at.edge <= event.at.edge);
            self.events.insert(index, event);
        } else {
            self.events.push_back(event);
        }
    }

    pub(crate) fn exception(&mut self, at: Time, cause: Exception, reg: &Registers) {
        self.push(Event {
            at,
            kind: EventKind::Exception {
                cause,
                handler: reg.pc,
                srr0: reg.srr0,
                srr1: reg.srr1,
            },
        });
    }

    pub(crate) fn level(&mut self, tick: u64, source: u8, active: bool) {
        self.push(Event {
            at: Time::pippin(tick),
            kind: EventKind::Level { source, active },
        });
    }

    pub(crate) fn write(
        &mut self,
        tick: u64,
        offset: u32,
        value: u32,
        old: &InterruptController,
        new: &InterruptController,
    ) {
        let at = Time::pippin(tick);
        if offset == interrupt::MASK {
            let before = old.read(interrupt::MASK).expect("mask register");
            if before != value {
                self.push(Event {
                    at,
                    kind: EventKind::Mask {
                        before,
                        after: value,
                    },
                });
            }
        } else {
            self.push(Event {
                at,
                kind: EventKind::Clear { value },
            });
            let levels = |irq: &InterruptController| irq.read(interrupt::LEVELS).expect("levels");
            let mut fallen = levels(old) & !levels(new);
            while fallen != 0 {
                self.level(tick, fallen.trailing_zeros() as u8, false);
                fallen &= fallen - 1;
            }
        }
    }
}
