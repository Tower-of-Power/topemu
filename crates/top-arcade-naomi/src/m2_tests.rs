// SPDX-License-Identifier: MPL-2.0
//! NAOMI M2 acceptance tests: `315-6146` MIE hardware registers, `top-z80`
//! controller execution, multi-part Maple replies and resets, mid-write
//! `93C46` save/restore, two-node JVS daisy-chain and cabinet service mode.

use crate::{
    io::{
        ANALOG_CENTER, BoardEeprom, CABINET_COIN1, CABINET_COIN2, CABINET_SERVICE, CABINET_TEST,
        CABINET_TILT, DEFAULT_EEPROM_TIMING, EEPROM_BYTES, JVS_BROADCAST_ADDR, JVS_CMD_ADD_COIN,
        JVS_CMD_CMD_REV, JVS_CMD_COMM_REV, JVS_CMD_FEATURES, JVS_CMD_IO_IDENT, JVS_CMD_JVS_REV,
        JVS_CMD_READ_ANALOG, JVS_CMD_READ_COINS, JVS_CMD_READ_ROTARY, JVS_CMD_READ_SWITCHES,
        JVS_CMD_RESET, JVS_CMD_RESET_ARG, JVS_CMD_SET_ADDR, JVS_CMD_SUB_COIN, JVS_CMD_WRITE_GPO,
        JVS_CMD_WRITE_GPO_BIT, JVS_HOST_ADDR, JVS_MARK, JVS_REPORT_OK, JVS_REPORT_PARAM_ERR,
        JVS_STATUS_CHECKSUM_ERR, JVS_STATUS_OK, JVS_SYNC, MIE_GPIO3_CLK_BIT, MIE_GPIO3_CS_BIT,
        MIE_GPIO3_DI_BIT, MIE_GPIO5_DO_BIT, MIE_GPIO5_MONITOR_31KHZ_BIT, MIE_GPIO5_SERVICE_N_BIT,
        MIE_GPIO5_TEST_N_BIT, PLAYER_DOWN, PLAYER_LEFT, PLAYER_PUSH1, PLAYER_PUSH2, PLAYER_PUSH3,
        PLAYER_PUSH4, PLAYER_PUSH5, PLAYER_PUSH6, PLAYER_PUSH7, PLAYER_RIGHT, PLAYER_SERVICE,
        PLAYER_START, PLAYER_UP, SH4_EEPROM_CLK_BIT, SH4_EEPROM_CS_BIT, SH4_EEPROM_DI_BIT,
        TYPE1_IO_IDENT, decode_jvs_frame, encode_jvs_frame,
    },
    jvs::{
        JVS_DEFAULT_TIMEOUT_TICKS, JVS_DEFAULT_TURNAROUND_TICKS, JVS_FEATURE_ROTARY,
        JVS_TICKS_PER_BYTE, JvsBus, JvsBusExchange, JvsBusState, JvsNodeProfile, JvsSenseLevel,
        TYPE1_ROTARY_IO_IDENT,
    },
    memory::{BoardConfig, BoardGeneration, BoardMemory, MonitorMode, SRAM_BASE},
    mie::{
        JVS_DRIVER_ENABLE_BIT, MAPLE_CTRL_BFOV, MAPLE_CTRL_CTXB, MAPLE_CTRL_EMP, MAPLE_CTRL_ENDP,
        MAPLE_CTRL_HRES, MAPLE_CTRL_RFB, MAPLE_CTRL_RXB, MAPLE_CTRL_TFB, MAPLE_CTRL_TXB,
        MIE_ERAM_BASE, MIE_ERAM_END, MIE_IRAM_BASE, MIE_IRAM_END, MIE_IRQ_MAPLE_NONE,
        MIE_IRQ_VECTOR_BASE, MIE_MAPLE_CONTROL_ADDR, MIE_MAPLE_LENGTH_ADDR, MIE_MAPLE_XFER_TICKS,
        MIE_MAX_MAPLE_WORDS, MIE_PORT_ADC, MIE_PORT_GPIO_DIR, MIE_PORT_GPIO_EEPROM,
        MIE_PORT_GPIO_STATUS, MIE_PORT_IRQ_ENABLE, MIE_PORT_IRQ_PENDING, MIE_PORT_JVS_DRIVER,
        MIE_PORT_JVS_SENSE, MIE_PORT_MAPLE_LEVEL, MIE_PORT_UART_DATA, MIE_PORT_UART_LCR,
        MIE_PORT_UART_LSR, MIE_ROM_BASE, MIE_STAGING_BASE, MIE_Z80_TICKS_PER_T, MieBus, MieConfig,
        MieController, MieControllerState, MieError, MieHardware, MieHardwareState, MieMapleStatus,
        UART_LCR_DIVISOR_ACCESS, UART_LSR_READABLE, UART_LSR_SENT, UART_LSR_WRITABLE,
    },
};
use alloc::{vec, vec::Vec};
use top_state::{Get, MemId, Pod, Put, StateError};

/// Maple interrupt level that the test programs select.
const TEST_MAPLE_LEVEL: u8 = 0;
/// GPIO direction with port 3, the EEPROM port, as the only output.
const GPIO_DIR_EEPROM_OUT: u8 = !(1 << MIE_PORT_GPIO_EEPROM);
/// Port `0x91` with no device, with an unaddressed one and with all addressed.
const SENSE_NO_DEVICE: u8 = 0x8D;
const SENSE_UNADDRESSED: u8 = 0x8C;
const SENSE_ADDRESSED: u8 = 0x8E;

struct TestSink(Vec<u8>);
impl Put for TestSink {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

struct TestSource<'a>(&'a [u8]);
impl Get for TestSource<'_> {
    fn get<const N: usize>(&mut self) -> Result<[u8; N], StateError> {
        if self.0.len() < N {
            return Err(StateError::Truncated);
        }
        let (head, tail) = self.0.split_at(N);
        let mut out = [0u8; N];
        out.copy_from_slice(head);
        self.0 = tail;
        Ok(out)
    }
}

fn roundtrip_pod<T: Pod + Copy>(value: T, mut target: T) -> T {
    let mut sink = TestSink(Vec::new());
    value.put(&mut sink);
    assert_eq!(sink.0.len(), T::WIRE_LEN);
    let mut source = TestSource(&sink.0);
    target.get(&mut source).unwrap();
    assert!(source.0.is_empty());
    target
}

fn copy_controller_blocks(src: &MieController, dst: &mut MieController) {
    let mut images: Vec<Vec<u8>> = Vec::new();
    src.visit_blocks(|blk| images.push(blk.bytes().to_vec()));
    let mut cursor = 0usize;
    dst.visit_blocks_mut(|blk| {
        let written = blk.write(0, &images[cursor]);
        assert!(written);
        cursor += 1;
    });
    assert_eq!(cursor, images.len());
}

/// Minimal clean-room Z80 bytecode assembler for original M2 controller test programs.
struct Z80Asm {
    code: Vec<u8>,
}

impl Z80Asm {
    fn new() -> Self {
        Self { code: Vec::new() }
    }

    fn pos(&self) -> u16 {
        u16::try_from(self.code.len()).unwrap()
    }

    fn emit(&mut self, byte: u8) {
        self.code.push(byte);
    }

    fn emit_u16(&mut self, word: u16) {
        self.code.extend_from_slice(&word.to_le_bytes());
    }

    fn patch_u16(&mut self, at: usize, word: u16) {
        let bytes = word.to_le_bytes();
        self.code[at] = bytes[0];
        self.code[at + 1] = bytes[1];
    }

    fn ld_sp_nn(&mut self, nn: u16) {
        self.emit(0x31);
        self.emit_u16(nn);
    }

    fn ld_hl_nn(&mut self, nn: u16) {
        self.emit(0x21);
        self.emit_u16(nn);
    }

    fn ld_de_nn(&mut self, nn: u16) {
        self.emit(0x11);
        self.emit_u16(nn);
    }

    fn ld_a_n(&mut self, n: u8) {
        self.emit(0x3E);
        self.emit(n);
    }

    fn ld_b_n(&mut self, n: u8) {
        self.emit(0x06);
        self.emit(n);
    }

    fn ld_a_nn(&mut self, nn: u16) {
        self.emit(0x3A);
        self.emit_u16(nn);
    }

    fn ld_nn_a(&mut self, nn: u16) {
        self.emit(0x32);
        self.emit_u16(nn);
    }

    fn ld_a_hl_ind(&mut self) {
        self.emit(0x7E);
    }

    fn ld_hl_ind_a(&mut self) {
        self.emit(0x77);
    }

    fn ld_de_ind_a(&mut self) {
        self.emit(0x12);
    }

    fn inc_hl(&mut self) {
        self.emit(0x23);
    }

    fn inc_de(&mut self) {
        self.emit(0x13);
    }

    fn inc_a(&mut self) {
        self.emit(0x3C);
    }

    fn and_n(&mut self, n: u8) {
        self.emit(0xE6);
        self.emit(n);
    }

    fn xor_n(&mut self, n: u8) {
        self.emit(0xEE);
        self.emit(n);
    }

    fn out_n_a(&mut self, port: u8) {
        self.emit(0xD3);
        self.emit(port);
    }

    fn in_a_n(&mut self, port: u8) {
        self.emit(0xDB);
        self.emit(port);
    }

    fn ld_i_a(&mut self) {
        self.emit(0xED);
        self.emit(0x47);
    }

    fn im2(&mut self) {
        self.emit(0xED);
        self.emit(0x5E);
    }

    fn ei(&mut self) {
        self.emit(0xFB);
    }

    fn reti(&mut self) {
        self.emit(0xED);
        self.emit(0x4D);
    }

    fn halt(&mut self) {
        self.emit(0x76);
    }

    fn push_all(&mut self) {
        self.emit(0xF5);
        self.emit(0xC5);
        self.emit(0xD5);
        self.emit(0xE5);
    }

    fn pop_all(&mut self) {
        self.emit(0xE1);
        self.emit(0xD1);
        self.emit(0xC1);
        self.emit(0xF1);
    }

    fn djnz_to(&mut self, target: u16) {
        let next_pc = i32::from(self.pos()) + 2;
        let offset = i8::try_from(i32::from(target) - next_pc).unwrap();
        self.emit(0x10);
        self.emit(offset.to_le_bytes()[0]);
    }

    fn jp_nn(&mut self, target: u16) {
        self.emit(0xC3);
        self.emit_u16(target);
    }

    fn jp_z_placeholder(&mut self) -> usize {
        self.emit(0xCA);
        let at = self.code.len();
        self.emit_u16(0);
        at
    }

    /// Spin until `mask` is set in the byte at `addr`.
    fn emit_wait_mem(&mut self, addr: u16, mask: u8) {
        let wait = self.pos();
        self.ld_a_nn(addr);
        self.and_n(mask);
        let patch = self.jp_z_placeholder();
        self.patch_u16(patch, wait);
    }

    fn emit_copy_xor(&mut self, src: u16, dst: u16, count: u8, mask: u8) {
        self.ld_hl_nn(src);
        self.ld_de_nn(dst);
        self.ld_b_n(count);
        let loop_pos = self.pos();
        self.ld_a_hl_ind();
        if mask != 0 {
            self.xor_n(mask);
        }
        self.ld_de_ind_a();
        self.inc_hl();
        self.inc_de();
        self.djnz_to(loop_pos);
    }

    fn emit_uart_jvs_frame(&mut self, frame: &[u8]) {
        self.ld_a_n(JVS_DRIVER_ENABLE_BIT);
        self.out_n_a(MIE_PORT_JVS_DRIVER);
        for &byte in frame {
            self.ld_a_n(byte);
            self.out_n_a(MIE_PORT_UART_DATA);
        }
        self.ld_a_n(0);
        self.out_n_a(MIE_PORT_JVS_DRIVER);
    }

