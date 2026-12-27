// SPDX-License-Identifier: MPL-2.0
//! Physical bus and interrupt traces of small 603 programs.

use alloc::vec::Vec;
use core::num::NonZeroU64;

use top_core::{Play, RunOutcome, System};
use top_pippin::map::{IO_BASE, ROM_BASE};
use top_time::PippinTimebase;

use super::*;
use crate::{
    Pippin, PippinExt, Refusal,
    tests::{LOOP, Program, RESET, STORE_AND_STOP, hash, run_to},
};

const fn at(clock: u64) -> Time {
    Time::pippin(clock * PippinTimebase::CORE_CLOCK)
}

fn power_on(program: &Program) -> System<Pippin> {
    Pippin::power_on(program.launch(), NonZeroU64::MIN).unwrap()
}

fn trace(system: &mut System<Pippin>, end: u64) -> Vec<BusEvent> {
    let mut recovery = system.slot();
    let mut events = Vec::new();
    let outcome =
        system.run_pippin_observed(&mut Play, at(end), &mut recovery, &mut (), &mut events);
    assert_eq!(outcome, RunOutcome::Reached(at(end)));
    events
}

fn store(value: u64) -> Transfer {
    Transfer::Write {
        value,
        result: Ok(()),
    }
}

#[test]
fn pippin_trace_merges_batched_deadlines_without_losing_newer_edges() {
    let mut pending = History::default();
    let mut retained = History::default();
    for tick in 1..=History::CAPACITY as u64 {
        pending.level(2 * tick, 13, tick % 2 == 1);
    }
    // Another device catches up, first behind the retained window and
    // then between the last two edges. A tie keeps observation order.
    let end = 2 * History::CAPACITY as u64;
    pending.level(1, 18, true);
    pending.level(end - 1, 18, false);
    pending.level(end, 28, true);
    pending.finish(Some(&mut retained));
    assert_eq!(retained.dropped(), 3);
    let events: Vec<_> = retained.events().copied().collect();
    assert_eq!(events.len(), History::CAPACITY);
    assert_eq!(events[0].at, Time::pippin(6));
    let last = events.last_chunk::<3>().unwrap();
    assert_eq!(last.map(|e| e.at.edge), [end - 1, end, end]);
    assert!(matches!(last[1].kind, EventKind::Level { source: 13, .. }));
    assert!(matches!(last[2].kind, EventKind::Level { source: 28, .. }));
    pending.reset();
    pending.finish(None);
    assert_eq!(retained.events().len(), History::CAPACITY);
    pending.reset();
    pending.finish(Some(&mut retained));
    assert_eq!((retained.events().len(), retained.dropped()), (0, 0));
}

#[test]
fn pippin_dma_trace_orders_the_source_before_entry_and_acknowledgement_before_fall() {
    let mut program = crate::tests::with_channel_interrupt();
    program.start_channel().word(LOOP);
    let mut system = power_on(&program);
    let bus = trace(&mut system, 200);
    let mut history = History::default();
    system.pippin_finish_trace(Some(&mut history));
    let events: Vec<_> = history.events().copied().collect();
    let [mask, rise, entry, clear, fall] = events.as_slice() else {
        panic!("{events:?}");
    };
    let write_at = |offset| {
        bus.iter()
            .find(|e| e.address == IO_BASE + offset && matches!(e.transfer, Transfer::Write { .. }))
            .unwrap()
            .at
    };
    assert_eq!(mask.at, write_at(interrupt::MASK));
    assert_eq!(
        mask.kind,
        EventKind::Mask {
            before: 0,
            after: 1 << 8
        }
    );
    assert_eq!(
        rise.kind,
        EventKind::Level {
            source: 8,
            active: true
        }
    );
    assert_eq!(rise.at, entry.at);
    assert!(matches!(
        entry.kind,
        EventKind::Exception {
            cause: Exception::External,
            handler: 0xfff0_0500,
            srr1: 0x8040,
            ..
        }
    ));
    assert_eq!(clear.at, write_at(interrupt::CLEAR));
    assert_eq!(clear.kind, EventKind::Clear { value: 1 << 8 });
    assert_eq!(fall.at, clear.at);
    assert_eq!(
        fall.kind,
        EventKind::Level {
            source: 8,
            active: false
        }
    );
}

