// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::flow::{
    AccessRole::{AddressAnchor, Compare, ControlTarget, Read, ReadModifyWrite, Write},
    ControlFlow::{Branch, Call, Fallthrough, Jump, Return, Stop, Trap, Vector},
    EffectiveAddress as Ea, Index, Register,
    Target::{AddressError, Direct, Indirect},
    Update,
    Width::{Byte, Long, Word},
};
use alloc::string::ToString;
use alloc::{collections::BTreeMap, vec, vec::Vec};
use core::fmt::Write as _;

#[test]
fn every_m68k_word_round_trips_through_its_extract_pattern() {
    let mut by_form = BTreeMap::<_, Vec<_>>::new();
    for &(name, pattern, nonzero) in PATTERNS {
        by_form.entry(name).or_default().push((pattern, nonzero));
    }
    let mut visited = alloc::collections::BTreeSet::new();
    for opcode in 0..=u16::MAX {
        let mut bytes = [0x5a; 10];
        bytes[..2].copy_from_slice(&opcode.to_be_bytes());
        let row = decode(Cpu::M68k, 0, &bytes).unwrap();
        let bits = format!("{opcode:016b}");
        let matches = by_form[row.form].iter().any(|(pattern, nonzero)| {
            let mut fields = BTreeMap::<u8, Vec<u8>>::new();
            for (p, b) in pattern.bytes().zip(bits.bytes()) {
                if p.is_ascii_digit() {
                    if p != b {
                        return false;
                    }
                } else {
                    fields.entry(p).or_default().push(b);
                }
            }
            if nonzero.bytes().any(|n| !fields[&n].contains(&b'1')) {
                return false;
            }
            // Encode the fields back into the decoded form (including the
            // ignored bits of LINE-A, LINE-F and illegal encodings).
            let encoded = pattern.bytes().fold(0u16, |word, p| {
                let b = if p.is_ascii_digit() {
                    p
                } else {
                    fields.get_mut(&p).unwrap().remove(0)
                };
                (word << 1) | u16::from(b - b'0')
            });
            encoded == opcode
        });
        assert!(matches, "{opcode:04x} decoded as {}", row.form);
        visited.insert(row.form);
    }
    assert_eq!(visited.len(), by_form.len());
}

#[test]
fn every_z80_form_and_transition_round_trips() {
    let spaces: &[(&str, &[u8])] = &[
        ("base", &[]),
        ("CB", &[0xcb]),
        ("ED", &[0xed]),
        ("DD", &[0xdd]),
        ("FD", &[0xfd]),
        ("DDCB", &[0xdd, 0xcb, 0xfe]),
        ("FDCB", &[0xfd, 0xcb, 0xfe]),
    ];
    for (index, (space, prefix)) in spaces.iter().enumerate() {
        for op in 0..=u8::MAX {
            let f = &Z80[index][usize::from(op)];
            let mut bytes = prefix.to_vec();
            bytes.push(op);
            let mut text = f.text.to_string();
            let expected_form = if let Some(next) = f.next {
                assert!(decode(Cpu::Z80, 0, &bytes).is_none());
                // Supply a terminal opcode to exercise the prefix itself.
                let next = next as usize;
                if next >= 5 {
                    bytes.push(0xfe);
                }
                bytes.push(0);
                text = Z80[next][0].text.into();
                format!("{}.00", spaces[next].0)
            } else {
                format!("{space}.{op:02x}")
            };
            if text.contains("+d") {
                if prefix.len() < 3 && f.next.is_none() {
                    bytes.push(0xfe);
                }
                text = text.replace("+d", "-2");
            }
            if text.contains("nn") {
                bytes.extend([0x34, 0x12]);
                text = text.replace("nn", "$1234");
            } else if text.contains('n') {
                bytes.push(0x56);
                text = text.replace('n', "$56");
            } else if text.ends_with('e') {
                bytes.push(0xfe);
                text.pop();
                write!(text, "${:04X}", bytes.len() - 2).unwrap();
            }
            let row = decode(Cpu::Z80, 0, &bytes).unwrap();
            assert_eq!(row.form, expected_form);
            assert_eq!(row.instruction, text);
            assert_eq!(row.bytes, bytes);
            check_boundaries(Cpu::Z80, 0, &bytes, row.bytes.len());
        }
    }
}

