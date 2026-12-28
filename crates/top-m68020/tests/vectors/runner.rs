// SPDX-License-Identifier: MPL-2.0
//! Deterministic sparse-memory bus and `Cpu` runner for `.vec` cases.

use std::collections::BTreeMap;

use top_m68020::bus::{DRIVEN_ADDRESS_MASK, Port, Transfer};
use top_m68020::cpu::{Cpu, Sequencer};
use top_m68020::decode::decode;
use top_m68020::ea::{Effective, Mode, Size};
use top_m68020::exception::{Frame, Vector};
use top_m68020::kernel::{arith, bcd, bit, bitfield, data_move, logic, muldiv};
use top_m68020::pending::{EXCEPTION_IDLE, RESET_IDLE};
use top_m68020::state::Stack;

use crate::format::{EaSpec, VectorCase, parse_hex_u8, parse_hex_u16, parse_hex_u32};

/// Recorded bus transaction for cycle-level assertions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Access {
    pub address: u32,
    pub size: u8,
    pub write: bool,
    pub function_code: u8,
    pub data: u32,
}

/// Sparse 24-bit bus supporting 8-, 16-, and 32-bit dynamic port widths.
#[derive(Clone, Debug)]
pub struct TestBus {
    bytes: BTreeMap<u32, u8>,
    port: Port,
    accesses: Vec<Access>,
}

impl TestBus {
    /// Creates an empty bus answering with `port` width.
    #[must_use]
    pub const fn new(port: Port) -> Self {
        Self {
            bytes: BTreeMap::new(),
            port,
            accesses: Vec::new(),
        }
    }

    /// Writes `data` starting at `address` (masked to 24 bits).
    pub fn load(&mut self, address: u32, data: &[u8]) {
        for (offset, &byte) in data.iter().enumerate() {
            let off = u32::try_from(offset).expect("test chunk fits in u32");
            let addr = address.wrapping_add(off) & DRIVEN_ADDRESS_MASK;
            self.bytes.insert(addr, byte);
        }
    }

    /// Reads one byte from 24-bit memory; unwritten addresses read as zero.
    #[must_use]
    pub fn read_byte(&self, address: u32) -> u8 {
        self.bytes
            .get(&(address & DRIVEN_ADDRESS_MASK))
            .copied()
            .unwrap_or(0)
    }

    /// Returns all completed bus cycles in chronological order.
    #[must_use]
    pub fn accesses(&self) -> &[Access] {
        &self.accesses
    }

    /// Serves one waiting cycle from `cpu` and records it.
    pub fn serve_waiting(&mut self, cpu: &mut Cpu) -> bool {
        let Some(transfer) = cpu.waiting_transfer() else {
            return false;
        };
        let moved = transfer.cycle_bytes(self.port);
        if transfer.write {
            let bytes = transfer.cycle_write_bytes(self.port);
            for index in 0..moved {
                let addr = transfer.address.wrapping_add(u32::from(index)) & DRIVEN_ADDRESS_MASK;
                self.bytes.insert(addr, bytes[usize::from(index)]);
            }
            self.accesses.push(Access {
                address: transfer.driven_address(),
                size: moved,
                write: true,
                function_code: transfer.function_code,
                data: transfer.data,
            });
            cpu.complete_waiting_transfer(0, self.port);
        } else {
            let bus_data = self.read_cycle(transfer);
            self.accesses.push(Access {
                address: transfer.driven_address(),
                size: moved,
                write: false,
                function_code: transfer.function_code,
                data: bus_data,
            });
            cpu.complete_waiting_transfer(bus_data, self.port);
        }
        true
    }

    fn read_cycle(&self, transfer: Transfer) -> u32 {
        let moved = transfer.cycle_bytes(self.port);
        let first_lane = match self.port {
            Port::Byte => 0,
            Port::Word => transfer.address & 1,
            Port::Long => transfer.address & 3,
        };
        let mut bus = 0u32;
        for index in 0..moved {
            let addr = transfer.address.wrapping_add(u32::from(index));
            let byte = self.read_byte(addr);
            let lane = first_lane + u32::from(index);
            bus |= u32::from(byte) << (8 * (3 - lane));
        }
        bus
    }
}