    fn emit_eeprom_x8_bits(&mut self, bits: u32, width: u8) {
        self.ld_a_n(MIE_GPIO3_CS_BIT);
        self.out_n_a(MIE_PORT_GPIO_EEPROM);
        for shift in (0..width).rev() {
            let di = if (bits >> shift) & 1 != 0 {
                MIE_GPIO3_DI_BIT
            } else {
                0
            };
            self.ld_a_n(MIE_GPIO3_CS_BIT | di);
            self.out_n_a(MIE_PORT_GPIO_EEPROM);
            self.ld_a_n(MIE_GPIO3_CS_BIT | MIE_GPIO3_CLK_BIT | di);
            self.out_n_a(MIE_PORT_GPIO_EEPROM);
        }
        self.ld_a_n(0x00);
        self.out_n_a(MIE_PORT_GPIO_EEPROM);
    }
}

/// Answer an 8-word request with 10 words, sent as parts of eight and two.
/// The first eight are the request XOR `0x5A`; the last two repeat its start.
fn emit_maple_isr(asm: &mut Z80Asm) -> u16 {
    let control_low = |bits: u32| bits.to_le_bytes()[0];
    let control_mid = |bits: u32| bits.to_le_bytes()[1];

    let entry = asm.pos();
    asm.push_all();
    asm.emit_copy_xor(MIE_STAGING_BASE, 0x7A00, 32, 0x5A);

    asm.emit_copy_xor(0x7A00, MIE_STAGING_BASE, 32, 0x00);
    asm.ld_a_n(9);
    asm.ld_nn_a(MIE_MAPLE_LENGTH_ADDR);
    asm.ld_a_n(control_low(MAPLE_CTRL_TXB));
    asm.ld_nn_a(MIE_MAPLE_CONTROL_ADDR);
    asm.emit_wait_mem(MIE_MAPLE_CONTROL_ADDR + 1, control_mid(MAPLE_CTRL_EMP));

    asm.emit_copy_xor(0x7A00, MIE_STAGING_BASE, 8, 0x00);
    asm.ld_a_n(control_low(
        MAPLE_CTRL_TXB | MAPLE_CTRL_CTXB | MAPLE_CTRL_ENDP,
    ));
    asm.ld_nn_a(MIE_MAPLE_CONTROL_ADDR);
    asm.emit_wait_mem(MIE_MAPLE_CONTROL_ADDR + 1, control_mid(MAPLE_CTRL_TFB));

    asm.ld_a_nn(0x7B00);
    asm.inc_a();
    asm.ld_nn_a(0x7B00);
    asm.pop_all();
    asm.ei();
    asm.reti();
    entry
}

fn build_mie_maple_jvs_rom() -> Vec<u8> {
    let mut asm = Z80Asm::new();
    let reset_wire =
        encode_jvs_frame(JVS_BROADCAST_ADDR, &[JVS_CMD_RESET, JVS_CMD_RESET_ARG]).unwrap();
    let assign_wire = encode_jvs_frame(JVS_BROADCAST_ADDR, &[JVS_CMD_SET_ADDR, 0x01]).unwrap();

    asm.ld_sp_nn(0x7FFF);
    asm.ld_a_n(0x00);
    asm.ld_nn_a(0x7B00);
    asm.ld_nn_a(0x7B01);
    asm.ld_nn_a(0x7B02);

    asm.ld_a_n(0);
    let patch_maple_lo = asm.code.len() - 1;
    asm.ld_nn_a(0x79F2);
    asm.ld_a_n(0);
    let patch_maple_hi = asm.code.len() - 1;
    asm.ld_nn_a(0x79F3);

    asm.ld_a_n(0x79);
    asm.ld_i_a();
    asm.im2();
    asm.ld_a_n(TEST_MAPLE_LEVEL);
    asm.out_n_a(MIE_PORT_MAPLE_LEVEL);
    asm.ld_a_n(1u8 << TEST_MAPLE_LEVEL);
    asm.out_n_a(MIE_PORT_IRQ_ENABLE);
    asm.ei();

    asm.emit_uart_jvs_frame(&reset_wire);
    asm.emit_uart_jvs_frame(&assign_wire);

    // Poll the cable sense and copy received bytes to 0x7B10 onwards.
    asm.ld_hl_nn(0x7B10);
    let idle_loop = asm.pos();
    asm.in_a_n(MIE_PORT_JVS_SENSE);
    asm.ld_nn_a(0x7B02);
    asm.in_a_n(MIE_PORT_UART_LSR);
    asm.and_n(UART_LSR_READABLE);
    let patch_nothing = asm.jp_z_placeholder();
    asm.patch_u16(patch_nothing, idle_loop);
    asm.in_a_n(MIE_PORT_UART_DATA);
    asm.ld_hl_ind_a();
    asm.inc_hl();
    asm.ld_a_nn(0x7B01);
    asm.inc_a();
    asm.ld_nn_a(0x7B01);
    asm.jp_nn(idle_loop);

    let maple_isr = emit_maple_isr(&mut asm);
    let maple_bytes = maple_isr.to_le_bytes();
    asm.code[patch_maple_lo] = maple_bytes[0];
    asm.code[patch_maple_hi] = maple_bytes[1];
    asm.code
}

fn build_mie_eeprom_writer_rom(addr: u8, value: u8) -> Vec<u8> {
    let mut asm = Z80Asm::new();
    asm.ld_sp_nn(0x7FFF);
    asm.ld_a_n(0x00);
    asm.ld_nn_a(0x7800);
    asm.ld_a_n(GPIO_DIR_EEPROM_OUT);
    asm.out_n_a(MIE_PORT_GPIO_DIR);
    asm.emit_eeprom_x8_bits(0b10_0110_0000, 10);
    let write_cmd = (0b101u32 << 15) | (u32::from(addr & 0x7F) << 8) | u32::from(value);
    asm.emit_eeprom_x8_bits(write_cmd, 18);
    asm.ld_a_n(0x01);
    asm.ld_nn_a(0x7800);
    asm.halt();
    asm.code
}

fn erased_mie_eeprom() -> BoardEeprom {
    BoardEeprom::mie(&[0xFF; EEPROM_BYTES], DEFAULT_EEPROM_TIMING)
}

fn erased_mainboard_eeprom() -> BoardEeprom {
    BoardEeprom::mainboard(&[0xFF; EEPROM_BYTES], DEFAULT_EEPROM_TIMING)
}

fn clock_sh4_x16_bits(eeprom: &mut BoardEeprom, t: &mut u64, bits: u32, width: u8) {
    for shift in (0..width).rev() {
        let di = if (bits >> shift) & 1 != 0 {
            SH4_EEPROM_DI_BIT
        } else {
            0
        };
        *t += 1_000;
        eeprom.write_port(*t, SH4_EEPROM_CS_BIT | di);
        *t += 1_000;
        eeprom.write_port(*t, SH4_EEPROM_CS_BIT | SH4_EEPROM_CLK_BIT | di);
    }
}

fn write_sh4_x16_word(eeprom: &mut BoardEeprom, t: &mut u64, word_addr: u8, value: u16) {
    eeprom.write_port(*t, SH4_EEPROM_CS_BIT);
    clock_sh4_x16_bits(eeprom, t, 0b1_0011_0000, 9);
    *t += 1_000;
    eeprom.write_port(*t, 0);

    *t += 1_000;
    eeprom.write_port(*t, SH4_EEPROM_CS_BIT);
    let write_cmd = (0b101u32 << 22) | (u32::from(word_addr & 0x3F) << 16) | u32::from(value);
    clock_sh4_x16_bits(eeprom, t, write_cmd, 25);
    *t += 1_000;
    eeprom.write_port(*t, 0);
}

fn write_mie_x8_byte_via_io(hw: &mut MieHardware, addr: u8, value: u8) {
    hw.write_io(MIE_PORT_GPIO_DIR, GPIO_DIR_EEPROM_OUT);
    let mut clock_bits = |bits: u32, width: u8| {
        hw.write_io(MIE_PORT_GPIO_EEPROM, MIE_GPIO3_CS_BIT);
        for shift in (0..width).rev() {
            let di = if (bits >> shift) & 1 != 0 {
                MIE_GPIO3_DI_BIT
            } else {
                0
            };
            hw.write_io(MIE_PORT_GPIO_EEPROM, MIE_GPIO3_CS_BIT | di);
            hw.write_io(
                MIE_PORT_GPIO_EEPROM,
                MIE_GPIO3_CS_BIT | MIE_GPIO3_CLK_BIT | di,
            );
        }
        hw.write_io(MIE_PORT_GPIO_EEPROM, 0);
    };
    clock_bits(0b10_0110_0000, 10);
    let write_cmd = (0b101u32 << 15) | (u32::from(addr & 0x7F) << 8) | u32::from(value);
    clock_bits(write_cmd, 18);
}

fn read_mie_x8_byte_via_io(hw: &mut MieHardware, addr: u8) -> u8 {
    hw.write_io(MIE_PORT_GPIO_DIR, GPIO_DIR_EEPROM_OUT);
    hw.write_io(MIE_PORT_GPIO_EEPROM, MIE_GPIO3_CS_BIT);
    let read_cmd = (0b110u32 << 7) | u32::from(addr & 0x7F);
    for shift in (0..10u8).rev() {
        let di = if (read_cmd >> shift) & 1 != 0 {
            MIE_GPIO3_DI_BIT
        } else {
            0
        };
        hw.write_io(MIE_PORT_GPIO_EEPROM, MIE_GPIO3_CS_BIT | di);
        hw.write_io(
            MIE_PORT_GPIO_EEPROM,
            MIE_GPIO3_CS_BIT | MIE_GPIO3_CLK_BIT | di,
        );
    }
    assert_eq!(hw.read_io(MIE_PORT_GPIO_STATUS) & MIE_GPIO5_DO_BIT, 0);
    let mut byte = 0u8;
    for _ in 0..8 {
        hw.write_io(MIE_PORT_GPIO_EEPROM, MIE_GPIO3_CS_BIT);
        hw.write_io(MIE_PORT_GPIO_EEPROM, MIE_GPIO3_CS_BIT | MIE_GPIO3_CLK_BIT);
        let bit = u8::from(hw.read_io(MIE_PORT_GPIO_STATUS) & MIE_GPIO5_DO_BIT != 0);
        byte = (byte << 1) | bit;
    }
    hw.write_io(MIE_PORT_GPIO_EEPROM, 0);
    byte
}

/// Send `wire` between the two edges of the driver enable.
fn mie_uart_send(hw: &mut MieHardware, wire: &[u8]) {
    hw.write_io(MIE_PORT_JVS_DRIVER, JVS_DRIVER_ENABLE_BIT);
    for &byte in wire {
        hw.write_io(MIE_PORT_UART_DATA, byte);
    }
    hw.write_io(MIE_PORT_JVS_DRIVER, 0);
}

fn read_maple_control(hw: &MieHardware) -> u32 {
    u32::from_le_bytes([
        hw.peek_mem(MIE_MAPLE_CONTROL_ADDR),
        hw.peek_mem(MIE_MAPLE_CONTROL_ADDR + 1),
        hw.peek_mem(MIE_MAPLE_CONTROL_ADDR + 2),
        0,
    ])
}

fn write_maple_control(hw: &mut MieHardware, bits: u32) {
    hw.write_mem(MIE_MAPLE_CONTROL_ADDR, bits.to_le_bytes()[0]);
}

fn fill_maple_buffer(hw: &mut MieHardware, words: &[u32]) {
    for (addr, byte) in (MIE_STAGING_BASE..).zip(words.iter().flat_map(|w| w.to_le_bytes())) {
        hw.write_mem(addr, byte);
    }
}