#[test]
fn operands_extensions_and_labels() {
    for (bytes, expected) in [
        (
            &[0x23, 0xfc, 0x12, 0x34, 0xab, 0xcd, 0, 0xff, 0x20, 0][..],
            "MOVE.L #$1234ABCD,$00FF2000.L",
        ),
        (&[0x48, 0xe7, 0x80, 0x01], "MOVEM.L D0/A7,-(A7)"),
        (&[0x66, 0xfe], "BNE.B $FFFFFF"),
        (&[0x4e, 0x72, 0x27, 0], "STOP #$2700"),
        (&[0x70, 0xff], "MOVEQ #-1,D0"),
    ] {
        let row = decode(Cpu::M68k, 0xff_ffff, bytes).unwrap();
        assert_eq!(row.instruction, expected);
        assert_eq!(row.bytes, bytes);
        for end in 0..bytes.len() {
            assert!(decode(Cpu::M68k, 0, &bytes[..end]).is_none());
        }
    }
    let mut symbols = Symbols::default();
    symbols.add_map("test.sym", "z80 fffe spin").unwrap();
    let row = decode(Cpu::Z80, 0xffff, &[0xdd, 0xfd, 0x18, 0xfe, 0]).unwrap();
    assert_eq!(
        row.render(&symbols),
        "z80 FFFF spin+$1  DD FD 18 FE  JR $0001"
    );
    assert!(decode(Cpu::Z80, 0, &vec![0xdd; 32768]).is_none());
}

