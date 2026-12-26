// SPDX-License-Identifier: MPL-2.0
//! Clock traces through Alice's three interrupt sources.

use super::{INT_BLIT, INT_COPER, INT_VERTB, Interrupts, Reg, Requests};
use crate::beam::{Slot, refresh_register};
use crate::blit::{Blitter, ChipRam};
use crate::blitter::USED;
use crate::copper::{Compare, CopperState};
use crate::counter::{Counter, LINE_CHANGE, PAL, Totals};
use crate::regs::Revision;
use crate::slot::{
    Allocator, BLTEN, BPLEN, COPEN, DMAEN, Fetch, Owner, Requests as BusRequests, copper_turn,
};

#[test]
fn vertical_blank_requests_on_the_first_refresh_for_line_zero() {
    for beamcon0 in [PAL, 0] {
        let totals = Totals::fixed(beamcon0);
        let mut beam = Counter {
            clock: LINE_CHANGE,
            line: totals.blank_end + 1,
            ..Counter::default()
        };
        let mut interrupts = Interrupts::default();
        let mut requests = 0;
        for _ in 0..2 * 313 * 228 {
            let edge = beam.step(totals, true);
            let slot = Slot::decided(&beam, totals);
            let strobe = refresh_register(slot, &beam, totals);
            let raised = interrupts.clock(strobe, None, false).hardware;
            if edge.field {
                assert_eq!(raised, INT_VERTB);
                assert_eq!((beam.line, beam.clock), (0, LINE_CHANGE));
                assert_eq!(slot.clock, slot.last);
                assert_eq!(strobe, Some(Reg::STREQU));
                requests += 1;
            } else {
                assert_eq!(raised, 0);
            }
        }
        assert_eq!(requests, 2);
    }
}

#[test]
fn only_the_first_vertical_strobe_after_horizontal_raises_a_request() {
    let mut interrupts = Interrupts::default();
    for (reg, expected) in [
        (Reg::STRHOR, 0),
        (Reg::STRLONG, 0),
        (Reg::NOOP, 0),
        (Reg::STRVBL, INT_VERTB),
        (Reg::STRLONG, 0),
        (Reg::STREQU, 0),
        (Reg::STRVBL, 0),
        (Reg::STRHOR, 0),
        (Reg::STREQU, INT_VERTB),
    ] {
        assert_eq!(interrupts.clock(Some(reg), None, false).hardware, expected);
    }
}

#[test]
fn copper_delivers_the_full_intreq_word_in_the_move_slot() {
    let mut copper = CopperState::cold();
    copper.start_field();
    let mut interrupts = Interrupts::default();
    let mut allocator = Allocator::default();
    let set = 0x8002 | INT_COPER;
    let list = [
        Reg::INTREQ.offset(),
        set,
        Reg::INTREQ.offset(),
        INT_COPER,
        0x0001,
        0xFF01,
        Reg::INTREQ.offset(),
        set,
        Reg::COLOR00.offset(),
        0,
    ];
    for clock in 0x40..=0x5C {
        copper.tick();
        let slot = Slot::short(clock);
        let dmacon = DMAEN | COPEN | BPLEN;
        let requests = BusRequests {
            copper: copper.wants_bus(),
            // Take the otherwise available second word of the first MOVE.
            fetch: if clock == 0x46 {
                Fetch::Plane(0)
            } else {
                Fetch::Idle
            },
            ..BusRequests::default()
        };
        let turn = copper_turn(slot, dmacon, requests);
        let owner = allocator.grant(slot, dmacon, requests);
        let address = copper.advance(turn, Compare::beam(0, clock), false);
        assert_eq!(owner == Owner::Copper, address.is_some());
        let write = address.and_then(|address| {
            let word = list[usize::try_from(address / 2).expect("fixture address")];
            copper.load(word, Revision::Aga)
        });
        let irq = interrupts.clock(None, write, false);
        let expected = match clock {
            0x48 => Some(set),
            0x4C => Some(INT_COPER),
            _ => None,
        };
        assert_eq!(
            irq,
            Requests {
                copper_write: expected,
                hardware: 0,
            },
            "slot {clock:#04X}"
        );
    }
}

#[derive(Default)]
struct Destination(u8);

impl ChipRam for Destination {
    fn read(&mut self, _address: u32) -> u16 {
        panic!("D-only fixture cannot read a source");
    }

    fn write(&mut self, _address: u32, value: u16) {
        assert_eq!(value, 0xFFFF);
        self.0 += 1;
    }
}

#[test]
fn blitter_completion_can_share_the_vertical_blank_request_clock() {
    let mut blitter = Blitter {
        control0: USED | 0xFF,
        ..Blitter::default()
    };
    blitter.write_size(0x41);
    let mut interrupts = Interrupts::default();
    // The trace begins on the final line, after its horizontal strobe.
    interrupts.clock(Some(Reg::STRHOR), None, false);
    let mut allocator = Allocator::default();
    let mut ram = Destination::default();
    let beam = Counter {
        clock: LINE_CHANGE,
        ..Counter::default()
    };
    for clock in (0xDD..=0xE2).chain([0, 1]) {
        let slot = Slot::short(clock);
        let (owner, advance) = allocator.grant_with_blitter(
            slot,
            DMAEN | BLTEN,
            BusRequests {
                blitter: blitter.request(),
                ..BusRequests::default()
            },
        );
        let strobe = if owner == Owner::Refresh {
            refresh_register(slot, &beam, Totals::fixed(PAL))
        } else {
            None
        };
        let finished = blitter.clock(advance, &mut ram);
        let raised = interrupts.clock(strobe, None, finished).hardware;
        assert_eq!(
            raised,
            if clock == 0xE2 {
                INT_VERTB | INT_BLIT
            } else {
                0
            }
        );
        assert_eq!(ram.0, u8::from(clock <= 1));
    }
}
