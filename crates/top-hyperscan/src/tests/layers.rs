// SPDX-License-Identifier: MPL-2.0
//! Synthetic producer traces. Single-source number-table interpretation
//! per `top_spg290::video::layers`. Bus ties and latch timing exercise Q6.

use super::alloc::vec;
use super::{Beat, HyperScan, Kind, Master, Memory, Reply, emit, store};
use top_spg290::CLOCK;
use top_spg290::video::{BUFCTL, MIU, PPU, TV, VideoEvent};

const BACK: u32 = 0x3_0000;

fn write(board: &mut HyperScan, address: u32, data: u32) {
    assert!(board.soc.write(address, data, u32::MAX));
}

fn producer() -> HyperScan {
    let mut board = HyperScan::default();
    write(&mut board, PPU + 0xc8, BACK);
    write(&mut board, MIU + 4, BACK);
    write(&mut board, BUFCTL + 0x18, 1);
    write(&mut board, BUFCTL + 4, 0x90);
    write(&mut board, BUFCTL + 0x3c, 1);
    write(&mut board, PPU, 0x1000);
    board
}

#[track_caller]
fn transfer(board: &mut HyperScan, memory: &mut Memory<'_>) -> Beat {
    for _ in 0..128 {
        if let Some(beat) = board.advance(memory, u64::MAX).1.beat {
            if beat.master != Master::Cpu {
                return beat;
            }
        }
    }
    panic!("no bus transfer")
}

#[test]
fn palette_dma_between_pattern_words_and_held_fetch_restore_preserve_both_colours() {
    let mut image = [0; 4];
    emit(&mut image, 0, 0x0c00_00c4);
    let mut ram = vec![0; BACK as usize + 32];
    ram[64..72].fill(0x11);
    let mut memory = Memory {
        ram: &mut ram,
        parallel: &image,
        internal: &[],
    };
    let mut board = producer();
    write(&mut board, PPU + 4, 3);
    write(&mut board, PPU + 0x4000, 1);
    write(&mut board, PPU + 0x4004, 0x11); // 16 x 8, four bits
    write(&mut board, PPU + 0x1804, 0x1f);
    board.set_waits(2);
    for _ in 0..32 {
        let _ = board.advance(&mut memory, u64::MAX);
        if board.arbiter.held.is_some_and(|g| g.master == Master::Ppu) {
            break;
        }
    }
    assert_eq!(board.arbiter.held.unwrap().request.address, 64);
    assert!(!board.queue_dma(store(PPU + 0x2000, 0, u32::MAX)));
    let dma = store(PPU + 0x1804, 0x7c00, 0xff00);
    assert!(board.queue_dma(dma));
    let mut copy = board.clone();
    let mut saved = memory.ram.to_vec();
    let mut restored = Memory {
        ram: &mut saved,
        parallel: &image,
        internal: &[],
    };
    for index in 0..11 {
        let beat = transfer(&mut board, &mut memory);
        assert_eq!(beat, transfer(&mut copy, &mut restored));
        if index == 1 {
            assert_eq!(beat.master, Master::Dma);
            assert_eq!(beat.request, dma);
            assert_eq!(board.soc.read(PPU + 0x1804), Some(0x7c1f));
            continue;
        }
        assert_eq!(beat.master, Master::Ppu);
        if index < 3 {
            assert_eq!(beat.request.kind, Kind::Load);
            assert_eq!(beat.request.address, 64 + 2 * index);
            assert_eq!(beat.reply, Reply::Ready(0x1111_1111));
        } else {
            let pixels = if index < 7 { 0x001f_001f } else { 0xf81f_f81f };
            assert_eq!(
                beat.request,
                store(BACK + 4 * (index - 3), pixels, u32::MAX)
            );
            assert_eq!(beat.reply, Reply::Ready(0));
        }
    }
    assert_eq!(copy, board);
    assert_eq!(memory.ram, restored.ram);
}