// The round trip above proves which form a word selects, not how the form is
// printed. These rows were encoded by hand from the MC68000PRM and Zilog
// UM0080 operand fields (crates/top-m68000/src/lib.rs §§4–5, crates/top-z80/src/lib.rs §§5, 7–9), so a wrong
// operand order, register field or table text fails here.
#[test]
fn hand_encoded_listings() {
    let m68k: &[(&[u8], &str)] = &[
        (&[0x48, 0xe7, 0xff, 0xfe], "MOVEM.L D0-D7/A0-A6,-(A7)"),
        (&[0x4c, 0xdf, 0x7f, 0xff], "MOVEM.L (A7)+,D0-D7/A0-A6"),
        (&[0x48, 0xe7, 0xc0, 0xc0], "MOVEM.L D0-D1/A0-A1,-(A7)"),
        (&[0x48, 0xa7, 0x80, 0x00], "MOVEM.W D0,-(A7)"),
        (&[0x48, 0x90, 0x05, 0x00], "MOVEM.W A0/A2,(A0)"),
        (&[0x4c, 0xd0, 0x00, 0x03], "MOVEM.L (A0),D0-D1"),
        (&[0x01, 0x08, 0x00, 0x10], "MOVEP.W (16,A0),D0"),
        (&[0x01, 0xc8, 0xff, 0xfe], "MOVEP.L D0,(-2,A0)"),
        (&[0x03, 0x48, 0x00, 0x04], "MOVEP.L (4,A0),D1"),
        (&[0x03, 0x88, 0x00, 0x04], "MOVEP.W D1,(4,A0)"),
        (&[0xc1, 0x09], "ABCD -(A1),-(A0)"),
        (&[0x81, 0x01], "SBCD D1,D0"),
        (&[0x48, 0x10], "NBCD (A0)"),
        (&[0xc3, 0x42], "EXG D1,D2"),
        (&[0xc3, 0x4a], "EXG A1,A2"),
        (&[0xc3, 0x8a], "EXG D1,A2"),
        (&[0x30, 0x3b, 0x10, 0xfe], "MOVE.W ($001000,PC,D1.W),D0"),
        (&[0x30, 0x30, 0x98, 0x80], "MOVE.W (-128,A0,A1.L),D0"),
        (
            &[0x31, 0xf8, 0x80, 0x00, 0xff, 0x00],
            "MOVE.W $8000.W,$FF00.W",
        ),
        (&[0xe5, 0x49], "LSL.W #2,D1"),
        (&[0xe3, 0xa8], "LSL.L D1,D0"),
        (&[0xe0, 0x98], "ROR.L #8,D0"),
        (&[0xe2, 0xd0], "LSR.W (A0)"),
        (&[0xb3, 0x4f], "CMPM.W (A7)+,(A1)+"),
        (&[0x4e, 0x60], "MOVE.L A0,USP"),
        (&[0x4e, 0x6f], "MOVE.L USP,A7"),
        (&[0x46, 0xfc, 0x27, 0x00], "MOVE.W #$2700,SR"),
        (&[0x02, 0x3c, 0x00, 0xfe], "ANDI.B #$FE,CCR"),
        (&[0x08, 0xd0, 0x00, 0x07], "BSET.B #$07,(A0)"),
        (&[0x0f, 0x00], "BTST.L D7,D0"),
        (&[0x61, 0x00, 0x00, 0x10], "BSR.W $001012"),
        (&[0x6e, 0xfe], "BGT.B $001000"),
        (&[0x51, 0xc8, 0xff, 0xfe], "DBF D0,$001000"),
        (&[0x57, 0xf9, 0x00, 0xff, 0x00, 0x00], "SEQ $00FF0000.L"),
        (&[0x52, 0x49], "ADDQ.W #1,A1"),
        (&[0x5f, 0x88], "SUBQ.L #7,A0"),
        (&[0x40, 0xa8, 0x00, 0x10], "NEGX.L (16,A0)"),
        (&[0x4e, 0x56, 0xff, 0xf0], "LINK.W A6,#-16"),
        (&[0x4a, 0xfc], "ILLEGAL"),
        // MOVE from CCR and SUBQ.B to An are not 68000 instructions.
        (&[0x42, 0xc0], "DC.W $42C0"),
        (&[0x51, 0x08], "DC.W $5108"),
        (&[0xa1, 0x23], "DC.W $A123"),
        (&[0xf2, 0x80], "DC.W $F280"),
    ];
    for &(bytes, expected) in m68k {
        let row = decode(Cpu::M68k, 0x1000, bytes).unwrap();
        assert_eq!((row.instruction.as_str(), row.bytes), (expected, bytes));
    }
    let z80: &[(&[u8], &str)] = &[
        (&[0xdd, 0xcb, 0x05, 0x06], "RLC (IX+5)"),
        (&[0xfd, 0xcb, 0xfe, 0x46], "BIT 0,(IY-2)"),
        (&[0xdd, 0xcb, 0x05, 0xc7], "SET 0,(IX+5),A"),
        (&[0xdd, 0x36, 0x05, 0xab], "LD (IX+5),$AB"),
        (&[0xdd, 0x26, 0x33], "LD IXh,$33"),
        (&[0xfd, 0x2c], "INC IYl"),
        (&[0xdd, 0x65], "LD IXh,IXl"),
        (&[0xdd, 0x66, 0x01], "LD H,(IX+1)"),
        (&[0xed, 0x6b, 0x34, 0x12], "LD HL,($1234)"),
        (&[0xed, 0x70], "IN (C)"),
        (&[0xed, 0x71], "OUT (C),0"),
        (&[0xed, 0x4c], "NEG"),
        (&[0xcb, 0x37], "SLL A"),
        (&[0xdd, 0xfd, 0x21, 0x34, 0x12], "LD IY,$1234"),
        (&[0x20, 0x80], "JR NZ,$0082"),
        (&[0x10, 0xfe], "DJNZ $0100"),
        (&[0xff], "RST $38"),
    ];
    for &(bytes, expected) in z80 {
        let row = decode(Cpu::Z80, 0x0100, bytes).unwrap();
        assert_eq!((row.instruction.as_str(), row.bytes), (expected, bytes));
    }
}

