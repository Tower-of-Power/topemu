// SPDX-License-Identifier: MPL-2.0
extern crate std;

use std::vec::Vec;

use crate::access::Port;
use crate::bus::{Bus, Purpose, Reply};
use crate::cpu::{Cpu, Event};
use crate::prefetch::{FAR, Queue};
use crate::regs::{CR0_PE, CR0_PG, Seg, gpr};

/// A bus cycle: clock of its start, what it does, address, whole word.
type Cycle = (u32, char, u32, bool);

/// 64 KiB of memory that is seen again at the top of the address space.
struct Board {
    memory: Vec<u8>,
    /// Clocks of the steps that are over.
    before: u32,
    log: Vec<Cycle>,
    /// Wait states of a fetch and of a data cycle.
    waits: (u32, u32),
}

impl Board {
    fn new(code: &[u8]) -> Self {
        let mut memory = std::vec![0x90; 0x1_0000];
        memory[START..][..code.len()].copy_from_slice(code);
        Self {
            memory,
            before: 0,
            log: Vec::new(),
            waits: (0, 0),
        }
    }

    fn note(&mut self, clock: u32, kind: char, address: u32, word: bool) {
        self.log.push((self.before + clock, kind, address, word));
    }
}

impl Bus for Board {
    fn read(&mut self, address: u32, word: bool, purpose: Purpose, clock: u32) -> Reply {
        let code = purpose == Purpose::Fetch;
        self.note(clock, if code { 'f' } else { 'r' }, address, word);
        let at = address as usize & 0xffff;
        Reply {
            value: u16::from_le_bytes([self.memory[at], self.memory[(at + 1) & 0xffff]]),
            wait: if code { self.waits.0 } else { self.waits.1 },
        }
    }

    fn write(&mut self, address: u32, value: u16, word: bool, _: Purpose, clock: u32) -> u32 {
        self.note(clock, 'w', address, word);
        let at = address as usize & 0xffff;
        for (at, byte) in (at..).zip(value.to_le_bytes()).take(1 + usize::from(word)) {
            self.memory[at] = byte;
        }
        self.waits.1
    }

    fn port_in(&mut self, port: u32, word: bool, clock: u32) -> Reply {
        self.note(clock, 'i', port, word);
        Reply {
            value: 0,
            wait: self.waits.1,
        }
    }

    fn port_out(&mut self, port: u32, _: u16, word: bool, clock: u32) -> u32 {
        self.note(clock, 'o', port, word);
        self.waits.1
    }

    fn hold_allowed(&mut self, _: bool, _: u32) {}

    fn interrupt_acknowledge(&mut self, _: bool, _: u32) -> Reply {
        unreachable!()
    }
}

const START: usize = 0x100;

/// A processor in real mode at `START`, with `CS`, `DS`, `ES` and `SS` at 0.
fn machine(code: &[u8]) -> (Cpu, Board) {
    let mut cpu = Cpu::reset();
    for seg in [Seg::Cs, Seg::Ds, Seg::Es, Seg::Ss] {
        cpu.registers.load_real(seg, 0);
    }
    cpu.registers.eip = START as u32;
    cpu.registers.gpr[gpr::ESP] = 0x800;
    cpu.registers.gpr[gpr::EBX] = 0x400;
    (cpu, Board::new(code))
}

/// Run steps. Returns the clocks of each, and the cycles with their clocks from
/// the first step on.
fn go(cpu: &mut Cpu, board: &mut Board, steps: usize) -> (Vec<u32>, Vec<Cycle>) {
    (board.before, board.log) = (0, Vec::new());
    let clocks = (0..steps)
        .map(|_| {
            let mut port = Port::new(board);
            assert_ne!(cpu.step(&mut port, false), Event::Shutdown);
            assert!(cpu.valid());
            let clocks = port.clock();
            board.before += clocks;
            clocks
        })
        .collect();
    (clocks, core::mem::take(&mut board.log))
}

/// Run code that has been fetched already.
fn ready(code: &[u8], waits: (u32, u32), steps: usize) -> (Vec<u32>, Vec<Cycle>) {
    let (mut cpu, mut board) = machine(code);
    cpu.warm(&mut board);
    board.waits = waits;
    go(&mut cpu, &mut board, steps)
}

