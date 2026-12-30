// SPDX-License-Identifier: MPL-2.0
//! Passive Neo Geo CD load requests (RE-NG-15). A request identifies
//! neither the firmware revision nor the bytes on disc.
//!
//! 1. Both system ROM vectors take a list in `A0`. Each name ends in NUL,
//!    followed by a bank byte and a big-endian long offset aligned to an
//!    even address. An empty next name ends the list. Only a singleton can
//!    name a write without observing the firmware's internal list cursor.
//! 2. Require an observed call into the canonical slot and sample only at
//!    instruction start. Keep the name through ROM helpers while the same
//!    stack frame is live. Abandon it on an exception, escape, unwind or
//!    another entry, even if the new list is unreadable.
//! 3. This is a request label for BIOS DMA and upload strobes. Ordinary
//!    work RAM writes (including stack traffic) are not installations by
//!    the loader. Never run or replace any part of the firmware here.
//!
//! References and confidence:
//! - Single-source: [`OpenNCD-BIOS`, `src/bios.s:239–242,1060–1123`](https://github.com/Imaha486/OpenNCD-BIOS/blob/2d8e8e8db23a6e69705ebae461b07c20186f9ff6/src/bios.s#L1060-L1123).
//!   Retail variants and multi-file attribution remain open (U-6490).
//! - Board decode: `crates/top-core/src/ngcd/board/evidence.rs:73-98`.
//!   The canonical slots always fetch system ROM. Stack and entry order:
//!   `crates/top-m68000/src/engine.rs:1133-1198,1216-1234,1566-1576`.

use super::{DMA, MAIN};
use alloc::string::String;
use top_core::observe::{ProducerId, StackBoundary, StackFlow, StackLevel};

pub(crate) const fn vector(pc: u32) -> bool {
    matches!(pc, 0xc0_0552 | 0xc0_0564)
}

// Fixed-size even in the speculative writer journal. Allocate only when
// exporting a retained image. Preserve case and the requested extension.
#[derive(Clone, Copy)]
pub(super) struct Name([u8; 12]);

impl Name {
    fn read(program: &[u8], pointer: u32) -> Option<Self> {
        // Exclude the switchable vector area and refuse aliases or wrap.
        let start = usize::try_from(pointer).ok().filter(|&p| p >= 0x80)?;
        let list = program.get(start..)?;
        let end = list.iter().take(13).position(|&b| b == 0)?;
        let name = &list[..end];
        let dot = name.iter().position(|&b| b == b'.')?;
        let valid = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_';
        if !(1..=8).contains(&dot)
            || !(1..=3).contains(&(end - dot - 1))
            || !name[..dot].iter().all(valid)
            || !name[dot + 1..].iter().all(valid)
        {
            return None;
        }
        let offset = (start + end + 2).next_multiple_of(2);
        if program.get(offset + 4) != Some(&0) {
            return None;
        }
        let mut bytes = [0; 12];
        bytes[..end].copy_from_slice(name);
        Some(Self(bytes))
    }

    pub(super) fn label(self) -> String {
        self.0
            .into_iter()
            .take_while(|&b| b != 0)
            .map(char::from)
            .collect()
    }
}

#[derive(Clone, Copy, Default)]
pub(super) enum Loader {
    #[default]
    Idle,
    Pending {
        pc: u32,
        frame: StackLevel,
    },
    Active {
        name: Name,
        frame: StackLevel,
    },
}

impl Loader {
    pub(super) fn boundary(&mut self, event: StackBoundary) {
        if vector(event.pc) {
            *self = if matches!(event.flow, StackFlow::Call { .. }) {
                Self::Pending {
                    pc: event.pc,
                    frame: event.level,
                }
            } else {
                Self::Idle
            };
        } else if let Self::Active { frame, .. } = *self {
            if !matches!(event.pc, 0xc0_0000..=0xcf_ffff)
                || matches!(
                    event.flow,
                    StackFlow::Exception { .. } | StackFlow::Interrupt
                )
                || event.level.supervisor != frame.supervisor
                || event.level.sp > frame.sp
            {
                *self = Self::Idle;
            }
        } else {
            *self = Self::Idle;
        }
    }

    pub(super) fn enter(&mut self, pc: u32, pointer: u32, program: &[u8]) {
        let Self::Pending { pc: target, frame } = *self else {
            return;
        };
        *self = match Name::read(program, pointer) {
            Some(name) if pc == target => Self::Active { name, frame },
            _ => Self::Idle,
        };
    }