fn read_maple_buffer(hw: &MieHardware) -> Vec<u32> {
    (0..8u16)
        .map(|word| {
            let base = MIE_STAGING_BASE + word * 4;
            u32::from_le_bytes([
                hw.peek_mem(base),
                hw.peek_mem(base + 1),
                hw.peek_mem(base + 2),
                hw.peek_mem(base + 3),
            ])
        })
        .collect()
}

fn finish_jvs_answer(hw: &mut MieHardware) {
    while let Some(arrival) = hw.pending_jvs_delivery_at() {
        hw.advance(arrival);
    }
}

fn mie_uart_exchange(hw: &mut MieHardware, wire: &[u8]) -> Option<Vec<u8>> {
    mie_uart_send(hw, wire);
    finish_jvs_answer(hw);
    if hw.read_io(MIE_PORT_UART_LSR) & UART_LSR_READABLE == 0 {
        return None;
    }
    let mut reply = Vec::new();
    while hw.read_io(MIE_PORT_UART_LSR) & UART_LSR_READABLE != 0 {
        reply.push(hw.read_io(MIE_PORT_UART_DATA));
    }
    Some(reply)
}

fn enumerate_two_node_bus() -> JvsBus {
    let mut bus =
        JvsBus::two_node_chain(JvsNodeProfile::Type1Standard, JvsNodeProfile::Type1Rotary);
    let reset_wire =
        encode_jvs_frame(JVS_BROADCAST_ADDR, &[JVS_CMD_RESET, JVS_CMD_RESET_ARG]).unwrap();
    let assign_far = encode_jvs_frame(JVS_BROADCAST_ADDR, &[JVS_CMD_SET_ADDR, 0x01]).unwrap();
    let assign_near = encode_jvs_frame(JVS_BROADCAST_ADDR, &[JVS_CMD_SET_ADDR, 0x02]).unwrap();
    let _ = bus.transact(&reset_wire);
    let _ = bus.transact(&reset_wire);
    assert!(matches!(
        bus.transact(&assign_far),
        JvsBusExchange::Reply {
            responder: 0x01,
            ..
        }
    ));
    assert!(matches!(
        bus.transact(&assign_near),
        JvsBusExchange::Reply {
            responder: 0x02,
            ..
        }
    ));
    assert_eq!(bus.sense_level(), JvsSenseLevel::Addressed0V);
    bus
}

// ---------------------------------------------------------------------------
// 1. MIE hardware registers, memory map, GPIO/ADC and side-effect-free peek
// ---------------------------------------------------------------------------

#[test]
fn mie_hardware_memory_map_gpio_and_adc() {
    let rom = [0xC3, 0x00, 0x01, 0x76];
    assert_eq!(
        MieHardware::new(
            MieConfig::standard(0x10),
            &rom,
            erased_mie_eeprom(),
            JvsBus::empty()
        )
        .err(),
        Some(MieError::InvalidConfig)
    );
    assert_eq!(
        MieHardware::new(
            MieConfig::standard(0x01),
            &vec![0u8; 2049],
            erased_mie_eeprom(),
            JvsBus::empty()
        )
        .err(),
        Some(MieError::RomTooLarge)
    );

    let mut hw_no_ext = MieHardware::new(
        MieConfig::standard(0b1011),
        &rom,
        erased_mie_eeprom(),
        JvsBus::single_type1(),
    )
    .unwrap();
    assert_eq!(hw_no_ext.read_mem(MIE_ROM_BASE), 0xC3);
    hw_no_ext.write_mem(MIE_ROM_BASE, 0x00);
    assert_eq!(hw_no_ext.read_mem(MIE_ROM_BASE), 0xC3);
    hw_no_ext.write_mem(MIE_IRAM_BASE, 0x5A);
    hw_no_ext.write_mem(MIE_IRAM_END, 0xA5);
    assert_eq!(hw_no_ext.read_mem(MIE_IRAM_BASE), 0x5A);
    assert_eq!(hw_no_ext.read_mem(MIE_IRAM_END), 0xA5);
    hw_no_ext.write_mem(MIE_ERAM_BASE, 0x42);
    assert_eq!(hw_no_ext.read_mem(MIE_ERAM_BASE), 0xFF);
    assert!(hw_no_ext.external_ram().is_none());

    let mut hw = MieHardware::new(
        MieConfig::standard(0b1011).with_external_ram(true),
        &rom,
        erased_mie_eeprom(),
        JvsBus::single_type1(),
    )
    .unwrap();
    hw.write_mem(MIE_ERAM_BASE, 0x11);
    hw.write_mem(MIE_ERAM_END, 0x99);
    assert_eq!(hw.read_mem(MIE_ERAM_BASE), 0x11);
    assert_eq!(hw.read_mem(MIE_ERAM_END), 0x99);

    // Fixed fills around the Maple block, and its images every 0x40 bytes.
    assert_eq!(hw.read_mem(0x0800), 0xFF);
    assert_eq!(hw.read_mem(0x6FFF), 0xFF);
    assert_eq!(hw.read_mem(0x7024), 0x00);
    assert_eq!(hw.read_mem(0x703F), 0x00);
    hw.write_mem(0x7043, 0x07);
    hw.write_mem(0x77C4, 0x5A);
    assert_eq!(hw.read_mem(MIE_MAPLE_LENGTH_ADDR), 0x07);
    assert_eq!(hw.read_mem(MIE_STAGING_BASE), 0x5A);

    let mut ids = Vec::new();
    hw.visit_blocks(|blk| ids.push(blk.id()));
    assert_eq!(ids.len(), 3);
    assert!(MemId::ordered(&ids));

    let idle_gpio5 = hw.read_io(MIE_PORT_GPIO_STATUS);
    assert_eq!(idle_gpio5 & 0x0F, 0b1011);
    assert_ne!(idle_gpio5 & MIE_GPIO5_MONITOR_31KHZ_BIT, 0);
    assert_ne!(idle_gpio5 & MIE_GPIO5_TEST_N_BIT, 0);
    assert_ne!(idle_gpio5 & MIE_GPIO5_SERVICE_N_BIT, 0);
    assert_ne!(idle_gpio5 & MIE_GPIO5_DO_BIT, 0);

    // Test pulls bit 4 low and Service bit 5. Neither moves another input.
    hw.set_cabinet_signals(CABINET_TEST, [0; 8]);
    assert_eq!(hw.read_io(MIE_PORT_GPIO_STATUS), idle_gpio5 & !0x10);
    hw.set_cabinet_signals(CABINET_SERVICE, [0; 8]);
    assert_eq!(hw.read_io(MIE_PORT_GPIO_STATUS), idle_gpio5 & !0x20);

    hw.set_cabinet_signals(
        CABINET_TEST | CABINET_SERVICE,
        [
            0x1200, 0x3400, 0x5600, 0x7800, 0x9A00, 0xBC00, 0xDE00, 0xF000,
        ],
    );
    let active_gpio5 = hw.read_io(MIE_PORT_GPIO_STATUS);
    assert_eq!(active_gpio5 & MIE_GPIO5_TEST_N_BIT, 0);
    assert_eq!(active_gpio5 & MIE_GPIO5_SERVICE_N_BIT, 0);

    for (ch, expected) in [0x12u8, 0x34, 0x56, 0x78, 0x9A, 0xBC, 0xDE, 0xF0]
        .into_iter()
        .enumerate()
    {
        hw.write_io(MIE_PORT_ADC, u8::try_from(ch).unwrap());
        assert_eq!(hw.read_io(MIE_PORT_ADC), expected);
    }

    // Each direction bit covers a whole port, and reset makes all of them inputs.
    assert_eq!(hw.read_io(MIE_PORT_GPIO_DIR), 0xFF);
    assert_eq!(hw.read_io(1), 0xFF);
    hw.set_gpio_input(1, 0xF0);
    hw.write_io(1, 0x0A);
    assert_eq!(hw.read_io(1), 0xF0);
    hw.write_io(MIE_PORT_GPIO_DIR, !(1 << 1));
    assert_eq!(hw.read_io(1), 0x0A);
    assert_eq!(hw.read_io(2), 0xFF);
}

#[test]
fn mie_gpio3_drives_di_cs_sk_only_as_an_output() {
    let mut hw = MieHardware::new(
        MieConfig::standard(0x01),
        &[],
        erased_mie_eeprom(),
        JvsBus::empty(),
    )
    .unwrap();
    let ewen_then_write = [
        (0b10_0110_0000u32, 10u8),
        ((0b101u32 << 15) | (0x15 << 8) | 0xA7, 18),
    ];
    // Literal pins: DI on bit 4, CS on bit 5, SK on bit 6.
    let clock_all = |hw: &mut MieHardware| {
        for (bits, width) in ewen_then_write {
            for shift in (0..width).rev() {
                let di = if (bits >> shift) & 1 != 0 { 0x10 } else { 0x00 };
                hw.write_io(MIE_PORT_GPIO_EEPROM, 0x20 | di);
                hw.write_io(MIE_PORT_GPIO_EEPROM, 0x60 | di);
            }
            hw.write_io(MIE_PORT_GPIO_EEPROM, 0x00);
        }
    };

    clock_all(&mut hw);
    assert!(hw.eeprom().busy_until().is_none());

    hw.write_io(MIE_PORT_GPIO_DIR, GPIO_DIR_EEPROM_OUT);
    clock_all(&mut hw);
    assert!(hw.eeprom().busy_until().is_some());
    hw.advance(hw.now() + DEFAULT_EEPROM_TIMING.write + 1);
    assert_eq!(hw.eeprom().bytes()[0x15], 0xA7);
}

#[test]
fn mie_hardware_uart_sense_and_side_effect_free_peek() {
    let mut hw = MieHardware::new(
        MieConfig::standard(0x01),
        &[],
        erased_mie_eeprom(),
        JvsBus::single_type1(),
    )
    .unwrap();

    assert_eq!(hw.read_io(MIE_PORT_JVS_SENSE), SENSE_UNADDRESSED);

    let assign_wire = encode_jvs_frame(JVS_BROADCAST_ADDR, &[JVS_CMD_SET_ADDR, 0x01]).unwrap();
    hw.write_io(MIE_PORT_JVS_DRIVER, JVS_DRIVER_ENABLE_BIT);
    for &byte in &assign_wire {
        hw.write_io(MIE_PORT_UART_DATA, byte);
    }
    // The transmitter reports sent before the driver goes off, so a program that
    // waits for it can end the packet. The falling edge brings the answer.
    hw.advance(hw.now() + jvs_line_ticks(assign_wire.len()));
    assert_eq!(
        hw.read_io(MIE_PORT_UART_LSR),
        UART_LSR_WRITABLE | UART_LSR_SENT
    );
    assert_eq!(hw.pending_jvs_delivery_at(), None);
    hw.write_io(MIE_PORT_JVS_DRIVER, 0);
    finish_jvs_answer(&mut hw);
    assert_ne!(hw.read_io(MIE_PORT_UART_LSR) & UART_LSR_READABLE, 0);
    assert_eq!(hw.read_io(MIE_PORT_JVS_SENSE), SENSE_ADDRESSED);

    // Side-effect-free peek never pops UART RX FIFO or mutates state.
    let before_peek = hw.save_state();
    assert_eq!(hw.peek_io(MIE_PORT_UART_DATA), JVS_SYNC);
    assert_eq!(hw.peek_io(MIE_PORT_UART_DATA), JVS_SYNC);
    assert_eq!(hw.peek_mem(MIE_IRAM_BASE), 0x00);
    assert_eq!(hw.save_state(), before_peek);

    // With divisor access on, port 10 moves no JVS data in either direction.
    hw.write_io(MIE_PORT_UART_LCR, UART_LCR_DIVISOR_ACCESS);
    assert_eq!(hw.read_io(MIE_PORT_UART_DATA), 0x00);
    mie_uart_send(&mut hw, &[0xAA]);
    assert_eq!(hw.pending_jvs_delivery_at(), None);
    hw.write_io(MIE_PORT_UART_LCR, 0x03);
    assert_eq!(hw.read_io(MIE_PORT_UART_DATA), JVS_SYNC);

    let empty = MieHardware::new(
        MieConfig::standard(0x01),
        &[],
        erased_mie_eeprom(),
        JvsBus::empty(),
    )
    .unwrap();
    assert_eq!(empty.peek_io(MIE_PORT_JVS_SENSE), SENSE_NO_DEVICE);
}

