// SPDX-License-Identifier: MPL-2.0

use super::{CLOCK, IRQ, Reset, Spg290, TIMER, write};
use crate::video::{BUFCTL, MIU, PPU, Parity, TV, VideoEvent};

const LINE: u32 = 1716;
const FIELD: u32 = 858 * 525;
const QVGA: u32 = 0x1100;

fn clocks(soc: &mut Spg290, count: u32) {
    for _ in 0..count {
        let _ = soc.video_clock();
    }
}

#[test]
fn coordinate_levels_and_simultaneous_timer_and_blank_clear_independently() {
    let mut soc = Spg290::default();
    write(&mut soc, TV, QVGA);
    write(&mut soc, PPU, 0x1000);
    for address in [TV + 0x18, PPU + 0x88] {
        write(&mut soc, address, 1);
        write(&mut soc, address + 4, 2);
    }
    write(&mut soc, TV + 0x40, 7);
    write(&mut soc, PPU + 0x80, 3);
    let hit = LINE + 436 + 2 * 4;
    clocks(&mut soc, hit - 1);
    assert_eq!(soc.pending(), 0);
    assert_eq!(soc.read(PPU + 0x84), Some(0));
    clocks(&mut soc, 1);
    assert_eq!(soc.read(PPU + 0x94), Some(1));
    assert_eq!(soc.read(TV + 0x20), Some(1));
    assert_eq!(soc.read(PPU + 0x84), Some(4));
    assert_eq!(soc.vector(), 47);
    write(&mut soc, PPU + 0x80, 7);
    assert_eq!(soc.read(IRQ), Some(3 << 16));
    write(&mut soc, TV + 0x40, 3);
    assert_eq!(soc.vector(), 46);
    assert!(soc.write(PPU + 0x84, u32::MAX, 0xff00));
    assert_eq!(soc.vector(), 46);
    write(&mut soc, PPU + 0x84, 4);
    assert_eq!(soc.pending(), 0);

    // Advance the final two reference periods on the shared grid.
    clocks(&mut soc, 240 * LINE - hit - 2);
    write(&mut soc, TIMER + 8, 0xffff);
    write(&mut soc, TIMER, 0x8800_0000);
    super::ticks(&mut soc, 9407);
    assert_eq!(soc.pending(), 0);
    assert_eq!(soc.read(TV + 0x20), Some(239));
    assert_eq!(soc.tick().video, Some(VideoEvent::BlankStart));
    assert_eq!(soc.read(TV + 0x20), Some(240));
    assert_eq!(soc.read(IRQ), Some(0x580));
    assert_eq!(soc.vector(), 56);
    write(&mut soc, TIMER, 0x0400_0000);
    assert_eq!(soc.vector(), 55);
    write(&mut soc, TV + 0x40, 2);
    assert_eq!(soc.vector(), 53);
    clocks(&mut soc, FIELD - 240 * LINE);
    assert_eq!(soc.read(PPU + 0x84), Some(3));
    assert_eq!(soc.read(IRQ + 4), Some(16));
    write(&mut soc, PPU + 0x84, 1);
    assert_eq!(soc.vector(), 27);
    write(&mut soc, TV + 0x40, 0);
    assert_eq!(soc.vector(), 27);
    write(&mut soc, PPU + 0x84, 2);
    assert_eq!(soc.pending(), 0);
}

#[test]
fn ppu_blank_extension_and_clock_stop_leave_the_encoder_running() {
    let mut soc = Spg290::default();
    write(&mut soc, TV, QVGA);
    write(&mut soc, PPU, 0x1000);
    write(&mut soc, PPU + 0x90, 3);
    write(&mut soc, PPU + 0x8c, 320);
    write(&mut soc, PPU + 0x80, 6);
    clocks(&mut soc, FIELD);
    assert_eq!(soc.read(TV + 0x20), Some(0));
    assert_eq!(soc.read(PPU + 0x94), Some(262));
    assert_eq!(soc.read(PPU + 0x84), Some(1));
    write(&mut soc, CLOCK + 0x20, 2);
    clocks(&mut soc, LINE);
    assert_eq!(soc.read(PPU + 0x94), Some(262));
    write(&mut soc, CLOCK + 0x20, 3);
    clocks(&mut soc, 3 * LINE - 1);
    assert_eq!(soc.pending(), 0);
    clocks(&mut soc, 1);
    assert_eq!(soc.vector(), 27);
    assert_eq!(soc.read(PPU + 0x94), Some(0));
    assert_eq!(soc.read(TV + 0x20), Some(4));
    write(&mut soc, CLOCK + 0x20, 0);
    assert_eq!(soc.pending(), 0);
    assert!(!soc.write(PPU, 0x1000, u32::MAX));
    assert_eq!(soc.read(BUFCTL + 0x34), Some(1));
}

