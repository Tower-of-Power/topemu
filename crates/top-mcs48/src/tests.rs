// SPDX-License-Identifier: MPL-2.0
//! Unit tests. The opcode chart and the instruction examples are taken
//! from the manual (crate reference \[1] ch. 4), not from the decoder.

use top_state::{Pod, Put, StateError, Stateful};

use crate::{
    Bus, ExpanderOp, Fetch, Inputs, Mcs48, Mnemonic, Model, Operand, Phase, Port, ProgramSource,
    Registers, Step, TABLE, TimerMode, VECTOR_EXTERNAL, VECTOR_TIMER,
};

/// Columns 0 to 7 of the manual's opcode chart, one row per high nibble.
const CHART_LOW: [[&str; 8]; 16] = [
    ["NOP", "?", "OUTL", "ADD", "JMP", "EN", "?", "DEC"],
    ["INC", "INC", "JB", "ADDC", "CALL", "DIS", "JTF", "INC"],
    ["XCH", "XCH", "?", "MOV", "JMP", "EN", "JNT0", "CLR"],
    ["XCHD", "XCHD", "JB", "?", "CALL", "DIS", "JT0", "CPL"],
    ["ORL", "ORL", "MOV", "ORL", "JMP", "STRT", "JNT1", "SWAP"],
    ["ANL", "ANL", "JB", "ANL", "CALL", "STRT", "JT1", "DA"],
    ["ADD", "ADD", "MOV", "?", "JMP", "STOP", "?", "RRC"],
    ["ADDC", "ADDC", "JB", "?", "CALL", "ENT0", "JF1", "RR"],
    ["MOVX", "MOVX", "?", "RET", "JMP", "CLR", "JNI", "?"],
    ["MOVX", "MOVX", "JB", "RETR", "CALL", "CPL", "JNZ", "CLR"],
    ["MOV", "MOV", "?", "MOVP", "JMP", "CLR", "?", "CPL"],
    ["MOV", "MOV", "JB", "JMPP", "CALL", "CPL", "JF0", "?"],
    ["?", "?", "?", "?", "JMP", "SEL", "JZ", "MOV"],
    ["XRL", "XRL", "JB", "XRL", "CALL", "SEL", "?", "MOV"],
    ["?", "?", "?", "MOVP3", "JMP", "SEL", "JNC", "RL"],
    ["MOV", "MOV", "JB", "?", "CALL", "SEL", "JC", "RLC"],
];

/// Columns 8 to F of the chart: the register forms, and the port and
/// expander instructions in rows 0, 3, 8 and 9.
const CHART_HIGH: [[&str; 8]; 16] = [
    ["INS", "IN", "IN", "?", "MOVD", "MOVD", "MOVD", "MOVD"],
    ["INC"; 8],
    ["XCH"; 8],
    ["?", "OUTL", "OUTL", "?", "MOVD", "MOVD", "MOVD", "MOVD"],
    ["ORL"; 8],
    ["ANL"; 8],
    ["ADD"; 8],
    ["ADDC"; 8],
    ["ORL", "ORL", "ORL", "?", "ORLD", "ORLD", "ORLD", "ORLD"],
    ["ANL", "ANL", "ANL", "?", "ANLD", "ANLD", "ANLD", "ANLD"],
    ["MOV"; 8],
    ["MOV"; 8],
    ["DEC"; 8],
    ["XRL"; 8],
    ["DJNZ"; 8],
    ["MOV"; 8],
];

/// Whether the manual lists the opcode as a two-byte instruction.
fn two_bytes(opcode: u8) -> bool {
    let high = opcode >> 4;
    match opcode & 0x0f {
        // MOV @Ri,#n.
        0x0 | 0x1 => high == 0xb,
        // JBb.
        0x2 => high & 1 == 1,
        // ADD, ADDC, MOV, ORL, ANL, XRL with an immediate.
        0x3 => matches!(high, 0x0 | 0x1 | 0x2 | 0x4 | 0x5 | 0xd),
        // JMP and CALL.
        0x4 => true,
        // Conditional jumps.
        0x6 => !matches!(high, 0x0 | 0x6 | 0xa | 0xd),
        0x5 | 0x7 => false,
        // ORL/ANL BUS,P1,P2 with an immediate; MOV Rr,#n; DJNZ.
        low => match high {
            0x8 | 0x9 => low <= 0xa,
            0xb | 0xe => true,
            _ => false,
        },
    }
}

/// Whether the manual lists the opcode with two machine cycles. Every
/// two-byte instruction has two; so have the port, expander, external
/// memory, return and table instructions.
fn two_cycles(opcode: u8) -> bool {
    two_bytes(opcode)
        || matches!(
            opcode,
            0x02 | 0x08..=0x0a
                | 0x0c..=0x0f
                | 0x39
                | 0x3a
                | 0x3c..=0x3f
                | 0x80
                | 0x81
                | 0x83
                | 0x8c..=0x8f
                | 0x90
                | 0x91
                | 0x93
                | 0x9c..=0x9f
                | 0xa3
                | 0xb3
                | 0xe3
        )
}