fn jvs_line_ticks(bytes: usize) -> u64 {
    u64::try_from(bytes).unwrap() * JVS_TICKS_PER_BYTE
}

/// One byte can wait while another one is on the line, as in a 16550.
#[test]
fn mie_transmitter_is_busy_while_its_bytes_are_on_the_line() {
    const BOTH: u8 = UART_LSR_WRITABLE | UART_LSR_SENT;
    let mut hw = MieHardware::new(
        MieConfig::standard(0x01),
        &[],
        erased_mie_eeprom(),
        JvsBus::single_type1(),
    )
    .unwrap();
    assert_eq!(hw.read_io(MIE_PORT_UART_LSR), BOTH);
    hw.write_io(MIE_PORT_JVS_DRIVER, JVS_DRIVER_ENABLE_BIT);
    hw.write_io(MIE_PORT_UART_DATA, JVS_SYNC);
    assert_eq!(hw.read_io(MIE_PORT_UART_LSR), UART_LSR_WRITABLE);
    hw.write_io(MIE_PORT_UART_DATA, JVS_BROADCAST_ADDR);
    assert_eq!(hw.read_io(MIE_PORT_UART_LSR), 0);

    hw.advance(JVS_TICKS_PER_BYTE - 1);
    assert_eq!(hw.read_io(MIE_PORT_UART_LSR), 0);
    hw.advance(JVS_TICKS_PER_BYTE);
    assert_eq!(hw.read_io(MIE_PORT_UART_LSR), UART_LSR_WRITABLE);
    hw.advance(2 * JVS_TICKS_PER_BYTE - 1);
    assert_eq!(hw.read_io(MIE_PORT_UART_LSR), UART_LSR_WRITABLE);
    hw.advance(2 * JVS_TICKS_PER_BYTE);
    assert_eq!(hw.read_io(MIE_PORT_UART_LSR), BOTH);
}

/// The name of the I/O board takes more than 5 ms on the line. A program can
/// read each byte when it arrives, also after a savestate in the middle.
#[test]
fn mie_jvs_answer_arrives_one_byte_at_a_time() {
    let boot = || {
        MieHardware::new(
            MieConfig::standard(0x01),
            &[],
            erased_mie_eeprom(),
            JvsBus::single_type1(),
        )
        .unwrap()
    };
    let mut hw = boot();
    let assign = encode_jvs_frame(JVS_BROADCAST_ADDR, &[JVS_CMD_SET_ADDR, 0x01]).unwrap();
    assert!(mie_uart_exchange(&mut hw, &assign).is_some());

    // The program waits until the request is sent, then drops the driver.
    let request = encode_jvs_frame(0x01, &[JVS_CMD_IO_IDENT]).unwrap();
    hw.write_io(MIE_PORT_JVS_DRIVER, JVS_DRIVER_ENABLE_BIT);
    for &byte in &request {
        hw.write_io(MIE_PORT_UART_DATA, byte);
    }
    let sent = hw.now() + jvs_line_ticks(request.len());
    hw.advance(sent);
    hw.write_io(MIE_PORT_JVS_DRIVER, 0);

    let mut wire = Vec::new();
    let mut expected = sent + JVS_DEFAULT_TURNAROUND_TICKS + JVS_TICKS_PER_BYTE;
    while let Some(arrival) = hw.pending_jvs_delivery_at() {
        assert_eq!(arrival, expected);
        hw.advance(arrival - 1);
        assert_eq!(hw.read_io(MIE_PORT_UART_LSR) & UART_LSR_READABLE, 0);
        hw.advance(arrival);
        assert_ne!(hw.read_io(MIE_PORT_UART_LSR) & UART_LSR_READABLE, 0);
        if wire.len() == 10 {
            let saved = hw.save_state();
            hw = boot();
            hw.load_state(&saved).unwrap();
            assert_eq!(hw.save_state(), saved);

            let mut lost_deadline = saved;
            lost_deadline.jvs_reply_at = None;
            assert_eq!(
                boot().load_state(&lost_deadline),
                Err(StateError::InvalidScalar)
            );
        }
        wire.push(hw.read_io(MIE_PORT_UART_DATA));
        expected += JVS_TICKS_PER_BYTE;
    }
    assert!(hw.now() - sent > 5_000 * 529_200);
    let payload = decode_jvs_frame(&wire).unwrap().payload;
    assert_eq!(payload[..2], [JVS_STATUS_OK, JVS_REPORT_OK]);
    assert!(payload[2..].starts_with(TYPE1_IO_IDENT));
}

// ---------------------------------------------------------------------------
// 2. MIE 7-level IM 2 interrupt priority, even vector sequence & acknowledge
// ---------------------------------------------------------------------------

#[test]
fn mie_irq_acknowledge_supplies_the_vector_and_clears_the_level() {
    let mut hw = MieHardware::new(
        MieConfig::standard(0x01),
        &[],
        erased_mie_eeprom(),
        JvsBus::empty(),
    )
    .unwrap();

    hw.write_io(MIE_PORT_IRQ_ENABLE, 0x7F);
    for level in 0..7u8 {
        hw.raise_irq(level);
    }
    assert_eq!(hw.read_io(MIE_PORT_IRQ_PENDING), 0x7F);

    for level in 0..7u8 {
        assert!(hw.irq_asserted());
        assert_eq!(hw.ack_irq_vector(), MIE_IRQ_VECTOR_BASE + level * 2);
        assert_eq!(hw.read_io(MIE_PORT_IRQ_PENDING), 0x7F & (0x7E << level));
    }
    assert!(!hw.irq_asserted());

    // A write to the pending register stores the byte.
    hw.write_io(MIE_PORT_IRQ_PENDING, 0x12);
    assert_eq!(hw.read_io(MIE_PORT_IRQ_PENDING), 0x12);
    hw.write_io(MIE_PORT_IRQ_PENDING, 0x00);
    assert!(!hw.irq_asserted());

    // After reset the Maple engine has no level, so a request interrupts nothing.
    assert_eq!(hw.read_io(MIE_PORT_MAPLE_LEVEL), MIE_IRQ_MAPLE_NONE);
    hw.host_submit_maple(1_000, &[0x0100_0001]).unwrap();
    hw.advance(1_000 + MIE_MAPLE_XFER_TICKS);
    assert_eq!(hw.read_io(MIE_PORT_IRQ_PENDING), 0x00);

    hw.write_io(MIE_PORT_MAPLE_LEVEL, 4);
    hw.write_io(MIE_PORT_IRQ_ENABLE, 1u8 << 4);
    let start = hw.now();
    hw.host_submit_maple(start, &[0x0100_0001]).unwrap();
    hw.advance(start + MIE_MAPLE_XFER_TICKS - 1);
    assert!(!hw.irq_asserted());
    hw.advance(start + MIE_MAPLE_XFER_TICKS);
    assert!(hw.irq_asserted());
    assert_eq!(hw.ack_irq_vector(), MIE_IRQ_VECTOR_BASE + 8);
    assert!(!hw.irq_asserted());
}

// ---------------------------------------------------------------------------
// 3. Maple receive, multi-part reply and reset
// ---------------------------------------------------------------------------

#[test]
fn mie_maple_receive_and_two_part_reply() {
    let cfg = MieConfig::standard(0x01);
    let mut hw = MieHardware::new(cfg, &[], erased_mie_eeprom(), JvsBus::empty()).unwrap();
    hw.write_io(MIE_PORT_IRQ_ENABLE, 0x7F);
    hw.write_io(MIE_PORT_MAPLE_LEVEL, 2);

    let request: Vec<u32> = (0u32..8).map(|i| 0xA000_0000 | (i * 0x0101)).collect();
    hw.host_submit_maple(10_000, &request).unwrap();
    assert_eq!(hw.host_maple_status(), MieMapleStatus::Pending);
    assert_eq!(read_maple_control(&hw), MAPLE_CTRL_RXB);
    assert!(!hw.irq_asserted());

    let received = 10_000 + MIE_MAPLE_XFER_TICKS;
    hw.advance(received);
    assert_eq!(read_maple_control(&hw), MAPLE_CTRL_RFB);
    assert_eq!(hw.read_mem(MIE_MAPLE_LENGTH_ADDR), 7);
    assert_eq!(read_maple_buffer(&hw), request);
    assert_eq!(hw.ack_irq_vector(), MIE_IRQ_VECTOR_BASE + 4);

    // The length register holds the whole reply and counts the parts down.
    let reply: Vec<u32> = (0u32..12).map(|i| 0x5500_0000 | (i + 1)).collect();
    fill_maple_buffer(&mut hw, &reply[..8]);
    hw.write_mem(MIE_MAPLE_LENGTH_ADDR, 11);
    write_maple_control(&mut hw, MAPLE_CTRL_TXB);
    assert_eq!(read_maple_control(&hw), MAPLE_CTRL_TXB);
    // The bit is already set, so writing it again starts nothing.
    hw.advance(received + 1_000);
    write_maple_control(&mut hw, MAPLE_CTRL_TXB);

    let first_part = received + MIE_MAPLE_XFER_TICKS;
    hw.advance(first_part);
    assert_eq!(read_maple_control(&hw), MAPLE_CTRL_TXB | MAPLE_CTRL_EMP);
    assert_eq!(hw.read_mem(MIE_MAPLE_LENGTH_ADDR), 3);
    assert_eq!(hw.host_maple_status(), MieMapleStatus::Pending);
    assert!(!hw.irq_asserted());

    fill_maple_buffer(&mut hw, &reply[8..]);
    write_maple_control(&mut hw, MAPLE_CTRL_TXB | MAPLE_CTRL_CTXB | MAPLE_CTRL_ENDP);
    hw.advance(first_part + MIE_MAPLE_XFER_TICKS);
    assert_eq!(
        read_maple_control(&hw),
        MAPLE_CTRL_ENDP | MAPLE_CTRL_EMP | MAPLE_CTRL_TFB
    );
    assert!(!hw.irq_asserted());
    assert_eq!(
        hw.host_maple_status(),
        MieMapleStatus::ReplyReady { words: 12 }
    );
    assert_eq!(hw.take_host_maple_reply(), Some(reply));
    assert_eq!(hw.host_maple_status(), MieMapleStatus::Idle);
}

