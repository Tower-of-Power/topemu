// SPDX-License-Identifier: MPL-2.0
//! Hand-derived expectations from the V810 header. Await #637 for oracle data.
#[path = "vectors/control.rs"]
mod control;
#[path = "vectors/datapath.rs"]
mod datapath;
#[path = "vectors/fpp.rs"]
mod fpp;
#[path = "vectors/strings.rs"]
mod strings;
#[path = "../../../testroms/pcfx/v810.rs"]
mod v810;

use std::collections::BTreeMap;
use top_state::{Pod, Put, xxh64};
use top_v810::{
    Beat, Bus, BusResult, BusState, Cpu, Event, Exception, Grant, Retirement, Snapshot, Space,
    WordBus,
};
use v810::Asm;

const START: u32 = 0x1000;

#[derive(Clone, Debug)]
struct Board {
    memory: BTreeMap<u32, u8>,
    io: BTreeMap<u32, u8>,
    fetch: WordBus,
    read: WordBus,
    write: WordBus,
    ports: WordBus,
    cache_enable: bool,
    wait: u64,
    effects: Vec<(u64, Beat, BusResult)>,
}

impl Default for Board {
    fn default() -> Self {
        Self {
            memory: BTreeMap::new(),
            io: BTreeMap::new(),
            fetch: WordBus::Native32,
            read: WordBus::Native32,
            write: WordBus::Native32,
            ports: WordBus::Split16,
            cache_enable: true,
            wait: 0,
            effects: Vec::new(),
        }
    }
}

impl Bus for Board {
    fn word_bus(&self, space: Space, _: u32, write: bool) -> WordBus {
        match (space, write) {
            (Space::Fetch, _) => self.fetch,
            (Space::Memory, false) => self.read,
            (Space::Memory, true) => self.write,
            (Space::Io, _) => self.ports,
        }
    }
    fn cache_enabled(&self) -> bool {
        self.cache_enable
    }
}

fn read(bytes: &BTreeMap<u32, u8>, address: u32, len: u32) -> u32 {
    (0..len)
        .map(|offset| {
            u32::from(
                bytes
                    .get(&address.wrapping_add(offset))
                    .copied()
                    .unwrap_or_default(),
            ) << (8 * offset)
        })
        .fold(0, |a, b| a | b)
}

fn load(bytes: &mut BTreeMap<u32, u8>, address: u32, data: &[u8]) {
    for (offset, value) in (0u32..).zip(data.iter().copied()) {
        bytes.insert(address.wrapping_add(offset), value);
    }
}

impl Board {
    fn apply(&mut self, now: u64, beat: Beat) -> BusResult {
        let map = if beat.space == Space::Io {
            &mut self.io
        } else {
            &mut self.memory
        };
        let len = beat.width.bytes();
        let result = if let Some(data) = beat.write {
            load(map, beat.address, &data.to_le_bytes()[..len as usize]);
            BusResult::Written
        } else {
            BusResult::Read(read(map, beat.address, len))
        };
        self.effects.push((now, beat, result));
        result
    }

    fn program(&mut self, pc: u32, asm: Asm) {
        load(&mut self.memory, pc, &asm.finish());
    }
    fn word(&mut self, addr: u32, data: u32) {
        load(&mut self.memory, addr, &data.to_le_bytes());
    }
    fn inspect(&self, addr: u32) -> u32 {
        read(&self.memory, addr, 4)
    }
}

#[derive(Clone, Default)]
struct Machine {
    cpu: Cpu,
    board: Board,
    now: u64,
    clocks: u64,
    exceptions: Vec<Exception>,
    /// Independent test-board arbiter state, also copied when restoring.
    receipt: Option<BusState>,
}

impl Machine {
    fn new(asm: Asm, registers: &[(u8, u32)]) -> Self {
        let mut machine = Self::default();
        assert!(machine.cpu.set_pc(START));
        machine.board.program(START, asm);
        for &(register, value) in registers {
            assert!(machine.cpu.set_register(register, value));
        }
        machine
    }

    fn one(opcode: u8, x: u8, y: u8, tail: Option<u16>, a: u32, b: u32, status: u32) -> Self {
        let mut asm = Asm::new();
        asm.op16(0x1c, 5, 3);
        if let Some(tail) = tail {
            asm.op32(opcode, x, y, tail);
        } else {
            asm.op16(opcode, x, y);
        }
        let mut machine = Self::new(asm, &[(1, b), (2, a), (3, status)]);
        machine.retire();
        machine.clocks = 0;
        machine.now = 0;
        machine.board.effects.clear();
        machine
    }