/// Initializes a `Cpu` and `TestBus` from `case`.
#[must_use]
pub fn apply_init(case: &VectorCase) -> (Cpu, TestBus) {
    let mut bus = TestBus::new(case.port);
    for chunk in &case.init_mem {
        bus.load(chunk.address, &chunk.bytes);
    }
    let pc = case.init_regs.pc.unwrap_or(0);
    if !case.code.is_empty() {
        bus.load(pc, &case.code);
    }

    let mut cpu = Cpu::new(pc);
    let init = case.init_regs;
    if let Some(sr) = init.sr {
        cpu.registers.set_sr(sr);
    }
    for (index, value) in init.d.into_iter().enumerate() {
        if let Some(value) = value {
            cpu.registers.d[index] = value;
        }
    }
    for (index, value) in init.a.into_iter().enumerate() {
        if let Some(value) = value {
            cpu.registers.a[index] = value;
        }
    }
    if let Some(usp) = init.usp {
        cpu.registers.usp = usp;
    }
    if let Some(isp) = init.isp {
        cpu.registers.isp = isp;
    }
    if let Some(msp) = init.msp {
        cpu.registers.msp = msp;
    }
    if let Some(a7) = init.a[7] {
        cpu.registers.a[7] = a7;
    } else if init.sr.is_some() || init.usp.is_some() || init.isp.is_some() || init.msp.is_some() {
        cpu.registers.a[7] = match Stack::selected(cpu.registers.sr) {
            Stack::User => cpu.registers.usp,
            Stack::Interrupt => cpu.registers.isp,
            Stack::Master => cpu.registers.msp,
        };
    }
    if let Some(vbr) = init.vbr {
        cpu.registers.vbr = vbr;
    }
    if let Some(sfc) = init.sfc {
        cpu.registers.sfc = sfc & 7;
    }
    if let Some(dfc) = init.dfc {
        cpu.registers.dfc = dfc & 7;
    }
    if let Some(cacr) = init.cacr {
        cpu.registers.cacr = cacr & 3;
    }
    if let Some(caar) = init.caar {
        cpu.registers.caar = caar;
    }
    if let Some(stopped) = init.stopped {
        cpu.registers.stopped = stopped;
    }
    (cpu, bus)
}

/// Checks every expected register and memory byte declared by `case`.
pub fn assert_expected(case: &VectorCase, cpu: &Cpu, bus: &TestBus, clocks: u32) {
    let expect = case.expect_regs;
    let regs = &cpu.registers;
    for (index, expected) in expect.d.into_iter().enumerate() {
        if let Some(expected) = expected {
            assert_eq!(
                regs.d[index], expected,
                "{}: D{index} got {:#010X}, expected {expected:#010X}",
                case.name, regs.d[index]
            );
        }
    }
    for (index, expected) in expect.a.into_iter().enumerate() {
        if let Some(expected) = expected {
            assert_eq!(
                regs.a[index], expected,
                "{}: A{index} got {:#010X}, expected {expected:#010X}",
                case.name, regs.a[index]
            );
        }
    }
    for (label, got, expected) in [
        ("USP", regs.usp, expect.usp),
        ("ISP", regs.isp, expect.isp),
        ("MSP", regs.msp, expect.msp),
        ("PC", regs.pc, expect.pc),
        ("VBR", regs.vbr, expect.vbr),
        ("CAAR", regs.caar, expect.caar),
    ] {
        if let Some(expected) = expected {
            assert_eq!(
                got, expected,
                "{}: {label} got {got:#010X}, expected {expected:#010X}",
                case.name
            );
        }
    }
    if let Some(expected_sr) = expect.sr {
        let mask = expect.sr_mask;
        assert_eq!(
            regs.sr & mask,
            expected_sr & mask,
            "{}: SR got {:#06X}, expected {expected_sr:#06X} (mask {mask:#06X})",
            case.name,
            regs.sr
        );
    }
    for (label, got, expected) in [
        ("SFC", regs.sfc, expect.sfc),
        ("DFC", regs.dfc, expect.dfc),
        ("CACR", regs.cacr, expect.cacr),
    ] {
        if let Some(expected) = expected {
            assert_eq!(got, expected, "{}: {label} mismatch", case.name);
        }
    }
    if let Some(expected) = expect.stopped {
        assert_eq!(regs.stopped, expected, "{}: stopped mismatch", case.name);
    }
    if let Some(expected_clocks) = case.expect_clocks {
        assert_eq!(
            clocks, expected_clocks,
            "{}: clock count mismatch",
            case.name
        );
    }
    for chunk in &case.expect_mem {
        for (offset, &expected) in chunk.bytes.iter().enumerate() {
            let off = u32::try_from(offset).expect("test chunk fits in u32");
            let addr = chunk.address.wrapping_add(off) & DRIVEN_ADDRESS_MASK;
            let got = bus.read_byte(addr);
            assert_eq!(
                got, expected,
                "{}: mem[{addr:#08X}] got {got:#04X}, expected {expected:#04X}",
                case.name
            );
        }
    }
}