/// The host gets each part when it has crossed the wire. If it looks late, the
/// part that is on the wire by then stays for the next look.
#[test]
fn mie_host_takes_a_reply_part_by_part() {
    let cfg = MieConfig::standard(0x01);
    let reply: Vec<u32> = (0u32..12).map(|i| 0x5500_0000 | (i + 1)).collect();
    for late in [false, true] {
        let mut hw = MieHardware::new(cfg, &[], erased_mie_eeprom(), JvsBus::empty()).unwrap();
        hw.host_submit_maple(0, &[0x0100_0001]).unwrap();
        hw.advance(MIE_MAPLE_XFER_TICKS);
        assert_eq!(hw.take_host_maple_part(), None);

        fill_maple_buffer(&mut hw, &reply[..8]);
        hw.write_mem(MIE_MAPLE_LENGTH_ADDR, 11);
        write_maple_control(&mut hw, MAPLE_CTRL_TXB);
        assert_eq!(hw.earliest_reply_at(), 2 * MIE_MAPLE_XFER_TICKS);
        assert_eq!(hw.take_host_maple_part(), None);
        hw.advance(2 * MIE_MAPLE_XFER_TICKS);

        let first = Some((reply[..8].to_vec(), false));
        if !late {
            assert_eq!(hw.take_host_maple_part(), first);
            assert_eq!(hw.take_host_maple_part(), None);
        }
        fill_maple_buffer(&mut hw, &reply[8..]);
        write_maple_control(&mut hw, MAPLE_CTRL_TXB | MAPLE_CTRL_CTXB | MAPLE_CTRL_ENDP);
        if late {
            assert_eq!(hw.take_host_maple_part(), first);
        }
        assert_eq!(hw.take_host_maple_part(), None);
        hw.advance(3 * MIE_MAPLE_XFER_TICKS);
        assert_eq!(hw.take_host_maple_part(), Some((reply[8..].to_vec(), true)));
        assert_eq!(hw.host_maple_status(), MieMapleStatus::Idle);
    }
}

#[test]
fn mie_maple_request_beyond_the_buffer_sets_overflow() {
    let cfg = MieConfig::standard(0x01);
    let mut hw = MieHardware::new(cfg, &[], erased_mie_eeprom(), JvsBus::empty()).unwrap();
    assert_eq!(
        hw.host_submit_maple(0, &[]),
        Err(MieError::InvalidMapleLength)
    );
    assert_eq!(
        hw.host_submit_maple(0, &vec![0; MIE_MAX_MAPLE_WORDS + 1]),
        Err(MieError::InvalidMapleLength)
    );

    let request: Vec<u32> = (1u32..=9).collect();
    hw.host_submit_maple(0, &request).unwrap();
    hw.advance(MIE_MAPLE_XFER_TICKS);
    assert_eq!(read_maple_control(&hw), MAPLE_CTRL_RFB | MAPLE_CTRL_BFOV);
    assert_eq!(hw.read_mem(MIE_MAPLE_LENGTH_ADDR), 8);
    assert_eq!(read_maple_buffer(&hw), request[..8]);

    hw.host_submit_maple(MIE_MAPLE_XFER_TICKS, &request[..1])
        .unwrap();
    assert_eq!(read_maple_control(&hw), MAPLE_CTRL_RXB);
}

/// The Sega program waits for `EMP` and `TFB` with no time limit, so nothing
/// that the host sends may keep a started reply from setting them.
#[test]
fn mie_reply_runs_to_its_end_under_a_request_or_a_reset() {
    let cfg = MieConfig::standard(0x01);
    for reset in [false, true] {
        let mut hw = MieHardware::new(cfg, &[], erased_mie_eeprom(), JvsBus::empty()).unwrap();
        hw.write_io(MIE_PORT_IRQ_ENABLE, 0x7F);
        hw.write_io(MIE_PORT_MAPLE_LEVEL, 2);
        hw.host_submit_maple(0, &[0x0100_0001]).unwrap();
        hw.advance(MIE_MAPLE_XFER_TICKS);
        assert_eq!(hw.ack_irq_vector(), MIE_IRQ_VECTOR_BASE + 4);

        // The first of two parts is on the wire when the host gives up.
        let reply = [0x5500_0001; 8];
        fill_maple_buffer(&mut hw, &reply);
        hw.write_mem(MIE_MAPLE_LENGTH_ADDR, 15);
        write_maple_control(&mut hw, MAPLE_CTRL_TXB);
        let cut = hw.now() + 1_000;
        let hres = if reset {
            hw.host_maple_reset(cut);
            MAPLE_CTRL_HRES
        } else {
            hw.host_submit_maple(cut, &[0x0100_0001]).unwrap();
            0
        };
        assert_eq!(read_maple_control(&hw), MAPLE_CTRL_TXB | hres);
        assert_eq!(read_maple_buffer(&hw), reply);
        assert_eq!(hw.host_maple_status(), MieMapleStatus::Idle);

        hw.advance(2 * MIE_MAPLE_XFER_TICKS);
        assert_eq!(
            read_maple_control(&hw),
            MAPLE_CTRL_TXB | MAPLE_CTRL_EMP | hres
        );
        // `TXB` holds the wire between the parts.
        hw.host_submit_maple(hw.now() + 1_000, &[0x0100_0001])
            .unwrap();
        assert_eq!(
            read_maple_control(&hw),
            MAPLE_CTRL_TXB | MAPLE_CTRL_EMP | hres
        );
        write_maple_control(
            &mut hw,
            MAPLE_CTRL_TXB | MAPLE_CTRL_CTXB | MAPLE_CTRL_ENDP | hres,
        );
        assert!(!hw.irq_asserted());
        hw.advance(hw.now() + MIE_MAPLE_XFER_TICKS);
        assert_eq!(
            read_maple_control(&hw),
            MAPLE_CTRL_ENDP | MAPLE_CTRL_EMP | MAPLE_CTRL_TFB | hres
        );
        // The reset pattern requests its interrupt now. No one gets the reply.
        assert_eq!(hw.irq_asserted(), reset);
        assert_eq!(hw.host_maple_status(), MieMapleStatus::Idle);
        assert_eq!(hw.take_host_maple_reply(), None);

        // The host asks again, and the part answers with the new reply only.
        // The end of the last reply stays visible until then.
        hw.host_submit_maple(hw.now(), &[0x0100_0001]).unwrap();
        assert_eq!(
            read_maple_control(&hw),
            MAPLE_CTRL_ENDP | MAPLE_CTRL_EMP | MAPLE_CTRL_TFB | MAPLE_CTRL_RXB
        );
        hw.advance(hw.now() + MIE_MAPLE_XFER_TICKS);
        fill_maple_buffer(&mut hw, &[0x0700_0000]);
        write_maple_control(&mut hw, MAPLE_CTRL_TXB | MAPLE_CTRL_ENDP);
        assert_eq!(read_maple_control(&hw), MAPLE_CTRL_TXB | MAPLE_CTRL_ENDP);
        hw.advance(hw.now() + MIE_MAPLE_XFER_TICKS);
        assert_eq!(hw.take_host_maple_reply(), Some(vec![0x0700_0000]));
    }
}

/// A reply that starts while the next request arrives is not its answer.
#[test]
fn mie_reply_that_meets_a_request_is_lost_with_it() {
    let cfg = MieConfig::standard(0x01);
    let mut hw = MieHardware::new(cfg, &[], erased_mie_eeprom(), JvsBus::empty()).unwrap();
    hw.host_submit_maple(0, &[0x0100_0001]).unwrap();
    hw.advance(MIE_MAPLE_XFER_TICKS);

    hw.host_submit_maple(MIE_MAPLE_XFER_TICKS + 1_000, &[0x0100_0001])
        .unwrap();
    write_maple_control(&mut hw, MAPLE_CTRL_TXB | MAPLE_CTRL_ENDP);
    hw.advance(hw.now() + MIE_MAPLE_XFER_TICKS);
    assert_eq!(
        read_maple_control(&hw),
        MAPLE_CTRL_ENDP | MAPLE_CTRL_EMP | MAPLE_CTRL_TFB
    );
    assert_eq!(hw.take_host_maple_reply(), None);
}

#[test]
fn mie_maple_reset_abandons_a_receive_and_roundtrips() {
    let cfg = MieConfig::standard(0x01);
    let mut hw = MieHardware::new(cfg, &[], erased_mie_eeprom(), JvsBus::empty()).unwrap();
    hw.write_io(MIE_PORT_IRQ_ENABLE, 0x7F);
    hw.write_io(MIE_PORT_MAPLE_LEVEL, 0);

    hw.host_submit_maple(1_000, &[0x1122_3344, 0x5566_7788])
        .unwrap();
    hw.host_maple_reset(1_500);
    assert_eq!(hw.host_maple_status(), MieMapleStatus::Idle);
    assert_eq!(read_maple_control(&hw), MAPLE_CTRL_HRES);

    // Save with the reset on the wire. Both copies finish it at the same time.
    let saved = hw.save_state();
    let rt = roundtrip_pod(
        saved,
        MieHardwareState::reset_state(cfg, JvsBus::empty().save_state()),
    );
    assert_eq!(rt, saved);
    let mut restored = MieHardware::new(cfg, &[], erased_mie_eeprom(), JvsBus::empty()).unwrap();
    restored.load_state(&rt).unwrap();
    for instance in [&mut hw, &mut restored] {
        instance.advance(1_000 + MIE_MAPLE_XFER_TICKS);
        assert!(!instance.irq_asserted());
        instance.advance(1_500 + MIE_MAPLE_XFER_TICKS);
        assert_eq!(instance.ack_irq_vector(), MIE_IRQ_VECTOR_BASE);
        assert_eq!(read_maple_control(instance), MAPLE_CTRL_HRES);
    }
    assert_eq!(restored.save_state(), hw.save_state());

    // The next request clears the reset flag.
    let now = hw.now();
    hw.host_submit_maple(now, &[0xDEAD_BEEF]).unwrap();
    assert_eq!(read_maple_control(&hw), MAPLE_CTRL_RXB);

    // A transfer without its deadline is not a state this part can reach.
    let mut forged = hw.save_state();
    forged.transfer_done_at = None;
    assert_eq!(hw.load_state(&forged), Err(StateError::InvalidScalar));
}

// ---------------------------------------------------------------------------
// 4. Executable top-z80 MIE controller running an original Z80 program
// ---------------------------------------------------------------------------

#[test]
fn mie_z80_controller_executes_original_program_over_maple_and_jvs() {
    let rom = build_mie_maple_jvs_rom();
    let cfg = MieConfig::standard(0x01);
    let mut ctrl =
        MieController::new(cfg, &rom, erased_mie_eeprom(), JvsBus::single_type1()).unwrap();

    // Execute Z80 boot, JVS reset + F1 01 enumeration, UART polling and sense sampling.
    ctrl.run_t_states(30_000);

    assert_eq!(
        ctrl.hardware().jvs_bus().node(0).unwrap().address(),
        Some(1)
    );
    assert_eq!(
        ctrl.hardware().jvs_bus().sense_level(),
        JvsSenseLevel::Addressed0V
    );
    assert_eq!(ctrl.hardware().peek_mem(0x7B02), SENSE_ADDRESSED);

    let rx_len = usize::from(ctrl.hardware().peek_mem(0x7B01));
    assert_eq!(rx_len, 6);
    let mut rx_wire = Vec::with_capacity(rx_len);
    for idx in 0..rx_len {
        rx_wire.push(
            ctrl.hardware()
                .peek_mem(0x7B10 + u16::try_from(idx).unwrap()),
        );
    }
    let decoded_jvs = decode_jvs_frame(&rx_wire).unwrap();
    assert_eq!(decoded_jvs.node, JVS_HOST_ADDR);
    assert_eq!(decoded_jvs.payload, vec![JVS_STATUS_OK, JVS_REPORT_OK]);

    let maple_req: [u32; 8] = [
        0x0102_0304,
        0x1112_1314,
        0x2122_2324,
        0x3132_3334,
        0x4142_4344,
        0x5152_5354,
        0x6162_6364,
        0x7172_7374,
    ];
    let expected_reply: Vec<u32> = maple_req
        .iter()
        .chain(&maple_req[..2])
        .map(|&w| w ^ 0x5A5A_5A5A)
        .collect();
    ctrl.host_submit_maple(&maple_req).unwrap();

    // Save with the first part of the reply on the wire.
    let sending = |ctrl: &MieController| read_maple_control(ctrl.hardware()) & MAPLE_CTRL_TXB != 0;
    for _ in 0..10_000 {
        if sending(&ctrl) {
            break;
        }
        ctrl.step_t_state();
    }
    ctrl.run_t_states(100);
    assert_eq!(read_maple_control(ctrl.hardware()), MAPLE_CTRL_TXB);
    let mid_state = ctrl.save_state();
    let mut clone =
        MieController::new(cfg, &rom, erased_mie_eeprom(), JvsBus::single_type1()).unwrap();
    let rt = roundtrip_pod(mid_state, clone.save_state());
    assert_eq!(rt, mid_state);
    clone
        .load_state(&rt, &roundtrip_pod(ctrl.save_cpu(), clone.save_cpu()))
        .unwrap();
    copy_controller_blocks(&ctrl, &mut clone);

    ctrl.run_t_states(10_000);
    clone.run_t_states(10_000);

    assert_eq!(
        ctrl.host_maple_status(),
        MieMapleStatus::ReplyReady { words: 10 }
    );
    assert_eq!(
        clone.host_maple_status(),
        MieMapleStatus::ReplyReady { words: 10 }
    );
    assert_eq!(ctrl.take_host_maple_reply(), Some(expected_reply.clone()));
    assert_eq!(clone.take_host_maple_reply(), Some(expected_reply));
    assert_eq!(ctrl.hardware().peek_mem(0x7B00), 1);
    assert_eq!(clone.hardware().peek_mem(0x7B00), 1);
    assert_eq!(ctrl.save_state(), clone.save_state());
    assert_eq!(ctrl.save_cpu(), clone.save_cpu());
}