#[test]
fn table_matches_the_manual_chart() {
    for opcode in 0..=u8::MAX {
        let entry = TABLE[usize::from(opcode)];
        let row = usize::from(opcode >> 4);
        let column = usize::from(opcode & 0x0f);
        let expected = if column < 8 {
            CHART_LOW[row][column]
        } else {
            CHART_HIGH[row][column - 8]
        };
        assert_eq!(entry.mnemonic.name(), expected, "opcode {opcode:#04x}");
        if entry.is_defined() {
            assert_eq!(
                entry.bytes == 2,
                two_bytes(opcode),
                "bytes of {opcode:#04x}"
            );
            assert_eq!(
                entry.cycles == 2,
                two_cycles(opcode),
                "cycles of {opcode:#04x}"
            );
        } else {
            assert_eq!((entry.bytes, entry.cycles), (1, 1));
        }
    }
}

#[test]
fn operand_forms_of_the_irregular_opcodes() {
    let cases = [
        (0x05_u8, Mnemonic::En, Operand::I),
        (0x15, Mnemonic::Dis, Operand::I),
        (0x25, Mnemonic::En, Operand::Tcnti),
        (0x35, Mnemonic::Dis, Operand::Tcnti),
        (0x45, Mnemonic::Strt, Operand::Counter),
        (0x55, Mnemonic::Strt, Operand::Timer),
        (0x65, Mnemonic::Stop, Operand::Tcnt),
        (0x85, Mnemonic::Clr, Operand::F0),
        (0x95, Mnemonic::Cpl, Operand::F0),
        (0xa5, Mnemonic::Clr, Operand::F1),
        (0xb5, Mnemonic::Cpl, Operand::F1),
        (0x97, Mnemonic::Clr, Operand::Carry),
        (0xa7, Mnemonic::Cpl, Operand::Carry),
        (0xc5, Mnemonic::Sel, Operand::RegisterBank(0)),
        (0xd5, Mnemonic::Sel, Operand::RegisterBank(1)),
        (0xe5, Mnemonic::Sel, Operand::MemoryBank(0)),
        (0xf5, Mnemonic::Sel, Operand::MemoryBank(1)),
        (0x42, Mnemonic::Mov, Operand::ATimer),
        (0x62, Mnemonic::Mov, Operand::TimerA),
        (0xc7, Mnemonic::Mov, Operand::APsw),
        (0xd7, Mnemonic::Mov, Operand::PswA),
        (0x09, Mnemonic::In, Operand::APort(1)),
        (0x0a, Mnemonic::In, Operand::APort(2)),
        (0x39, Mnemonic::Outl, Operand::PortA(1)),
        (0x3a, Mnemonic::Outl, Operand::PortA(2)),
        (0x0c, Mnemonic::Movd, Operand::AExpander(4)),
        (0x3f, Mnemonic::Movd, Operand::ExpanderA(7)),
        (0x8d, Mnemonic::Orld, Operand::ExpanderA(5)),
        (0x9e, Mnemonic::Anld, Operand::ExpanderA(6)),
        (0x81, Mnemonic::Movx, Operand::AInd(1)),
        (0x90, Mnemonic::Movx, Operand::IndA(0)),
        (0x12, Mnemonic::Jb, Operand::BitAddr8(0)),
        (0xf2, Mnemonic::Jb, Operand::BitAddr8(7)),
        (0x04, Mnemonic::Jmp, Operand::Addr11(0)),
        (0xe4, Mnemonic::Jmp, Operand::Addr11(7)),
        (0xf4, Mnemonic::Call, Operand::Addr11(7)),
        (0xab, Mnemonic::Mov, Operand::RegA(3)),
        (0xfe, Mnemonic::Mov, Operand::AReg(6)),
    ];
    for (opcode, mnemonic, operand) in cases {
        let entry = TABLE[usize::from(opcode)];
        assert_eq!((entry.mnemonic, entry.operand), (mnemonic, operand));
    }
}

/// A board with 4 KiB of program memory and 256 bytes behind `MOVX`.
struct Board {
    program: [u8; 0x1000],
    external: [u8; 256],
    inputs: Inputs,
    outside: [u8; 2],
    latches: [u8; 2],
    bus_out: u8,
    last_source: ProgramSource,
    expander: (u8, u8),
    /// Position of the last latch change, in states.
    states: u8,
    /// Pin levels that a `MOVX` write produces.
    after_write: Option<Inputs>,
}

impl Board {
    fn new() -> Self {
        Self {
            program: [0; 0x1000],
            external: [0; 256],
            inputs: Inputs::default(),
            outside: [0xff; 2],
            latches: [0xff; 2],
            bus_out: 0xff,
            last_source: ProgramSource::Internal,
            expander: (0, 0),
            states: 0xff,
            after_write: None,
        }
    }

    fn with(at: u16, bytes: &[u8]) -> Self {
        let mut board = Self::new();
        board.load(at, bytes);
        board
    }

    fn load(&mut self, at: u16, bytes: &[u8]) {
        let start = usize::from(at);
        self.program[start..start + bytes.len()].copy_from_slice(bytes);
    }
}