/// Pumps `cpu` and `bus` until `done` returns true or `max_clocks` elapses.
pub fn run_until(
    cpu: &mut Cpu,
    bus: &mut TestBus,
    max_clocks: u32,
    mut done: impl FnMut(&Cpu) -> bool,
) -> u32 {
    let mut elapsed = 0u32;
    let mut stalls = 0u32;
    while elapsed < max_clocks {
        if done(cpu) {
            return elapsed;
        }
        if bus.serve_waiting(cpu) {
            stalls = 0;
            continue;
        }
        let step = cpu.run(1);
        if step.clocks == 0 {
            stalls += 1;
            assert!(
                stalls < 64,
                "cpu stalled without opening or completing a transfer"
            );
        } else {
            stalls = 0;
            elapsed += step.clocks;
        }
    }
    assert!(done(cpu), "case did not settle within {max_clocks} clocks");
    elapsed
}

/// Runs a `decode` vector against `top_m68020::decode::decode`.
pub fn run_decode_case(case: &VectorCase) {
    assert!(
        case.code.len() >= 2,
        "{}: decode case needs at least 2 code bytes",
        case.name
    );
    let opcode = u16::from_be_bytes([case.code[0], case.code[1]]);
    let expected = case
        .expect_mnemonic
        .as_deref()
        .unwrap_or_else(|| panic!("{}: missing expect_mnemonic", case.name));
    let got = format!("{:?}", decode(opcode));
    assert_eq!(got, expected, "{}: opcode {opcode:#06X}", case.name);
}

/// Runs an `ea` vector through `Cpu::start_effective_address` and `TestBus`.
pub fn run_ea_case(case: &VectorCase) {
    let (mut cpu, mut bus) = apply_init(case);
    let mode_field = case
        .ea_mode
        .unwrap_or_else(|| panic!("{}: missing ea_mode", case.name));
    let mode = Mode::decode(u16::from(mode_field))
        .unwrap_or_else(|| panic!("{}: invalid ea_mode {mode_field:#04X}", case.name));
    let size = case.ea_size.unwrap_or(Size::Long);
    cpu.start_effective_address(mode, size);
    let clocks = run_until(&mut cpu, &mut bus, 256, Cpu::effective_ready);
    if let Some(expected_ea) = case.expect_ea {
        let got = cpu
            .effective()
            .unwrap_or_else(|| panic!("{}: no effective address", case.name));
        let expected = match expected_ea {
            EaSpec::DataRegister(reg) => Effective::DataRegister(reg),
            EaSpec::AddressRegister(reg) => Effective::AddressRegister(reg),
            EaSpec::Immediate(val) => Effective::Immediate(val),
            EaSpec::Memory(addr) => Effective::Memory(addr),
        };
        assert_eq!(got, expected, "{}: effective address mismatch", case.name);
    }
    assert_expected(case, &cpu, &bus, clocks);
}