// ---------------------------------------------------------------------------
// 5. Mid-programming 93C46 x8 (via Z80 GPIO 3) & x16 (SH-4) save/restore
// ---------------------------------------------------------------------------

#[test]
fn mie_mid_programming_eeprom_x8_save_restore_without_corruption() {
    let rom = build_mie_eeprom_writer_rom(0x15, 0xA7);
    let cfg = MieConfig::standard(0x01);
    let mut ctrl = MieController::new(cfg, &rom, erased_mie_eeprom(), JvsBus::empty()).unwrap();

    ctrl.run_t_states(3_000);
    assert_eq!(ctrl.hardware().peek_mem(0x7800), 0x01);
    let busy_until = ctrl.hardware().eeprom().busy_until().unwrap();
    assert_eq!(ctrl.hardware().eeprom().bytes()[0x15], 0xFF);

    let mid_state: MieControllerState = ctrl.save_state();
    let mut restored = MieController::new(cfg, &rom, erased_mie_eeprom(), JvsBus::empty()).unwrap();
    let wire_rt = roundtrip_pod(mid_state, restored.save_state());
    assert_eq!(wire_rt, mid_state);
    restored
        .load_state(
            &wire_rt,
            &roundtrip_pod(ctrl.save_cpu(), restored.save_cpu()),
        )
        .unwrap();
    copy_controller_blocks(&ctrl, &mut restored);
    assert_eq!(restored.hardware().eeprom().bytes()[0x15], 0xFF);

    let finish_at = busy_until + MIE_Z80_TICKS_PER_T * 16;
    for instance in [&mut ctrl, &mut restored] {
        instance.hardware_mut().advance(finish_at);
        assert!(instance.hardware().eeprom().busy_until().is_none());
        assert_eq!(
            instance.hardware().eeprom().bytes()[0x14..0x17],
            [0xFF, 0xA7, 0xFF]
        );
        assert_eq!(read_mie_x8_byte_via_io(instance.hardware_mut(), 0x15), 0xA7);
    }
}

#[test]
fn mainboard_mid_programming_eeprom_x16_save_restore_without_corruption() {
    let mut eeprom = erased_mainboard_eeprom();
    let mut now = 1_000;
    write_sh4_x16_word(&mut eeprom, &mut now, 0x07, 0xBEEF);
    assert!(eeprom.busy_until().is_some());
    assert_eq!(eeprom.bytes()[14..16], [0xFF, 0xFF]);

    let mid_state = eeprom.save_state();
    let mut restored = erased_mainboard_eeprom();
    let wire_rt = roundtrip_pod(mid_state, restored.save_state());
    assert_eq!(wire_rt, mid_state);
    restored.load_state(&wire_rt).unwrap();

    for instance in [&mut eeprom, &mut restored] {
        instance.advance(now + DEFAULT_EEPROM_TIMING.write);
        assert!(instance.busy_until().is_none());
        assert_eq!(instance.bytes()[12..16], [0xFF, 0xFF, 0xBE, 0xEF]);
    }
}

#[test]
fn mie_controller_state_must_agree_with_its_clock_and_straps() {
    let cfg = MieConfig::standard(0x01);
    let mut ctrl = MieController::new(cfg, &[], erased_mie_eeprom(), JvsBus::empty()).unwrap();
    ctrl.run_t_states(10);
    ctrl.host_submit_maple(&[0x0000_0001]).unwrap();
    let good = ctrl.save_state();
    let cpu = ctrl.save_cpu();
    assert_eq!(good.validate(&cpu), Ok(()));

    let mut wrong_clock = good;
    wrong_clock.hardware.now += 1;
    let mut overdue = good;
    overdue.hardware.transfer_done_at = Some(good.hardware.now);
    let mut other_straps = good;
    other_straps.hardware.config = MieConfig::standard(0x00);
    for forged in [wrong_clock, overdue, other_straps] {
        assert_eq!(
            ctrl.load_state(&forged, &cpu),
            Err(StateError::InvalidScalar)
        );
        assert_eq!(ctrl.save_state(), good);
        assert_eq!(ctrl.save_cpu(), cpu);
    }
}

/// A host that sleeps until [`MieController::earliest_reply_at`] sees the reply
/// at the T-state that completes it, and never needs more than one look per
/// Maple transfer.
#[test]
fn mie_reply_bound_never_sleeps_past_the_end_of_a_reply() {
    let rom = build_mie_maple_jvs_rom();
    let cfg = MieConfig::standard(0x01);
    let request: [u32; 8] = core::array::from_fn(|word| u32::try_from(word).unwrap());
    let ready = |ctrl: &MieController| {
        matches!(
            ctrl.host_maple_status(),
            MieMapleStatus::ReplyReady { words: 10 }
        )
    };

    let mut exact =
        MieController::new(cfg, &rom, erased_mie_eeprom(), JvsBus::single_type1()).unwrap();
    exact.run_t_states(30_000);
    exact.host_submit_maple(&request).unwrap();
    for _ in 0..10_000 {
        if ready(&exact) {
            break;
        }
        exact.step_t_state();
    }
    assert!(ready(&exact));

    let mut sleeper =
        MieController::new(cfg, &rom, erased_mie_eeprom(), JvsBus::single_type1()).unwrap();
    sleeper.run_t_states(30_000);
    sleeper.host_submit_maple(&request).unwrap();
    for _ in 0..16 {
        if ready(&sleeper) {
            break;
        }
        let wake_at = sleeper.earliest_reply_at();
        assert!(wake_at > sleeper.arcade_now());
        sleeper.run_until_arcade(wake_at);
    }
    assert!(ready(&sleeper));
    assert_eq!(sleeper.arcade_now(), exact.arcade_now());
    assert_eq!(sleeper.save_state(), exact.save_state());
    assert_eq!(sleeper.save_cpu(), exact.save_cpu());
}

// ---------------------------------------------------------------------------
// 6. Full JVS two-node daisy-chain, rotary, checksum error & stall timeout
// ---------------------------------------------------------------------------

#[test]
fn jvs_two_node_daisy_chain_sense_progression() {
    let mut bus =
        JvsBus::two_node_chain(JvsNodeProfile::Type1Standard, JvsNodeProfile::Type1Rotary);
    assert_eq!(bus.node_count(), 2);
    assert_eq!(bus.sense_level(), JvsSenseLevel::Unaddressed2V5);

    let reset_wire =
        encode_jvs_frame(JVS_BROADCAST_ADDR, &[JVS_CMD_RESET, JVS_CMD_RESET_ARG]).unwrap();
    for _ in 0..2 {
        assert!(matches!(
            bus.transact(&reset_wire),
            JvsBusExchange::NoResponse { .. }
        ));
    }

    // First F1 01 assigns far node (index 1); near node stays unassigned so SENSE stays 2.5V.
    let assign_far = encode_jvs_frame(JVS_BROADCAST_ADDR, &[JVS_CMD_SET_ADDR, 0x01]).unwrap();
    let JvsBusExchange::Reply {
        reply_wire: far_reply,
        responder: far_id,
        ..
    } = bus.transact(&assign_far)
    else {
        panic!("expected reply from far node");
    };
    assert_eq!(far_id, 0x01);
    assert_eq!(
        decode_jvs_frame(&far_reply).unwrap().payload,
        vec![JVS_STATUS_OK, JVS_REPORT_OK]
    );
    assert_eq!(bus.sense_level(), JvsSenseLevel::Unaddressed2V5);

    // Second F1 02 assigns near node (index 0) -> SENSE drops to 0V.
    let assign_near = encode_jvs_frame(JVS_BROADCAST_ADDR, &[JVS_CMD_SET_ADDR, 0x02]).unwrap();
    let JvsBusExchange::Reply {
        reply_wire: near_reply,
        responder: near_id,
        ..
    } = bus.transact(&assign_near)
    else {
        panic!("expected reply from near node");
    };
    assert_eq!(near_id, 0x02);
    assert_eq!(
        decode_jvs_frame(&near_reply).unwrap().payload,
        vec![JVS_STATUS_OK, JVS_REPORT_OK]
    );
    assert_eq!(bus.sense_level(), JvsSenseLevel::Addressed0V);
}

#[test]
fn jvs_two_node_discovery_and_rotary_reads() {
    let mut bus = enumerate_two_node_bus();

    let discover_far = encode_jvs_frame(
        0x01,
        &[
            JVS_CMD_IO_IDENT,
            JVS_CMD_CMD_REV,
            JVS_CMD_JVS_REV,
            JVS_CMD_COMM_REV,
            JVS_CMD_FEATURES,
        ],
    )
    .unwrap();
    let JvsBusExchange::Reply {
        reply_wire: disc_far_wire,
        ..
    } = bus.transact(&discover_far)
    else {
        panic!("expected discovery reply from far node");
    };
    let disc_far = decode_jvs_frame(&disc_far_wire).unwrap().payload;
    assert_eq!(
        &disc_far[2..2 + TYPE1_ROTARY_IO_IDENT.len()],
        TYPE1_ROTARY_IO_IDENT
    );
    assert!(
        disc_far
            .windows(4)
            .any(|w| w == [JVS_FEATURE_ROTARY, 2, 0x00, 0x00])
    );

    let discover_near = encode_jvs_frame(0x02, &[JVS_CMD_IO_IDENT, JVS_CMD_FEATURES]).unwrap();
    let JvsBusExchange::Reply {
        reply_wire: disc_near_wire,
        ..
    } = bus.transact(&discover_near)
    else {
        panic!("expected discovery reply from near node");
    };
    let disc_near = decode_jvs_frame(&disc_near_wire).unwrap().payload;
    assert_eq!(&disc_near[2..2 + TYPE1_IO_IDENT.len()], TYPE1_IO_IDENT);
    assert!(
        !disc_near
            .windows(4)
            .any(|w| w == [JVS_FEATURE_ROTARY, 2, 0x00, 0x00])
    );

    // Rotary read (0x23) on far node succeeds; on near node reports PARAM_ERR.
    bus.node_by_address_mut(0x01)
        .unwrap()
        .add_rotary_delta(0, 120);
    bus.node_by_address_mut(0x01)
        .unwrap()
        .add_rotary_delta(1, -5);
    let rotary_far = encode_jvs_frame(0x01, &[JVS_CMD_READ_ROTARY, 2]).unwrap();
    let JvsBusExchange::Reply {
        reply_wire: rot_far_wire,
        ..
    } = bus.transact(&rotary_far)
    else {
        panic!("expected rotary reply");
    };
    assert_eq!(
        decode_jvs_frame(&rot_far_wire).unwrap().payload,
        vec![JVS_STATUS_OK, JVS_REPORT_OK, 0x00, 0x78, 0xFF, 0xFB]
    );

    let rotary_near = encode_jvs_frame(0x02, &[JVS_CMD_READ_ROTARY, 1]).unwrap();
    let JvsBusExchange::Reply {
        reply_wire: rot_near_wire,
        ..
    } = bus.transact(&rotary_near)
    else {
        panic!("expected param error reply");
    };
    assert_eq!(
        decode_jvs_frame(&rot_near_wire).unwrap().payload,
        vec![JVS_STATUS_OK, JVS_REPORT_PARAM_ERR]
    );
}

