// SPDX-License-Identifier: MPL-2.0
//! Blitter bus traces. Each position is a colour clock, as in the
//! module header, with the drain's final write written as lowercase d.
//! The position of that write after intervening DMA uses the single-source
//! `WinUAE` countdown.

extern crate std;

use std::string::String;

use super::{Blitter, ChipRam};
use crate::beam::Slot;
use crate::blitter::{DESC, IFE, LINE, USEA, USEC, USED};
use crate::slot::{
    Allocator, BLTEN, BLTPRI, BPLEN, BlitterRequest, COPEN, DMAEN, Fetch, Owner, Requests,
};

const ENABLED: u16 = DMAEN | BLTEN;

#[derive(Default)]
struct Bus {
    access: Option<char>,
    address: u32,
    data: u16,
}

impl ChipRam for Bus {
    fn read(&mut self, address: u32) -> u16 {
        let channel = match address & 0x300 {
            0x000 => 'A',
            0x100 => 'B',
            _ => 'C',
        };
        assert!(self.access.replace(channel).is_none());
        self.address = address;
        0x005A
    }

    fn write(&mut self, address: u32, data: u16) {
        assert!(self.access.replace('D').is_none());
        self.address = address;
        self.data = data;
    }
}

fn area(channels: u16, control1: u16, width: u16) -> Blitter {
    let mut blitter = Blitter {
        control0: (channels << 8) | 0xFF,
        control1,
        first_mask: 0xFFFF,
        last_mask: 0xFFFF,
        pointer: [0x080, 0x180, 0x280, 0x380],
        ..Blitter::default()
    };
    blitter.write_size(0x40 | width);
    blitter
}

fn trace(mut blitter: Blitter) -> String {
    let mut alloc = Allocator::default();
    let mut bus = Bus::default();
    let mut trace = String::new();
    // No fixed DMA channels claim slots in this span.
    for clock in 0x40..0x60 {
        let blitter_request = blitter.request();
        let (owner, advance) = alloc.grant_with_blitter(
            Slot::short(clock),
            ENABLED,
            Requests {
                blitter: blitter_request,
                ..Requests::default()
            },
        );
        blitter.clock(advance, &mut bus);
        assert_eq!(owner == Owner::Blitter, bus.access.is_some());
        let action = bus.access.take().unwrap_or('.');
        trace.push(if blitter_request == BlitterRequest::Final {
            assert_eq!(action, 'D');
            action.to_ascii_lowercase()
        } else {
            action
        });
        if !blitter.busy() {
            assert_eq!(blitter.request(), BlitterRequest::None);
            return trace;
        }
    }
    panic!("blit did not finish in one trace");
}

macro_rules! area_trace {
    ($name:ident, $channels:literal, $expected:literal) => {
        #[test]
        fn $name() {
            assert_eq!(trace(area($channels, 0, 3)), $expected);
        }
    };
}

area_trace!(no_channels, 0x0, "........");
area_trace!(d, 0x1, ".....D.D.d");
area_trace!(c, 0x2, "...C.C.C");
area_trace!(cd, 0x3, "...C..CD.CD.d");
area_trace!(b, 0x4, "...B..B..B.");
area_trace!(bd, 0x5, "...B..BD.BD.d");
area_trace!(bc, 0x6, "...BC.BC.BC");
area_trace!(bcd, 0x7, "...BC..BCD.BCD.d");
area_trace!(a, 0x8, "..A.A.A.");
area_trace!(ad, 0x9, "..A.ADAD.d");
area_trace!(ac, 0xA, "..ACACAC");
area_trace!(acd, 0xB, "..AC.ACDACD.d");
area_trace!(ab, 0xC, "..AB.AB.AB.");
area_trace!(abd, 0xD, "..AB.ABDABD.d");
area_trace!(abc, 0xE, "..ABCABCABC");
area_trace!(abcd, 0xF, "..ABC.ABCDABCD.d");

#[test]
fn fill_inserts_an_idle_after_d_when_c_is_disabled() {
    for (channels, expected) in [
        (0x1, "......D..D..d"),
        (0x5, "...B...BD..BD..d"),
        (0x9, "..A..AD.AD..d"),
        (0xD, "..AB..ABD.ABD..d"),
    ] {
        assert_eq!(trace(area(channels, DESC | IFE, 3)), expected);
    }
    for channels in 0..16 {
        if channels & 3 != 1 {
            assert_eq!(
                trace(area(channels, DESC | IFE, 3)),
                trace(area(channels, 0, 3)),
                "mask {channels:X}"
            );
        }
    }
}

