// SPDX-License-Identifier: MPL-2.0
//! Authored SDRAM patterns and CPU instructions only.

use super::alloc::vec;
use super::{Event, HyperScan, Master, Memory, Reply, emit, store};
use top_score7::{Boundary, Cause, RESET};
use top_spg290::CLOCK;
use top_spg290::video::{BUFCTL, Buffer, Field, MIU, PPU, Parity, TV, VideoEvent};

const NTSC: u64 = 2_118_916_800;
const PAL: u64 = 2_540_160_000;
const REFERENCE: u64 = 4704;
const QVGA: u32 = 0x1100;
const VGA: u32 = 0x1105;
const VGA_PAL: u32 = 0x1107;
const HVGA_PAL: u32 = 0x110a;
const SECOND: u32 = 0x30000;
const THIRD: u32 = 0x60000;

fn write(board: &mut HyperScan, address: u32, data: u32) {
    assert!(board.soc.write(address, data, u32::MAX));
}

fn start(mode: u32) -> HyperScan {
    let mut board = HyperScan::default();
    write(&mut board, CLOCK + 4, 3); // one AHB edge per reference clock
    write(&mut board, MIU + 4, SECOND);
    write(&mut board, MIU + 8, THIRD);
    write(&mut board, TV, mode);
    board
}

fn hash(previous: u64, sample: u16) -> u64 {
    (previous ^ u64::from(sample)).wrapping_mul(0x100_0000_01b3)
}

// Generate the reference hash in drawing order, independent of fetches.
// For VGA, write the even and odd rows as two separate patterns.
fn paint(ram: &mut [u8], width: u16, pitch: usize, seed: u16) -> u64 {
    let mut digest = 0;
    for y in 0..240_u16 {
        for x in 0..width {
            let pixel = seed ^ x.rotate_left(5) ^ y.wrapping_mul(257);
            let offset = usize::from(y) * pitch + usize::from(x) * 2;
            ram[offset..offset + 2].copy_from_slice(&pixel.to_le_bytes());
            digest = hash(digest, pixel);
        }
    }
    digest
}

// Leave exactly one grid tick for a write immediately before the field latch.
fn scan(board: &mut HyperScan, memory: &mut Memory<'_>, period: u64, width: u32) -> u64 {
    let mut remaining = period - 1;
    let mut digest = 0;
    let mut pixels = 0;
    let mut reads = 0;
    let mut blank = false;
    while remaining > 0 {
        let (elapsed, event) = board.advance(memory, remaining);
        remaining -= elapsed;
        if let Some(beat) = event.beat {
            assert_ne!(beat.reply, Reply::Error);
            if beat.master == Master::Tv {
                assert!(!blank);
                assert_eq!(beat.request.address & 3, 0);
                reads += 1;
            }
        }
        match event.video {
            Some(VideoEvent::Pixel { x, y, sample }) => {
                assert!(!blank);
                assert_eq!((x, y), (pixels % width, pixels / width));
                digest = hash(digest, sample.unwrap());
                pixels += 1;
            }
            Some(VideoEvent::BlankStart) => {
                assert!(!blank);
                assert_eq!(pixels, width * 240);
                let clocks = if period == PAL { 1728 } else { 1716 };
                assert_eq!(period - 1 - remaining, 240 * clocks * REFERENCE);
                blank = true;
            }
            Some(VideoEvent::FieldEnd(_)) => panic!("short field"),
            None => {}
        }
    }
    assert!(blank);
    assert_eq!(2 * reads, pixels);
    let last = if period == PAL { 312 } else { 262 };
    assert_eq!(board.soc.read(TV + 0x20), Some(last));
    digest
}

fn wrap(board: &mut HyperScan, memory: &mut Memory<'_>) -> Field {
    let Some(VideoEvent::FieldEnd(field)) = board.tick(memory).video else {
        panic!("missing field edge")
    };
    assert_eq!(board.soc.read(TV + 0x20), Some(0));
    field
}

#[test]
fn software_selector_and_base_writes_straddle_the_same_field_latch() {
    let mut image = [0; 4];
    emit(&mut image, 0, 0x0c00_00c4); // sleep
    let mut ram = vec![0; 3 * SECOND as usize];
    let a = paint(&mut ram, 320, 640, 0xf800);
    let b = paint(&mut ram[SECOND as usize..], 320, 640, 0x07e0);
    let c = paint(&mut ram[THIRD as usize..], 320, 640, 0x001f);
    let mut memory = Memory {
        ram: &mut ram,
        parallel: &image,
        internal: &[],
    };
    let mut board = start(QVGA);
    assert_eq!(scan(&mut board, &mut memory, NTSC, 320), a);
    write(&mut board, BUFCTL + 0x20, 1);
    write(&mut board, MIU + 4, THIRD);
    assert_eq!(wrap(&mut board, &mut memory).buffer.unwrap().base, 0);
    assert_eq!(board.soc.tv_field().unwrap().buffer.unwrap().base, THIRD);
    write(&mut board, MIU + 4, SECOND);
    write(&mut board, BUFCTL + 0x20, 0);
    assert_eq!(board.soc.read(MIU + 4), Some(SECOND));
    assert_eq!(board.soc.read(BUFCTL + 0x20), Some(0));
    assert_eq!(scan(&mut board, &mut memory, NTSC, 320), c);
    assert_eq!(wrap(&mut board, &mut memory).buffer.unwrap().slot, 1);
    assert_eq!(scan(&mut board, &mut memory, NTSC, 320), a);
    write(&mut board, BUFCTL + 0x20, 1);
    let _ = wrap(&mut board, &mut memory);
    assert_eq!(scan(&mut board, &mut memory, NTSC, 320), b);
}