#[test]
fn relative_operands_resolve_in_their_cpu_address_space() {
    let mut symbols = Symbols::default();
    symbols
        .add_map("targets.sym", "m68k 000000 vectors\nz80 0000 reset")
        .unwrap();
    // The mask precedes the PC-relative extension. Its own address is the base.
    let movem = decode(Cpu::M68k, 0xff_fffc, &[0x4c, 0xba, 0, 1, 0, 2]).unwrap();
    assert_eq!(movem.relative_target, Some(2));
    assert!(
        movem
            .render(&symbols)
            .ends_with("MOVEM.W ($000002,PC),D0 <vectors+$2>")
    );
    let jr = decode(Cpu::Z80, 0xfffe, &[0x18, 0]).unwrap();
    assert!(jr.render(&symbols).ends_with("JR $0000 <reset>"));
}

#[test]
fn latch_prefix_bound_agrees_with_every_decoded_form() {
    for opcode in 0..=u16::MAX {
        let mut bytes = [0; 12];
        bytes[..2].copy_from_slice(&opcode.to_be_bytes());
        let row = super::decode(super::Cpu::M68k, 0, &bytes).unwrap();
        check_boundaries(Cpu::M68k, 0, &bytes, row.bytes.len());
        assert_eq!(
            usize::from(super::m68k_bytes(opcode)),
            row.bytes.len(),
            "{opcode:04x} {}",
            row.form
        );
    }
}

fn check_boundaries(cpu: Cpu, pc: u32, bytes: &[u8], len: usize) {
    let facts = decode_facts(cpu, pc, bytes).unwrap();
    assert_eq!(facts.byte_len, len, "{bytes:02x?}");
    assert_eq!(
        facts.next_pc,
        pc.wrapping_add(u32::try_from(len).unwrap()) & cpu.mask()
    );
    for end in 0..len {
        assert!(decode(cpu, pc, &bytes[..end]).is_none());
        assert_eq!(
            decode_facts(cpu, pc, &bytes[..end]),
            Err(Unresolved::Truncated),
            "{bytes:02x?} at {end}"
        );
    }
}

fn fixture(cpu: Cpu, pc: u32, bytes: &[u8], text: &str) -> InstructionFacts {
    let row = decode(cpu, pc, bytes).unwrap();
    assert_eq!(row.instruction, text);
    assert_eq!(row.bytes, bytes);
    check_boundaries(cpu, pc, bytes, bytes.len());
    decode_facts(cpu, pc, bytes).unwrap()
}

#[test]
fn m68k_bit_extensions_and_move_use_independent_addresses() {
    // The byte at the even address is the high lane. The next opcode
    // starts after both the immediate bit number and the absolute EA.
    let bytes = [0x08, 0x38, 0, 7, 0x80, 0, 0x31, 0xf8, 0x80, 0, 0xff, 0];
    let bit = decode_facts(Cpu::M68k, 0, &bytes).unwrap();
    assert_eq!(
        bit,
        fixture(Cpu::M68k, 0, &bytes[..6], "BTST.B #$07,$8000.W")
    );
    assert_eq!(bit.operands[0].ea, Ea::Immediate(7));
    assert_eq!(
        bit.operands[1],
        Operand {
            ea: Ea::Absolute {
                raw: 0x8000,
                address: 0xff_8000
            },
            role: Read,
            width: Byte,
        }
    );
    let mov = fixture(
        Cpu::M68k,
        bit.next_pc,
        &bytes[bit.byte_len..],
        "MOVE.W $8000.W,$FF00.W",
    );
    assert_eq!(mov.operands[0].ea.address(), Some(0xff_8000));
    assert_eq!(mov.operands[1].ea.address(), Some(0xff_ff00));
    assert_eq!((mov.operands[0].role, mov.operands[1].role), (Read, Write));
    assert_eq!(mov.operands[0].width, Word);
    let reg = fixture(Cpu::M68k, 0, &[1, 0x38, 0x80, 0], "BTST.B D0,$8000.W");
    assert_eq!(reg.operands[0], bit.operands[1]);
    let tagged = fixture(
        Cpu::M68k,
        0,
        &[0x23, 0xfc, 0xaa, 0, 1, 2, 0xbb, 0, 3, 4],
        "MOVE.L #$AA000102,$BB000304.L",
    );
    assert_eq!(tagged.operands[0].ea, Ea::Immediate(0xaa00_0102));
    assert_eq!(
        tagged.operands[1].ea,
        Ea::Absolute {
            raw: 0xbb00_0304,
            address: 0x304
        }
    );
}