/// Fetches of whole words, by clock and address.
fn fetches<const N: usize>(list: [(u32, u32); N]) -> Vec<Cycle> {
    list.map(|(clock, address)| (clock, 'f', address, true))
        .to_vec()
}

/// Fetches of words that follow each other, two clocks apart.
fn stream(clock: u32, address: u32, count: u32) -> Vec<Cycle> {
    (0..count)
        .map(|word| (clock + 2 * word, 'f', address + 2 * word, true))
        .collect()
}

#[test]
fn the_first_fetches_after_reset() {
    let (mut cpu, mut board) = (Cpu::reset(), Board::new(&[]));
    // NOPs. The first word ends at clock 2 and can be decoded at 5, so the
    // first instruction runs from 6 to 9. The queue fills without a gap.
    assert_eq!(
        go(&mut cpu, &mut board, 5),
        ([9, 3, 3, 3, 3].to_vec(), stream(0, 0xff_fff0, 8))
    );
}

#[test]
fn a_start_at_an_odd_address_fetches_the_whole_word() {
    let (mut cpu, mut board) = machine(&[]);
    cpu.registers.eip += 1;
    let (clocks, cycles) = go(&mut cpu, &mut board, 2);
    assert_eq!((clocks, cycles), ([9, 3].to_vec(), stream(0, 0x100, 6)));
}

#[test]
fn cycles_of_reads() {
    // The code is MOV and two NOPs. The queue is full, so every fetch waits for
    // the room of a word behind the instruction in execution.
    for (code, clocks, data, code_cycles) in [
        // MOV AX, [400h]: one cycle.
        (
            &[0x8b, 0x07][..],
            4,
            &[(1, 'r', 0x400, true)][..],
            [(3, 0x110), (7, 0x112)],
        ),
        // MOV AX, [401h]: a byte from each half of the bus.
        (
            &[0x8b, 0x47, 1],
            5,
            &[(1, 'r', 0x401, false), (3, 'r', 0x402, false)],
            [(5, 0x110), (7, 0x112)],
        ),
        // MOV EAX, [400h]
        (
            &[0x66, 0x8b, 0x07],
            5,
            &[(1, 'r', 0x400, true), (3, 'r', 0x402, true)],
            [(5, 0x110), (7, 0x112)],
        ),
    ] {
        let mut cycles = data.to_vec();
        cycles.extend(fetches(code_cycles));
        let expected = ([clocks, 3, 3].to_vec(), cycles);
        assert_eq!(ready(code, (0, 0), 3), expected, "{code:x?}");
    }
    // MOV EAX, [401h]: the order is that of U-4721.
    let (clocks, cycles) = ready(&[0x66, 0x8b, 0x47, 1], (0, 0), 1);
    assert_eq!(clocks, [7]);
    assert_eq!(
        cycles,
        [
            (1, 'r', 0x404, false),
            (3, 'r', 0x401, false),
            (5, 'r', 0x402, true)
        ]
    );
}

