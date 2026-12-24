// SPDX-License-Identifier: MPL-2.0
//! Tests of the processor's transfers against the slot allocator.

extern crate std;

use std::vec::Vec;

use super::*;
use crate::beam::Slot;
use crate::slot::{
    Allocator, BLTEN, BLTPRI, BPLEN, BlitterRequest, DMAEN, Fetch, PROCESSOR_PATIENCE, Requests,
};

const DMACON: u16 = DMAEN | BPLEN | BLTEN;
/// A slot that belongs to no channel, for lines without fixed slots.
const FREE_SLOT: u8 = 0x60;

/// Opens a transfer after `clock` clocks of a step and returns its length in
/// processor clocks. `users` gives the other requests of each step after that
/// one.
fn length(clock: u8, dmacon: u16, mut users: impl FnMut(u32) -> Requests) -> u32 {
    let mut access = ProcessorAccess::default();
    let mut allocator = Allocator::default();
    assert!(!access.asks());
    access.open(clock);
    assert!(!access.ends(Owner::Free));
    for step in 0..200 {
        let requests = Requests {
            processor: access.asks(),
            ..users(step)
        };
        let owner = allocator.grant(Slot::short(FREE_SLOT), dmacon, requests);
        assert!(requests.processor || owner != Owner::Processor);
        if access.ends(owner) {
            assert!(!access.asks());
            return 4 * (step + 2) - u32::from(clock);
        }
    }
    panic!("the transfer did not end");
}

fn blitter(_: u32) -> Requests {
    Requests {
        blitter: BlitterRequest::Access,
        ..Requests::default()
    }
}

#[test]
fn a_free_bus_takes_8_to_11_clocks() {
    let lengths: Vec<_> = (0..=4)
        .map(|clock| length(clock, DMACON, |_| Requests::default()))
        .collect();
    assert_eq!(lengths, [8, 11, 10, 9, 8]);
}

#[test]
fn a_transfer_ends_in_the_first_free_slot_after_the_display() {
    for denied in 0..20 {
        // Opened at clock 0, it asks from the step after it.
        let display = |step| Requests {
            fetch: if step < denied {
                Fetch::Plane(0)
            } else {
                Fetch::Idle
            },
            ..Requests::default()
        };
        assert_eq!(length(0, DMACON, display), 8 + 4 * denied);
        // Opened later, the first of these slots passes without a request.
        assert_eq!(length(4, DMACON, display), 8 + 4 * denied.saturating_sub(1));
    }
}

#[test]
fn the_blitter_yields_after_the_wait_and_not_when_it_has_priority() {
    let waited = 4 * u32::from(PROCESSOR_PATIENCE);
    assert_eq!(length(0, DMACON, blitter), 8 + waited);
    // The colour clock in which the address arrives is not part of the wait.
    assert_eq!(length(4, DMACON, blitter), 8 + waited);
    let until_30 = |step| {
        if step < 30 {
            blitter(step)
        } else {
            Requests::default()
        }
    };
    assert_eq!(length(0, DMACON | BLTPRI, until_30), 8 + 4 * 30);
}

#[test]
fn each_part_of_a_split_transfer_waits_for_a_slot() {
    let mut access = ProcessorAccess::default();
    let mut owners = Vec::new();
    access.open(0);
    let mut parts = 2;
    while parts > 0 {
        let owner = if access.asks() {
            Owner::Processor
        } else {
            Owner::Free
        };
        owners.push(owner);
        if access.ends(owner) {
            parts -= 1;
            access.open(4);
        }
    }
    // One colour clock in which the address arrives, one for the transfer; the
    // first of them is the step in which the first part opened.
    assert_eq!(owners, [Owner::Processor, Owner::Free, Owner::Processor]);
}

#[test]
fn dma_comes_between_the_parts_and_each_part_waits_anew() {
    let mut access = ProcessorAccess::default();
    let mut allocator = Allocator::default();
    let mut granted = Vec::new();
    access.open(0);
    for step in 0..200 {
        let requests = Requests {
            processor: access.asks(),
            ..blitter(step)
        };
        let owner = allocator.grant(Slot::short(FREE_SLOT), DMACON, requests);
        if access.ends(owner) {
            granted.push(step);
            if granted.len() == 2 {
                break;
            }
            access.open(4);
        }
    }
    // The address of the second part arrives in one colour clock, and then its
    // wait is as long as that of the first.
    let wait = u32::from(PROCESSOR_PATIENCE);
    assert_eq!(granted, [wait, 2 * wait + 2]);
}

#[test]
fn a_slot_of_another_user_ends_nothing() {
    let mut access = ProcessorAccess::default();
    assert!(!access.ends(Owner::Processor));
    access.open(1);
    for owner in [Owner::Refresh, Owner::Copper, Owner::Blitter, Owner::Free] {
        access.asks();
        assert!(!access.ends(owner));
    }
    assert!(access.asks());
    assert!(access.ends(Owner::Processor));
    assert_eq!(access, ProcessorAccess::default());
}