    fn cpu_event(&mut self) -> Event {
        let event = self.cpu.advance(&self.board);
        if matches!(self.receipt, Some(BusState::Applied(..))) {
            self.receipt = None;
        }
        match event {
            Event::Clock => {
                self.clocks += 1;
                self.now += 1;
            }
            Event::Exception(exception) => self.exceptions.push(exception),
            Event::Request(beat) => self.receipt = Some(BusState::Request(beat)),
            _ => {}
        }
        event
    }

    fn grant(&mut self, beat: Beat) -> Grant {
        let grant = Grant {
            beat,
            token: beat.sequence ^ 0xfeed,
        };
        self.cpu.grant(grant).unwrap();
        self.receipt = Some(BusState::Granted(grant));
        self.now += self.board.wait;
        grant
    }

    fn apply(&mut self, grant: Grant) {
        let result = self.board.apply(self.now, grant.beat);
        self.cpu.complete_bus(grant, result).unwrap();
        self.receipt = Some(BusState::Applied(grant, result));
    }

    fn next(&mut self) -> Event {
        let event = self.cpu_event();
        if let Event::Request(beat) = event {
            let grant = self.grant(beat);
            self.apply(grant);
        }
        event
    }

    fn retire(&mut self) -> Retirement {
        for _ in 0..8192 {
            match self.next() {
                Event::Retired(retirement) => return retirement,
                Event::Halted(halt) => panic!("unexpected halt {halt:?}"),
                _ => {}
            }
        }
        panic!("no retirement within the fixture bound");
    }

    fn reg(&self, reg: usize) -> u32 {
        self.cpu.registers()[reg]
    }
    fn status(&self) -> u32 {
        self.cpu.system_register(5)
    }

    fn round_trip(&mut self) {
        let bytes = snapshot_bytes(&self.cpu);
        let mut read = bytes.as_slice();
        let mut snapshot = Snapshot::default();
        snapshot.get(&mut read).unwrap();
        assert!(read.is_empty());
        let mut restored = Cpu::new();
        restored
            .restore(snapshot, self.receipt)
            .unwrap_or_else(|error| {
                panic!(
                    "restore failed at {:?} {:?}: {error:?}",
                    self.cpu.continuation(),
                    self.receipt
                )
            });
        self.cpu = restored;
    }

    fn retire_with_cuts(&mut self) -> Retirement {
        for _ in 0..8192 {
            self.round_trip();
            match self.cpu_event() {
                Event::Retired(retired) => return retired,
                Event::Request(beat) => {
                    self.round_trip();
                    let grant = self.grant(beat);
                    self.round_trip();
                    assert_eq!(self.cpu_event(), Event::Waiting(grant));
                    self.apply(grant);
                    self.round_trip();
                    assert!(self.cpu.complete_bus(grant, BusResult::Written).is_err());
                }
                event => assert!(!matches!(event, Event::Halted(_))),
            }
        }
        panic!("no retirement with cuts within the fixture bound")
    }
}

#[derive(Default)]
struct Bytes(Vec<u8>);
impl Put for Bytes {
    fn put(&mut self, value: &[u8]) {
        self.0.extend_from_slice(value);
    }
}

fn snapshot_bytes(cpu: &Cpu) -> Vec<u8> {
    let mut bytes = Bytes::default();
    cpu.snapshot().put(&mut bytes);
    bytes.0
}

/// Same consumer for spec vectors and #637: construct the initial machine
/// from the producer's inputs and compare architectural observation and ordered
/// beats. Timing comparison can be omitted for a producer that supplies no
/// CPU clocks. Neither this hook nor the fixtures require an installed oracle.
fn check_vector(mut machine: Machine, expected: &Vector<'_>) {
    let retirement = machine.retire();
    assert_eq!(retirement.next_pc, expected.next_pc);
    assert_eq!(machine.status(), expected.psw);
    assert_eq!(
        machine.exceptions.last().map(|exception| exception.code),
        expected.exception
    );
    for &(register, value) in expected.registers {
        assert_eq!(machine.reg(register), value);
    }
    if let Some(clocks) = expected.clocks {
        assert_eq!(machine.clocks, clocks);
    }
    if let Some(beats) = expected.beats {
        let actual: Vec<_> = machine
            .board
            .effects
            .iter()
            .map(|&(_, beat, result)| (beat.space, beat.address, beat.width, beat.write, result))
            .collect();
        assert_eq!(actual, beats);
    }
}