#[test]
fn a_write_goes_on_behind_its_instruction() {
    for (code, data) in [
        // MOV [400h], AX; MOV [401h], AX; MOV [400h], EAX
        (&[0x89, 0x07][..], &[(1, 'w', 0x400, true)][..]),
        (
            &[0x89, 0x47, 1],
            &[(1, 'w', 0x401, false), (3, 'w', 0x402, false)],
        ),
        (
            &[0x66, 0x89, 0x07],
            &[(1, 'w', 0x400, true), (3, 'w', 0x402, true)],
        ),
        (
            &[0x66, 0x89, 0x47, 1],
            &[
                (1, 'w', 0x404, false),
                (3, 'w', 0x401, false),
                (5, 'w', 0x402, true),
            ],
        ),
    ] {
        let (clocks, cycles) = ready(code, (0, 0), 3);
        assert_eq!(clocks, [2, 3, 3], "{code:x?}");
        assert_eq!(&cycles[..data.len()], data);
        // Fetches go on when the last cycle is over.
        let free = 1 + 2 * data.len() as u32;
        assert_eq!(cycles[data.len()], (free, 'f', 0x110, true));
    }
    // MOV [400h], AX twice and a read: only wait states make a difference to
    // the counts of 2, 2 and 4.
    let code = &[0x89, 0x07, 0x89, 0x07, 0x8b, 0x07];
    let data = |second, third| {
        [
            (1, 'w', 0x400, true),
            (second, 'w', 0x400, true),
            (third, 'r', 0x400, true),
        ]
    };
    let (clocks, cycles) = ready(code, (0, 0), 3);
    assert_eq!(
        (&clocks[..], &cycles[..3]),
        (&[2, 2, 4][..], &data(3, 5)[..])
    );
    let (clocks, cycles) = ready(code, (0, 2), 3);
    assert_eq!(
        (&clocks[..], &cycles[..3]),
        (&[2, 4, 8][..], &data(5, 9)[..])
    );
}

#[test]
fn port_cycles_end_before_the_instruction() {
    // IN AX, 40h and OUT 40h, AX with two wait states
    for (code, kind, clocks) in [([0xe5, 0x40], 'i', 12 + 2), ([0xe7, 0x40], 'o', 10 + 2)] {
        let mut cycles = [(1, kind, 0x40, true)].to_vec();
        cycles.extend(fetches([(5, 0x110)]));
        assert_eq!(ready(&code, (0, 2), 1), ([clocks].to_vec(), cycles));
    }
}

#[test]
fn a_fetch_that_has_begun_delays_a_read() {
    // NOP; MOV AX, [400h] with six wait states on a fetch. The NOP gives no
    // room for a word; the one behind it does, and its fetch at clock 3 holds
    // the bus until 11. The read asks for it at 7.
    let (clocks, cycles) = ready(&[0x90, 0x90, 0x8b, 0x07], (6, 0), 3);
    assert_eq!(clocks, [3, 3, 4 + 4]);
    assert_eq!(cycles[0], (3, 'f', 0x110, true));
    assert_eq!(cycles[1], (11, 'r', 0x400, true));
}

#[test]
fn a_transfer_refills_the_queue() {
    // JMP to 122h and 123h: the fetches start 5 clocks before the count without
    // its `m`, which the target pays.
    for target in [0x20, 0x21] {
        assert_eq!(
            ready(&[0xeb, target], (0, 0), 2),
            ([7, 1 + 3].to_vec(), stream(2, 0x122, 5))
        );
    }
    // The target waits for its word.
    assert_eq!(
        ready(&[0xeb, 0x20], (2, 0), 2),
        (
            [7, 2 + 1 + 3].to_vec(),
            fetches([(2, 0x122), (6, 0x124), (10, 0x126)])
        )
    );
}

#[test]
fn an_entry_and_its_return_refill_the_queue() {
    // INT 20h, IRET in the handler, NOP
    let (mut cpu, mut board) = machine(&[0xcd, 0x20]);
    board.memory[0x80..0x84].copy_from_slice(&[0, 3, 0, 0]);
    board.memory[0x300] = 0xcf;
    cpu.warm(&mut board);
    let (clocks, cycles) = go(&mut cpu, &mut board, 3);
    assert_eq!(clocks, [37, 24, 4 + 3]);
    let code: Vec<_> = cycles.into_iter().filter(|c| c.1 == 'f').collect();
    // One word 10 clocks before the end of the entry, the next one before it.
    // Then from 2 clocks before the end of the return.
    let mut expected = fetches([(27, 0x300), (36, 0x302)]);
    expected.extend(stream(59, 0x102, 5));
    assert_eq!(code, expected);
}