const fn index(port: Port) -> usize {
    match port {
        Port::P1 => 0,
        Port::P2 => 1,
    }
}

impl Bus for Board {
    fn inputs(&mut self) -> Inputs {
        self.inputs
    }
    fn program(&mut self, address: u16, _kind: Fetch, source: ProgramSource) -> u8 {
        self.last_source = source;
        self.program[usize::from(address)]
    }
    fn read_external(&mut self, address: u8) -> u8 {
        self.external[usize::from(address)]
    }
    fn write_external(&mut self, address: u8, data: u8) {
        self.external[usize::from(address)] = data;
        if let Some(inputs) = self.after_write {
            self.inputs = inputs;
        }
    }
    fn read_bus(&mut self) -> u8 {
        0x5a
    }
    fn write_bus(&mut self, data: u8, states: u8) {
        self.bus_out = data;
        self.states = states;
    }
    fn read_port(&mut self, port: Port) -> u8 {
        self.outside[index(port)]
    }
    fn write_port(&mut self, port: Port, latch: u8, states: u8) {
        self.latches[index(port)] = latch;
        self.states = states;
    }
    fn expander(&mut self, op: ExpanderOp, port: u8, data: u8) -> u8 {
        self.expander = (port, data);
        if op == ExpanderOp::Read { 0xfb } else { 0 }
    }
}

/// Runs machine cycles until an instruction completes.
fn step(cpu: &mut Mcs48, board: &mut Board) -> Step {
    loop {
        let result = cpu.cycle(board);
        if matches!(result, Step::Completed { .. }) {
            return result;
        }
    }
}

fn run(cpu: &mut Mcs48, board: &mut Board, instructions: usize) {
    for _ in 0..instructions {
        step(cpu, board);
    }
}

fn cpu() -> Mcs48 {
    Mcs48::new(Model::I8048)
}

#[test]
fn add_and_addc_set_carry_and_auxiliary_carry() {
    // MOV A,#0x3a; ADD A,#0xc8; ADDC A,#0x0f; ADD A,#0x01.
    let mut board = Board::with(0, &[0x23, 0x3a, 0x03, 0xc8, 0x13, 0x0f, 0x03, 0x01]);
    let mut cpu = cpu();
    run(&mut cpu, &mut board, 2);
    assert_eq!(cpu.registers().a, 0x02);
    assert!(cpu.registers().carry() && cpu.registers().aux_carry());
    run(&mut cpu, &mut board, 1);
    // 0x02 + 0x0f + carry = 0x12: carry out of bit 3 only.
    assert_eq!(cpu.registers().a, 0x12);
    assert!(!cpu.registers().carry() && cpu.registers().aux_carry());
    run(&mut cpu, &mut board, 1);
    assert_eq!(cpu.registers().a, 0x13);
    assert!(!cpu.registers().carry() && !cpu.registers().aux_carry());
}

#[test]
fn decimal_adjust_follows_the_manual_example() {
    // The manual's example: 0x9b becomes 0x01 with carry.
    let mut board = Board::with(0, &[0x23, 0x9b, 0x57, 0x23, 0x45, 0x57, 0x23, 0x0a, 0x57]);
    let mut cpu = cpu();
    run(&mut cpu, &mut board, 2);
    assert_eq!(cpu.registers().a, 0x01);
    assert!(cpu.registers().carry());
    // A carry that is already set adds 0x60 again (U-4200).
    run(&mut cpu, &mut board, 2);
    assert_eq!(cpu.registers().a, 0xa5);
    assert!(cpu.registers().carry());
    // CLR C is not in this program; check the plain low-digit case on a
    // fresh part.
    let mut board = Board::with(0, &[0x23, 0x0a, 0x57]);
    let mut cpu = self::cpu();
    run(&mut cpu, &mut board, 2);
    assert_eq!(cpu.registers().a, 0x10);
    assert!(!cpu.registers().carry());
}

#[test]
fn rotates_swap_and_exchange_digit() {
    // MOV A,#0x81; RLC A; RLC A; RRC A; RR A; RL A; SWAP A.
    let mut board = Board::with(0, &[0x23, 0x81, 0xf7, 0xf7, 0x67, 0x77, 0xe7, 0x47]);
    let mut cpu = cpu();
    run(&mut cpu, &mut board, 2);
    assert_eq!((cpu.registers().a, cpu.registers().carry()), (0x02, true));
    run(&mut cpu, &mut board, 1);
    assert_eq!((cpu.registers().a, cpu.registers().carry()), (0x05, false));
    run(&mut cpu, &mut board, 1);
    assert_eq!((cpu.registers().a, cpu.registers().carry()), (0x02, true));
    run(&mut cpu, &mut board, 1);
    assert_eq!((cpu.registers().a, cpu.registers().carry()), (0x01, true));
    run(&mut cpu, &mut board, 2);
    assert_eq!(cpu.registers().a, 0x20);

    // MOV R0,#0x20; MOV @R0,#0x12; MOV A,#0x34; XCHD A,@R0.
    let mut board = Board::with(0, &[0xb8, 0x20, 0xb0, 0x12, 0x23, 0x34, 0x30]);
    let mut cpu = self::cpu();
    run(&mut cpu, &mut board, 4);
    assert_eq!(cpu.registers().a, 0x32);
    assert_eq!(cpu.registers().ram[0x20], 0x14);
}