type ObservedBeat = (Space, u32, top_v810::Width, Option<u32>, BusResult);

struct Vector<'a> {
    next_pc: u32,
    psw: u32,
    exception: Option<u16>,
    registers: &'a [(usize, u32)],
    clocks: Option<u64>,
    beats: Option<&'a [ObservedBeat]>,
}

fn compare_cuts(machine: Machine) -> Machine {
    let mut reference = machine.clone();
    let mut restored = machine;
    assert_eq!(reference.retire(), restored.retire_with_cuts());
    let prefix = snapshot_bytes(&reference.cpu);
    let resumed = snapshot_bytes(&restored.cpu);
    assert_eq!(xxh64(0, &prefix), xxh64(0, &resumed));
    assert_eq!(prefix, resumed);
    assert_eq!(reference.board.effects, restored.board.effects);
    assert_eq!(reference.board.memory, restored.board.memory);
    assert_eq!(reference.board.io, restored.board.io);
    assert_eq!(reference.now, restored.now);
    restored
}

#[test]
fn debugger_refuses_an_extension_already_delivered_with_the_opcode() {
    let mut code = Asm::new();
    code.op32(0x28, 0, 2, 0x1234); // MOVEA $1234,r0,r2
    let mut m = Machine::new(code, &[]);
    assert!(m.cpu.set_system_register(24, 2));
    assert_eq!(m.next(), Event::Instruction(START));
    assert_eq!(m.next(), Event::Clock);
    assert_eq!(m.next(), Event::Clock);
    assert!(matches!(m.next(), Event::Request(_)));
    assert!(matches!(m.receipt, Some(BusState::Applied(..))));
    let before = snapshot_bytes(&m.cpu);
    assert!(
        !m.cpu
            .debug_edit_instruction(&m.board, [None, None, Some(5), None])
    );
    assert_eq!(snapshot_bytes(&m.cpu), before);
    m.retire_with_cuts();
    assert_eq!(m.reg(2), 0x1234);
}

#[test]
fn debugger_keeps_an_issued_extension_fetch_only_for_a_long_replacement() {
    let mut code = Asm::new();
    code.op32(0x28, 0, 2, 0x1234); // MOVEA $1234,r0,r2
    let mut m = Machine::new(code, &[]);
    assert_eq!(m.next(), Event::Instruction(START));
    assert!(matches!(m.next(), Event::Request(_)));
    assert_eq!(m.next(), Event::Clock);
    // The tail is prepared but has not reached the board. A short MOV
    // may still replace the whole instruction.
    let short = [Some(0x47), Some(0x40), None, None];
    let mut early = m.clone();
    assert!(early.cpu.debug_edit_instruction(&early.board, short));
    assert_eq!(early.retire_with_cuts().next_pc, START + 2);
    assert_eq!(early.reg(2), 7);
    assert_eq!(early.board.effects.len(), 1);

    assert_eq!(m.cpu_event(), Event::Clock);
    let Event::Request(beat) = m.cpu_event() else {
        panic!("missing extension request");
    };
    let grant = m.grant(beat);
    let before = snapshot_bytes(&m.cpu);
    assert!(!m.cpu.debug_edit_instruction(&m.board, short));
    assert_eq!(snapshot_bytes(&m.cpu), before);
    // Change the destination to r3 and preserve the original receipt.
    assert!(
        m.cpu
            .debug_edit_instruction(&m.board, [Some(0x60), None, None, None])
    );
    m.round_trip();
    m.apply(grant);
    assert_eq!(m.retire_with_cuts().next_pc, START + 4);
    assert_eq!(m.reg(2), 0);
    assert_eq!(m.reg(3), 0x1234);
    assert_eq!(m.board.effects.len(), 2);
}

#[test]
fn mailbox_program_from_reset() {
    let mut m = Machine::default();
    load(&mut m.board.memory, v810::BOOT_BASE, &v810::mailbox_image());
    for _ in 0..30 {
        m.retire();
        if m.board.inspect(v810::MAILBOX_ADDR + 4) == v810::MAILBOX_PASS {
            break;
        }
    }
    assert_eq!(m.board.inspect(v810::MAILBOX_ADDR), v810::MAILBOX_MAGIC);
    assert_eq!(m.board.inspect(v810::MAILBOX_ADDR + 4), v810::MAILBOX_PASS);
    assert_eq!(
        m.board.inspect(v810::MAILBOX_ADDR + 8),
        v810::MAILBOX_RESULT
    );
}