/// Runs an `exception` vector (`reset`, `exception:...`, or `rte:...`).
pub fn run_exception_case(case: &VectorCase) {
    let (mut cpu, mut bus) = apply_init(case);
    let action = case
        .action
        .as_deref()
        .unwrap_or_else(|| panic!("{}: missing action", case.name));
    let parts: Vec<&str> = action.split(':').collect();
    match parts.as_slice() {
        ["reset"] => {
            cpu.begin_reset();
            let clocks = run_until(&mut cpu, &mut bus, 256, |cpu| {
                cpu.pending.reset_step == RESET_IDLE
            });
            assert_expected(case, &cpu, &bus, clocks);
        }
        ["exception", frame_name, vector_s, saved_pc_s, rest @ ..] => {
            let frame = match *frame_name {
                "short" => Frame::Short,
                "instr" => Frame::InstructionAddress,
                other => panic!("{}: unsupported frame `{other}`", case.name),
            };
            let vector = vector_s
                .parse::<u8>()
                .unwrap_or_else(|_| panic!("{}: bad vector `{vector_s}`", case.name));
            let saved_pc = parse_hex_u32(0, saved_pc_s).expect("saved_pc");
            let ia = rest.first().map_or(0, |text| {
                parse_hex_u32(0, text).expect("instruction_address")
            });
            cpu.take_exception(Vector(vector), frame, saved_pc, ia);
            let clocks = run_until(&mut cpu, &mut bus, 256, |cpu| {
                cpu.pending.exception_step == EXCEPTION_IDLE
            });
            if let Some(expected_vec) = case.expect_vector {
                assert_eq!(cpu.pending.vector, expected_vec, "{}: vector", case.name);
            }
            assert_expected(case, &cpu, &bus, clocks);
        }
        ["rte", ia_s] => {
            let ia = parse_hex_u32(0, ia_s).expect("rte instruction address");
            cpu.begin_rte(ia);
            let clocks = run_until(&mut cpu, &mut bus, 256, |cpu| {
                cpu.pending.exception_step == EXCEPTION_IDLE
            });
            if let Some(expected_vec) = case.expect_vector {
                assert_eq!(cpu.pending.vector, expected_vec, "{}: vector", case.name);
            }
            assert_expected(case, &cpu, &bus, clocks);
        }
        _ => panic!("{}: unknown exception action `{action}`", case.name),
    }
}

/// Runs a `control` vector end-to-end through `Cpu` and `TestBus`.
pub fn run_control_case(case: &VectorCase) {
    let (mut cpu, mut bus) = apply_init(case);
    let target_pc = case
        .expect_regs
        .pc
        .unwrap_or_else(|| panic!("{}: control case missing out.pc", case.name));
    let mut started = false;
    let clocks = run_until(&mut cpu, &mut bus, 1024, |cpu| {
        if cpu.sequencer != Sequencer::idle() || cpu.pending.exception_step != EXCEPTION_IDLE {
            started = true;
        }
        started
            && cpu.registers.pc == target_pc
            && cpu.sequencer == Sequencer::idle()
            && cpu.pending.exception_step == EXCEPTION_IDLE
            && cpu.bus.transfer.is_none()
    });
    if let Some(expected_vec) = case.expect_vector {
        assert_eq!(cpu.pending.vector, expected_vec, "{}: vector", case.name);
    }
    assert_expected(case, &cpu, &bus, clocks);
}