#[test]
fn call_and_return_use_the_documented_stack_layout() {
    // 0x100: CPL C; CALL 0x234. 0x234: CLR C; RET.
    let mut board = Board::with(0x100, &[0xa7, 0x54, 0x34]);
    board.load(0x234, &[0x97, 0x83]);
    let mut cpu = cpu();
    cpu.state.pc = 0x100;
    run(&mut cpu, &mut board, 2);
    let regs = cpu.registers();
    assert_eq!(regs.pc, 0x234);
    assert_eq!(regs.stack_pointer(), 1);
    // Return address 0x103: low byte at location 8; PSW bits 7-4 and
    // address bits 11-8 at location 9.
    assert_eq!(regs.ram[8], 0x03);
    assert_eq!(regs.ram[9], 0x81);
    run(&mut cpu, &mut board, 2);
    let regs = cpu.registers();
    assert_eq!(regs.pc, 0x103);
    assert_eq!(regs.stack_pointer(), 0);
    // RET does not restore the status bits.
    assert!(!regs.carry());
}

#[test]
fn retr_restores_the_status_bits() {
    // 0x000: CPL C; CALL 0x040. 0x040: CLR C; CPL F0; RETR.
    let mut board = Board::with(0, &[0xa7, 0x14, 0x40]);
    board.load(0x40, &[0x97, 0x95, 0x93]);
    let mut cpu = cpu();
    run(&mut cpu, &mut board, 5);
    let regs = cpu.registers();
    assert_eq!(regs.pc, 0x003);
    assert_eq!(regs.psw_read(), 0x88);
}

#[test]
fn the_stack_pointer_wraps_after_eight_levels() {
    // CALL 0x000 forever.
    let mut board = Board::with(0, &[0x14, 0x00]);
    let mut cpu = cpu();
    run(&mut cpu, &mut board, 8);
    assert_eq!(cpu.registers().stack_pointer(), 0);
    run(&mut cpu, &mut board, 1);
    assert_eq!(cpu.registers().stack_pointer(), 1);
}

#[test]
fn memory_bank_select_takes_effect_on_a_jump_only() {
    // SEL MB1; NOP; JMP 0x123.
    let mut board = Board::with(0, &[0xf5, 0x00, 0x24, 0x23]);
    let mut cpu = cpu();
    run(&mut cpu, &mut board, 2);
    assert_eq!(cpu.registers().pc, 0x002);
    run(&mut cpu, &mut board, 1);
    assert_eq!(cpu.registers().pc, 0x923);
}

#[test]
fn the_program_counter_increments_inside_2k() {
    let mut board = Board::new();
    let mut cpu = cpu();
    cpu.state.pc = 0xfff;
    step(&mut cpu, &mut board);
    assert_eq!(cpu.registers().pc, 0x800);
    assert_eq!(board.last_source, ProgramSource::External);
    cpu.state.pc = 0x3ff;
    step(&mut cpu, &mut board);
    assert_eq!(board.last_source, ProgramSource::Internal);
    step(&mut cpu, &mut board);
    assert_eq!(board.last_source, ProgramSource::External);
}

#[test]
fn conditional_jumps_use_the_page_of_the_operand() {
    // JZ at 0x1fe with its operand at 0x1ff stays in page 1.
    let mut board = Board::with(0x1fe, &[0xc6, 0x10]);
    let mut cpu = cpu();
    cpu.state.pc = 0x1fe;
    step(&mut cpu, &mut board);
    assert_eq!(cpu.registers().pc, 0x110);
    // JZ at 0x1ff has its operand at 0x200 and goes to page 2.
    let mut board = Board::with(0x1ff, &[0xc6, 0x10]);
    let mut cpu = self::cpu();
    cpu.state.pc = 0x1ff;
    step(&mut cpu, &mut board);
    assert_eq!(cpu.registers().pc, 0x210);
    // Not taken: JNZ with A = 0 falls through.
    let mut board = Board::with(0, &[0x96, 0x80]);
    let mut cpu = self::cpu();
    step(&mut cpu, &mut board);
    assert_eq!(cpu.registers().pc, 0x002);
}

