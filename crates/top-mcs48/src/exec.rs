// SPDX-License-Identifier: MPL-2.0
//! Instruction semantics, written from the manual's instruction pages
//! (crate reference \[1] ch. 4). Note numbers refer to the crate header.

use crate::{
    EXTERNAL_STATES, LOGIC_STATES, OUTL_STATES, alu,
    bus::{Bus, ExpanderOp, Fetch, Inputs, Port},
    cpu::{Mcs48, PRESCALER_START, PSW_AC, PSW_BS, PSW_CY, PSW_F0, PSW_ONE, TimerMode},
    table::{Entry, Mnemonic as M, Operand as O, TABLE},
};

/// Maps the port number of an operand (1 or 2) to the port.
const fn port_of(number: u8) -> Port {
    if number == 1 { Port::P1 } else { Port::P2 }
}

impl Mcs48 {
    /// Executes a one-cycle instruction. Its opcode has been fetched and
    /// PC points at the next instruction.
    #[allow(clippy::too_many_lines, reason = "one arm per instruction form")]
    pub(crate) fn execute_single<B: Bus>(&mut self, opcode: u8, bus: &mut B) {
        let entry = TABLE[usize::from(opcode)];
        match (entry.mnemonic, entry.operand) {
            // Interrupt and timer control (notes 6 to 8).
            (M::En, O::I) => self.state.external_enabled = true,
            (M::Dis, O::I) => self.state.external_enabled = false,
            (M::En, O::Tcnti) => self.state.timer_enabled = true,
            (M::Dis, O::Tcnti) => {
                self.state.timer_enabled = false;
                self.state.timer_request = false;
            }
            (M::Strt, O::Counter) => self.state.timer_mode = TimerMode::Counter,
            (M::Strt, O::Timer) => {
                self.state.timer_mode = TimerMode::Timer;
                self.state.prescaler = PRESCALER_START;
            }
            (M::Stop, _) => self.state.timer_mode = TimerMode::Stopped,
            (M::Ent0, _) => {
                self.state.t0_clock = true;
                bus.t0_clock_enabled();
            }

            // Flags and bank selects.
            (M::Clr, O::F0) => self.set_flag(PSW_F0, false),
            (M::Cpl, O::F0) => self.state.psw ^= PSW_F0,
            (M::Clr, O::F1) => self.state.f1 = false,
            (M::Cpl, O::F1) => self.state.f1 = !self.state.f1,
            (M::Clr, O::Carry) => self.set_flag(PSW_CY, false),
            (M::Cpl, O::Carry) => self.state.psw ^= PSW_CY,
            (M::Sel, O::RegisterBank(bank)) => self.set_flag(PSW_BS, bank != 0),
            (M::Sel, O::MemoryBank(bank)) => self.state.dbf = bank != 0,

            // Accumulator alone.
            (M::Dec, O::A) => self.state.a = self.state.a.wrapping_sub(1),
            (M::Inc, O::A) => self.state.a = self.state.a.wrapping_add(1),
            (M::Clr, O::A) => self.state.a = 0,
            (M::Cpl, O::A) => self.state.a = !self.state.a,
            (M::Swap, _) => self.state.a = self.state.a.rotate_left(4),
            (M::Rl, _) => self.state.a = self.state.a.rotate_left(1),
            (M::Rr, _) => self.state.a = self.state.a.rotate_right(1),
            (M::Rlc, _) => {
                let a = self.state.a;
                self.state.a = (a << 1) | u8::from(self.state.carry());
                self.set_flag(PSW_CY, a & 0x80 != 0);
            }
            (M::Rrc, _) => {
                let a = self.state.a;
                self.state.a = (a >> 1) | (u8::from(self.state.carry()) << 7);
                self.set_flag(PSW_CY, a & 0x01 != 0);
            }
            (M::Da, _) => {
                let (value, carry) =
                    alu::decimal_adjust(self.state.a, self.state.carry(), self.state.aux_carry());
                self.state.a = value;
                self.set_flag(PSW_CY, carry);
            }

            // Status word and timer moves. MOV PSW,A also writes the
            // stack pointer (note 5).
            (M::Mov, O::APsw) => self.state.a = self.state.psw_read(),
            (M::Mov, O::PswA) => self.state.psw = self.state.a & !PSW_ONE,
            (M::Mov, O::ATimer) => self.state.a = self.state.timer,
            (M::Mov, O::TimerA) => self.state.timer = self.state.a,

            // Register and indirect forms without the accumulator.
            (M::Inc, O::Reg(r)) => self.set_reg(r, self.reg(r).wrapping_add(1)),
            (M::Dec, O::Reg(r)) => self.set_reg(r, self.reg(r).wrapping_sub(1)),
            (M::Inc, O::Ind(i)) => {
                let address = self.reg(i);
                self.set_ram(address, self.ram(address).wrapping_add(1));
            }

            // Stores.
            (M::Mov, O::RegA(r)) => self.set_reg(r, self.state.a),
            (M::Mov, O::IndA(i)) => {
                let address = self.reg(i);
                self.set_ram(address, self.state.a);
            }

            // Exchanges.
            (M::Xch, O::AReg(r)) => {
                let value = self.reg(r);
                self.set_reg(r, self.state.a);
                self.state.a = value;
            }
            (M::Xch, O::AInd(i)) => {
                let address = self.reg(i);
                let value = self.ram(address);
                self.set_ram(address, self.state.a);
                self.state.a = value;
            }
            (M::Xchd, O::AInd(i)) => {
                let address = self.reg(i);
                let value = self.ram(address);
                self.set_ram(address, (value & 0xf0) | (self.state.a & 0x0f));
                self.state.a = (self.state.a & 0xf0) | (value & 0x0f);
            }

            // Accumulator with a register or a RAM byte.
            (mnemonic, O::AReg(r)) => {
                let value = self.reg(r);
                self.accumulate(mnemonic, value);
            }
            (mnemonic, O::AInd(i)) => {
                let value = self.ram(self.reg(i));
                self.accumulate(mnemonic, value);
            }

            // NOP, and the undefined opcodes, which this core treats as
            // NOP (note 12, U-4199).
            _ => {}
        }
    }