#[test]
fn completed_ppu_buffers_alternate_and_stalls_repeat_the_displayed_field() {
    let mut image = [0; 4];
    emit(&mut image, 0, 0x0c00_00c4);
    let mut ram = vec![0; 2 * SECOND as usize];
    let a = paint(&mut ram, 320, 640, 0x4321);
    let b = paint(&mut ram[SECOND as usize..], 320, 640, 0x1234);
    let mut memory = Memory {
        ram: &mut ram,
        parallel: &image,
        internal: &[],
    };
    let mut board = start(QVGA);
    write(&mut board, PPU, 0x1000);
    write(&mut board, PPU + 0xc8, SECOND);
    write(&mut board, BUFCTL + 0x18, 1);
    write(&mut board, BUFCTL + 4, 0x90);
    write(&mut board, BUFCTL + 0x3c, 1);
    let back = Buffer {
        slot: 1,
        base: SECOND,
    };
    assert_eq!(board.soc.ppu_target(), Some(back));
    assert_eq!(scan(&mut board, &mut memory, NTSC, 320), a);
    assert!(board.soc.complete_ppu_frame(back));
    assert!(!board.soc.complete_ppu_frame(back));
    assert_eq!(board.soc.ppu_target(), None);
    assert_eq!(board.soc.read(BUFCTL + 0x20), Some(0));
    let _ = wrap(&mut board, &mut memory);
    assert_eq!(board.soc.read(BUFCTL + 0x20), Some(1));
    let front = board.soc.ppu_target().unwrap();
    assert_eq!(front, Buffer { slot: 0, base: 0 });
    for _ in 0..2 {
        assert_eq!(scan(&mut board, &mut memory, NTSC, 320), b);
        assert_eq!(wrap(&mut board, &mut memory).buffer, Some(back));
    }
    assert_eq!(board.soc.read(BUFCTL + 0x2c), Some(1));
    assert_eq!(board.soc.read(BUFCTL + 0x34), Some(3));
    assert!(board.soc.complete_ppu_frame(front));
    assert_eq!(scan(&mut board, &mut memory, NTSC, 320), b);
    let _ = wrap(&mut board, &mut memory);
    assert_eq!(scan(&mut board, &mut memory, NTSC, 320), a);
    assert_eq!(board.soc.ppu_target(), Some(back));
}

#[test]
fn vga_weaves_alternate_rows_then_pal_hvga_restarts_progressive() {
    let mut image = [0; 4];
    emit(&mut image, 0, 0x0c00_00c4);
    let mut ram = vec![0; 640 * 480 * 2];
    let even = paint(&mut ram, 640, 2560, 0xaaaa);
    let odd = paint(&mut ram[1280..], 640, 2560, 0x5555);
    let mut memory = Memory {
        ram: &mut ram,
        parallel: &image,
        internal: &[],
    };
    let mut board = start(VGA);
    assert_eq!(scan(&mut board, &mut memory, NTSC, 640), even);
    write(&mut board, TV, VGA_PAL);
    assert_eq!(wrap(&mut board, &mut memory).parity, Parity::Even);
    write(&mut board, TV, HVGA_PAL);
    write(&mut board, TV + 0x0c, 0x1a5);
    assert_eq!(scan(&mut board, &mut memory, PAL, 640), odd);
    let finished = wrap(&mut board, &mut memory);
    assert_eq!(finished.parity, Parity::Odd);
    assert_eq!(finished.mode, VGA_PAL);
    assert_eq!(finished.fade, 0);
    let progressive = paint(memory.ram, 640, 1280, 0xf81f);
    assert_eq!(scan(&mut board, &mut memory, PAL, 640), progressive);
    write(&mut board, TV, QVGA | 1);
    let finished = wrap(&mut board, &mut memory);
    assert_eq!(finished.mode, HVGA_PAL);
    assert_eq!(finished.parity, Parity::Progressive);
    assert_eq!(finished.fade, 0xa5);
    assert_eq!(board.soc.tv_field().unwrap().parity, Parity::Even);
}

// In the 27 MHz CPU configuration only the last tick can carry a bus
// response or a video event. A slow oscillator edge may split the interval.
fn run(board: &mut HyperScan, memory: &mut Memory<'_>, clocks: u64) -> Event {
    let mut remaining = clocks * REFERENCE;
    loop {
        let (spent, event) = board.advance(memory, remaining);
        remaining -= spent;
        if remaining == 0 {
            return event;
        }
    }
}