#[test]
fn jvs_escaped_checksum_and_bad_checksum_rejection() {
    let mut bus = enumerate_two_node_bus();

    // Escaped 0xE0 checksum byte round-trip (0x02 + 0x04 + 0x32 + 0x01 + 0xA7 = 0xE0).
    let escaped_sum_req = encode_jvs_frame(0x02, &[JVS_CMD_WRITE_GPO, 1, 0xA7]).unwrap();
    assert_eq!(
        escaped_sum_req[escaped_sum_req.len() - 2..],
        [JVS_MARK, JVS_SYNC - 1]
    );
    let JvsBusExchange::Reply {
        reply_wire: gpo_reply,
        ..
    } = bus.transact(&escaped_sum_req)
    else {
        panic!("expected GPO reply");
    };
    assert_eq!(
        decode_jvs_frame(&gpo_reply).unwrap().payload,
        vec![JVS_STATUS_OK, JVS_REPORT_OK]
    );
    assert_eq!(bus.node_by_address(0x02).unwrap().outputs(), 0xA4);

    // Bad checksum on addressed node 0x02 -> JVS_STATUS_CHECKSUM_ERR without mutating outputs.
    let mut bad_sum_wire = encode_jvs_frame(0x02, &[JVS_CMD_WRITE_GPO, 1, 0x00]).unwrap();
    let tail_idx = bad_sum_wire.len() - 1;
    bad_sum_wire[tail_idx] = bad_sum_wire[tail_idx].wrapping_add(1);
    let JvsBusExchange::Reply {
        reply_wire: err_wire,
        responder: err_node,
        ..
    } = bus.transact(&bad_sum_wire)
    else {
        panic!("expected checksum error reply");
    };
    assert_eq!(err_node, 0x02);
    assert_eq!(
        decode_jvs_frame(&err_wire).unwrap().payload,
        vec![JVS_STATUS_CHECKSUM_ERR]
    );
    assert_eq!(bus.checksum_error_count(), 1);
    assert_eq!(bus.node_by_address(0x02).unwrap().outputs(), 0xA4);
}

#[test]
fn jvs_stalled_node_timeout_and_pod_roundtrip() {
    let mut bus = enumerate_two_node_bus();

    // Stalled node 0x01 times out while peer node 0x02 continues replying normally.
    let rotary_req = encode_jvs_frame(0x01, &[JVS_CMD_READ_ROTARY, 2]).unwrap();
    let ident_near = encode_jvs_frame(0x02, &[JVS_CMD_IO_IDENT]).unwrap();
    bus.node_by_address_mut(0x01).unwrap().set_stalled(true);
    assert!(matches!(
        bus.transact_timed(1_000, &rotary_req, JVS_DEFAULT_TIMEOUT_TICKS),
        JvsBusExchange::Timeout {
            target_node: 0x01,
            ..
        }
    ));
    assert_eq!(bus.timeout_count(), 1);
    assert!(matches!(
        bus.transact_timed(2_000, &ident_near, JVS_DEFAULT_TIMEOUT_TICKS),
        JvsBusExchange::Reply {
            responder: 0x02,
            ..
        }
    ));

    // Unstalled slow node exceeding timeout budget also times out, then succeeds once normal.
    let node_far = bus.node_by_address_mut(0x01).unwrap();
    node_far.set_stalled(false);
    node_far.set_turnaround_ticks(JVS_DEFAULT_TIMEOUT_TICKS + 1);
    assert!(matches!(
        bus.transact_timed(3_000, &rotary_req, JVS_DEFAULT_TIMEOUT_TICKS),
        JvsBusExchange::Timeout {
            target_node: 0x01,
            ..
        }
    ));
    bus.node_by_address_mut(0x01)
        .unwrap()
        .set_turnaround_ticks(JVS_DEFAULT_TURNAROUND_TICKS);
    assert!(matches!(
        bus.transact_timed(4_000, &rotary_req, JVS_DEFAULT_TIMEOUT_TICKS),
        JvsBusExchange::Reply {
            responder: 0x01,
            ..
        }
    ));

    let saved = bus.save_state();
    let rt = roundtrip_pod(
        saved,
        JvsBusState::reset_state(
            2,
            [JvsNodeProfile::Type1Standard, JvsNodeProfile::Type1Rotary],
        ),
    );
    assert_eq!(rt, saved);
    let mut restored_bus =
        JvsBus::two_node_chain(JvsNodeProfile::Type1Standard, JvsNodeProfile::Type1Rotary);
    restored_bus.load_state(rt).unwrap();
    assert_eq!(restored_bus.save_state(), saved);

    let mut dup_state = saved;
    dup_state.nodes[0].io.address = 0x01;
    assert_eq!(
        restored_bus.load_state(dup_state),
        Err(StateError::InvalidScalar)
    );
}

// ---------------------------------------------------------------------------
// 7. Service-mode diagnostic scenario: missing I/O, 2P + tilt + coins +
//    analog sweeps + setting persistence across reboot
// ---------------------------------------------------------------------------

#[test]
fn jvs_missing_io_board_diagnostic() {
    let mut missing_io = MieHardware::new(
        MieConfig::standard(0x01),
        &[],
        erased_mie_eeprom(),
        JvsBus::empty(),
    )
    .unwrap();
    assert_eq!(missing_io.jvs_bus().sense_level(), JvsSenseLevel::Open5V);
    assert_eq!(missing_io.read_io(MIE_PORT_JVS_SENSE), SENSE_NO_DEVICE);
    let assign_wire = encode_jvs_frame(JVS_BROADCAST_ADDR, &[JVS_CMD_SET_ADDR, 0x01]).unwrap();
    assert_eq!(mie_uart_exchange(&mut missing_io, &assign_wire), None);
    assert!(matches!(
        missing_io.last_jvs_exchange(),
        Some(JvsBusExchange::NoResponse { .. })
    ));
}

fn verify_service_mode_coin_and_gpo_ops(hw: &mut MieHardware) {
    let ops = encode_jvs_frame(
        0x01,
        &[
            JVS_CMD_ADD_COIN,
            1,
            0x00,
            0x02,
            JVS_CMD_SUB_COIN,
            1,
            0x00,
            0x02,
            JVS_CMD_WRITE_GPO,
            1,
            0xFF,
            JVS_CMD_WRITE_GPO_BIT,
            2,
            0,
        ],
    )
    .unwrap();
    let ops_rep = decode_jvs_frame(&mie_uart_exchange(hw, &ops).unwrap()).unwrap();
    assert_eq!(
        ops_rep.payload,
        vec![
            JVS_STATUS_OK,
            JVS_REPORT_OK,
            JVS_REPORT_OK,
            JVS_REPORT_OK,
            JVS_REPORT_OK
        ]
    );
    assert_eq!(hw.jvs_bus().node(0).unwrap().outputs(), 0xBC);
}

fn run_service_mode_analog_and_switch_sweep(hw: &mut MieHardware) {
    let all_p1 = PLAYER_START
        | PLAYER_SERVICE
        | PLAYER_UP
        | PLAYER_DOWN
        | PLAYER_LEFT
        | PLAYER_RIGHT
        | PLAYER_PUSH1
        | PLAYER_PUSH2
        | PLAYER_PUSH3
        | PLAYER_PUSH4
        | PLAYER_PUSH5
        | PLAYER_PUSH6
        | PLAYER_PUSH7;
    let p2_pattern = PLAYER_START | PLAYER_LEFT | PLAYER_PUSH1 | PLAYER_PUSH4 | PLAYER_PUSH7;
    let switches = CABINET_TEST | CABINET_TILT | CABINET_SERVICE | CABINET_COIN1 | CABINET_COIN2;
    let poll_wire = encode_jvs_frame(
        0x01,
        &[
            JVS_CMD_READ_SWITCHES,
            2,
            2,
            JVS_CMD_READ_COINS,
            2,
            JVS_CMD_READ_ANALOG,
            8,
        ],
    )
    .unwrap();

    for (step, &level) in [0x0000u16, 0x4000, ANALOG_CENTER, 0xC000, 0xFFFF]
        .iter()
        .enumerate()
    {
        let mut analog = [0u16; 8];
        for (ch, slot) in analog.iter_mut().enumerate() {
            *slot = level.wrapping_add(u16::try_from(ch).unwrap().wrapping_mul(0x0101));
        }
        hw.jvs_bus_mut()
            .node_mut(0)
            .unwrap()
            .set_inputs([all_p1, p2_pattern], switches, analog)
            .unwrap();
        hw.set_cabinet_signals(switches, analog);

        // Two consecutive reads per step prove strict no-double-coin retention.
        let first_poll = decode_jvs_frame(&mie_uart_exchange(hw, &poll_wire).unwrap()).unwrap();
        let second_poll = decode_jvs_frame(&mie_uart_exchange(hw, &poll_wire).unwrap()).unwrap();
        assert_eq!(first_poll, second_poll);

        let payload = &first_poll.payload;
        assert_eq!(
            &payload[..5],
            &[JVS_STATUS_OK, JVS_REPORT_OK, 0xC0, 0xFF, 0xF8]
        );
        assert_eq!(
            &payload[7..13],
            &[JVS_REPORT_OK, 0x00, 0x01, 0x00, 0x01, JVS_REPORT_OK]
        );
        for (ch, &expected_ch) in analog.iter().enumerate() {
            let off = 13 + ch * 2;
            assert_eq!(&payload[off..off + 2], &expected_ch.to_be_bytes());
        }
        assert_eq!(
            hw.read_io(MIE_PORT_GPIO_STATUS) & (MIE_GPIO5_TEST_N_BIT | MIE_GPIO5_SERVICE_N_BIT),
            0
        );
        if step == 0 {
            verify_service_mode_coin_and_gpo_ops(hw);
        }
    }
}

