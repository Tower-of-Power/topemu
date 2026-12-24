// SPDX-License-Identifier: MPL-2.0
//! Instruction text and jump targets. The texts are the forms the manual
//! prints on its instruction pages (crate reference \[1] ch. 4).

use top_mcs48::{Instruction, decode};

const fn at(address: u16, bytes: [u8; 2]) -> Instruction {
    Instruction {
        address,
        bytes,
        upper_bank: false,
    }
}

#[test]
fn every_operand_form_reads_as_in_the_manual() {
    let forms: [([u8; 2], &str); 44] = [
        ([0x00, 0], "NOP"),
        ([0x02, 0], "OUTL BUS,A"),
        ([0x03, 0x05], "ADD A,#05H"),
        ([0x05, 0], "EN I"),
        ([0x07, 0], "DEC A"),
        ([0x08, 0], "INS A,BUS"),
        ([0x09, 0], "IN A,P1"),
        ([0x0c, 0], "MOVD A,P4"),
        ([0x11, 0], "INC @R1"),
        ([0x1a, 0], "INC R2"),
        ([0x23, 0xa3], "MOV A,#0A3H"),
        ([0x25, 0], "EN TCNTI"),
        ([0x2f, 0], "XCH A,R7"),
        ([0x30, 0], "XCHD A,@R0"),
        ([0x3a, 0], "OUTL P2,A"),
        ([0x3f, 0], "MOVD P7,A"),
        ([0x42, 0], "MOV A,T"),
        ([0x45, 0], "STRT CNT"),
        ([0x55, 0], "STRT T"),
        ([0x62, 0], "MOV T,A"),
        ([0x65, 0], "STOP TCNT"),
        ([0x75, 0], "ENT0 CLK"),
        ([0x81, 0], "MOVX A,@R1"),
        ([0x83, 0], "RET"),
        ([0x85, 0], "CLR F0"),
        ([0x88, 0xff], "ORL BUS,#0FFH"),
        ([0x8d, 0], "ORLD P5,A"),
        ([0x90, 0], "MOVX @R0,A"),
        ([0x93, 0], "RETR"),
        ([0x97, 0], "CLR C"),
        ([0x99, 0xf0], "ANL P1,#0F0H"),
        ([0xa0, 0], "MOV @R0,A"),
        ([0xa3, 0], "MOVP A,@A"),
        ([0xa5, 0], "CLR F1"),
        ([0xab, 0], "MOV R3,A"),
        ([0xb1, 0x10], "MOV @R1,#10H"),
        ([0xb3, 0], "JMPP @A"),
        ([0xbe, 0x7f], "MOV R6,#7FH"),
        ([0xc7, 0], "MOV A,PSW"),
        ([0xcd, 0], "DEC R5"),
        ([0xd5, 0], "SEL RB1"),
        ([0xd7, 0], "MOV PSW,A"),
        ([0xe3, 0], "MOVP3 A,@A"),
        ([0xf5, 0], "SEL MB1"),
    ];
    for (bytes, text) in forms {
        assert_eq!(at(0x400, bytes).to_string(), text, "{:02X}", bytes[0]);
    }
}

#[test]
fn jumps_name_their_whole_target() {
    // Conditional jumps stay in the page of their operand byte, which is the
    // next page for an opcode in the last byte of one.
    assert_eq!(at(0x412, [0x96, 0x34]).to_string(), "JNZ 434H");
    assert_eq!(at(0x4ff, [0xe8, 0x34]).to_string(), "DJNZ R0,534H");
    assert_eq!(at(0x7ff, [0xf2, 0x34]).to_string(), "JB7 034H");
    assert_eq!(at(0xfff, [0xc6, 0x34]).to_string(), "JZ 834H");
    // Bit 11 of JMP and CALL is the caller's reading of the memory bank.
    let call = at(0x000, [0xf4, 0x12]);
    assert_eq!(call.to_string(), "CALL 712H");
    assert!(call.is_call());
    let upper = Instruction {
        upper_bank: true,
        ..call
    };
    assert_eq!(upper.to_string(), "CALL 0F12H");
    assert_eq!(upper.target(), Some(0xf12));
    // The bank does not reach the jumps inside a page.
    let near = Instruction {
        upper_bank: true,
        ..at(0x412, [0x96, 0x34])
    };
    assert_eq!(near.target(), Some(0x434));
    assert_eq!(at(0x000, [0xb3, 0]).target(), None);
}

#[test]
fn the_next_address_wraps_inside_a_bank() {
    assert_eq!(at(0x7ff, [0x00, 0]).next(), 0x000);
    assert_eq!(at(0x7fe, [0x23, 0]).next(), 0x000);
    assert_eq!(at(0xfff, [0x00, 0]).next(), 0x800);
    assert_eq!(at(0x3ff, [0x04, 0]).next(), 0x401);
}

#[test]
fn an_opcode_without_an_instruction_is_data() {
    let mut data = 0;
    for opcode in 0..=u8::MAX {
        let text = at(0, [opcode, 0]).to_string();
        assert_eq!(text.starts_with("DB "), !decode(opcode).is_defined());
        data += usize::from(text.starts_with("DB "));
    }
    assert_eq!(data, 26);
    assert_eq!(at(0, [0xc0, 0]).to_string(), "DB 0C0H");
    assert_eq!(at(0, [0x01, 0]).to_string(), "DB 01H");
}
