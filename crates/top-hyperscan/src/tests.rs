// SPDX-License-Identifier: MPL-2.0
//! Synthetic K4386 wiring and a small reset program with a timer vector.

extern crate alloc;

use super::{Beat, Event, HyperScan, Kind, Master, Memory, Reply, Request};
use alloc::vec::Vec;
use top_score7::{Boundary, Cause, RESET, Site, Width};

fn emit(program: &mut [u8], address: usize, payload: u32) {
    let encoded = 0x8000_8000 | ((payload & !0x7fff) << 1) | (payload & 0x7fff);
    program[address..address + 4].copy_from_slice(&encoded.to_le_bytes());
}

fn reset_program() -> [u8; 768] {
    let mut image = [0; 768];
    for (index, payload) in [
        0x0a1d_3e00, // ldis r1, 9f00 (parallel)
        0x0a2d_4000, // ldis r2, a000 (cached SDRAM)
        0x0a4d_102c, // ldis r4, 8816 (timer zero)
        0x025d_fffe, // ldi r5, -1
        0x0a6d_1000, // ldis r6, 8800 (enable and interrupt)
        0x027c_0002, // ldi r7, 1
        0x0a8c_0800, // ldis r8, 0400 (stop and acknowledge)
        0x029c_00b4, // ldi r9, 5a (marker)
        0x20a0_8100,
        0x28a1_0000, // copy four instructions to RAM
        0x20a0_8104,
        0x28a1_0004,
        0x20a0_8108,
        0x28a1_0008,
        0x20a0_810c,
        0x28a1_000c,
        0x0001_3c08, // br r2
    ]
    .into_iter()
    .enumerate()
    {
        emit(&mut image, index * 4, payload);
    }
    emit(&mut image, 0x100, 0x2852_0008); // sw r5,[r4,8]
    emit(&mut image, 0x104, 0x2862_0000); // sw r6,[r4]
    emit(&mut image, 0x108, 0x0c70_0000); // mtcr r7,cr0
    emit(&mut image, 0x10c, 0x0400_000c); // j to self
    emit(&mut image, 0x2e0, 0x2882_0000); // sw r8,[r4]
    emit(&mut image, 0x2e4, 0x2891_0040); // sw r9,[r2,64]
    emit(&mut image, 0x2e8, 0x0c00_0084); // rte
    image
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Trace {
    beats: Vec<Beat>,
    irq: bool,
}

impl Trace {
    fn record(&mut self, event: Event) -> bool {
        if let Some(beat) = event.beat {
            assert_ne!(beat.reply, Reply::Error, "{beat:?}");
            self.beats.push(beat);
        }
        match event.boundary {
            Some(Boundary::Exception { cause, site, .. }) => {
                assert_eq!(cause, Cause::Interrupt, "{site:?}");
                assert_eq!(site.pc, 0xa000_000c);
                self.irq = true;
            }
            Some(Boundary::Retired(Site { pc, width })) if pc == RESET + 0x2e8 => {
                assert_eq!(width, Some(Width::Long));
                return true;
            }
            _ => {}
        }
        false
    }
}

fn boot(cuts: &[u64], by_edge: bool) -> (HyperScan, [u8; 128], Trace, u64) {
    let image = reset_program();
    let mut board = HyperScan::default();
    board.set_waits(1);
    let mut ram = [0; 128];
    let mut trace = Trace::default();
    let mut elapsed = 0;
    for &slice in cuts.iter().cycle() {
        let mut remaining = slice;
        while remaining != 0 {
            let mut memory = Memory {
                ram: &mut ram,
                parallel: &image,
                internal: &[],
            };
            let (spent, event) = if by_edge {
                board.advance(&mut memory, remaining)
            } else {
                (1, board.tick(&mut memory))
            };
            remaining -= spent;
            elapsed += spent;
            if trace.record(event) {
                return (board, ram, trace, elapsed);
            }
            assert!(elapsed < 500_000, "stuck at {:?}", board.cpu().site());
        }
        // Recreate both chip state and owned storage at arbitrary cuts.
        let checkpoint = (board.clone(), ram);
        (board, ram) = checkpoint;
    }
    unreachable!()
}

#[test]
fn reset_to_cached_ram_and_timer_return_match_irregular_partitions() {
    let whole = boot(&[500_000], false);
    let restored = boot(&[1176, 2352, 1, 7047, 9311, 59, 33], true);
    assert_eq!(whole, restored);
    let (board, ram, trace, _) = whole;
    assert!(trace.irq);
    assert_eq!(board.cpu().registers().pc, 0xa000_000c);
    assert_eq!(board.cpu().registers().cr[0] & 1, 1);
    assert_eq!(board.soc.vector(), 0);
    assert_eq!(&ram[64..68], &[0x5a, 0, 0, 0]);
    assert_eq!(trace.beats[0].request.address, RESET);
}

fn store(address: u32, data: u32, mask: u32) -> Request {
    Request {
        kind: Kind::Store,
        address,
        data,
        mask,
    }
}

#[test]
fn cached_and_uncached_aliases_select_the_same_lanes_and_holes_do_not_wrap() {
    let mut board = HyperScan::default();
    let mut ram = [0x55; 8];
    let mut memory = Memory {
        ram: &mut ram,
        parallel: &[1, 2, 3, 4],
        internal: &[5, 6, 7, 8],
    };
    let write = store(0xa000_0006, 0x1234_0000, 0xffff_0000);
    assert_eq!(memory.respond(&mut board.soc, write), Reply::Ready(0));
    for (address, expected) in [
        (0x8000_0004, 0x1234_5555),
        (0xa000_0004, 0x1234_5555),
        (RESET, 0x0403_0201),
        (0x9e00_0000, 0x0403_0201),
        (0x8b00_0000, 0x0807_0605),
    ] {
        let request = Request {
            kind: Kind::Load,
            address,
            ..write
        };
        assert_eq!(
            memory.respond(&mut board.soc, request),
            Reply::Ready(expected)
        );
    }
    for address in [8, 0x0100_0000, 0x9f00_0000, 0x8816_0014] {
        assert_eq!(
            memory.respond(&mut board.soc, store(address, 0, u32::MAX)),
            Reply::Error
        );
    }
    assert_eq!(ram, [0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 0x34, 0x12]);
}

#[test]
fn dma_wins_new_tie_but_cannot_steal_a_held_fetch() {
    let mut board = HyperScan::default();
    board.set_waits(2);
    let mut ram = [0; 8];
    let mut memory = Memory {
        ram: &mut ram,
        parallel: &[0; 8],
        internal: &[],
    };
    for _ in 0..1176 {
        assert_eq!(board.tick(&mut memory).beat, None);
    }
    assert!(board.queue_dma(store(0, 0xab00, 0xff00)));
    assert!(!board.queue_dma(store(4, 3, u32::MAX)));
    let mut order = [Master::Dma; 3];
    let mut count = 0;
    for tick in 1..=15 * 1176 {
        let event = board.tick(&mut memory);
        if tick == 6 * 1176 {
            assert!(board.queue_dma(store(4, 3, u32::MAX)));
        }
        if let Some(beat) = event.beat {
            assert_eq!(tick, (count + 1) * 4 * 1176);
            order[count] = beat.master;
            count += 1;
            if count == 3 {
                break;
            }
        }
    }
    assert_eq!(count, 3);
    assert_eq!(order, [Master::Dma, Master::Cpu, Master::Dma]);
    assert_eq!(ram, [0, 0xab, 0, 0, 3, 0, 0, 0]);
}

#[test]
fn absent_reset_socket_reports_the_failed_fetch() {
    let mut board = HyperScan::default();
    let mut memory = Memory {
        ram: &mut [],
        parallel: &[],
        internal: &[],
    };
    for _ in 0..5000 {
        if let Some(event) = board.tick(&mut memory).boundary {
            assert!(matches!(event, Boundary::Exception {
                cause: Cause::FetchBus, beat: Some(req), ..
            } if req.physical() == 0x1f00_0000));
            return;
        }
    }
    panic!("reset fetch never completed")
}

// A CPU reset skips one CPU grid tick while the peripheral phase continues.
// Cross any intervening peripheral edge before sampling the 108 MHz edge.
fn cpu_period(board: &mut HyperScan, memory: &mut Memory<'_>) -> Event {
    for _ in 0..1175 {
        assert_eq!(board.tick(memory), Event::default());
    }
    board.tick(memory)
}

#[test]
fn stalled_dma_survives_cpu_reset_and_system_reset_cancels_both_requests() {
    use top_spg290::{CLOCK, Reset};

    let mut board = HyperScan::default();
    let mut memory = Memory {
        ram: &mut [0; 8],
        parallel: &[0; 4],
        internal: &[],
    };
    assert!(board.soc.write(CLOCK + 16, 6, u32::MAX));
    let first = store(0, 1, u32::MAX);
    assert!(board.queue_dma(first));
    for _ in 0..3 {
        let event = cpu_period(&mut board, &mut memory);
        assert_eq!(event.beat, None);
    }
    assert_eq!(memory.ram[0], 0);
    assert!(board.soc.write(CLOCK, 0x27, u32::MAX));
    assert_eq!(board.tick(&mut memory).reset, Reset::Cpu);
    assert!(board.soc.write(CLOCK + 16, 7, u32::MAX));
    let resumed = cpu_period(&mut board, &mut memory);
    assert_eq!(resumed.beat.unwrap().request, first);
    assert_eq!(memory.ram[0], 1);

    assert!(board.queue_dma(store(0, 2, u32::MAX)));
    let _ = cpu_period(&mut board, &mut memory);
    assert!(board.queue_dma(store(4, 3, u32::MAX)));
    assert!(board.soc.write(CLOCK, 0x47, u32::MAX));
    assert_eq!(board.tick(&mut memory).reset, Reset::System);
    for _ in 0..4 {
        let event = cpu_period(&mut board, &mut memory);
        assert!(event.beat.is_none_or(|beat| beat.master == Master::Cpu));
    }
    assert_eq!(memory.ram, &[1, 0, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn cpu_reset_releases_the_held_fetch_before_a_new_dma_grant() {
    use top_spg290::{CLOCK, Reset};

    let mut board = HyperScan::default();
    let mut memory = Memory {
        ram: &mut [0; 4],
        parallel: &[0; 4],
        internal: &[],
    };
    for _ in 0..2 {
        let _ = cpu_period(&mut board, &mut memory);
    }
    assert_eq!(board.arbiter.held.unwrap().master, Master::Cpu);
    assert!(board.soc.write(CLOCK, 0x27, u32::MAX));
    assert_eq!(board.tick(&mut memory).reset, Reset::Cpu);
    assert!(board.arbiter.held.is_none());
    assert!(board.queue_dma(store(0, 42, u32::MAX)));
    let _ = cpu_period(&mut board, &mut memory);
    let event = cpu_period(&mut board, &mut memory);
    assert_eq!(event.beat.unwrap().master, Master::Dma);
    assert_eq!(memory.ram[0], 42);
}

mod audio;
mod cd;
mod layers;
mod video;