#[test]
fn m68k_memory_roles_follow_direction_and_dummy_reads() {
    for opcode in [
        0x4010_u16, 0x4210, 0x4410, 0x4610, 0x4810, 0x4ad0, // unary
        0xd110, 0x9110, 0xc110, 0x8110, 0xb110, 0x5210, 0x5310, // binary and quick
        0x0150, 0x0190, 0x01d0, 0x57d0,
    ] {
        let facts = decode_facts(Cpu::M68k, 0, &opcode.to_be_bytes()).unwrap();
        assert_eq!(
            (facts.operands[0].role, facts.operands[0].width),
            (ReadModifyWrite, Byte),
            "{opcode:04x}"
        );
    }
    for op in [0x50, 0x90, 0xd0] {
        let bytes = [8, op, 0, 7, 0x30, 0x10];
        let facts = decode_facts(Cpu::M68k, 0, &bytes).unwrap();
        assert_eq!(facts.operands[1].role, ReadModifyWrite);
        assert_eq!(facts.byte_len, 4);
        fixture(Cpu::M68k, 4, &bytes[facts.byte_len..], "MOVE.W (A0),D0");
    }
    for (opcode, role) in [
        (0xd050_u16, Read),
        (0xb050, Compare),
        (0x4a50, Compare),
        (0xe2d0, ReadModifyWrite),
    ] {
        let facts = decode_facts(Cpu::M68k, 0, &opcode.to_be_bytes()).unwrap();
        assert_eq!(
            (facts.operands[0].role, facts.operands[0].width),
            (role, Word)
        );
    }
    for op in [0x41, 0x48] {
        let bytes = [op, if op == 0x41 { 0xfa } else { 0x7a }, 0xff, 0xfc];
        let facts = decode_facts(Cpu::M68k, 0, &bytes).unwrap();
        assert_eq!(facts.operands[0].role, AddressAnchor);
        assert_eq!(facts.operands[0].ea.address(), Some(0xff_fffe));
        assert_eq!(facts.control, Fallthrough);
    }
}

#[test]
fn m68k_direct_indirect_and_faulting_control_operands() {
    let call = fixture(
        Cpu::M68k,
        0,
        &[0x4e, 0xb9, 0xab, 0x12, 0x34, 0x56],
        "JSR $AB123456.L",
    );
    assert_eq!(
        call.control,
        Call {
            target: Direct(0x12_3456),
            conditional: false
        }
    );
    assert_eq!(call.operands[0].role, ControlTarget);
    assert_eq!(
        call.operands[0].ea,
        Ea::Absolute {
            raw: 0xab12_3456,
            address: 0x12_3456
        }
    );
    let jump = fixture(Cpu::M68k, 0, &[0x4e, 0xf8, 0x80, 1], "JMP $8001.W");
    assert_eq!(
        jump.control,
        Jump {
            target: AddressError(0xff_8001),
            conditional: false
        }
    );
    let indexed = fixture(
        Cpu::M68k,
        0x1000,
        &[0x4e, 0xfb, 0x10, 0xfe],
        "JMP ($001000,PC,D1.W)",
    );
    assert_eq!(
        indexed.control,
        Jump {
            target: Indirect,
            conditional: false
        }
    );
    assert_eq!(
        indexed.operands[0].ea,
        Ea::Relative {
            base: 0x1000,
            displacement: -2,
            index: Some(Index {
                register: Register::Data(1),
                width: Word
            }),
        }
    );
    let reg = fixture(
        Cpu::M68k,
        0,
        &[0x4e, 0xb0, 0x98, 0x80],
        "JSR (-128,A0,A1.L)",
    );
    assert_eq!(
        reg.control,
        Call {
            target: Indirect,
            conditional: false
        }
    );
    assert_eq!(
        reg.operands[0].ea,
        Ea::Indirect {
            register: Register::Address(0),
            displacement: -128,
            index: Some(Index {
                register: Register::Address(1),
                width: Long
            }),
            update: Update::None,
        }
    );
    let mask = fixture(
        Cpu::M68k,
        0xff_fffc,
        &[0x4c, 0xba, 0, 1, 0, 2],
        "MOVEM.W ($000002,PC),D0",
    );
    assert_eq!(mask.operands[0].ea.address(), Some(2));
}