    /// Executes the second cycle of a two-cycle instruction. The operand
    /// byte, if there is one, is fetched in this cycle.
    #[allow(clippy::too_many_lines, reason = "one arm per instruction form")]
    pub(crate) fn execute_double<B: Bus>(&mut self, opcode: u8, bus: &mut B) {
        let entry = TABLE[usize::from(opcode)];
        let operand_address = self.state.pc;
        let operand = if entry.bytes == 2 {
            self.fetch(bus, Fetch::Operand)
        } else {
            0
        };
        match (entry.mnemonic, entry.operand) {
            // Immediates.
            (mnemonic, O::AImm) => self.accumulate(mnemonic, operand),
            (M::Mov, O::RegImm(r)) => self.set_reg(r, operand),
            (M::Mov, O::IndImm(i)) => {
                let address = self.reg(i);
                self.set_ram(address, operand);
            }

            // Unconditional transfers (note 3).
            (M::Jmp, O::Addr11(high)) => self.state.pc = self.long_target(high, operand),
            (M::Call, O::Addr11(high)) => {
                self.push();
                self.state.pc = self.long_target(high, operand);
            }
            (M::Ret, _) => self.pop(false),
            (M::Retr, _) => {
                self.state.in_service = false;
                self.pop(true);
            }

            // Jumps inside the page (note 4).
            (M::Djnz, O::RegAddr(r)) => {
                let value = self.reg(r).wrapping_sub(1);
                self.set_reg(r, value);
                if value != 0 {
                    self.jump_in_page(operand_address, operand);
                }
            }
            (_, O::Addr8 | O::BitAddr8(_)) => {
                if self.state.condition {
                    self.jump_in_page(operand_address, operand);
                }
            }

            // Program memory as data (note 4). PC already points at the
            // next instruction.
            (M::Movp, _) => {
                let address = (self.state.pc & 0x0f00) | u16::from(self.state.a);
                self.state.a = self.read_program(bus, address, Fetch::Table);
            }
            (M::Movp3, _) => {
                let address = 0x0300 | u16::from(self.state.a);
                self.state.a = self.read_program(bus, address, Fetch::Table);
            }
            (M::Jmpp, _) => {
                let page = self.state.pc & 0x0f00;
                let target = self.read_program(bus, page | u16::from(self.state.a), Fetch::Table);
                self.state.pc = page | u16::from(target);
            }

            // BUS as a port (note 9).
            (M::Ins, _) => self.state.a = bus.read_bus(),
            (M::Orl, O::BusImm) => {
                self.write_bus_latch(bus, self.state.bus_latch | operand, LOGIC_STATES);
            }
            (M::Anl, O::BusImm) => {
                self.write_bus_latch(bus, self.state.bus_latch & operand, LOGIC_STATES);
            }

            // Ports 1 and 2 (note 9). ANL and ORL use the latch (U-4202).
            (M::In, O::APort(number)) => {
                let port = port_of(number);
                self.state.a = self.port_latch(port) & bus.read_port(port);
            }
            (M::Orl, O::PortImm(number)) => {
                let port = port_of(number);
                self.write_port_latch(bus, port, self.port_latch(port) | operand, LOGIC_STATES);
            }
            (M::Anl, O::PortImm(number)) => {
                let port = port_of(number);
                self.write_port_latch(bus, port, self.port_latch(port) & operand, LOGIC_STATES);
            }

            // OUTL was done in the first cycle, and MOVX and the expander
            // accesses before the pins were sampled. No other two-cycle
            // form exists in the table.
            _ => {}
        }
    }