#[test]
fn only_the_last_store_publishes_to_the_next_tv_field() {
    let mut image = [0; 4];
    emit(&mut image, 0, 0x0c00_00c4);
    let mut ram = vec![0; BACK as usize + 320 * 240 * 2];
    ram[0x1000..0x1020].fill(0x12);
    let mut memory = Memory {
        ram: &mut ram,
        parallel: &image,
        internal: &[],
    };
    let mut board = producer();
    write(&mut board, TV, 0x1100);
    write(&mut board, PPU + 0x28, 1);
    write(&mut board, PPU + 0x2c, 14);
    write(&mut board, PPU + 0x30, 0x200);
    write(&mut board, PPU + 0xa0, 0x1000);
    write(&mut board, PPU + 0x1004, 0x7c00);
    write(&mut board, PPU + 0x1008, 0x03e0);
    let mut transfers = 0;
    let mut swapped = false;
    for _ in 0..2_000_000 {
        let event = board.advance(&mut memory, u64::MAX).1;
        if let Some(beat) = event.beat {
            if beat.master == Master::Ppu && !swapped {
                let row = transfers / 162;
                let word = transfers % 162;
                assert_ne!(beat.reply, Reply::Error);
                match word {
                    0 => assert_eq!(beat.request.address, 0x200),
                    1 => assert_eq!(beat.request.address, 0x1000 + (row % 8) * 4),
                    _ => assert_eq!(
                        beat.request,
                        store(BACK + row * 640 + (word - 2) * 4, 0x07e0_f800, u32::MAX)
                    ),
                }
                transfers += 1;
                assert_eq!(
                    board.soc.read(BUFCTL + 0x2c),
                    Some(u32::from(transfers == 162 * 240))
                );
                assert_eq!(board.soc.read(BUFCTL + 0x20), Some(0));
            }
        }
        match event.video {
            Some(VideoEvent::FieldEnd(field)) => {
                assert_eq!(field.buffer.unwrap().slot, 0);
                assert_eq!(transfers, 162 * 240);
                assert_eq!(board.soc.read(BUFCTL + 0x20), Some(1));
                swapped = true;
            }
            Some(VideoEvent::Pixel { x, y, sample }) if swapped => {
                assert_eq!(y, 0);
                assert_eq!(sample, Some(if x == 0 { 0xf800 } else { 0x07e0 }));
                if x == 1 {
                    return;
                }
            }
            _ => {}
        }
    }
    panic!("no produced field")
}

#[test]
fn reset_cancels_a_held_store_and_failed_writes_never_publish() {
    let mut image = [0; 4];
    emit(&mut image, 0, 0x0c00_00c4);
    let mut ram = vec![0x55; BACK as usize + 4];
    let mut memory = Memory {
        ram: &mut ram,
        parallel: &image,
        internal: &[],
    };
    let mut board = producer();
    write(&mut board, PPU + 4, 3);
    assert_eq!(
        transfer(&mut board, &mut memory).request,
        store(BACK, 0, u32::MAX)
    );
    let fault = transfer(&mut board, &mut memory);
    assert_eq!(fault.request.address, BACK + 4);
    assert_eq!(fault.reply, Reply::Error);
    assert_eq!(board.soc.ppu_request(), None);
    assert_eq!(board.soc.read(BUFCTL + 0x2c), Some(0));
    assert_eq!(board.soc.read(BUFCTL + 0x20), Some(0));

    write(&mut board, PPU, 0);
    write(&mut board, PPU, 0x1000);
    board.set_waits(3);
    memory.ram[BACK as usize..].fill(0x55);
    for _ in 0..32 {
        let _ = board.advance(&mut memory, u64::MAX);
        if board.arbiter.held.is_some_and(|g| g.master == Master::Ppu) {
            break;
        }
    }
    assert_eq!(board.arbiter.held.unwrap().request.address, BACK);
    write(&mut board, CLOCK + 0x20, 0);
    for _ in 0..32 {
        assert_eq!(board.advance(&mut memory, u64::MAX).1.beat, None);
    }
    assert_eq!(&memory.ram[BACK as usize..], &[0x55; 4]);
    assert!(board.arbiter.held.is_none());
}

#[test]
fn sdram_dma_changes_only_pattern_words_that_have_yet_to_retire() {
    let mut image = [0; 4];
    emit(&mut image, 0, 0x0c00_00c4);
    let mut ram = vec![0; BACK as usize + 32];
    ram[64..72].fill(0x11);
    let mut memory = Memory {
        ram: &mut ram,
        parallel: &image,
        internal: &[],
    };
    let mut board = producer();
    write(&mut board, PPU + 0x28, 0x11);
    write(&mut board, PPU + 0x2c, 14);
    write(&mut board, PPU + 0x30, 0x100);
    write(&mut board, PPU + 0x1004, 1);
    write(&mut board, PPU + 0x1008, 2);
    memory.ram[0x100] = 1;
    let number = transfer(&mut board, &mut memory);
    assert_eq!(number.master, Master::Ppu);
    assert_eq!(number.request.address, 0x100);
    let first = transfer(&mut board, &mut memory);
    assert_eq!(first.request.address, 64);
    assert_eq!(first.reply, Reply::Ready(0x1111_1111));

    let update = store(68, 0x2222_2222, u32::MAX);
    assert!(board.queue_dma(update));
    let dma = transfer(&mut board, &mut memory);
    assert_eq!(dma.master, Master::Dma);
    assert_eq!(dma.request, update);
    let second = transfer(&mut board, &mut memory);
    assert_eq!(second.request.address, 68);
    assert_eq!(second.reply, Reply::Ready(0x2222_2222));

    let late = store(64, 0x2222_2222, u32::MAX);
    assert!(board.queue_dma(late));
    assert_eq!(transfer(&mut board, &mut memory).request, late);
    for index in 0..8 {
        let pixels = if index < 4 { 0x0001_0001 } else { 0x0002_0002 };
        let beat = transfer(&mut board, &mut memory);
        assert_eq!(beat.master, Master::Ppu);
        assert_eq!(beat.request, store(BACK + 4 * index, pixels, u32::MAX));
        assert_eq!(beat.reply, Reply::Ready(0));
    }
}