#[test]
fn m68k_branch_bases_returns_and_vectors() {
    let cases: &[(&[u8], &str, crate::flow::ControlFlow)] = &[
        (
            &[0x60, 2],
            "BRA.B $001004",
            Branch {
                target: Direct(0x1004),
                conditional: false,
            },
        ),
        (
            &[0x61, 0, 0, 0x10],
            "BSR.W $001012",
            Call {
                target: Direct(0x1012),
                conditional: false,
            },
        ),
        (
            &[0x66, 0xff],
            "BNE.B $001001",
            Branch {
                target: AddressError(0x1001),
                conditional: true,
            },
        ),
        (
            &[0x51, 0xc8, 0xff, 0xfe],
            "DBF D0,$001000",
            Branch {
                target: Direct(0x1000),
                conditional: true,
            },
        ),
        (&[0x50, 0xc8, 0, 1], "DBT D0,$001003", Fallthrough),
        (&[0x4e, 0x75], "RTS", Return { conditional: false }),
        (&[0x4e, 0x73], "RTE", Return { conditional: false }),
        (&[0x4e, 0x77], "RTR", Return { conditional: false }),
        (
            &[0x4e, 0x4f],
            "TRAP #15",
            Trap {
                vector: 47,
                conditional: false,
            },
        ),
        (
            &[0x4e, 0x76],
            "TRAPV",
            Trap {
                vector: 7,
                conditional: true,
            },
        ),
        (&[0xa1, 0x23], "DC.W $A123", Vector(10)),
        (&[0xf2, 0x80], "DC.W $F280", Vector(11)),
        (&[0x4a, 0xfc], "ILLEGAL", Vector(4)),
        (&[0x4e, 0x72, 0x27, 0], "STOP #$2700", Stop),
    ];
    for &(bytes, text, control) in cases {
        assert_eq!(fixture(Cpu::M68k, 0x1000, bytes, text).control, control);
    }
}

#[test]
fn z80_port_direction_and_block_repeat() {
    for (bytes, text, ea, role) in [
        ([0xdb, 0x80], "IN A,($80)", Ea::PortImmediate(0x80), Read),
        ([0xd3, 0x81], "OUT ($81),A", Ea::PortImmediate(0x81), Write),
        (
            [0xed, 0x70],
            "IN (C)",
            Ea::PortBc {
                decrement_b_first: false,
            },
            Read,
        ),
        (
            [0xed, 0x71],
            "OUT (C),0",
            Ea::PortBc {
                decrement_b_first: false,
            },
            Write,
        ),
    ] {
        let facts = fixture(Cpu::Z80, 0, &bytes, text);
        assert_eq!(
            facts.operands[0],
            Operand {
                ea,
                width: Byte,
                role
            }
        );
    }
    let input = fixture(Cpu::Z80, 0, &[0xed, 0xa2], "INI");
    assert_eq!(
        (input.operands[0].role, input.operands[1].role),
        (Read, Write)
    );
    let out = fixture(Cpu::Z80, 0xffff, &[0xdd, 0xed, 0xb3], "OTIR");
    assert_eq!(
        out.operands[1].ea,
        Ea::PortBc {
            decrement_b_first: true
        }
    );
    assert_eq!(out.operands[1].role, Write);
    assert_eq!(
        out.control,
        Branch {
            target: Direct(0),
            conditional: true
        }
    );
}