#[test]
fn table_reads_use_the_page_of_the_next_instruction() {
    // MOVP A,@A at 0x2ff reads page 3; MOVP3 anywhere reads page 3.
    let mut board = Board::with(0x2ff, &[0xa3]);
    board.load(0x300, &[0x77]);
    board.load(0x010, &[0xe3]);
    board.load(0x305, &[0x99]);
    let mut cpu = cpu();
    cpu.state.pc = 0x2ff;
    step(&mut cpu, &mut board);
    assert_eq!(cpu.registers().a, 0x77);
    cpu.state.pc = 0x010;
    cpu.state.a = 0x05;
    step(&mut cpu, &mut board);
    assert_eq!(cpu.registers().a, 0x99);
    assert_eq!(cpu.registers().pc, 0x011);
    // Also from the upper bank.
    board.load(0x810, &[0xe3]);
    cpu.state.pc = 0x810;
    cpu.state.a = 0x05;
    step(&mut cpu, &mut board);
    assert_eq!(cpu.registers().a, 0x99);
    // JMPP @A: the byte at page|A is the new low address byte.
    board.load(0x120, &[0xb3]);
    board.load(0x105, &[0x42]);
    cpu.state.pc = 0x120;
    cpu.state.a = 0x05;
    step(&mut cpu, &mut board);
    assert_eq!(cpu.registers().pc, 0x142);
}

#[test]
fn djnz_and_register_banks() {
    // MOV R2,#2; SEL RB1; MOV R2,#7; SEL RB0; DJNZ R2,0x09; (skipped) ...
    let mut board = Board::with(0, &[0xba, 0x02, 0xd5, 0xba, 0x07, 0xc5, 0xea, 0x09]);
    board.load(0x09, &[0xea, 0x20]);
    let mut cpu = cpu();
    run(&mut cpu, &mut board, 5);
    let regs = cpu.registers();
    assert_eq!((regs.ram[2], regs.ram[26]), (1, 7));
    assert_eq!(regs.pc, 0x009);
    // The second DJNZ reaches zero and falls through.
    run(&mut cpu, &mut board, 1);
    assert_eq!(cpu.registers().ram[2], 0);
    assert_eq!(cpu.registers().pc, 0x00b);
}

#[test]
fn status_word_reads_bit_3_set_and_writes_the_stack_pointer() {
    // MOV A,PSW; MOV A,#0xf7; MOV PSW,A; MOV A,PSW.
    let mut board = Board::with(0, &[0xc7, 0x23, 0xf7, 0xd7, 0xc7]);
    let mut cpu = cpu();
    step(&mut cpu, &mut board);
    assert_eq!(cpu.registers().a, 0x08);
    run(&mut cpu, &mut board, 3);
    assert_eq!(cpu.registers().a, 0xff);
    assert_eq!(cpu.registers().stack_pointer(), 7);
    assert_eq!(cpu.registers().bank_base(), 24);
}

#[test]
fn ports_latch_outputs_and_and_inputs() {
    // MOV A,#0xf0; OUTL P1,A; IN A,P1; ORL P1,#0x03; ANL P2,#0x7f.
    let mut board = Board::with(0, &[0x23, 0xf0, 0x39, 0x09, 0x89, 0x03, 0x9a, 0x7f]);
    board.outside[0] = 0x3c;
    let mut cpu = cpu();
    run(&mut cpu, &mut board, 3);
    assert_eq!(board.latches[0], 0xf0);
    assert_eq!(cpu.registers().a, 0x30);
    run(&mut cpu, &mut board, 2);
    assert_eq!((board.latches[0], board.latches[1]), (0xf3, 0x7f));
    assert_eq!((cpu.registers().p1, cpu.registers().p2), (0xf3, 0x7f));
}

#[test]
fn external_memory_bus_port_and_expander() {
    // MOV R1,#0x90; MOV A,#0x6b; MOVX @R1,A; CLR A; MOVX A,@R1;
    // OUTL BUS,A; INS A,BUS; MOVD P5,A; MOVD A,P6.
    let mut board = Board::with(
        0,
        &[
            0xb9, 0x90, 0x23, 0x6b, 0x91, 0x27, 0x81, 0x02, 0x08, 0x3d, 0x0e,
        ],
    );
    let mut cpu = cpu();
    run(&mut cpu, &mut board, 3);
    assert_eq!(board.external[0x90], 0x6b);
    run(&mut cpu, &mut board, 2);
    assert_eq!(cpu.registers().a, 0x6b);
    run(&mut cpu, &mut board, 2);
    assert_eq!(board.bus_out, 0x6b);
    assert_eq!(cpu.registers().a, 0x5a);
    run(&mut cpu, &mut board, 1);
    // The access leaves its data in the port 2 latch.
    assert_eq!((board.expander, board.latches[1]), ((5, 0x0a), 0xfa));
    run(&mut cpu, &mut board, 1);
    assert_eq!((cpu.registers().a, board.latches[1]), (0x0b, 0xff));
}