#[test]
fn line_mode_uses_c_to_enable_both_accesses() {
    let line = |channels| {
        let mut blitter = area(channels, LINE, 2);
        blitter.write_size((2 << 6) | 2);
        trace(blitter)
    };
    assert_eq!(line((USEA | USEC) >> 8), "...C.D.C.D");
    assert_eq!(line((USEA | USEC | USED) >> 8), "...C.D.C.D");
    assert_eq!(line((USEA | USED) >> 8), "..........");
}

#[test]
fn bltpri_controls_forced_yields_but_the_cpu_can_use_internal_slots() {
    for priority in [0, BLTPRI] {
        let mut blitter = area(0xF, 0, 2);
        let mut alloc = Allocator::default();
        let mut bus = Bus::default();
        let mut tick = |clock, blitter: &mut Blitter| {
            let (owner, advance) = alloc.grant_with_blitter(
                Slot::short(clock),
                ENABLED | priority | BPLEN,
                Requests {
                    blitter: blitter.request(),
                    processor: true,
                    ..Requests::default()
                },
            );
            blitter.clock(advance, &mut bus);
            (owner, bus.access.take())
        };
        assert_eq!(tick(0x40, &mut blitter), (Owner::Processor, None));
        assert_eq!(tick(0x41, &mut blitter), (Owner::Processor, None));
        for (clock, channel) in (0x42..).zip(['A', 'B', 'C']) {
            assert_eq!(tick(clock, &mut blitter), (Owner::Blitter, Some(channel)));
        }
        assert_eq!(tick(0x45, &mut blitter), (Owner::Processor, None));
        if priority == 0 {
            assert_eq!(tick(0x46, &mut blitter), (Owner::Processor, None));
        } else {
            assert_eq!(tick(0x46, &mut blitter), (Owner::Blitter, Some('A')));
        }
        for clock in 0x47..0x60 {
            let (owner, access) = tick(clock, &mut blitter);
            if !blitter.busy() {
                assert_eq!((owner, access), (Owner::Blitter, Some('D')));
                break;
            }
        }
        assert!(!blitter.busy());
    }
}

#[test]
fn higher_dma_and_a_disabled_blitter_hold_the_slot_phase() {
    let mut blitter = area(0x9, 0, 1);
    let mut alloc = Allocator::default();
    let mut bus = Bus::default();
    for request in [BlitterRequest::Idle, BlitterRequest::Access] {
        assert_eq!(blitter.request(), request);
        let before = blitter;
        for (dma, fetch, copper, owner) in [
            (ENABLED | BPLEN, Fetch::Plane(0), false, Owner::Plane(0)),
            (ENABLED | COPEN, Fetch::Idle, true, Owner::Copper),
            (DMAEN, Fetch::Idle, false, Owner::Free),
            (BLTEN, Fetch::Idle, false, Owner::Free),
        ] {
            let turn = alloc.grant_with_blitter(
                Slot::short(0x40),
                dma,
                Requests {
                    fetch,
                    copper,
                    blitter: request,
                    ..Requests::default()
                },
            );
            assert_eq!(turn, (owner, false));
            blitter.clock(turn.1, &mut bus);
            assert_eq!(blitter, before);
            assert_eq!(bus.access, None);
        }
        if request == BlitterRequest::Idle {
            blitter.clock(true, &mut bus);
            blitter.clock(true, &mut bus);
        }
    }
}

#[test]
fn drain_latency_elapses_during_higher_dma_and_only_the_final_write_retries() {
    let mut blitter = area(0x9, 0, 1);
    let mut bus = Bus::default();
    assert!(blitter.step(&mut bus));
    assert_eq!(bus.access.take(), Some('A'));
    assert_eq!(blitter.request(), BlitterRequest::None);
    blitter.clock(false, &mut bus);
    for _ in 0..3 {
        assert_eq!(blitter.request(), BlitterRequest::Final);
        blitter.clock(false, &mut bus);
        assert_eq!(bus.access, None);
    }
    blitter.clock(true, &mut bus);
    assert_eq!(bus.access, Some('D'));
    assert_eq!((bus.address, bus.data), (0x380, 0xFFFF));
    assert!(!blitter.busy());
}