#[test]
fn z80_indirect_memory_and_prefix_trains() {
    for (bytes, text, role) in [
        ([0xfd, 0xcb, 0xfe, 0x46], "BIT 0,(IY-2)", Read),
        ([0xfd, 0xcb, 0xfe, 0xc7], "SET 0,(IY-2),A", ReadModifyWrite),
        ([0xdd, 0xfd, 0xbe, 0xfe], "CP (IY-2)", Compare),
        ([0xfd, 0x36, 0xfe, 0xab], "LD (IY-2),$AB", Write),
    ] {
        let facts = fixture(Cpu::Z80, 0, &bytes, text);
        assert_eq!(
            facts.operands[0],
            Operand {
                ea: Ea::Indirect {
                    register: Register::Iy,
                    displacement: -2,
                    index: None,
                    update: Update::None
                },
                width: Byte,
                role,
            }
        );
    }
    let load = fixture(Cpu::Z80, 0, &[0xed, 0x6b, 0x34, 0x12], "LD HL,($1234)");
    assert_eq!(load.operands[0].ea.address(), Some(0x1234));
    assert_eq!(
        (load.operands[0].role, load.operands[0].width),
        (Read, Word)
    );
    let mut train = vec![0xdd; 65_536];
    assert_eq!(
        decode_facts(Cpu::Z80, 0, &train),
        Err(Unresolved::Truncated)
    );
    train.extend([0xfd, 0xcb, 0x80]);
    assert_eq!(
        decode_facts(Cpu::Z80, 0, &train),
        Err(Unresolved::Truncated)
    );
    assert_eq!(
        decode_facts(Cpu::M65sc02, 0, &[0xea]),
        Err(Unresolved::UnsupportedCpu)
    );
}

#[test]
fn z80_control_targets_wrap_and_use_the_last_index() {
    for (bytes, text, reg) in [
        (&[0xe9][..], "JP (HL)", Register::Hl),
        (&[0xfd, 0xdd, 0xe9], "JP (IX)", Register::Ix),
        (&[0xdd, 0xfd, 0xe9], "JP (IY)", Register::Iy),
    ] {
        let facts = fixture(Cpu::Z80, 0xffff, bytes, text);
        assert_eq!(
            facts.control,
            Jump {
                target: Indirect,
                conditional: false
            }
        );
        assert_eq!(
            facts.operands[0],
            Operand {
                ea: Ea::Register(reg),
                width: Word,
                role: ControlTarget
            }
        );
    }
    let cases: &[(&[u8], &str, crate::flow::ControlFlow)] = &[
        (
            &[0xdd, 0xfd, 0x18, 0xfe],
            "JR $0001",
            Branch {
                target: Direct(1),
                conditional: false,
            },
        ),
        (
            &[0x20, 0xfe],
            "JR NZ,$FFFF",
            Branch {
                target: Direct(0xffff),
                conditional: true,
            },
        ),
        (
            &[0x10, 0xff],
            "DJNZ $0000",
            Branch {
                target: Direct(0),
                conditional: true,
            },
        ),
        (
            &[0xca, 0x34, 0x12],
            "JP Z,$1234",
            Jump {
                target: Direct(0x1234),
                conditional: true,
            },
        ),
        (
            &[0xcd, 0x34, 0x12],
            "CALL $1234",
            Call {
                target: Direct(0x1234),
                conditional: false,
            },
        ),
        (
            &[0xdc, 0x34, 0x12],
            "CALL C,$1234",
            Call {
                target: Direct(0x1234),
                conditional: true,
            },
        ),
        (
            &[0xff],
            "RST $38",
            Call {
                target: Direct(0x38),
                conditional: false,
            },
        ),
        (&[0xc0], "RET NZ", Return { conditional: true }),
        (&[0xc9], "RET", Return { conditional: false }),
        (&[0xed, 0x4d], "RETI", Return { conditional: false }),
        (&[0xed, 0x45], "RETN", Return { conditional: false }),
        (&[0x76], "HALT", Stop),
    ];
    for &(bytes, text, control) in cases {
        assert_eq!(fixture(Cpu::Z80, 0xffff, bytes, text).control, control);
    }
}