#[test]
fn external_interrupt_entry_and_return() {
    // 0x000: EN I; SEL MB1; NOP; NOP. 0x003 would be the vector, so the
    // handler is checked by address only: JMP 0x050 there, RETR at 0x050.
    let mut board = Board::with(0x10, &[0x05, 0xf5, 0x00, 0x00]);
    board.load(0x03, &[0x04, 0x50]);
    board.load(0x50, &[0x93]);
    let mut cpu = cpu();
    cpu.state.pc = 0x10;
    run(&mut cpu, &mut board, 2);
    // The request is sampled in the last cycle of an instruction.
    board.inputs.int_low = true;
    step(&mut cpu, &mut board);
    assert_eq!(
        cpu.cycle(&mut board),
        Step::InterruptEntry {
            vector: VECTOR_EXTERNAL
        }
    );
    assert_eq!(cpu.cycle(&mut board), Step::InterruptEntered);
    let regs = cpu.registers();
    assert!(regs.in_service);
    assert_eq!(
        (regs.pc, regs.ram[8], regs.stack_pointer()),
        (0x003, 0x13, 1)
    );
    // The level is still low: no second entry while in service, and the
    // jump stays in the lower bank although SEL MB1 is in effect.
    step(&mut cpu, &mut board);
    assert_eq!(cpu.registers().pc, 0x050);
    board.inputs.int_low = false;
    step(&mut cpu, &mut board);
    let regs = cpu.registers();
    assert!(!regs.in_service && regs.dbf);
    assert_eq!(regs.pc, 0x013);
}

#[test]
fn jni_reads_the_interrupt_pin() {
    let mut board = Board::with(0, &[0x86, 0x40]);
    board.inputs.int_low = true;
    let mut cpu = cpu();
    step(&mut cpu, &mut board);
    assert_eq!(cpu.registers().pc, 0x040);
}

/// Measured on an 8048 (crate reference 5): after `MOV T,#$FF; STRT T` a
/// `MOV A,T` reads $FF behind 31 `NOP`s and 0 behind 32.
#[test]
fn the_timer_starts_one_cycle_after_strt() {
    for (nops, expected) in [(31, 0xff), (32, 0x00)] {
        let mut board = Board::with(0, &[0x23, 0xff, 0x62, 0x55]);
        board.load(4 + nops, &[0x42]);
        let mut cpu = cpu();
        run(&mut cpu, &mut board, 4 + usize::from(nops));
        assert_eq!(cpu.registers().a, expected, "{nops} NOPs");
    }
}

/// Measured on an 8048 (crate reference 5): with `INC A` repeated after
/// `STRT T`, the timer interrupt is taken when A is $22.
#[test]
fn the_timer_interrupt_follows_after_34_instructions() {
    // MOV A,#0xff; MOV T,A; INC A; EN TCNTI; STRT T; INC A …
    let mut board = Board::with(0x10, &[0x23, 0xff, 0x62, 0x17, 0x25, 0x55]);
    board.load(0x16, &[0x17; 64]);
    let mut cpu = cpu();
    cpu.state.pc = 0x10;
    run(&mut cpu, &mut board, 5);
    loop {
        if let Step::InterruptEntry { vector } = cpu.cycle(&mut board) {
            assert_eq!(vector, VECTOR_TIMER);
            break;
        }
    }
    let regs = cpu.registers();
    assert_eq!(regs.a, 0x22);
    assert!(!regs.timer_request);
    // The flag stays until JTF tests it.
    assert!(regs.timer_flag);
}

#[test]
fn a_return_inside_an_interrupt_stays_in_the_lower_bank() {
    // The handler at 0x003 finds a return address in the upper bank.
    let mut board = Board::with(0x003, &[0x83]);
    let mut cpu = cpu();
    cpu.state.in_service = true;
    cpu.state.psw = 1;
    cpu.state.ram[8] = 0x34;
    cpu.state.ram[9] = 0x0a;
    cpu.state.pc = 0x003;
    step(&mut cpu, &mut board);
    assert_eq!(cpu.registers().pc, 0x234);
    // RETR ends the service first and restores all 12 bits.
    board.load(0x234, &[0x93]);
    cpu.state.psw = 1;
    step(&mut cpu, &mut board);
    assert_eq!(cpu.registers().pc, 0xa34);
}

#[test]
fn jtf_clears_the_flag_and_overflow_without_enable_does_not_interrupt() {
    // MOV A,#0xff; MOV T,A; STRT T; NOPs; later JTF.
    let mut board = Board::with(0, &[0x23, 0xff, 0x62, 0x55]);
    board.load(0x80, &[0x16, 0x90]);
    let mut cpu = cpu();
    run(&mut cpu, &mut board, 3);
    for _ in 0..40 {
        assert!(matches!(cpu.cycle(&mut board), Step::Completed { .. }));
    }
    assert!(cpu.registers().timer_flag && !cpu.registers().timer_request);
    cpu.state.pc = 0x80;
    step(&mut cpu, &mut board);
    assert_eq!(cpu.registers().pc, 0x090);
    assert!(!cpu.registers().timer_flag);
}

/// Instruction timing figure: the count is in state 4. `MOV T,A` therefore
/// replaces the counted value, and the overflow has already set the flag.
#[test]
fn a_timer_load_in_the_overflow_cycle_keeps_the_flag() {
    // MOV T,A.
    let mut board = Board::with(0, &[0x62]);
    let mut cpu = cpu();
    cpu.state.a = 0x34;
    cpu.state.timer_mode = TimerMode::Timer;
    cpu.state.timer = 0xff;
    cpu.state.prescaler = 31;
    step(&mut cpu, &mut board);
    let regs = cpu.registers();
    assert_eq!((regs.timer, regs.prescaler), (0x34, 0));
    assert!(regs.timer_flag);
}