#[test]
fn fetches_and_narrow_stores_keep_the_pc_lanes_and_ram_alias() {
    let mut program = Program::new();
    program.set(1, 0x0040_0000).set(2, 0x1234_ABCD).words(&[
        0x9841_0000, // stb r2, 0(r1)
        0xB041_0002, // sth r2, 2(r1)
        0xA061_0002, // lhz r3, 2(r1)
        LOOP,
    ]);
    let mut system = power_on(&program);
    let events = trace(&mut system, 10);
    assert_eq!(events.len(), 10);
    assert_eq!(
        events[0],
        BusEvent {
            at: at(0),
            master: Master::Processor,
            pc: Some(RESET),
            address: RESET,
            region: Region::Rom(RESET - ROM_BASE),
            size: Size::Word,
            transfer: Transfer::Fetch(Ok(0x3C20_0040)),
        }
    );
    for (index, pc, offset, size, transfer) in [
        (5, RESET + 16, 0, Size::Byte, store(0xCD)),
        (7, RESET + 20, 2, Size::Half, store(0xABCD)),
        (9, RESET + 24, 2, Size::Half, Transfer::Read(Ok(0xABCD))),
    ] {
        assert_eq!(
            events[index],
            BusEvent {
                at: at(index as u64),
                master: Master::Processor,
                pc: Some(pc),
                address: 0x0040_0000 + offset,
                region: Region::Ram(0x200 + offset),
                size,
                transfer,
            }
        );
    }
    assert_eq!(system.machine().cpu().reg.gpr[3], 0xABCD);
}

#[test]
fn a_doubleword_is_one_beat_in_each_direction() {
    let mut program = Program::new();
    program
        .store(0x1000, 0x0123_4567)
        .store(0x1004, 0x89AB_CDEF)
        .set(4, 0x2040)
        .words(&[
            0x7C80_0124, // mtmsr r4 (enable floating point)
            0xC820_1000, // lfd f1, 0x1000(0)
            0xD820_1008, // stfd f1, 0x1008(0)
            LOOP,
        ]);
    let transfers: Vec<_> = trace(&mut power_on(&program), 60)
        .into_iter()
        .filter(|event| event.size == Size::Double)
        .map(|event| (event.address, event.transfer))
        .collect();
    let bits = 0x0123_4567_89AB_CDEF;
    assert_eq!(
        transfers,
        [(0x1000, Transfer::Read(Ok(bits))), (0x1008, store(bits))]
    );
}

#[test]
fn a_translated_split_store_resumes_without_repeating_a_byte() {
    let mut program = Program::new();
    // DBAT0 maps the first 128 KiB at 0x1000_0000 to physical zero.
    program
        .set(2, 0x1000_0003)
        .set(3, 2)
        .words(&[0x7C58_83A6, 0x7C79_83A6])
        .set(4, 0x0050)
        .word(0x7C80_0124)
        .store(0x1000_0FFE, 0x1234_5678)
        .word(LOOP);
    let mut whole = power_on(&program);
    let expected = trace(&mut whole, 50);
    let stores: Vec<_> = expected
        .iter()
        .filter(|event| matches!(event.transfer, Transfer::Write { .. }))
        .collect();
    assert_eq!(stores.len(), 4);
    for (index, byte) in [0x12, 0x34, 0x56, 0x78].into_iter().enumerate() {
        let event = stores[index];
        assert_eq!(event.at.edge, stores[0].at.edge + at(index as u64).edge);
        assert_eq!(event.pc, stores[0].pc);
        assert_eq!(event.address, 0xFFE + index as u32);
        assert_eq!((event.size, event.transfer), (Size::Byte, store(byte)));
    }
    let mut split = power_on(&program);
    let mut events = trace(&mut split, stores[2].at.edge / PippinTimebase::CORE_CLOCK);
    assert_eq!(events.last(), Some(stores[1]));
    let mut kept = split.slot();
    split.save(&mut kept).unwrap();
    run_to(&mut split, 50);
    split.load(&mut kept).unwrap();
    events.extend(trace(&mut split, 50));
    assert_eq!(events, expected);
    assert_eq!(hash(&mut split), hash(&mut whole));
}