    pub(super) fn writer(
        &self,
        producer: ProducerId,
        pc: Option<u32>,
        logical: u64,
    ) -> Option<Name> {
        let Self::Active { name, .. } = *self else {
            return None;
        };
        let upload = producer == MAIN && matches!(logical, 0xe0_0000..=0xef_ffff);
        (matches!(pc, Some(0xc0_0000..=0xcf_ffff)) && (producer == DMA || upload)).then_some(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_source_list_needs_the_entire_aligned_record_and_empty_next_name() {
        let mut ram = [0; 0x100];
        ram[0x80..0x8c].copy_from_slice(b"Long_123.PRG");
        ram[0x8d] = 2;
        ram[0x91] = 1; // offset ends here
        assert_eq!(Name::read(&ram, 0x80).unwrap().label(), "Long_123.PRG");
        assert!(Name::read(&ram[..0x92], 0x80).is_none());
        ram[0x92] = b'B';
        assert!(Name::read(&ram, 0x80).is_none());
        // Alignment is absolute, even when the name begins on an odd byte.
        ram[0x81..0x87].copy_from_slice(b"Ab.CD\0");
        ram[0x87] = 1;
        ram[0x8c] = 0;
        assert_eq!(Name::read(&ram, 0x81).unwrap().label(), "Ab.CD");
    }

    #[test]
    fn reset_rewind_and_restart_bound_the_observed_call() {
        use super::super::Capture;
        use top_core::{InputKind, ProbeEvent, Time};
        use top_host_api::provenance::{ProvenanceConfig, TransferProvenance};

        let mut capture = Capture::new(Time::ngcd(0));
        capture
            .set_config(Some(ProvenanceConfig::default()))
            .unwrap();
        let mut ram = [0; 0x100];
        ram[0x80..0x85].copy_from_slice(b"A.PRG");
        let level = StackLevel {
            sp: 0x1000,
            supervisor: true,
        };
        let call = StackBoundary {
            at: 1,
            pc: 0xc0_0552,
            level,
            flow: StackFlow::Call {
                return_pc: 0x400,
                caller: StackLevel {
                    sp: 0x1004,
                    ..level
                },
            },
            interrupt_frame: None,
        };
        let named = |capture: &Capture| {
            capture
                .journal
                .as_ref()
                .unwrap()
                .loader
                .writer(DMA, Some(0xc0_0900), 0x400)
                .is_some()
        };
        capture.boundary(0, call);
        assert!(!named(&capture));
        let pending = capture.mark().unwrap();
        capture.load_entry(call.pc, 0x80, &ram);
        assert!(named(&capture));
        let active = capture.mark().unwrap();
        capture.probe(&ProbeEvent::Accept {
            master: 0,
            at: 2,
            kind: InputKind::Reset,
        });
        assert!(!named(&capture));
        capture.rewind(&pending);
        assert!(!named(&capture));
        capture.load_entry(call.pc, 0x80, &ram);
        assert!(named(&capture));
        capture.boundary(0, call);
        capture.load_entry(call.pc, u32::MAX, &ram);
        assert!(!named(&capture));
        capture.rewind(&active);
        assert!(named(&capture));
        capture.clear().unwrap();
        assert!(!named(&capture));

        // With provenance active a CDL restart keeps observing the same
        // request, but clearing provenance starts a new overlay segment.
        capture.boundary(0, call);
        capture.load_entry(call.pc, 0x80, &ram);
        capture.analysis(Time::ngcd(0), true, true).unwrap();
        assert!(named(&capture));
        capture.clear().unwrap();
        assert!(!named(&capture));
    }

    #[test]
    fn names_reject_paths_truncation_and_non_ascii() {
        for invalid in [
            b"".as_slice(),
            b".PRG",
            b"NOEXT",
            b"BAD.",
            b"X.Y.Z",
            b"A/B.PRG",
            b"X.1234",
            b"123456789.P",
            b"A.\xff",
            b"\n.PRG",
            b"ABC.PRG;1",
        ] {
            let mut ram = [0; 0x100];
            ram[0x80..0x80 + invalid.len()].copy_from_slice(invalid);
            assert!(Name::read(&ram, 0x80).is_none(), "{invalid:?}");
        }
        let mut ram = [0; 0x100];
        ram[..5].copy_from_slice(b"A.PRG");
        assert!(Name::read(&ram, 0).is_none());
        assert!(Name::read(&ram, u32::MAX).is_none());
    }
}
