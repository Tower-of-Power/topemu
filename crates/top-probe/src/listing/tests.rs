// SPDX-License-Identifier: MPL-2.0
use super::*;
use alloc::string::ToString;
use alloc::{collections::BTreeMap, vec, vec::Vec};
use core::fmt::Write;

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
            for end in 0..bytes.len() {
                assert!(decode(Cpu::Z80, 0, &bytes[..end]).is_none());
            }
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
        assert_eq!(
            usize::from(super::m68k_bytes(opcode)),
            row.bytes.len(),
            "{opcode:04x} {}",
            row.form
        );
    }
}