#[test]
fn a_write_does_not_change_the_queue() {
    // MOV byte [105h], INC AX: the NOP there has been fetched.
    let code = [0xc6, 0x06, 0x05, 0x01, 0x40, 0x90];
    let (mut cpu, mut board) = machine(&code);
    cpu.warm(&mut board);
    go(&mut cpu, &mut board, 2);
    assert_eq!((board.memory[0x105], cpu.registers.eip), (0x40, 0x106));
    assert_eq!(cpu.registers.gpr[gpr::EAX], 0);
    // A transfer to the next instruction brings the new byte.
    let code = [0xc6, 0x06, 0x07, 0x01, 0x40, 0xeb, 0, 0x90];
    let (mut cpu, mut board) = machine(&code);
    cpu.warm(&mut board);
    go(&mut cpu, &mut board, 3);
    assert_eq!(cpu.registers.gpr[gpr::EAX], 1);
}

#[test]
fn a_repeated_string_over_itself_runs_to_its_end() {
    // REP STOSB from its own first byte, NOP
    let (mut cpu, mut board) = machine(&[0xf3, 0xaa]);
    cpu.registers.gpr[gpr::EAX] = 0x40;
    cpu.registers.gpr[gpr::ECX] = 4;
    cpu.registers.gpr[gpr::EDI] = START as u32;
    cpu.warm(&mut board);
    go(&mut cpu, &mut board, 5);
    assert_eq!(
        &board.memory[START..START + 5],
        [0x40, 0x40, 0x40, 0x40, 0x90]
    );
    // Both the elements and the NOP came from the queue.
    assert_eq!(cpu.registers.eip, START as u32 + 3);
    assert_eq!(cpu.registers.gpr[gpr::EAX], 0x40);
}

#[test]
fn fetches_stop_at_the_limit_of_the_segment() {
    let (mut cpu, mut board) = machine(&[]);
    cpu.registers.seg[Seg::Cs as usize].limit = 0x104;
    let (_, cycles) = go(&mut cpu, &mut board, 5);
    assert_eq!(cycles, stream(0, 0x100, 3));
}

#[test]
fn fetches_stop_at_a_page_without_a_translation() {
    let (mut cpu, mut board) = machine(&[]);
    // A directory at 2000h, and a table at 3000h that maps the first pages to
    // themselves. All of them are marked as accessed.
    board.memory[0x2000..0x2004].copy_from_slice(&[0x27, 0x30, 0, 0]);
    for page in 0..2 {
        board.memory[0x3000 + 4 * page..][..4].copy_from_slice(&[0x27, 16 * page as u8, 0, 0]);
    }
    cpu.registers.cr0 |= CR0_PE | CR0_PG;
    cpu.registers.cr3 = 0x2000;
    cpu.registers.eip = 0xffc;
    let walk = |clock, entry| {
        [0x2000, 0x2002, entry, entry + 2]
            .into_iter()
            .zip((clock..).step_by(2))
            .map(|(address, clock)| (clock, 'r', address, true))
            .collect::<Vec<_>>()
    };
    // The walk for the second page comes with the first byte of it, at the end
    // of the fourth NOP.
    let (clocks, cycles) = go(&mut cpu, &mut board, 5);
    assert_eq!(clocks, [8 + 9, 3, 3, 3, 8 + 9]);
    let expected = [walk(0, 0x3000), stream(8, 0xffc, 2), walk(26, 0x3004)].concat();
    assert_eq!(&cycles[..10], &expected[..]);
    assert_eq!(cycles[10], (34, 'f', 0x1000, true));
}

#[test]
fn a_locked_instruction_keeps_the_bus() {
    // LOCK INC word [400h]
    let (clocks, cycles) = ready(&[0xf0, 0xff, 0x07], (0, 0), 1);
    assert_eq!(clocks, [6]);
    let data = [(1, 'r', 0x400, true), (3, 'w', 0x400, true)];
    assert_eq!(cycles, [&data[..], &fetches([(5, 0x110)])].concat());
}

#[test]
fn a_halt_stops_the_fetches() {
    // HLT with an empty queue: the fetches end two clocks after its start.
    let (mut cpu, mut board) = machine(&[0xf4]);
    let (clocks, cycles) = go(&mut cpu, &mut board, 2);
    assert_eq!(clocks, [6 + 5, 0]);
    assert_eq!(cycles, stream(0, 0x100, 4));
}