/// Runs a pure kernel vector (`muldiv-w`, `muldiv-l`, `bcd`, `bit-bf`).
pub fn run_kernel_case(case: &VectorCase) {
    let spec = case
        .kernel
        .as_deref()
        .unwrap_or_else(|| panic!("{}: missing kernel spec", case.name));
    let parts: Vec<&str> = spec.split_whitespace().collect();
    if run_arith_kernel(&case.name, parts.as_slice())
        || run_logic_kernel(&case.name, parts.as_slice())
        || run_muldiv_kernel(&case.name, parts.as_slice())
        || run_bcd_kernel(&case.name, parts.as_slice())
        || run_bit_kernel(&case.name, parts.as_slice())
        || run_bitfield_kernel(&case.name, parts.as_slice())
        || run_data_move_kernel(&case.name, parts.as_slice())
    {
        return;
    }
    panic!("{}: unknown kernel spec `{spec}`", case.name);
}

fn run_arith_kernel(name: &str, parts: &[&str]) -> bool {
    match parts {
        ["add", dst, src, size, ccr, exp_val, exp_ccr] => {
            let (got, got_ccr) = arith::add(
                parse_hex_u32(0, dst).unwrap(),
                parse_hex_u32(0, src).unwrap(),
                parse_size_arg(size),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(got, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["addx", dst, src, size, ccr, exp_val, exp_ccr] => {
            let (got, got_ccr) = arith::addx(
                parse_hex_u32(0, dst).unwrap(),
                parse_hex_u32(0, src).unwrap(),
                parse_size_arg(size),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(got, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["sub", dst, src, size, ccr, exp_val, exp_ccr] => {
            let (got, got_ccr) = arith::sub(
                parse_hex_u32(0, dst).unwrap(),
                parse_hex_u32(0, src).unwrap(),
                parse_size_arg(size),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(got, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["subx", dst, src, size, ccr, exp_val, exp_ccr] => {
            let (got, got_ccr) = arith::subx(
                parse_hex_u32(0, dst).unwrap(),
                parse_hex_u32(0, src).unwrap(),
                parse_size_arg(size),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(got, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["cmp", dst, src, size, ccr, exp_ccr] => {
            let got_ccr = arith::cmp(
                parse_hex_u32(0, dst).unwrap(),
                parse_hex_u32(0, src).unwrap(),
                parse_size_arg(size),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["cmpa", dst, src, size, ccr, exp_ccr] => {
            let got_ccr = arith::cmpa(
                parse_hex_u32(0, dst).unwrap(),
                parse_hex_u32(0, src).unwrap(),
                parse_size_arg(size),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["neg", dst, size, ccr, exp_val, exp_ccr] => {
            let (got, got_ccr) = arith::neg(
                parse_hex_u32(0, dst).unwrap(),
                parse_size_arg(size),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(got, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["negx", dst, size, ccr, exp_val, exp_ccr] => {
            let (got, got_ccr) = arith::negx(
                parse_hex_u32(0, dst).unwrap(),
                parse_size_arg(size),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(got, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        _ => return false,
    }
    true
}

fn run_logic_kernel(name: &str, parts: &[&str]) -> bool {
    match parts {
        ["and", dst, src, size, ccr, exp_val, exp_ccr] => {
            let (got, got_ccr) = logic::and(
                parse_hex_u32(0, dst).unwrap(),
                parse_hex_u32(0, src).unwrap(),
                parse_size_arg(size),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(got, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["or", dst, src, size, ccr, exp_val, exp_ccr] => {
            let (got, got_ccr) = logic::or(
                parse_hex_u32(0, dst).unwrap(),
                parse_hex_u32(0, src).unwrap(),
                parse_size_arg(size),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(got, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["eor", dst, src, size, ccr, exp_val, exp_ccr] => {
            let (got, got_ccr) = logic::eor(
                parse_hex_u32(0, dst).unwrap(),
                parse_hex_u32(0, src).unwrap(),
                parse_size_arg(size),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(got, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["not", dst, _src, size, ccr, exp_val, exp_ccr] => {
            let (got, got_ccr) = logic::not(
                parse_hex_u32(0, dst).unwrap(),
                parse_size_arg(size),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(got, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["asl", dst, count, size, ccr, exp_val, exp_ccr] => {
            let (got, got_ccr) = logic::asl(
                parse_hex_u32(0, dst).unwrap(),
                parse_hex_u32(0, count).unwrap(),
                parse_size_arg(size),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(got, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["lsr", dst, count, size, ccr, exp_val, exp_ccr] => {
            let (got, got_ccr) = logic::lsr(
                parse_hex_u32(0, dst).unwrap(),
                parse_hex_u32(0, count).unwrap(),
                parse_size_arg(size),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(got, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["rol", dst, count, size, ccr, exp_val, exp_ccr] => {
            let (got, got_ccr) = logic::rol(
                parse_hex_u32(0, dst).unwrap(),
                parse_hex_u32(0, count).unwrap(),
                parse_size_arg(size),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(got, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["roxl", dst, count, size, ccr, exp_val, exp_ccr] => {
            let (got, got_ccr) = logic::roxl(
                parse_hex_u32(0, dst).unwrap(),
                parse_hex_u32(0, count).unwrap(),
                parse_size_arg(size),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(got, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        _ => return false,
    }
    true
}

fn run_muldiv_kernel(name: &str, parts: &[&str]) -> bool {
    match parts {
        ["mul_w", src, dst, signed, ccr, exp_prod, exp_ccr] => {
            let (prod, got_ccr) = muldiv::mul_w(
                parse_hex_u16(0, src).unwrap(),
                parse_hex_u16(0, dst).unwrap(),
                parse_flag(signed),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(prod, parse_hex_u32(0, exp_prod).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["div_w", dividend, divisor, signed, ccr, outcome, rest @ ..] => {
            let got = muldiv::div_w(
                parse_hex_u32(0, dividend).unwrap(),
                parse_hex_u16(0, divisor).unwrap(),
                parse_flag(signed),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_div(name, got, outcome, rest);
        }
        [
            "mul_l",
            src,
            dst,
            signed,
            wide,
            ccr,
            exp_hi,
            exp_lo,
            exp_ccr,
        ] => {
            let (hi, lo, got_ccr) = muldiv::mul_l(
                parse_hex_u32(0, src).unwrap(),
                parse_hex_u32(0, dst).unwrap(),
                parse_flag(signed),
                parse_flag(wide),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(hi, parse_hex_u32(0, exp_hi).unwrap(), "{name}");
            assert_eq!(lo, parse_hex_u32(0, exp_lo).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        [
            "div_l",
            hi,
            lo,
            divisor,
            signed,
            wide,
            keep,
            ccr,
            outcome,
            rest @ ..,
        ] => {
            let got = muldiv::div_l(
                parse_hex_u32(0, hi).unwrap(),
                parse_hex_u32(0, lo).unwrap(),
                parse_hex_u32(0, divisor).unwrap(),
                parse_flag(signed),
                parse_flag(wide),
                parse_flag(keep),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_div(name, got, outcome, rest);
        }
        _ => return false,
    }
    true
}

fn run_bcd_kernel(name: &str, parts: &[&str]) -> bool {
    match parts {
        ["abcd", src, dst, ccr, exp_val, exp_ccr] => {
            let (val, got_ccr) = bcd::abcd(
                parse_hex_u8(0, src).unwrap(),
                parse_hex_u8(0, dst).unwrap(),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(val, parse_hex_u8(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["sbcd", src, dst, ccr, exp_val, exp_ccr] => {
            let (val, got_ccr) = bcd::sbcd(
                parse_hex_u8(0, src).unwrap(),
                parse_hex_u8(0, dst).unwrap(),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(val, parse_hex_u8(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["nbcd", dst, ccr, exp_val, exp_ccr] => {
            let (val, got_ccr) = bcd::nbcd(
                parse_hex_u8(0, dst).unwrap(),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(val, parse_hex_u8(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["pack", src, adjust, exp_val] => {
            let val = bcd::pack(
                parse_hex_u16(0, src).unwrap(),
                parse_hex_u16(0, adjust).unwrap(),
            );
            assert_eq!(val, parse_hex_u8(0, exp_val).unwrap(), "{name}");
        }
        ["unpack", src, adjust, exp_val] => {
            let val = bcd::unpack(
                parse_hex_u8(0, src).unwrap(),
                parse_hex_u16(0, adjust).unwrap(),
            );
            assert_eq!(val, parse_hex_u16(0, exp_val).unwrap(), "{name}");
        }
        _ => return false,
    }
    true
}

fn run_bit_kernel(name: &str, parts: &[&str]) -> bool {
    let parse_op = |text: &str| match text {
        "test" => bit::BitOp::Test,
        "change" => bit::BitOp::Change,
        "clear" => bit::BitOp::Clear,
        "set" => bit::BitOp::Set,
        other => panic!("{name}: invalid bit op `{other}`"),
    };
    match parts {
        ["bit_reg", op, val, bit_num, ccr, exp_val, exp_ccr] => {
            let (got_val, got_ccr) = bit::apply_register(
                parse_op(op),
                parse_hex_u32(0, val).unwrap(),
                parse_hex_u32(0, bit_num).unwrap(),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(got_val, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["bit_mem", op, val, bit_num, ccr, exp_val, exp_ccr] => {
            let (got_val, got_ccr) = bit::apply_memory(
                parse_op(op),
                parse_hex_u8(0, val).unwrap(),
                parse_hex_u32(0, bit_num).unwrap(),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(got_val, parse_hex_u8(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        _ => return false,
    }
    true
}

fn run_bitfield_kernel(name: &str, parts: &[&str]) -> bool {
    match parts {
        ["bftst", field, width, ccr, exp_ccr] => {
            let got_ccr = bitfield::test(
                parse_hex_u32(0, field).unwrap(),
                parse_hex_u8(0, width).unwrap(),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["bfext", field, width, signed, ccr, exp_val, exp_ccr] => {
            let (val, got_ccr) = bitfield::extract(
                parse_hex_u32(0, field).unwrap(),
                parse_hex_u8(0, width).unwrap(),
                parse_flag(signed),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(val, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["bfchg", field, width, ccr, exp_val, exp_ccr] => {
            let (val, got_ccr) = bitfield::change(
                parse_hex_u32(0, field).unwrap(),
                parse_hex_u8(0, width).unwrap(),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(val, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["bfclr", field, width, ccr, exp_val, exp_ccr] => {
            let (val, got_ccr) = bitfield::clear(
                parse_hex_u32(0, field).unwrap(),
                parse_hex_u8(0, width).unwrap(),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(val, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["bfset", field, width, ccr, exp_val, exp_ccr] => {
            let (val, got_ccr) = bitfield::set(
                parse_hex_u32(0, field).unwrap(),
                parse_hex_u8(0, width).unwrap(),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(val, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["bfffo", field, offset, width, ccr, exp_val, exp_ccr] => {
            let (val, got_ccr) = bitfield::find_first_one(
                parse_hex_u32(0, field).unwrap(),
                parse_hex_u32(0, offset).unwrap(),
                parse_hex_u8(0, width).unwrap(),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(val, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["bfins", dst, src, width, ccr, exp_val, exp_ccr] => {
            let (val, got_ccr) = bitfield::insert(
                parse_hex_u32(0, dst).unwrap(),
                parse_hex_u32(0, src).unwrap(),
                parse_hex_u8(0, width).unwrap(),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(val, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["bf_reg", reg, off, wid, replace, exp_field, exp_reg] => {
            let register = parse_hex_u32(0, reg).unwrap();
            let offset = parse_hex_u32(0, off).unwrap();
            let width = parse_hex_u8(0, wid).unwrap();
            let replacement = parse_hex_u32(0, replace).unwrap();
            assert_eq!(
                bitfield::register_field(register, offset, width),
                parse_hex_u32(0, exp_field).unwrap(),
                "{name}"
            );
            assert_eq!(
                bitfield::replace_register_field(register, offset, width, replacement),
                parse_hex_u32(0, exp_reg).unwrap(),
                "{name}"
            );
        }
        _ => return false,
    }
    true
}

fn parse_size_arg(text: &str) -> Size {
    match text {
        "b" => Size::Byte,
        "w" => Size::Word,
        "l" => Size::Long,
        other => panic!("invalid kernel size `{other}`"),
    }
}

fn run_data_move_kernel(name: &str, parts: &[&str]) -> bool {
    match parts {
        ["move", dst, val, size, ccr, exp_val, exp_ccr] => {
            let (got, got_ccr) = data_move::move_value(
                parse_hex_u32(0, dst).unwrap(),
                parse_hex_u32(0, val).unwrap(),
                parse_size_arg(size),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(got, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["movea", val, size, exp_val] => {
            let got = data_move::movea_value(parse_hex_u32(0, val).unwrap(), parse_size_arg(size));
            assert_eq!(got, parse_hex_u32(0, exp_val).unwrap(), "{name}");
        }
        ["moveq", imm, ccr, exp_val, exp_ccr] => {
            let (got, got_ccr) = data_move::moveq(
                parse_hex_u8(0, imm).unwrap(),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(got, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["clr", dst, size, ccr, exp_val, exp_ccr] => {
            let (got, got_ccr) = data_move::clr(
                parse_hex_u32(0, dst).unwrap(),
                parse_size_arg(size),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(got, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["swap", val, ccr, exp_val, exp_ccr] => {
            let (got, got_ccr) = data_move::swap(
                parse_hex_u32(0, val).unwrap(),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(got, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["ext_w", val, ccr, exp_val, exp_ccr] => {
            let (got, got_ccr) = data_move::ext_w(
                parse_hex_u32(0, val).unwrap(),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(got, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["ext_l", val, ccr, exp_val, exp_ccr] => {
            let (got, got_ccr) = data_move::ext_l(
                parse_hex_u32(0, val).unwrap(),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(got, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        ["extb_l", val, ccr, exp_val, exp_ccr] => {
            let (got, got_ccr) = data_move::extb_l(
                parse_hex_u32(0, val).unwrap(),
                parse_hex_u16(0, ccr).unwrap(),
            );
            assert_eq!(got, parse_hex_u32(0, exp_val).unwrap(), "{name}");
            assert_eq!(got_ccr, parse_hex_u16(0, exp_ccr).unwrap(), "{name}");
        }
        _ => return false,
    }
    true
}

fn parse_flag(text: &str) -> bool {
    match text {
        "s" | "wide" | "keep" | "1" | "true" => true,
        "u" | "narrow" | "drop" | "0" | "false" => false,
        other => panic!("invalid boolean kernel flag `{other}`"),
    }
}

fn assert_div(name: &str, got: muldiv::Div, outcome: &str, rest: &[&str]) {
    match (outcome, rest) {
        ("ok", [q, r, ccr]) => assert_eq!(
            got,
            muldiv::Div::Ok {
                quotient: parse_hex_u32(0, q).unwrap(),
                remainder: parse_hex_u32(0, r).unwrap(),
                ccr: parse_hex_u16(0, ccr).unwrap(),
            },
            "{name}"
        ),
        ("ovf", [ccr]) => assert_eq!(
            got,
            muldiv::Div::Overflow {
                ccr: parse_hex_u16(0, ccr).unwrap(),
            },
            "{name}"
        ),
        ("div0", [ccr]) => assert_eq!(
            got,
            muldiv::Div::DivideByZero {
                ccr: parse_hex_u16(0, ccr).unwrap(),
            },
            "{name}"
        ),
        _ => panic!("{name}: invalid div expectation `{outcome}`"),
    }
}