#[track_caller]
fn assert_pixel(event: Option<VideoEvent>, x: u32, sample: Option<u16>) {
    assert_eq!(event, Some(VideoEvent::Pixel { x, y: 0, sample }));
}

#[test]
fn tv_wins_fresh_dma_tie_and_restores_a_held_fetch_and_half_word() {
    let mut board = start(QVGA | 0x200);
    let mut image = [0; 4];
    emit(&mut image, 0, 0x0c00_00c4);
    let mut memory = Memory {
        ram: &mut [0x34, 0x12, 0x78, 0x56, 0xef, 0xcd, 0xab, 0x89],
        parallel: &image,
        internal: &[],
    };
    run(&mut board, &mut memory, 427);
    assert!(board.queue_dma(store(0, 0x2222_1111, u32::MAX)));
    let first = run(&mut board, &mut memory, 2).beat.unwrap();
    assert_eq!(first.master, Master::Tv);
    assert_eq!(first.reply, Reply::Ready(0x5678_1234));
    let store = run(&mut board, &mut memory, 2).beat.unwrap();
    assert_eq!(store.master, Master::Dma);
    assert_eq!(memory.ram[0], 0x11);
    assert_pixel(run(&mut board, &mut memory, 5).video, 0, Some(0x3412));

    let mut restored = board.clone();
    let mut copy = memory.ram.to_vec();
    let mut restored_memory = Memory {
        ram: &mut copy,
        parallel: &image,
        internal: &[],
    };
    for clock in 1..=16 {
        let event = run(&mut board, &mut memory, 1);
        for _ in 1..REFERENCE {
            assert_eq!(restored.tick(&mut restored_memory), Event::default());
        }
        assert_eq!(event, restored.tick(&mut restored_memory));
        match clock {
            1 => assert_eq!(event.beat.unwrap().request.address, 4),
            4 => assert_pixel(event.video, 1, Some(0x7856)),
            8 => assert_pixel(event.video, 2, Some(0xefcd)),
            9 => assert_eq!(event.beat.unwrap().reply, Reply::Error),
            12 => assert_pixel(event.video, 3, Some(0xab89)),
            16 => assert_pixel(event.video, 4, None),
            _ => assert_eq!(event.video, None),
        }
    }
    assert_eq!(board, restored);
    assert_eq!(memory.ram, restored_memory.ram);
}

#[test]
fn word_retiring_on_the_pixel_edge_cannot_leak_into_the_next_pair() {
    let mut board = start(QVGA);
    let mut image = [0; 4];
    emit(&mut image, 0, 0x0c00_00c4);
    let mut memory = Memory {
        ram: &mut [1, 2, 3, 4, 5, 6, 7, 8],
        parallel: &image,
        internal: &[],
    };
    board.set_waits(7);
    run(&mut board, &mut memory, 428);
    board.set_waits(0);
    let late = run(&mut board, &mut memory, 8);
    assert_pixel(late.video, 0, None);
    assert_eq!(late.beat.unwrap().reply, Reply::Ready(0x0403_0201));
    assert_pixel(run(&mut board, &mut memory, 4).video, 1, None);
    assert_pixel(run(&mut board, &mut memory, 4).video, 2, Some(0x0605));
}

#[test]
fn coordinate_match_and_vertical_blank_wake_score_at_their_vectors() {
    let mut image = [0; 28];
    emit(&mut image, 0, 0x0a4d_1002); // ldis r4, 8801 (uncached PPU)
    emit(&mut image, 4, 0x025c_000e); // ldi r5, 7
    emit(&mut image, 8, 0x2852_008c); // sw r5, [r4, 8c] (match X)
    emit(&mut image, 12, 0x2062_008c); // lw r6, [r4, 8c]
    emit(&mut image, 16, 0x027c_0002); // ldi r7, 1
    emit(&mut image, 20, 0x0c70_0000); // mtcr r7, cr0
    emit(&mut image, 24, 0x0c00_00c4); // sleep
    for (enable, vector, clock) in [(4, 46, 436 + 7 * 4), (1, 55, 240 * 1716)] {
        let mut board = start(QVGA);
        let mut memory = Memory {
            ram: &mut [],
            parallel: &image,
            internal: &[],
        };
        write(&mut board, PPU, 0x1000);
        write(&mut board, PPU + 0x80, enable & 4);
        write(&mut board, TV + 0x40, enable & 1);
        run(&mut board, &mut memory, clock - 1);
        assert_eq!(board.soc.pending(), 0);
        assert_eq!(board.cpu().registers().gpr[6], 7);
        assert_eq!(board.cpu().registers().pc, RESET + 28);
        let event = run(&mut board, &mut memory, 1);
        assert!(matches!(
            event.boundary,
            Some(Boundary::Exception {
                cause: Cause::Interrupt,
                ..
            })
        ));
        assert_eq!(board.cpu().registers().pc, RESET + 0x200 + vector * 4);
        assert_eq!(board.cpu().registers().cr[5], RESET + 28);
    }
}
