// SPDX-License-Identifier: MPL-2.0
use super::{decode, listing};

#[test]
fn canonical_encodings_and_fixed_fields() {
    for (word, expected) in [
        (0x0000_u16, "nop"),
        (0x0065, "ret"),
        (0x0037, "ld a,p"),
        (0x0080, "ld pm0,-"),
        (0x0019, "ld x,pm1"),
        (0x00ab, "ld pm2,pm3"),
        (0x00ce, "ld pm4,pmc"),
        (0x00fd, "ld al,ext5"),
        (0x0326, "ld y,(r6+!)"),
        (0x0419, "ld (r1-),x"),
        (0x07ae, "ldd a,($1AE)"),
        (0x08b0, "ldi pm3,#$ABCD"),
        (0x0b1f, "ld x,((r7|3))"),
        (0x0c0e, "ldi (r2+),#$ABCD"),
        (0x0ef1, "ldd ($0F1),a"),
        (0x1331, "ld a,r5"),
        (0x1492, "ld r2,pm1"),
        (0x1e80, "ldi r6,#$80"),
        (0x37a5, "mpys (r1+!),(r6-)"),
        (0x97c0, "mpya (r0),(r4+)"),
        (0xb773, "mld (r3|0),(r7|1)"),
        (0x4800, "call $ABCD"),
        (0x4950, "call z=1,$ABCD"),
        (0x4a30, "ld a,(ah)"),
        (0x4c20, "bra usr0=0,$ABCD"),
        (0x4d00, "bra cond0=1,$ABCD"),
        (0x9002, "mod asr"),
        (0x9133, "mod usr1=1,shl"),
        (0x9046, "mod l=0,neg"),
        (0x9177, "mod n=1,abs"),
        (0x9402, "mod f,l=0"),
        (0x9405, "mod f,ie=1"),
        (0x9409, "mod f,op=1"),
        (0x940e, "mod f,l+ie+op=0"),
        (0x2007, "sub a,p"),
        (0x6308, "cmp a,(r4-)"),
        (0x8780, "add a,($180)"),
        (0xa800, "and a,#$ABCD"),
        (0xca02, "or a,((r2))"),
        (0xf301, "eor a,r5"),
        (0xf8ff, "eor a,#$FF"),
        (0x0811, "dc.w $0811"),
        (0x0a14, "dc.w $0A14"),
        (0x3600, "dc.w $3600"),
        (0x4c80, "dc.w $4C80,$ABCD"),
        (0x9012, "dc.w $9012"),
        (0x9407, "dc.w $9407"),
        (0xffff, "dc.w $FFFF"),
    ] {
        let [hi, lo] = word.to_be_bytes();
        let row = decode(9, &[hi, lo, 0xab, 0xcd]).unwrap();
        assert_eq!(row.instruction, expected, "{word:04X}");
    }
}

#[test]
fn every_first_word_has_a_stable_width_and_complete_bytes() {
    assert!(decode(0, &[]).is_none());
    for word in 0..=u16::MAX {
        let [hi, lo] = word.to_be_bytes();
        let bytes = [hi, lo, 0xde, 0xad];
        let two = match hi {
            0x08 | 0x48 | 0x49 | 0x4c | 0x4d => lo.trailing_zeros() >= 4,
            0x0c | 0x0d => lo < 16,
            0x28 | 0x68 | 0x88 | 0xa8 | 0xc8 | 0xe8 => lo == 0,
            _ => false,
        };
        let row = decode(42, &bytes).unwrap();
        assert_eq!(row.opcode, word);
        assert_eq!(row.extension, two.then_some(0xdead), "{word:04X}");
        assert!(!row.instruction.is_empty());
        let size = if two { 4 } else { 2 };
        assert!(decode(42, &bytes[..size - 1]).is_none());
        assert_eq!(decode(42, &bytes[..size]), Some(row));
    }
}

#[test]
fn word_pc_wraps_and_missing_extension_stops_listing() {
    let rows: alloc::vec::Vec<_> = listing(0xffff, 8, |pc| match pc {
        0xffff => Some(0x0860),
        0 => Some(0x4567),
        1 => Some(0x4d60),
        2 => Some(0xff00),
        3 => Some(0x0065),
        4 => Some(0x4800),
        _ => None,
    })
    .collect();
    assert_eq!(rows.len(), 3);
    assert_eq!((rows[0].pc, rows[0].target), (0xffff, Some(0x4567)));
    assert_eq!((rows[1].pc, rows[1].target), (1, Some(0xff00)));
    assert_eq!((rows[2].pc, rows[2].target), (3, None));
}