/// Crate note 7: `DIS TCNTI` drops a waiting request, and `EN TCNTI` does
/// not bring it back.
#[test]
fn disabling_the_timer_interrupt_drops_a_waiting_request() {
    // DIS TCNTI; EN TCNTI; NOPs.
    let mut board = Board::with(0, &[0x35, 0x25]);
    let mut cpu = cpu();
    cpu.state.timer_enabled = true;
    cpu.state.timer_request = true;
    cpu.state.timer_flag = true;
    step(&mut cpu, &mut board);
    assert!(!cpu.registers().timer_request);
    for _ in 0..4 {
        assert!(matches!(cpu.cycle(&mut board), Step::Completed { .. }));
    }
    assert!(cpu.registers().timer_flag && !cpu.registers().timer_request);
}

#[test]
fn counter_counts_falling_edges_of_t1() {
    // STRT CNT; NOPs.
    let mut board = Board::with(0, &[0x45]);
    let mut cpu = cpu();
    step(&mut cpu, &mut board);
    assert_eq!(cpu.registers().timer_mode, TimerMode::Counter);
    for level in [true, true, false, false, true, false] {
        board.inputs.t1 = level;
        cpu.cycle(&mut board);
    }
    assert_eq!(cpu.registers().timer, 2);
    // STOP TCNT.
    board.load(0x10, &[0x65]);
    cpu.state.pc = 0x10;
    step(&mut cpu, &mut board);
    board.inputs.t1 = true;
    cpu.cycle(&mut board);
    board.inputs.t1 = false;
    cpu.cycle(&mut board);
    assert_eq!(cpu.registers().timer, 2);
}

#[test]
fn test_pins_drive_their_jumps() {
    // JT0 0x20; at 0x20 JNT1 0x30; at 0x30 JT1 0x40 (not taken).
    let mut board = Board::with(0, &[0x36, 0x20]);
    board.load(0x20, &[0x46, 0x30]);
    board.load(0x30, &[0x56, 0x40]);
    board.inputs.t0 = true;
    let mut cpu = cpu();
    run(&mut cpu, &mut board, 3);
    assert_eq!(cpu.registers().pc, 0x032);
}

/// Instruction timing figure: state 3 of the first cycle.
#[test]
fn a_conditional_jump_samples_in_its_first_cycle() {
    for level in [false, true] {
        // JT1 0x40.
        let mut board = Board::with(0, &[0x56, 0x40]);
        let mut cpu = cpu();
        board.inputs.t1 = level;
        cpu.cycle(&mut board);
        board.inputs.t1 = !level;
        cpu.cycle(&mut board);
        let expected = if level { 0x40 } else { 0x02 };
        assert_eq!(cpu.registers().pc, expected);
    }
}

/// Instruction timing figure: the timer counts in state 4, after the
/// sample of the condition.
#[test]
fn jtf_misses_an_overflow_of_its_first_cycle() {
    // JTF 0x40, reached with the overflow due in the given cycle.
    for (cycles_before, expected) in [(0, 0x02), (1, 0x40)] {
        let mut board = Board::with(cycles_before, &[0x16, 0x40]);
        let mut cpu = cpu();
        cpu.state.timer_mode = TimerMode::Timer;
        cpu.state.timer = 0xff;
        cpu.state.prescaler = 31;
        for _ in 0..cycles_before {
            step(&mut cpu, &mut board);
        }
        step(&mut cpu, &mut board);
        assert_eq!(cpu.registers().pc, expected);
        // An overflow that came too late is still there for the next one.
        assert_eq!(cpu.registers().timer_flag, cycles_before == 0);
    }
}

/// Instruction timing figure: `OUTL` in state 5 of the first cycle, `ANL`
/// and `ORL` in state 4 of the second.
#[test]
fn port_latches_change_at_their_state() {
    // MOV A,#0x5a, then the instruction.
    for (code, first, port_1, bus) in [
        ([0x39, 0x00], true, 0x5a, 0xff),
        ([0x02, 0x00], true, 0xff, 0x5a),
        ([0x99, 0x0f], false, 0x0f, 0xff),
        ([0x98, 0x0f], false, 0xff, 0x0f),
        ([0x89, 0x00], false, 0xff, 0xff),
    ] {
        let mut board = Board::with(0, &[0x23, 0x5a, code[0], code[1]]);
        let mut cpu = cpu();
        step(&mut cpu, &mut board);
        cpu.cycle(&mut board);
        assert_eq!(board.states, if first { 4 } else { 0xff });
        cpu.cycle(&mut board);
        assert_eq!(board.states, if first { 4 } else { 3 });
        assert_eq!((board.latches[0], board.bus_out), (port_1, bus));
    }
}

#[test]
fn indirect_addresses_wrap_at_the_size_of_the_part() {
    // MOV R0,#0x45; MOV @R0,#0x99: location 5 on a 64-byte part.
    let program = [0xb8, 0x45, 0xb0, 0x99];
    let mut board = Board::with(0, &program);
    let mut cpu = cpu();
    run(&mut cpu, &mut board, 2);
    assert_eq!(cpu.registers().ram[0x05], 0x99);
    let mut board = Board::with(0, &program);
    let mut cpu = Mcs48::new(Model::I8049);
    run(&mut cpu, &mut board, 2);
    assert_eq!(cpu.registers().ram[0x45], 0x99);
}