#[test]
fn register_masks_reserved_selector_and_reset_leave_no_stale_scanout() {
    let mut soc = Spg290::default();
    write(&mut soc, MIU + 8, u32::MAX);
    assert!(soc.write(MIU + 8, 0x1200, 0xffff));
    assert_eq!(soc.read(MIU + 8), Some(0x00ff_1200));
    assert_eq!(soc.read(MIU + 0x44), None);
    assert!(!soc.write(MIU + 2, 0, u32::MAX));
    assert!(!soc.write(TV + 0x20, 7, u32::MAX));
    assert!(!soc.write(PPU + 0x94, 7, u32::MAX));
    write(&mut soc, BUFCTL + 0x20, 3);
    write(&mut soc, TV, QVGA | 1);
    clocks(&mut soc, 435);
    assert_eq!(soc.tv_field().unwrap().buffer, None);
    assert_eq!(soc.tv_request(), None);
    assert_eq!(
        soc.video_clock(),
        Some(VideoEvent::Pixel {
            x: 0,
            y: 0,
            sample: None
        })
    );
    write(&mut soc, TV, 0);
    assert_eq!(soc.tv_field(), None);
    write(&mut soc, BUFCTL + 0x20, 2);
    write(&mut soc, TV, QVGA | 1);
    clocks(&mut soc, 428);
    assert_eq!(soc.tv_request(), Some(0x00ff_1200));
    write(&mut soc, CLOCK + 0x30, 2);
    assert_eq!(soc.tv_request(), None);
    clocks(&mut soc, FIELD);
    assert_eq!(soc.read(BUFCTL + 0x34), Some(0));
    write(&mut soc, CLOCK + 0x30, 3);
    assert_eq!(soc.tv_request(), Some(0x00ff_1200));
    assert_eq!(soc.tv_field().unwrap().parity, Parity::Even);
    write(&mut soc, CLOCK + 0x30, 0);
    assert_eq!(soc.tv_field(), None);
    assert_eq!(soc.tv_request(), None);
    assert!(!soc.write(TV, QVGA, u32::MAX));
    assert_eq!(soc.read(MIU + 8), Some(0x00ff_1200));
    write(&mut soc, CLOCK, 0x47);
    assert_eq!(soc.tick().reset, Reset::System);
    assert_eq!(soc, Spg290::default());
}

#[test]
fn software_counter_strobes_do_not_publish_or_retarget_a_producer() {
    let mut soc = Spg290::default();
    write(&mut soc, PPU, 0x1000);
    let old = soc.ppu_target().unwrap();
    write(&mut soc, BUFCTL + 0x18, 2);
    assert!(!soc.complete_ppu_frame(old));
    write(&mut soc, BUFCTL + 4, 0x90);
    write(&mut soc, BUFCTL + 0x3c, 1);
    for _ in 0..17 {
        write(&mut soc, BUFCTL + 0x30, 0);
    }
    assert!(soc.write(BUFCTL + 0x30, 1, 0));
    assert_eq!(soc.read(BUFCTL + 0x2c), Some(1));
    write(&mut soc, BUFCTL + 0x2c, 1);
    assert_eq!(soc.read(BUFCTL + 0x2c), Some(0));
    write(&mut soc, TV, QVGA);
    clocks(&mut soc, FIELD);
    assert_eq!(soc.read(BUFCTL + 0x20), Some(0));
    assert_eq!(soc.read(BUFCTL + 0x18), Some(2));
    write(&mut soc, BUFCTL + 0x34, 0);
    assert_eq!(soc.read(BUFCTL + 0x34), Some(0));
}

#[test]
fn automatic_routing_waits_until_the_old_front_slot_is_free() {
    let mut soc = Spg290::default();
    write(&mut soc, PPU, 0x1000);
    write(&mut soc, TV, QVGA);
    clocks(&mut soc, 1);
    write(&mut soc, BUFCTL + 0x20, 1);
    write(&mut soc, BUFCTL + 0x18, 1);
    write(&mut soc, BUFCTL + 4, 0x90);
    write(&mut soc, BUFCTL + 0x3c, 1);
    assert_eq!(soc.read(BUFCTL + 0x18), Some(0));
    assert_eq!(soc.ppu_target(), None);
    assert!(!soc.write(BUFCTL + 0x20, 2, u32::MAX));
    clocks(&mut soc, FIELD - 1);
    assert_eq!(soc.tv_field().unwrap().buffer.unwrap().slot, 1);
    assert_eq!(soc.ppu_target().unwrap().slot, 0);
}