/// A machine in protected mode whose first 16 pages map to themselves.
fn paging(code: &[u8]) -> (Cpu, Board) {
    let (mut cpu, mut board) = machine(code);
    board.memory[0x2000..0x2004].copy_from_slice(&[0x67, 0x30, 0, 0]);
    for page in 0..16 {
        board.memory[0x3000 + 4 * page..][..4].copy_from_slice(&[0x67, 16 * page as u8, 0, 0]);
    }
    cpu.registers.cr0 |= CR0_PE | CR0_PG;
    cpu.registers.cr3 = 0x2000;
    (cpu, board)
}

#[test]
fn a_new_directory_stops_the_fetches_of_the_old_one() {
    // MOV CR3, EAX with a directory at 4000h that maps the code to page 5.
    let (mut cpu, mut board) = paging(&[0x0f, 0x22, 0xd8]);
    board.memory[0x4000..0x4004].copy_from_slice(&[0x67, 0x60, 0, 0]);
    board.memory[0x6000..0x6004].copy_from_slice(&[0x67, 0x50, 0, 0]);
    // INC BX where the old page has NOP.
    board.memory[0x5100..0x5140].fill(0x43);
    cpu.registers.gpr[gpr::EAX] = 0x4000;
    let (_, cycles) = go(&mut cpu, &mut board, 1);
    let old = cycles.iter().rfind(|c| c.1 == 'f').unwrap().2 + 2;
    let (_, cycles) = go(&mut cpu, &mut board, 40);
    // The old bytes run first, and then those of the new page.
    let first = cycles.iter().find(|c| c.1 == 'f').unwrap();
    assert_eq!(first.2, 0x5000 + old);
    let fetched = 0x100 + 3 + 40 - old;
    assert_eq!(cpu.registers.gpr[gpr::EBX], 0x400 + fetched);
}

#[test]
fn a_page_walk_for_data_goes_before_a_fetch() {
    // MOV AX, [1400h], whose page is not in the cache, behind a full queue
    let (mut cpu, mut board) = paging(&[0x90, 0x90, 0x90, 0x90, 0x8b, 0x07]);
    cpu.registers.gpr[gpr::EBX] = 0x1400;
    go(&mut cpu, &mut board, 4);
    let (_, cycles) = go(&mut cpu, &mut board, 1);
    assert_eq!(cycles[0], (1, 'r', 0x2000, true));
}

#[test]
fn fetches_stop_at_the_end_of_the_address_space() {
    let (mut cpu, mut board) = machine(&[]);
    cpu.registers.seg[Seg::Cs as usize].limit = u32::MAX;
    cpu.registers.seg[Seg::Cs as usize].big = true;
    cpu.registers.eip = 0xffff_fffc;
    let (_, cycles) = go(&mut cpu, &mut board, 4);
    assert_eq!(cycles, stream(0, 0xff_fffc, 2));
}

#[test]
fn a_very_long_step_keeps_the_times_in_range() {
    // A board may let a halted processor sleep for long.
    for clocks in [1 << 31, u32::MAX] {
        let mut queue = Queue::new();
        for _ in 0..3 {
            queue.end(clocks, 0);
            assert_eq!((queue.free(), queue.decoded()), (0, 0));
        }
    }
}

#[test]
fn an_impossible_queue_is_refused() {
    let mut good = Queue::new();
    good.restart::<Board>(0xffff_fff6);
    assert!(good.valid());
    // An instruction of 15 bytes and all the room behind it, across the end of
    // the address space.
    good.behind = 5;
    good.next = 20;
    good.free = 100;
    assert!(good.valid());
    let changes: [fn(&mut Queue); 9] = [
        |q| q.behind = 6,
        |q| q.behind = q.head - 1,
        |q| q.next = 22,
        |q| q.next = q.head - 4,
        |q| q.next = 19,
        |q| q.free = -1,
        |q| q.free = FAR as i32,
        |q| q.decoded = FAR as i32,
        |q| q.usable[3] = i32::MAX,
    ];
    for (index, change) in changes.into_iter().enumerate() {
        let mut queue = good;
        change(&mut queue);
        assert!(!queue.valid(), "{index}");
    }
}