#[test]
fn jvs_service_mode_2p_analog_sweep_no_double_coin_and_reboot() {
    let mut hw = MieHardware::new(
        MieConfig::standard(0x01),
        &[],
        erased_mie_eeprom(),
        JvsBus::single_type1(),
    )
    .unwrap();
    let mut board_mem = BoardMemory::erased(BoardConfig::new(
        BoardGeneration::Naomi1,
        MonitorMode::Vga31kHz,
    ))
    .unwrap();

    // Enumerate JVS node 1 via MIE UART and verify SENSE 2.5V -> 0V.
    assert_eq!(hw.read_io(MIE_PORT_JVS_SENSE), SENSE_UNADDRESSED);
    let reset_wire =
        encode_jvs_frame(JVS_BROADCAST_ADDR, &[JVS_CMD_RESET, JVS_CMD_RESET_ARG]).unwrap();
    let assign_wire = encode_jvs_frame(JVS_BROADCAST_ADDR, &[JVS_CMD_SET_ADDR, 0x01]).unwrap();
    assert_eq!(mie_uart_exchange(&mut hw, &reset_wire), None);
    assert_eq!(mie_uart_exchange(&mut hw, &reset_wire), None);
    assert_eq!(
        decode_jvs_frame(&mie_uart_exchange(&mut hw, &assign_wire).unwrap())
            .unwrap()
            .payload,
        vec![JVS_STATUS_OK, JVS_REPORT_OK]
    );
    assert_eq!(hw.read_io(MIE_PORT_JVS_SENSE), SENSE_ADDRESSED);

    run_service_mode_analog_and_switch_sweep(&mut hw);

    // Persist cabinet settings across MIE ×8 EEPROM, mainboard ×16 EEPROM & 32 KiB SRAM, then reboot.
    write_mie_x8_byte_via_io(&mut hw, 0x20, 0x3C);
    let mut mainboard = erased_mainboard_eeprom();
    let mut t_sh4 = hw.now();
    write_sh4_x16_word(&mut mainboard, &mut t_sh4, 0x0A, 0x4E41);
    let written_at = t_sh4 + DEFAULT_EEPROM_TIMING.write + 10_000;
    mainboard.advance(written_at);
    hw.advance(written_at);
    assert_eq!(
        board_mem.write_u32_le(SRAM_BASE + 0x100, 0xC0FF_EE01),
        crate::memory::WriteOutcome::Written
    );

    hw.reset_controller();
    assert_eq!(hw.jvs_bus().node(0).unwrap().address(), None);
    assert_eq!(hw.jvs_bus().node(0).unwrap().outputs(), 0x00);
    assert_eq!(hw.read_io(MIE_PORT_JVS_SENSE), SENSE_UNADDRESSED);

    assert!(mie_uart_exchange(&mut hw, &assign_wire).is_some());
    assert_eq!(hw.read_io(MIE_PORT_JVS_SENSE), SENSE_ADDRESSED);
    assert_eq!(read_mie_x8_byte_via_io(&mut hw, 0x20), 0x3C);
    assert_eq!(mainboard.bytes()[20..22], [0x4E, 0x41]);
    assert_eq!(board_mem.read_u32_le(SRAM_BASE + 0x100), Some(0xC0FF_EE01));
}

// ---------------------------------------------------------------------------
// 8. Edge-case regressions (duplicate broadcast address, compound RESET+SET_ADDR
//    stall check, a request over an unfinished reply, >256 B escaped JVS replies,
//    and Z80 sample-edge IRQ visibility)
// ---------------------------------------------------------------------------

#[test]
fn jvs_duplicate_broadcast_set_addr_preserves_valid_state() {
    let mut bus =
        JvsBus::two_node_chain(JvsNodeProfile::Type1Standard, JvsNodeProfile::Type1Rotary);
    let assign_one = encode_jvs_frame(JVS_BROADCAST_ADDR, &[JVS_CMD_SET_ADDR, 0x01]).unwrap();

    // First F1 01 assigns far node (index 1).
    assert!(matches!(
        bus.transact(&assign_one),
        JvsBusExchange::Reply {
            responder: 0x01,
            ..
        }
    ));
    assert_eq!(bus.node(1).unwrap().address(), Some(0x01));
    assert_eq!(bus.node(0).unwrap().address(), None);

    // Repeating F1 01 MUST NOT assign duplicate address 0x01 to the near node!
    assert!(matches!(
        bus.transact(&assign_one),
        JvsBusExchange::NoResponse { .. }
    ));
    assert_eq!(bus.node(0).unwrap().address(), None);
    assert_eq!(bus.sense_level(), JvsSenseLevel::Unaddressed2V5);
    assert!(bus.save_state().validate().is_ok());

    // Subsequent distinct F1 02 assigns near node cleanly and grounds SENSE.
    let assign_two = encode_jvs_frame(JVS_BROADCAST_ADDR, &[JVS_CMD_SET_ADDR, 0x02]).unwrap();
    assert!(matches!(
        bus.transact(&assign_two),
        JvsBusExchange::Reply {
            responder: 0x02,
            ..
        }
    ));
    assert_eq!(bus.sense_level(), JvsSenseLevel::Addressed0V);
    assert!(bus.save_state().validate().is_ok());
}

#[test]
fn jvs_compound_broadcast_reset_then_set_addr_enforces_stall_timeout() {
    let mut bus =
        JvsBus::two_node_chain(JvsNodeProfile::Type1Standard, JvsNodeProfile::Type1Rotary);
    bus.node_mut(1).unwrap().set_stalled(true);

    // Single broadcast frame carrying RESET (F0 D9) followed by SET_ADDR (F1 01).
    let compound = encode_jvs_frame(
        JVS_BROADCAST_ADDR,
        &[JVS_CMD_RESET, JVS_CMD_RESET_ARG, JVS_CMD_SET_ADDR, 0x01],
    )
    .unwrap();
    assert!(matches!(
        bus.transact_timed(1_000, &compound, JVS_DEFAULT_TIMEOUT_TICKS),
        JvsBusExchange::Timeout {
            target_node: JVS_BROADCAST_ADDR,
            ..
        }
    ));
    assert_eq!(bus.node(1).unwrap().address(), None);
    assert_eq!(bus.node(0).unwrap().address(), None);
    assert_eq!(bus.timeout_count(), 1);
    assert!(bus.save_state().validate().is_ok());
}

/// The host gives up one tick before the reply ends and asks again. It gets the
/// answer to a later request, never the late reply.
#[test]
fn mie_late_reply_does_not_answer_the_next_request() {
    let cfg = MieConfig::standard(0x01);
    let mut hw = MieHardware::new(cfg, &[], erased_mie_eeprom(), JvsBus::empty()).unwrap();
    hw.host_submit_maple(1_000, &[0x1234_5678]).unwrap();
    let received = 1_000 + MIE_MAPLE_XFER_TICKS;
    hw.advance(received);
    write_maple_control(&mut hw, MAPLE_CTRL_TXB | MAPLE_CTRL_ENDP);

    let sent = received + MIE_MAPLE_XFER_TICKS;
    hw.host_submit_maple(sent - 1, &[0x9ABC_DEF0]).unwrap();
    hw.advance(sent - 1 + MIE_MAPLE_XFER_TICKS);
    assert_eq!(hw.take_host_maple_reply(), None);
    assert_eq!(read_maple_control(&hw) & MAPLE_CTRL_RFB, 0);

    hw.host_submit_maple(hw.now(), &[0x9ABC_DEF0]).unwrap();
    hw.advance(hw.now() + MIE_MAPLE_XFER_TICKS);
    assert_ne!(read_maple_control(&hw) & MAPLE_CTRL_RFB, 0);
    write_maple_control(&mut hw, MAPLE_CTRL_TXB | MAPLE_CTRL_ENDP);
    hw.advance(hw.now() + MIE_MAPLE_XFER_TICKS);
    assert_eq!(hw.take_host_maple_reply(), Some(vec![0x9ABC_DEF0]));
}

#[test]
fn mie_retains_complete_escaped_jvs_reply_beyond_256_bytes() {
    let mut hw = MieHardware::new(
        MieConfig::standard(0x01),
        &[],
        erased_mie_eeprom(),
        JvsBus::single_type1(),
    )
    .unwrap();

    let assign_one = encode_jvs_frame(JVS_BROADCAST_ADDR, &[JVS_CMD_SET_ADDR, 0x01]).unwrap();
    assert!(mie_uart_exchange(&mut hw, &assign_one).is_some());

    // Set all 8 analog channels to 0xE0E0 so every analog byte requires JVS 0xD0 escaping.
    hw.jvs_bus_mut()
        .node_mut(0)
        .unwrap()
        .set_inputs([0, 0], 0, [0xE0E0; 8])
        .unwrap();

    // Eight [READ_ANALOG, 8] commands -> 1 status + 8 * (1 report + 16 data) = 137 unescaped
    // payload bytes, and 1 + 1 + 1 + 1 + 8 * (1 + 32) + 1 = 269 escaped bytes on the wire!
    let mut req_payload = Vec::with_capacity(16);
    for _ in 0..8 {
        req_payload.push(JVS_CMD_READ_ANALOG);
        req_payload.push(8);
    }
    let req_wire = encode_jvs_frame(0x01, &req_payload).unwrap();
    let reply_wire = mie_uart_exchange(&mut hw, &req_wire).unwrap();
    assert!(reply_wire.len() > 256);

    let decoded = decode_jvs_frame(&reply_wire).unwrap();
    assert_eq!(decoded.node, JVS_HOST_ADDR);
    assert_eq!(decoded.payload.len(), 1 + 8 * 17);
    assert_eq!(decoded.payload[0], JVS_STATUS_OK);
    for chunk in decoded.payload[1..].chunks_exact(17) {
        assert_eq!(chunk[0], JVS_REPORT_OK);
        assert!(chunk[1..].iter().all(|&b| b == 0xE0));
    }
}

/// Return address that the interrupt pushes when a request reaches the MIE at
/// T-state `submit_at`. The request interrupts 320 T-states (20 µs) later.
fn run_z80_irq_sample_edge_probe(submit_at: u64) -> u16 {
    const LEVEL: u8 = 6;
    let mut asm = Z80Asm::new();
    asm.ld_sp_nn(0x7FFF); // 0x0000: 10 T -> 10
    asm.ld_a_n(0x79); // 0x0003: 7 T  -> 17
    asm.ld_i_a(); // 0x0005: 9 T  -> 26
    asm.im2(); // 0x0007: 8 T  -> 34
    asm.ld_a_n(1u8 << LEVEL); // 0x0009: 7 T  -> 41
    asm.out_n_a(MIE_PORT_IRQ_ENABLE); // 0x000B: 11 T -> 52
    asm.ei(); // 0x000D: 4 T  -> 56
    // NOP number k, from 1, is at 0x000D + k and samples INT at edge 55 + 4 * k.
    for _ in 0..100 {
        asm.emit(0x00);
    }
    asm.halt();
    let isr_addr = asm.pos();
    asm.halt();

    let cfg = MieConfig::standard(0x01);
    let mut ctrl =
        MieController::new(cfg, &asm.code, erased_mie_eeprom(), JvsBus::empty()).unwrap();
    let isr_bytes = isr_addr.to_le_bytes();
    ctrl.hardware_mut().write_mem(0x79FE, isr_bytes[0]);
    ctrl.hardware_mut().write_mem(0x79FF, isr_bytes[1]);
    ctrl.hardware_mut().write_io(MIE_PORT_MAPLE_LEVEL, LEVEL);

    ctrl.run_t_states(submit_at);
    ctrl.host_submit_maple(&[0xCAFE_BABE]).unwrap();
    ctrl.run_t_states(400);

    u16::from_le_bytes([
        ctrl.hardware().peek_mem(0x7FFD),
        ctrl.hardware().peek_mem(0x7FFE),
    ])
}

#[test]
fn mie_z80_samples_irq_at_current_edge_not_next_t_state() {
    assert_eq!(MIE_MAPLE_XFER_TICKS, 320 * MIE_Z80_TICKS_PER_T);
    // NOP 82 at 0x005F samples INT at edge 383. An IRQ due at that edge is seen
    // there, so the interrupt pushes 0x0060.
    assert_eq!(run_z80_irq_sample_edge_probe(63), 0x0060);
    // An IRQ due at edge 384 must not leak into the sample at 383. NOP 83 runs
    // and takes it at edge 387, so the interrupt pushes 0x0061.
    assert_eq!(run_z80_irq_sample_edge_probe(64), 0x0061);
}