    /// Accesses whose strobe ends with state 2 of the second cycle. They
    /// come before the sample of the pins in that cycle (note 13).
    pub(crate) fn execute_strobe<B: Bus>(&mut self, entry: Entry, bus: &mut B) {
        match (entry.mnemonic, entry.operand) {
            // External data memory. MOVX loses the BUS latch (note 9).
            (M::Movx, O::AInd(i)) => {
                let address = self.reg(i);
                self.state.a = bus.read_external(address);
            }
            (M::Movx, O::IndA(i)) => {
                let address = self.reg(i);
                bus.write_external(address, self.state.a);
            }

            // Expander ports 4 to 7 (note 10).
            (M::Movd, O::AExpander(port)) => {
                self.state.a = self.expander(bus, ExpanderOp::Read, port);
            }
            (M::Movd, O::ExpanderA(port)) => {
                self.expander(bus, ExpanderOp::Write, port);
            }
            (M::Orld, O::ExpanderA(port)) => {
                self.expander(bus, ExpanderOp::Or, port);
            }
            (M::Anld, O::ExpanderA(port)) => {
                self.expander(bus, ExpanderOp::And, port);
            }
            _ => {}
        }
    }

    /// What a two-cycle instruction does in its first cycle besides the
    /// jump condition: `OUTL` changes its latch (note 13).
    pub(crate) fn execute_first_half<B: Bus>(&mut self, entry: Entry, bus: &mut B) {
        match (entry.mnemonic, entry.operand) {
            (M::Outl, O::BusA) => self.write_bus_latch(bus, self.state.a, OUTL_STATES),
            (M::Outl, O::PortA(number)) => {
                self.write_port_latch(bus, port_of(number), self.state.a, OUTL_STATES);
            }
            _ => {}
        }
    }

    /// Applies an accumulator instruction with its second operand.
    fn accumulate(&mut self, mnemonic: M, value: u8) {
        match mnemonic {
            M::Mov => self.state.a = value,
            M::Orl => self.state.a |= value,
            M::Anl => self.state.a &= value,
            M::Xrl => self.state.a ^= value,
            M::Add | M::Addc => {
                let carry_in = matches!(mnemonic, M::Addc) && self.state.carry();
                let sum = alu::add(self.state.a, value, carry_in);
                self.state.a = sum.value;
                self.set_flag(PSW_CY, sum.carry);
                self.set_flag(PSW_AC, sum.aux);
            }
            _ => {}
        }
    }

    /// Evaluates the condition of a conditional jump; `false` for other
    /// instructions. `JTF` clears the timer flag it tests (note 7); `JNI`
    /// reads the pin (note 6).
    pub(crate) fn sample_condition(&mut self, entry: Entry, inputs: Inputs) -> bool {
        match (entry.mnemonic, entry.operand) {
            (M::Jb, O::BitAddr8(bit)) => self.state.a & (1 << (bit & 7)) != 0,
            (M::Jtf, _) => {
                let flag = self.state.timer_flag;
                self.state.timer_flag = false;
                flag
            }
            (M::Jnt0, _) => !inputs.t0,
            (M::Jt0, _) => inputs.t0,
            (M::Jnt1, _) => !inputs.t1,
            (M::Jt1, _) => inputs.t1,
            (M::Jf0, _) => self.state.psw & PSW_F0 != 0,
            (M::Jf1, _) => self.state.f1,
            (M::Jni, _) => inputs.int_low,
            (M::Jnz, _) => self.state.a != 0,
            (M::Jz, _) => self.state.a == 0,
            (M::Jnc, _) => !self.state.carry(),
            (M::Jc, _) => self.state.carry(),
            _ => false,
        }
    }

    /// Target of `JMP` and `CALL`: bit 11 from the memory bank flip-flop,
    /// forced to 0 while an interrupt is in service (note 3).
    fn long_target(&self, high: u8, low: u8) -> u16 {
        let bank = if self.state.dbf && !self.state.in_service {
            0x0800
        } else {
            0
        };
        bank | ((u16::from(high) & 0x07) << 8) | u16::from(low)
    }

    /// Replaces PC bits 7–0, with the page taken from the address of the
    /// operand byte (note 4, U-4201).
    fn jump_in_page(&mut self, operand_address: u16, target: u8) {
        self.state.pc = (operand_address & 0x0f00) | u16::from(target);
    }

    /// One expander access. It goes through the low nibble of the port 2
    /// latch, which keeps the data written, or ones after a read (note 10).
    fn expander<B: Bus>(&mut self, bus: &mut B, op: ExpanderOp, port: u8) -> u8 {
        let read = matches!(op, ExpanderOp::Read);
        let data = if read { 0x0f } else { self.state.a & 0x0f };
        let answer = bus.expander(op, port, data) & 0x0f;
        self.write_port_latch(
            bus,
            Port::P2,
            (self.state.p2 & 0xf0) | data,
            EXTERNAL_STATES,
        );
        answer
    }

    const fn port_latch(&self, port: Port) -> u8 {
        match port {
            Port::P1 => self.state.p1,
            Port::P2 => self.state.p2,
        }
    }

    fn write_port_latch<B: Bus>(&mut self, bus: &mut B, port: Port, latch: u8, states: u8) {
        match port {
            Port::P1 => self.state.p1 = latch,
            Port::P2 => self.state.p2 = latch,
        }
        bus.write_port(port, latch, states);
    }

    fn write_bus_latch<B: Bus>(&mut self, bus: &mut B, latch: u8, states: u8) {
        self.state.bus_latch = latch;
        bus.write_bus(latch, states);
    }
}