#[test]
fn the_io_map_and_byte_order_are_those_of_the_access() {
    let mask = IO_BASE + 0x24;
    let mut program = Program::new();
    program
        .load_le(3, mask)
        .open_io()
        .store_le(mask, 0x1234_5678)
        .load_le(4, mask)
        .word(LOOP);
    let mut system = power_on(&program);
    let accesses: Vec<_> = trace(&mut system, 100)
        .into_iter()
        .filter(|event| event.address == mask)
        .map(|event| (event.region, event.transfer))
        .collect();
    let register = Region::Device(Unit::IoController, 0x24);
    assert_eq!(
        accesses,
        [
            (Region::Unknown, Transfer::Read(Ok(0xFFFF_FFFF))),
            (register, store(0x7856_3412)),
            (register, Transfer::Read(Ok(0x7856_3412))),
        ]
    );
    assert_eq!(system.machine().cpu().reg.gpr[4], 0x1234_5678);
    assert_eq!(system.machine().board().memory().unanswered, 1);
}

#[test]
fn watching_a_fifo_read_does_not_consume_a_second_byte() {
    let fifo = IO_BASE + 0x1_8020;
    let mut program = Program::new();
    program.open_io().set(1, fifo).words(&[
        0x3840_0012, // li r2, 0x12
        0x9841_0000, // stb r2, 0(r1)
        0x3840_0034, // li r2, 0x34
        0x9841_0000, // stb r2, 0(r1)
        0x8861_0000, // lbz r3, 0(r1)
        0x8881_0040, // lbz r4, 0x40(r1) (FIFO count)
        LOOP,
    ]);
    let mut system = power_on(&program);
    let transfers: Vec<_> = trace(&mut system, 100)
        .into_iter()
        .filter(|event| event.address == fifo)
        .map(|event| event.transfer)
        .collect();
    assert_eq!(
        transfers,
        [store(0x12), store(0x34), Transfer::Read(Ok(0x12))]
    );
    assert_eq!(system.machine().cpu().reg.gpr[3..5], [0x12, 1]);
    let mut plain = power_on(&program);
    run_to(&mut plain, 100);
    assert_eq!(hash(&mut system), hash(&mut plain));
}

#[test]
fn a_failed_fetch_is_visible_once_before_checkstop() {
    let mut program = Program::new();
    program.set(1, 0x8000_0000).words(&[
        0x7C28_03A6, // mtlr r1
        0x4E80_0020, // blr
    ]);
    let mut system = power_on(&program);
    let events = trace(&mut system, 100);
    assert!(system.machine().is_halted());
    assert_eq!(events.len(), 5);
    assert_eq!(events[4].address, 0x8000_0000);
    assert_eq!(events[4].region, Region::Unknown);
    assert_eq!(events[4].transfer, Transfer::Fetch(Err(BusFault)));
}

