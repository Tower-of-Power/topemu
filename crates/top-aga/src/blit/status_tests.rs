// SPDX-License-Identifier: MPL-2.0
//! Status edges at the end of each slot. The first-cycle zero reset and
//! elapsed AGA completion delay follow the single-source timing of `WinUAE`.

use super::{BBUSY, BZERO, Blitter, ChipRam};
use crate::beam::Slot;
use crate::blitter::{LINE, USEA, USEC, USED};
use crate::regs::Reg;
use crate::slot::{Allocator, BLTEN, BPLEN, BlitterRequest, DMAEN, Fetch, Owner, Requests};

struct Ram {
    nonzero_at: u32,
    writes: u16,
}

impl ChipRam for Ram {
    fn read(&mut self, address: u32) -> u16 {
        u16::from(address == self.nonzero_at)
    }

    fn write(&mut self, _address: u32, _value: u16) {
        self.writes += 1;
    }
}

fn copy_a(channels: u16) -> Blitter {
    Blitter {
        control0: channels | 0xF0,
        first_mask: 0xFFFF,
        last_mask: 0xFFFF,
        ..Blitter::default()
    }
}

#[test]
fn legacy_size_sets_busy_before_the_first_granted_clock() {
    let dma = DMAEN | BLTEN;
    let mut blit = copy_a(USEA | USED);
    let mut ram = Ram {
        nonzero_at: 0,
        writes: 0,
    };
    assert_eq!(blit.dmaconr(u16::MAX), 0x07FF);
    assert!(blit.write_size_register(Reg::BLTSIZE, (1 << 6) | 1));
    assert_eq!(blit.dmaconr(dma), dma | BBUSY);
    for _ in 0..3 {
        assert!(!blit.clock(false, &mut ram));
        assert_eq!(blit.dmaconr(dma), dma | BBUSY);
    }
    for (cycle, expected) in [BBUSY | BZERO, BBUSY | BZERO, BBUSY | BZERO, BBUSY, BBUSY, 0]
        .into_iter()
        .enumerate()
    {
        assert_eq!(blit.clock(true, &mut ram), cycle == 5);
        assert_eq!(blit.dmaconr(dma), dma | expected, "clock {cycle}");
    }
    assert_eq!(ram.writes, 1);
    assert!(!blit.clock(true, &mut ram));
}

#[test]
fn large_blit_updates_zero_without_d_and_completes_on_its_last_word() {
    let mut blit = copy_a(USEA);
    let mut ram = Ram {
        nonzero_at: 128,
        writes: 0,
    };
    assert!(blit.write_size_register(Reg::BLTSIZV, 0x8002));
    assert!(!blit.active());
    assert!(blit.write_size_register(Reg::BLTSIZH, 0xF841));
    assert_eq!((blit.width, blit.rows), (65, 2));
    assert_eq!(blit.dmaconr(0), BBUSY);
    for cycle in 0..=261 {
        assert_eq!(blit.clock(true, &mut ram), cycle == 261);
        let expected = match cycle {
            0..=130 => BBUSY | BZERO,
            131..=260 => BBUSY,
            _ => 0,
        };
        assert_eq!(blit.dmaconr(0), expected, "clock {cycle}");
    }
    assert_eq!(ram.writes, 0);
    assert!(!blit.clock(true, &mut ram));
}

#[test]
fn completion_counts_elapsed_clocks_when_display_dma_blocks_the_final_write() {
    let mut blit = copy_a(USEA | USED);
    let mut ram = Ram {
        nonzero_at: u32::MAX,
        writes: 0,
    };
    blit.write_size(0x41);
    let mut alloc = Allocator::default();
    for cycle in 0..=8 {
        let (owner, advance) = alloc.grant_with_blitter(
            Slot::short(0x40 + cycle),
            DMAEN | BLTEN | BPLEN,
            Requests {
                fetch: if (4..8).contains(&cycle) {
                    Fetch::Plane(0)
                } else {
                    Fetch::Idle
                },
                blitter: blit.request(),
                ..Requests::default()
            },
        );
        assert_eq!(blit.clock(advance, &mut ram), cycle == 5);
        assert_eq!(blit.busy(), cycle < 5);
        assert_eq!(blit.active(), cycle < 8);
        if (5..8).contains(&cycle) {
            assert_eq!(owner, Owner::Plane(0));
            assert_eq!(ram.writes, 0);
            assert_eq!(blit.request(), BlitterRequest::Final);
        }
    }
    assert_eq!(blit.dmaconr(0), BZERO);
    assert_eq!(ram.writes, 1);
    assert!(!blit.clock(true, &mut ram));
}

#[test]
fn line_blit_completes_with_its_last_pixel() {
    let mut blit = Blitter {
        control0: USEC,
        control1: LINE,
        ..Blitter::default()
    };
    let mut ram = Ram {
        nonzero_at: u32::MAX,
        writes: 0,
    };
    blit.write_size(0x42);
    for cycle in 0..6 {
        assert_eq!(blit.clock(true, &mut ram), cycle == 5);
        assert_eq!(blit.busy(), cycle < 5);
        assert_eq!(ram.writes, u16::from(cycle == 5));
    }
    assert!(!blit.clock(true, &mut ram));
}

#[test]
fn the_size_registers_share_height_and_apply_their_own_limits() {
    let mut blit = Blitter::default();
    assert!(!blit.write_size_register(Reg::DMACON, u16::MAX));
    assert!(blit.write_size_register(Reg::BLTSIZV, 0x8000));
    assert!(!blit.busy());
    assert!(blit.write_size_register(Reg::BLTSIZH, 0xF800));
    assert_eq!((blit.width, blit.rows), (2048, 32768));
    assert!(blit.write_size_register(Reg::BLTSIZE, 0));
    assert_eq!((blit.width, blit.rows), (64, 1024));
    assert!(blit.write_size_register(Reg::BLTSIZH, 70));
    assert_eq!((blit.width, blit.rows), (70, 1024));
    assert!(blit.write_size_register(Reg::BLTSIZV, 300));
    assert_eq!((blit.width, blit.rows), (70, 1024));
    assert!(blit.write_size_register(Reg::BLTSIZH, 71));
    assert_eq!((blit.width, blit.rows), (71, 300));
}