#[test]
fn undefined_opcodes_take_one_cycle_and_change_nothing() {
    let mut board = Board::with(0, &[0x01]);
    let mut cpu = cpu();
    let before = cpu.snapshot();
    assert_eq!(
        cpu.cycle(&mut board),
        Step::Completed {
            address: 0,
            opcode: 0x01
        }
    );
    let after = cpu.snapshot();
    assert_eq!(after.pc, 1);
    assert_eq!(
        Registers {
            pc: before.pc,
            opcode: before.opcode,
            ..after
        },
        before
    );
}

#[test]
fn reset_keeps_what_the_manual_says_it_keeps() {
    // CPL C; MOV A,#0x44; MOV T,A; SEL MB1; EN I; MOV R0,#9; OUTL P1,A.
    let mut board = Board::with(0, &[0xa7, 0x23, 0x44, 0x62, 0xf5, 0x05, 0xb8, 0x09, 0x39]);
    let mut cpu = cpu();
    run(&mut cpu, &mut board, 7);
    cpu.reset();
    let regs = cpu.registers();
    assert_eq!((regs.a, regs.timer, regs.ram[0]), (0x44, 0x44, 9));
    assert!(regs.carry());
    assert_eq!((regs.pc, regs.p1, regs.stack_pointer()), (0, 0xff, 0));
    assert!(!regs.dbf && !regs.external_enabled);
}

#[test]
fn the_pins_are_sampled_after_an_external_strobe() {
    // STRT CNT; EN I; NOP; MOVX @R0,A. The write lowers T1 and INT.
    let mut board = Board::with(0, &[0x45, 0x05, 0x00, 0x90]);
    board.inputs.t1 = true;
    board.after_write = Some(Inputs {
        int_low: true,
        ..Inputs::default()
    });
    let mut cpu = cpu();
    run(&mut cpu, &mut board, 3);
    assert!(matches!(cpu.cycle(&mut board), Step::Fetched { .. }));
    assert_eq!(cpu.registers().timer, 0);
    // The cycle of the write counts the edge and sees the request.
    assert!(matches!(cpu.cycle(&mut board), Step::Completed { .. }));
    assert_eq!(cpu.registers().timer, 1);
    assert!(cpu.registers().int_sampled);
    assert!(matches!(cpu.cycle(&mut board), Step::InterruptEntry { .. }));
}

/// A byte sink for the state codec.
struct Sink {
    bytes: [u8; 512],
    len: usize,
}

impl Put for Sink {
    fn put(&mut self, bytes: &[u8]) {
        self.bytes[self.len..self.len + bytes.len()].copy_from_slice(bytes);
        self.len += bytes.len();
    }
}

#[test]
fn state_round_trips_through_the_codec() {
    let mut board = Board::with(0, &[0x23, 0x9b, 0xa7, 0x14, 0x40, 0x55]);
    board.load(0x40, &[0xb8, 0x33, 0x45]);
    let mut cpu = cpu();
    run(&mut cpu, &mut board, 5);
    // Stop in the middle of a two-cycle instruction.
    board.load(0x43, &[0x23, 0x01]);
    assert!(matches!(cpu.cycle(&mut board), Step::Fetched { .. }));
    let saved = cpu.snapshot();
    let mut sink = Sink {
        bytes: [0; 512],
        len: 0,
    };
    saved.put(&mut sink);
    assert_eq!(sink.len, Registers::WIRE_LEN);
    let mut loaded = Registers::power_on(Model::I8048);
    let mut source = &sink.bytes[..sink.len];
    loaded.get(&mut source).unwrap();
    assert_eq!(loaded, saved);
    let mut other = self::cpu();
    other.restore(&loaded).unwrap();
    assert_eq!(other.cycle(&mut board), cpu.cycle(&mut board));
    assert_eq!(other.snapshot(), cpu.snapshot());
}

#[test]
fn validate_rejects_states_the_part_cannot_be_in() {
    let good = Registers::power_on(Model::I8048);
    assert_eq!(Mcs48::validate(&good, &Model::I8048), Ok(()));
    assert_eq!(
        Mcs48::validate(&good, &Model::I8049),
        Err(StateError::Identity)
    );
    let mut ram_beyond = good;
    ram_beyond.ram[64] = 1;
    let cases = [
        Registers { pc: 0x1000, ..good },
        Registers { psw: 0x08, ..good },
        Registers {
            prescaler: 32,
            ..good
        },
        Registers {
            timer_request: true,
            ..good
        },
        // NOP has no second cycle.
        Registers {
            phase: Phase::Second,
            opcode: 0x00,
            ..good
        },
        ram_beyond,
    ];
    for state in cases {
        assert_eq!(
            Mcs48::validate(&state, &Model::I8048),
            Err(StateError::InvalidScalar)
        );
    }
}