#[test]
fn channels_precede_the_processor_and_keep_descriptor_order() {
    let mut program = Program::new();
    program
        .open_io()
        .commands(0x2000, &STORE_AND_STOP)
        // Channel 0 loops over a no-op while channel 8 stores a word.
        .commands(0x4000, &[[0x600C_0000, 0, 0x4000]])
        .channel(0x2000)
        .store_le(IO_BASE + 0x800C, 0x4000)
        .store_le(IO_BASE + 0x8000, 0x8000_8000)
        .start_channel()
        .word(LOOP);
    let mut system = power_on(&program);
    let events = trace(&mut system, 200);
    let channel = Master::Channel(8);
    let dma: Vec<_> = events
        .iter()
        .filter(|event| event.master == channel)
        .collect();
    // Three descriptor reads, the store, status and count, then the stop.
    assert_eq!(dma.len(), 9);
    for (event, (address, size, transfer)) in dma.iter().zip([
        (0x2000, Size::Word, Transfer::Read(Ok(0x0400_3040))),
        (0x2004, Size::Word, Transfer::Read(Ok(0x0030_0000))),
        (0x2008, Size::Word, Transfer::Read(Ok(0x7856_3412))),
        (0x3000, Size::Word, store(0x7856_3412)),
        (0x200E, Size::Half, store(0x0084)),
        (0x200C, Size::Half, store(0x0400)),
    ]) {
        assert_eq!(
            (event.address, event.size, event.transfer),
            (address, size, transfer)
        );
        assert_eq!(event.region, Region::Ram(address));
        assert_eq!(event.pc, None);
    }
    let tied: Vec<_> = events
        .iter()
        .filter(|event| event.at == dma[0].at)
        .map(|event| event.master)
        .collect();
    assert!(tied.starts_with(&[Master::Channel(0)]));
    assert!(tied.ends_with(&[channel, channel, channel, channel, Master::Processor]));
    let mut plain = power_on(&program);
    run_to(&mut plain, 200);
    assert_eq!(hash(&mut system), hash(&mut plain));
}

#[test]
fn stopping_a_transfer_records_the_nested_writeback() {
    let mut program = Program::new();
    program
        .open_io()
        .commands(0x2000, &[[0x1000_0008, 0x3000, 0]])
        .store(0x3000, 0x1234_5678)
        .channel(0x2000)
        .start_channel()
        // The output buffer takes four bytes. Clear run before it drains.
        .store_le(IO_BASE + 0x8800, 0x8000_0000)
        .word(LOOP);
    let events = trace(&mut power_on(&program), 200);
    let data: Vec<_> = events
        .iter()
        .filter(|event| event.master == Master::Channel(8) && event.size == Size::Byte)
        .map(|event| (event.address, event.transfer))
        .collect();
    assert_eq!(
        data,
        [
            (0x3000, Transfer::Read(Ok(0x12))),
            (0x3001, Transfer::Read(Ok(0x34))),
            (0x3002, Transfer::Read(Ok(0x56))),
            (0x3003, Transfer::Read(Ok(0x78))),
        ]
    );
    let stop = events
        .iter()
        .find(|event| event.address == IO_BASE + 0x8800 && event.transfer == store(0x80))
        .unwrap();
    let tied: Vec<_> = events
        .iter()
        .filter(|event| event.at == stop.at)
        .map(|event| (event.master, event.address, event.transfer))
        .collect();
    assert_eq!(
        tied,
        [
            (Master::Channel(8), 0x200E, store(4)),
            (Master::Channel(8), 0x200C, store(0x0400)),
            (Master::Processor, IO_BASE + 0x8800, store(0x80)),
        ]
    );
}

#[test]
fn a_refused_part_leaves_only_the_committed_prefix_once() {
    for master in [Master::Processor, Master::Channel(8)] {
        let mut program = Program::new();
        match master {
            Master::Processor => {
                program.load_le(3, 0xF200_0000);
            }
            Master::Channel(_) => {
                // Three descriptor reads succeed in the part that refuses the store.
                program
                    .open_io()
                    .commands(0x2000, &[[0x4000_0004, 0xF100_0000, 0]])
                    .channel(0x2000)
                    .start_channel();
            }
        }
        program.word(LOOP);
        let mut system = power_on(&program);
        let mut events = trace(&mut system, 1);
        let mut recovery = system.slot();
        for _ in 0..2 {
            let outcome =
                system.run_pippin_observed(&mut Play, at(200), &mut recovery, &mut (), &mut events);
            let RunOutcome::UnknownHardware { cut, .. } = outcome else {
                panic!("{outcome:?}");
            };
            let refused = system.pippin_refused().unwrap();
            assert!(
                matches!(refused.refusal, Refusal::Access { master: who, .. } if who == master)
            );
            assert_eq!(cut, at(refused.clock));
            let mut plain = power_on(&program);
            assert_eq!(events, trace(&mut plain, refused.clock));
            assert_eq!(hash(&mut system), hash(&mut plain));
        }
    }
}
