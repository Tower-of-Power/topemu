// SPDX-License-Identifier: MPL-2.0
//! Synthetic physical images only. The optional assembler runs use the same
//! fixtures and verify the assembled bytes against the original manifest.

use std::{collections::BTreeSet, fs, io::ErrorKind, path::Path, process::Command};
use top_host_api::evidence::StoreId;
use top_probe::{
    layout::{
        AttachedComment, AttachedLabel, DataType, SourceLayout, SpanKind, SpanSpec, StoreIdentity,
    },
    symbols::Provenance,
    vasm::{Dialect, Fallback, Row, Source},
};

fn label(offset: u64, name: &str) -> AttachedLabel {
    AttachedLabel {
        offset,
        name: name.into(),
        provenance: Provenance::User,
        producer: None,
        logical_address: None,
        origin: None,
    }
}

fn layout(bytes: &[u8], spans: Vec<SpanSpec>) -> SourceLayout {
    SourceLayout::build_with_fallback(
        StoreIdentity {
            store: StoreId(6),
            name: "test".into(),
            generation: u64::MAX,
            byte_len: bytes.len() as u64,
        },
        bytes,
        spans,
    )
    .unwrap()
}

fn code(start: u64, end: u64) -> SpanSpec {
    SpanSpec::new(start, end, SpanKind::Code, Provenance::Observed)
}

// Exact encodings, written in the syntax of Macro Assembler AS. AS 1.42 Beta
// (build 318) assembles every statement to these bytes.
#[rustfmt::skip]
const ASL_68000: [(&str, &str); 33] = [
    ("4E71", "NOP"),
    ("4E75", "RTS"),
    ("4E40", "TRAP #0"),
    ("4E722700", "STOP #$2700"),
    ("7001", "MOVEQ #1,D0"),
    ("303C1234", "MOVE.W #$1234,D0"),
    ("303C8000", "MOVE.W #$8000,D0"),
    ("13FC000100A11100", "MOVE.B #$01,$00A11100.L"),
    ("23FC12345678FFFF0000", "MOVE.L #$12345678,$FFFF0000.L"),
    ("41F900FF0200", "LEA $00FF0200.L,A0"),
    ("43F8FFFE", "LEA $FFFFFFFE.W,A1"),
    ("31C08000", "MOVE.W D0,$FFFF8000.W"),
    ("48E7FFFE", "MOVEM.L D0-D7/A0-A6,-(A7)"),
    ("4CDF7FFF", "MOVEM.L (A7)+,D0-D7/A0-A6"),
    ("4EB900000200", "JSR $00000200.L"),
    ("4EB80200", "JSR $0200.W"),
    ("0839000000A11100", "BTST.B #$00,$00A11100.L"),
    ("0C400010", "CMPI.W #$0010,D0"),
    ("0C40FFFF", "CMPI.W #$FFFF,D0"),
    ("32280004", "MOVE.W (4,A0),D1"),
    ("32300004", "MOVE.W (4,A0,D0.W),D1"),
    ("3230F804", "MOVE.W (4,A0,A7.L),D1"),
    ("30300000", "MOVE.W (0,A0,D0.W),D0"),
    ("31B028042010", "MOVE.W (4,A0,D2.L),(16,A0,D2.W)"),
    ("E548", "LSL.W #2,D0"),
    ("80C1", "DIVU.W D1,D0"),
    ("4E56FFF0", "LINK.W A6,#-16"),
    ("01C8FFFE", "MOVEP.L D0,(-2,A0)"),
    ("C342", "EXG D1,D2"),
    ("46FC2700", "MOVE.W #$2700,SR"),
    ("4E68", "MOVE.L USP,A0"),
    ("007C0700", "ORI.W #$0700,SR"),
    ("023C00FE", "ANDI.B #$FE,CCR"),
];
#[rustfmt::skip]
const ASL_Z80: [(&str, &str); 26] = [
    ("00", "NOP"),
    ("4E", "LD C,(HL)"),
    ("75", "LD (HL),L"),
    ("3E1F", "LD A,01Fh"),
    ("210080", "LD HL,08000h"),
    ("3A0040", "LD A,(04000h)"),
    ("CD3800", "CALL 00038h"),
    ("C7", "RST 000h"),
    ("08", "EX AF,AF'"),
    ("D3FF", "OUT (0FFh),A"),
    ("E9", "JP (HL)"),
    ("CB40", "BIT 0,B"),
    ("CBFE", "SET 7,(HL)"),
    ("CB3F", "SRL A"),
    ("DD7E05", "LD A,(IX+5)"),
    ("DD7EFE", "LD A,(IX-2)"),
    ("FD360080", "LD (IY+0),080h"),
    ("DDCB0546", "BIT 0,(IX+5)"),
    ("FDCBFE86", "RES 0,(IY-2)"),
    ("DD210080", "LD IX,08000h"),
    ("DDE9", "JP (IX)"),
    ("ED56", "IM 1"),
    ("ED5B0040", "LD DE, (04000h)"),
    ("ED4F", "LD R,A"),
    ("EDB0", "LDIR"),
    ("C9", "RET"),
];

// Exact encodings in the syntax of GNU `as`. Binutils 2.44 and 2.47 assemble
// every statement to these bytes.
#[rustfmt::skip]
const GNU_68000: [(&str, &str); 66] = [
    ("4E71", "nop"),
    ("4E75", "rts"),
    ("4AFC", "illegal"),
    ("4E40", "trap #0"),
    ("4E722700", "stop #0x2700"),
    ("7001", "moveq #1,%d0"),
    ("70FF", "moveq #-1,%d0"),
    ("303C1234", "move.w #0x1234,%d0"),
    ("303C8000", "move.w #0x8000,%d0"),
    ("303CFFFF", "move.w #0xFFFF,%d0"),
    ("303C0001", "move.w #0x0001,%d0"),
    ("103C0080", "move.b #0x80,%d0"),
    ("203C00000080", "move.l #0x00000080,%d0"),
    ("203CFFFFFF7F", "move.l #0xFFFFFF7F,%d0"),
    ("203C0000FFFF", "move.l #0x0000FFFF,%d0"),
    ("207C00000001", "movea.l #0x00000001,%a0"),
    ("307C8000", "movea.w #0x8000,%a0"),
    ("13FC000100A11100", "move.b #0x01,0x00A11100:l"),
    ("23FC12345678FFFF0000", "move.l #0x12345678,0xFFFF0000:l"),
    ("41F900FF0200", "lea 0x00FF0200:l,%a0"),
    ("41F900000004", "lea 0x00000004:l,%a0"),
    ("43F8FFFE", "lea 0xFFFFFFFE:w,%a1"),
    ("31C08000", "move.w %d0,0xFFFF8000:w"),
    ("48E7FFFE", "movem.l %d0-%d7/%a0-%a6,-(%a7)"),
    ("4CDF7FFF", "movem.l (%a7)+,%d0-%d7/%a0-%a6"),
    ("48E78080", "movem.l %d0/%a0,-(%a7)"),
    ("4CA8000F0010", "movem.w (16,%a0),%d0-%d3"),
    ("48B980010000FFFE", "movem.w %d0/%a7,0x0000FFFE:l"),
    ("4EB900000200", "jsr 0x00000200:l"),
    ("4EB80200", "jsr 0x0200:w"),
    ("4EF00804", "jmp (4,%a0,%d0.l)"),
    ("0839000000A11100", "btst.b #0x00,0x00A11100:l"),
    ("0C400010", "cmpi.w #0x0010,%d0"),
    ("0C40FFFF", "cmpi.w #0xFFFF,%d0"),
    ("06408000", "addi.w #0x8000,%d0"),
    ("068000000001", "addi.l #0x00000001,%d0"),
    ("D0FC8000", "adda.w #0x8000,%a0"),
    ("80FC8000", "divu.w #0x8000,%d0"),
    ("41BC8000", "chk.w #0x8000,%d0"),
    ("32280004", "move.w (4,%a0),%d1"),
    ("32288000", "move.w (-32768,%a0),%d1"),
    ("3218", "move.w (%a0)+,%d1"),
    ("3210", "move.w (%a0),%d1"),
    ("32300004", "move.w (4,%a0,%d0.w),%d1"),
    ("3230F804", "move.w (4,%a0,%a7.l),%d1"),
    ("30300000", "move.w (0,%a0,%d0.w),%d0"),
    ("31B028042010", "move.w (4,%a0,%d2.l),(16,%a0,%d2.w)"),
    ("5048", "addq.w #8,%a0"),
    ("E548", "lsl.w #2,%d0"),
    ("E0D0", "asr.w (%a0)"),
    ("80C1", "divu.w %d1,%d0"),
    ("4E56FFF0", "link.w %a6,#-16"),
    ("4E5E", "unlk %a6"),
    ("01C8FFFE", "movep.l %d0,(-2,%a0)"),
    ("C342", "exg %d1,%d2"),
    ("C188", "exg %d0,%a0"),
    ("C108", "abcd -(%a0),-(%a0)"),
    ("B308", "cmpm.b (%a0)+,(%a1)+"),
    ("5DC0", "slt %d0"),
    ("4AD0", "tas (%a0)"),
    ("46FC2700", "move.w #0x2700,%sr"),
    ("44FC001F", "move.w #0x001F,%ccr"),
    ("40C0", "move.w %sr,%d0"),
    ("4E68", "move.l %usp,%a0"),
    ("007C0700", "ori.w #0x0700,%sr"),
    ("023C00FE", "andi.b #0xFE,%ccr"),
];

// Exact encodings of the SH-2, taken from `sh-elf-as -big -isa=sh2` of Binutils
// 2.44 and not from our decoder.
#[rustfmt::skip]
const GNU_SH2: [(&str, &str); 60] = [
    ("0009", "nop"),
    ("000B", "rts"),
    ("002B", "rte"),
    ("001B", "sleep"),
    ("0008", "clrt"),
    ("0018", "sett"),
    ("0028", "clrmac"),
    ("0019", "div0u"),
    ("6013", "mov r1,r0"),
    ("E0FF", "mov #-1,r0"),
    ("EF7F", "mov #127,r15"),
    ("7380", "add #-128,r3"),
    ("88FF", "cmp/eq #-1,r0"),
    ("C9FF", "and #255,r0"),
    ("C880", "tst #128,r0"),
    ("CE0F", "xor.b #15,@(r0,gbr)"),
    ("C3FF", "trapa #255"),
    ("3FE2", "cmp/hs r14,r15"),
    ("4815", "cmp/pl r8"),
    ("3324", "div1 r2,r3"),
    ("254D", "xtrct r4,r5"),
    ("6768", "swap.b r6,r7"),
    ("698D", "extu.w r8,r9"),
    ("3BAD", "dmuls.l r10,r11"),
    ("2DCF", "muls.w r12,r13"),
    ("0217", "mul.l r1,r2"),
    ("421F", "mac.w @r1+,@r2+"),
    ("043F", "mac.l @r3+,@r4+"),
    ("4510", "dt r5"),
    ("4628", "shll16 r6"),
    ("4725", "rotcr r7"),
    ("481B", "tas.b @r8"),
    ("422B", "jmp @r2"),
    ("410B", "jsr @r1"),
    ("0423", "braf r4"),
    ("0303", "bsrf r3"),
    ("2210", "mov.b r1,@r2"),
    ("2211", "mov.w r1,@r2"),
    ("6312", "mov.l @r1,r3"),
    ("2434", "mov.b r3,@-r4"),
    ("2FE6", "mov.l r14,@-r15"),
    ("6655", "mov.w @r5+,r6"),
    ("6EF6", "mov.l @r15+,r14"),
    ("0214", "mov.b r1,@(r0,r2)"),
    ("043E", "mov.l @(r0,r3),r4"),
    ("801F", "mov.b r0,@(15,r1)"),
    ("852F", "mov.w @(30,r2),r0"),
    ("143F", "mov.l r3,@(60,r4)"),
    ("5650", "mov.l @(0,r5),r6"),
    ("C0FF", "mov.b r0,@(255,gbr)"),
    ("C5FF", "mov.w @(510,gbr),r0"),
    ("C6FF", "mov.l @(1020,gbr),r0"),
    ("410E", "ldc r1,sr"),
    ("0222", "stc vbr,r2"),
    ("4317", "ldc.l @r3+,gbr"),
    ("4403", "stc.l sr,@-r4"),
    ("450A", "lds r5,mach"),
    ("061A", "sts macl,r6"),
    ("4F26", "lds.l @r15+,pr"),
    ("4F22", "sts.l pr,@-r15"),
];

// Encodings that AS would shorten, clean up or reject, with their text.
const LITERAL_68000: [(&str, &str); 14] = [
    ("6702", "BEQ.B"),
    ("60000002", "BRA.W"),
    ("51C8FFFE", "DBF D0"),
    ("41FA0002", "LEA"),
    ("30280000", "MOVE.W (0,A0),D0"),
    ("103CAB01", "MOVE.B #$01,D0"),
    ("08010100", "BTST.L #$00,D1"),
    ("0C00FF10", "CMPI.B #$10,D0"),
    ("32300104", "MOVE.W (4,A0,D0.W),D1"),
    ("31B000042110", "MOVE.W (4,A0,D0.W),(16,A0,D2.W)"),
    ("42300204", "CLR.B (4,A0,D0.W)"),
    ("48900000", "MOVEM.W #0,(A0)"),
    ("4AFB", "DC.W $4AFB"),
    ("A123", "DC.W $A123"),
];
// GNU `as` also prefers another encoding for these.
const LITERAL_GNU: [(&str, &str); 14] = [
    ("D03C0012", "ADD.B #$12,D0"),
    ("D07C8000", "ADD.W #$8000,D0"),
    ("D0BC12345678", "ADD.L #$12345678,D0"),
    ("907C0001", "SUB.W #$0001,D0"),
    ("B07C0012", "CMP.W #$0012,D0"),
    ("BEBC00000001", "CMP.L #$00000001,D7"),
    ("C03C0080", "AND.B #$80,D0"),
    ("807CFFFF", "OR.W #$FFFF,D0"),
    ("203C00000000", "MOVE.L #$00000000,D0"),
    ("203C0000007F", "MOVE.L #$0000007F,D0"),
    ("2E3CFFFFFF80", "MOVE.L #$FFFFFF80,D7"),
    ("203CFFFFFFFF", "MOVE.L #$FFFFFFFF,D0"),
    ("4CD00000", "MOVEM.L (A0),#0"),
    ("48A70000", "MOVEM.W #0,-(A7)"),
];
const LITERAL_Z80: [(&str, &str); 14] = [
    ("18FE", "JR"),
    ("10FE", "DJNZ"),
    ("CB37", "SLL A"),
    ("DD00", "NOP"),
    ("DD7C", "LD A,IXh"),
    ("DDFD210080", "LD IY,$8000"),
    ("DDCB0540", "BIT 0,(IX+5)"),
    ("DDCB0536", "SLL (IX+5)"),
    ("ED4C", "NEG"),
    ("ED6B0040", "LD HL,($4000)"),
    ("ED70", "IN (C)"),
    ("ED71", "OUT (C),0"),
    ("EDFF", "NOP"),
    ("DDED56", "IM 1"),
];

// Distances from the PC, and opcodes that the SH-2 does not define. The last
// five are FADD, PREF, MOVCA.L, SHAD and LDC to SPC of later processors.
const LITERAL_SH2: [(&str, &str); 16] = [
    ("8902", "bt 0x00000008"),
    ("8BFE", "bf 0x00000000"),
    ("8D02", "bt/s 0x00000008"),
    ("8FFE", "bf/s 0x00000000"),
    ("AFFE", "bra 0x00000000"),
    ("B002", "bsr 0x00000008"),
    ("9101", "mov.w @(2,pc),r1"),
    ("D101", "mov.l @(4,pc),r1"),
    ("C701", "mova @(4,pc),r0"),
    ("0000", ".word 0x0000"),
    ("FFFF", ".word 0xffff"),
    ("F000", ".word 0xf000"),
    ("0183", ".word 0x0183"),
    ("00C3", ".word 0x00c3"),
    ("400C", ".word 0x400c"),
    ("404E", ".word 0x404e"),
];

// Exact encodings in the syntax of ASM68K. `clownassembler` 2.0 assembles
// every statement to these bytes.
#[rustfmt::skip]
const ASM68K: [(&str, &str); 73] = [
    ("4E71", "NOP"),
    ("4E75", "RTS"),
    ("4AFC", "ILLEGAL"),
    ("4E40", "TRAP #0"),
    ("4E722700", "STOP #$2700"),
    ("70FF", "MOVEQ #-1,D0"),
    ("303C8000", "MOVE.W #$8000,D0"),
    ("303CFFFF", "MOVE.W #$FFFF,D0"),
    ("13FC00FF00A11100", "MOVE.B #$FF,$00A11100.L"),
    ("23FC12345678FFFF0000", "MOVE.L #$12345678,$FFFF0000.L"),
    ("41F900FF0200", "LEA $00FF0200.L,A0"),
    ("43F8FFFE", "LEA $FFFFFFFE.W,A1"),
    ("41E8FFFE", "LEA -2(A0),A0"),
    ("41F0F8FE", "LEA -2(A0,A7.L),A0"),
    ("31C08000", "MOVE.W D0,$FFFF8000.W"),
    ("31F88000FF00", "MOVE.W $FFFF8000.W,$FFFFFF00.W"),
    ("21F87FFF8000", "MOVE.L $7FFF.W,$FFFF8000.W"),
    ("32280004", "MOVE.W 4(A0),D1"),
    ("32300004", "MOVE.W 4(A0,D0.W),D1"),
    ("30300000", "MOVE.W 0(A0,D0.W),D0"),
    ("3230F8FC", "MOVE.W -4(A0,A7.L),D1"),
    ("31B028042010", "MOVE.W 4(A0,D2.L),16(A0,D2.W)"),
    ("48E7FFFE", "MOVEM.L D0-D7/A0-A6,-(A7)"),
    ("4CDF7FFF", "MOVEM.L (A7)+,D0-D7/A0-A6"),
    ("48900500", "MOVEM.W A0/A2,(A0)"),
    ("4CB800038000", "MOVEM.W $FFFF8000.W,D0-D1"),
    ("48E80003FFFC", "MOVEM.L D0-D1,-4(A0)"),
    ("01080010", "MOVEP.W 16(A0),D0"),
    ("01C8FFFE", "MOVEP.L D0,-2(A0)"),
    ("4EB900000200", "JSR $00000200.L"),
    ("4EB80200", "JSR $0200.W"),
    ("4EAB0010", "JSR 16(A3)"),
    ("0839000700A11100", "BTST.B #$07,$00A11100.L"),
    ("0800001F", "BTST.L #$1F,D0"),
    ("08E800070010", "BSET.B #$07,16(A0)"),
    ("0C40FFFF", "CMPI.W #$FFFF,D0"),
    ("0C688000FFFE", "CMPI.W #$8000,-2(A0)"),
    ("0640FFFF", "ADDI.W #$FFFF,D0"),
    ("04B980000000FFFF8000", "SUBI.L #$80000000,$FFFF8000.L"),
    ("0A40FFFF", "EORI.W #$FFFF,D0"),
    ("D040", "ADD.W D0,D0"),
    ("D0689000", "ADD.W -28672(A0),D0"),
    ("D1688000", "ADD.W D0,-32768(A0)"),
    ("D0FC8000", "ADDA.W #$8000,A0"),
    ("9BFC80000000", "SUBA.L #$80000000,A5"),
    ("B0FC8000", "CMPA.W #$8000,A0"),
    ("B34F", "CMPM.W (A7)+,(A1)+"),
    ("B368FFFE", "EOR.W D1,-2(A0)"),
    ("C109", "ABCD -(A1),-(A0)"),
    ("5248", "ADDQ.W #1,A0"),
    ("5F88", "SUBQ.L #7,A0"),
    ("5078FFFE", "ADDQ.W #8,$FFFFFFFE.W"),
    ("E548", "LSL.W #2,D0"),
    ("E3A8", "LSL.L D1,D0"),
    ("E098", "ROR.L #8,D0"),
    ("E2D0", "LSR.W (A0)"),
    ("E1E88000", "ASL.W -32768(A0)"),
    ("80C1", "DIVU.W D1,D0"),
    ("C1FC8000", "MULS.W #$8000,D0"),
    ("4E56FFF0", "LINK.W A6,#-16"),
    ("C342", "EXG D1,D2"),
    ("C38A", "EXG D1,A2"),
    ("4840", "SWAP D0"),
    ("48C0", "EXT.L D0"),
    ("4180", "CHK.W D0,D0"),
    ("4AE8FFFF", "TAS -1(A0)"),
    ("57F900FF0000", "SEQ $00FF0000.L"),
    ("40F88000", "MOVE.W SR,$FFFF8000.W"),
    ("46FC2700", "MOVE.W #$2700,SR"),
    ("44E8FFFE", "MOVE.W -2(A0),CCR"),
    ("4E68", "MOVE.L USP,A0"),
    ("007C0700", "ORI.W #$0700,SR"),
    ("023C00FE", "ANDI.B #$FE,CCR"),
];
// Relative operands, lost bits and operands, immediates that turn ADD into
// ADDI, and bit numbers beyond the operand, with their listing text.
#[rustfmt::skip]
const LITERAL_ASM68K: [(&str, &str); 36] = [
    ("6702", "BEQ.B"),
    ("60000002", "BRA.W"),
    ("61000010", "BSR.W"),
    ("51C8FFFE", "DBF D0"),
    ("41FA0002", "LEA"),
    ("303B1002", "MOVE.W"),
    ("30280000", "MOVE.W (0,A0),D0"),
    ("01080000", "MOVEP.W (0,A0),D0"),
    ("48E800030000", "MOVEM.L D0-D1,(0,A0)"),
    ("103CAB01", "MOVE.B #$01,D0"),
    ("0C00FF10", "CMPI.B #$10,D0"),
    ("003CFF01", "ORI.B #$01,CCR"),
    ("32300104", "MOVE.W (4,A0,D0.W),D1"),
    ("31B000042110", "MOVE.W (4,A0,D0.W),(16,A0,D2.W)"),
    ("31B001042010", "MOVE.W (4,A0,D0.W),(16,A0,D2.W)"),
    ("42300204", "CLR.B (4,A0,D0.W)"),
    ("48F000030204", "MOVEM.L D0-D1,(4,A0,D0.W)"),
    ("48900000", "MOVEM.W #0,(A0)"),
    ("4CDF0000", "MOVEM.L (A7)+,#0"),
    ("08000020", "BTST.L #$20,D0"),
    ("08100008", "BTST.B #$08,(A0)"),
    ("08B900FF00A11100", "BCLR.B #$FF,$00A11100.L"),
    ("D07C0001", "ADD.W #$0001,D0"),
    ("D03C00FF", "ADD.B #$FF,D0"),
    ("907CFFFF", "SUB.W #$FFFF,D0"),
    ("90BC00000001", "SUB.L #$00000001,D0"),
    ("807C8000", "OR.W #$8000,D0"),
    ("C07C00FF", "AND.W #$00FF,D0"),
    ("C0BCFFFFFFFF", "AND.L #$FFFFFFFF,D0"),
    ("B07C0001", "CMP.W #$0001,D0"),
    ("B03C0080", "CMP.B #$80,D0"),
    ("4AFB", "DC.W $4AFB"),
    ("A123", "DC.W $A123"),
    ("F280", "DC.W $F280"),
    ("42C0", "DC.W $42C0"),
    ("5108", "DC.W $5108"),
];

type Encodings = Vec<(&'static str, &'static str)>;

/// The dialects that spell out every instruction they can.
const FULL: [Dialect; 5] = [
    Dialect::AslM68k,
    Dialect::AslZ80,
    Dialect::Asm68k,
    Dialect::GnuM68k,
    Dialect::GnuSh2,
];

fn encodings(dialect: Dialect) -> (Encodings, Encodings) {
    match dialect {
        Dialect::AslM68k => (ASL_68000.to_vec(), LITERAL_68000.to_vec()),
        Dialect::AslZ80 => (ASL_Z80.to_vec(), LITERAL_Z80.to_vec()),
        Dialect::Asm68k => (ASM68K.to_vec(), LITERAL_ASM68K.to_vec()),
        Dialect::GnuM68k => (
            GNU_68000.to_vec(),
            [&LITERAL_68000[..], &LITERAL_GNU[..]].concat(),
        ),
        Dialect::GnuSh2 => (GNU_SH2.to_vec(), LITERAL_SH2.to_vec()),
        _ => panic!("{} has fixed opcodes only", dialect.name()),
    }
}

/// Header, comment character and the start of a literal instruction.
fn framing(dialect: Dialect) -> (&'static str, char, &'static str) {
    match dialect {
        Dialect::AslM68k => (
            "    cpu 68000\n    supmode on\n    padding off\n    org 0\n",
            ';',
            "    dc.w $",
        ),
        Dialect::AslZ80 => ("    cpu z80\n    org 0\n", ';', "    db 0"),
        Dialect::Asm68k => (
            "    opt ae-,op-,os-,ow-,oz-,oaq-,osq-,omq-\n    org 0\n",
            ';',
            "    dc.w $",
        ),
        Dialect::GnuM68k => (
            "    .arch 68000\n    .text\n    .org 0\n",
            '|',
            "    .word 0x",
        ),
        Dialect::GnuSh2 => ("    .big\n    .text\n    .org 0\n", '!', "    .uaword 0x"),
        _ => panic!("{} has fixed opcodes only", dialect.name()),
    }
}

fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
        .collect()
}

/// Assemble the statements that the fixtures of a full dialect may emit.
fn statement_bytes(dialect: Dialect, source: &str) -> Vec<u8> {
    let (exact, _) = encodings(dialect);
    let (header, comment, _) = framing(dialect);
    let mut out = Vec::new();
    // A row other than the first has no header.
    for line in source.strip_prefix(header).unwrap_or(source).lines() {
        let line = line.split(comment).next().unwrap().trim();
        if line.is_empty() || line.ends_with(':') {
            continue;
        }
        let (name, values) = line.split_once(' ').unwrap_or((line, ""));
        let width = match name {
            "db" | "dc.b" | ".byte" => 1,
            "dc.w" | ".word" | ".uaword" => 2,
            "dc.l" | ".long" | ".ualong" => 4,
            _ => {
                let known = exact.iter().find(|(_, text)| *text == line);
                out.extend(hex(known
                    .unwrap_or_else(|| panic!("unexpected statement {line}"))
                    .0));
                continue;
            }
        };
        for value in values.split(',') {
            let digits = value
                .trim_start_matches("0x")
                .trim_start_matches('$')
                .trim_end_matches('h');
            let value = u32::from_str_radix(digits, 16).unwrap();
            out.extend(&value.to_be_bytes()[4 - width..]);
        }
    }
    out
}

// Independently account for the emitted statements even without vasm on PATH.
fn emitted_len(dialect: Dialect, source: &str) -> u64 {
    if FULL.contains(&dialect) {
        return statement_bytes(dialect, source).len() as u64;
    }
    let mut total = 0;
    for line in source.lines() {
        let line = line.split(';').next().unwrap().trim();
        if line.is_empty() || line.ends_with(':') || line.starts_with('.') || line == "org 0" {
            continue;
        }
        let count = line.matches(',').count() as u64 + 1;
        total += match line.split_whitespace().next().unwrap() {
            "dc.b" | "db" => count,
            "dc.w" => 2 * count,
            "dc.l" => 4 * count,
            "reset" | "nop" | "rte" | "rts" | "trapv" | "rtr" if dialect == Dialect::M68kMot => 2,
            "nop" | "halt" | "ret" | "di" | "ei" if dialect == Dialect::Z80Std => 1,
            _ => panic!("unexpected statement {line}"),
        };
    }
    total
}

fn render(dialect: Dialect, bytes: &[u8], layout: &SourceLayout) -> Vec<Row> {
    let source = Source::new(layout, bytes, dialect).unwrap();
    let rows: Vec<_> = source.rows_from(0).collect();
    assert!(source.rows_from(0).eq(rows.iter().cloned()));
    let mut next = 0;
    for row in &rows {
        assert_eq!(row.start, next);
        assert!(row.end > row.start);
        assert_eq!(emitted_len(dialect, &row.source), row.end - row.start);
        let span = &layout.spans()[row.span];
        assert!(span.start() <= next && row.end <= span.end());
        next = row.end;
    }
    assert_eq!(next, layout.totals().total_bytes);
    rows
}

#[test]
fn branches_displacements_and_ignored_immediate_bits_are_literal() {
    let bytes = [
        0x4e, 0x71, 0x60, 2, 0x60, 0, 0, 2, 0x30, 0x28, 0, 0, 0x10, 0x3c, 0xab, 1, 0x4e, 0x75,
        0x60, 0,
    ];
    let layout = layout(&bytes, vec![code(0, bytes.len() as u64)]);
    let rows = render(Dialect::M68kMot, &bytes, &layout);
    assert_eq!(rows[0].source, "    org 0\n    nop\n");
    for (row, literal) in rows[1..5].iter().zip([
        "$60,$02 ; BRA",
        "$60,$00,$00,$02 ; BRA",
        "$30,$28,$00,$00 ; MOVE",
        "$10,$3C,$AB,$01 ; MOVE",
    ]) {
        assert_eq!(row.fallback, Some(Fallback::UnverifiedEncoding));
        assert!(row.source.contains(literal), "{row:?}");
    }
    assert_eq!(rows[5].source, "    rts\n");
    assert_eq!(rows[6].fallback, Some(Fallback::Undecoded));
    assert_eq!(rows[6].source, "    dc.b $60,$00 ; undecoded\n");
    let mut changed = bytes;
    changed[0] ^= 1;
    assert!(Source::new(&layout, &changed, Dialect::M68kMot).is_err());
}

#[test]
fn z80_redundant_prefixes_aliases_and_truncation_cannot_be_normalized() {
    let bytes = [
        0xdd, 0xfd, 0, 0xed, 0x4c, 0x18, 0xfe, 0xc9, 0xfd, 0xcb, 0x44,
    ];
    let layout = layout(&bytes, vec![code(0, bytes.len() as u64)]);
    let rows = render(Dialect::Z80Std, &bytes, &layout);
    assert!(rows[0].source.contains("db 0xDD,0xFD,0x00 ; NOP"));
    assert!(rows[1].source.contains("db 0xED,0x4C ; NEG"));
    assert!(rows[2].source.contains("db 0x18,0xFE ; JR"));
    assert!(
        rows[..3]
            .iter()
            .all(|r| r.fallback == Some(Fallback::UnverifiedEncoding))
    );
    assert_eq!(rows[3].source, "    ret\n");
    assert_eq!(rows[4].fallback, Some(Fallback::Undecoded));
}

#[test]
fn long_prefix_runs_keep_the_terminal_opcode_in_a_fallback() {
    for count in 16..=48 {
        let mut bytes = vec![0xdd; count];
        bytes.extend([0x00, 0xc9]);
        let layout = layout(&bytes, vec![code(0, bytes.len() as u64)]);
        let rows = render(Dialect::Z80Std, &bytes, &layout);
        let (last, prefixed) = rows.split_last().unwrap();
        assert_eq!(last.source, "    ret\n");
        assert!(prefixed.iter().all(|row| row.fallback.is_some()));
        assert!(prefixed.last().unwrap().source.contains("0xDD,0x00 ; NOP"));
    }
}

fn fixture(dialect: Dialect) -> (Vec<u8>, SourceLayout) {
    let mut bytes = match dialect {
        Dialect::M68kMot => vec![
            0x4e, 0x71, 0x4e, 0x70, 0x4e, 0x71, 0x4e, 0x73, 0x4e, 0x75, 0x4e, 0x76, 0x4e, 0x77,
            0x60, 0, 0xff, 0xfe, 0x30, 0x39, 0, 0, 0, 2,
        ],
        Dialect::Z80Std => vec![
            0, 0x76, 0xc9, 0xf3, 0xfb, 0x08, 0xdd, 0, 0xfd, 0xcb, 0xf8, 0x46, 0xed, 0x4c, 0x18,
            0xfe,
        ],
        Dialect::AslM68k
        | Dialect::AslZ80
        | Dialect::Asm68k
        | Dialect::GnuM68k
        | Dialect::GnuSh2 => {
            let (exact, literal) = encodings(dialect);
            exact
                .iter()
                .chain(&literal)
                .flat_map(|(bytes, _)| hex(bytes))
                .collect()
        }
    };
    let end = bytes.len() as u64;
    let mut program = code(0, end);
    for name in [
        "org", "db", "D0", "IX", "rts", "NOP", "nop", "1 + a", "1___a", "Ω;:",
    ] {
        program.labels.push(label(0, name));
    }
    program.labels.push(label(1, "inside"));
    program.comments.push(AttachedComment {
        offset: 0,
        text: "note\\\n dc.b $FF /*".into(),
        provenance: Provenance::User,
    });
    let mut word = SpanSpec::new(end, end + 4, SpanKind::TypedData, Provenance::User);
    word.data_type = Some(DataType::Word);
    let mut long = SpanSpec::new(end + 4, end + 8, SpanKind::TypedData, Provenance::User);
    long.data_type = Some(DataType::Long);
    let padding = SpanSpec::new(end + 8, end + 9, SpanKind::Padding, Provenance::Unknown);
    let odd = code(end + 9, end + 11);
    bytes.extend([0, 1, 0xff, 0xfe, 0xfe, 0xdc, 0xba, 0x98, 0, 0x4e, 0x75]);
    bytes.extend(0..=255);
    let layout = layout(&bytes, vec![odd, program, long, padding, word]);
    (bytes, layout)
}

#[test]
fn labels_and_comments_are_inert_and_anchored_without_alignment_fill() {
    let (bytes, layout) = fixture(Dialect::M68kMot);
    let rows = render(Dialect::M68kMot, &bytes, &layout);
    assert_eq!(rows[0].fallback, Some(Fallback::InteriorAnnotation));
    let source: String = rows.iter().map(|r| r.source.as_str()).collect();
    let names: BTreeSet<_> = source
        .lines()
        .filter_map(|s| s.strip_suffix(':'))
        .map(str::to_ascii_lowercase)
        .collect();
    assert_eq!(names.len(), 11);
    assert!(names.iter().all(|s| s.starts_with('l') && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')));
    assert!(source.contains("dc.b $4E ; NOP\nL00000001_0_inside:\n    dc.b $71"));
    assert!(source.contains("; note_\n;  dc.b $FF _*\n"));
    assert!(source.contains("dc.w $0001,$FFFE\n    dc.l $FEDCBA98"));
    assert!(
        rows.iter()
            .any(|r| r.fallback == Some(Fallback::OddAddress) && r.source.contains("dc.b $4E,$75"))
    );
    assert_eq!(rows.last().unwrap().fallback, Some(Fallback::Unclassified));
}

#[test]
fn exact_statements_are_spelled_out_and_every_other_encoding_is_literal() {
    for dialect in FULL {
        let (header, comment, data) = framing(dialect);
        let (exact, literal) = encodings(dialect);
        for (encoding, text) in exact {
            let bytes = hex(encoding);
            let layout = layout(&bytes, vec![code(0, bytes.len() as u64)]);
            let rows = render(dialect, &bytes, &layout);
            assert_eq!(rows.len(), 1, "{rows:?}");
            assert_eq!(rows[0].fallback, None, "{rows:?}");
            assert_eq!(rows[0].source, format!("{header}    {text}\n"));
        }
        for (encoding, text) in literal {
            let bytes = hex(encoding);
            let layout = layout(&bytes, vec![code(0, bytes.len() as u64)]);
            let rows = render(dialect, &bytes, &layout);
            assert_eq!(rows.len(), 1, "{rows:?}");
            assert_eq!(rows[0].fallback, Some(Fallback::UnverifiedEncoding));
            let source = rows[0].source.strip_prefix(header).unwrap();
            assert!(source.starts_with(data), "{source}");
            assert!(source.contains(&format!(" {comment} {text}")), "{source}");
            assert_eq!(statement_bytes(dialect, source), bytes);
        }
    }
}

#[test]
fn full_units_keep_every_byte_with_typed_odd_and_annotated_spans() {
    for dialect in FULL {
        let (bytes, layout) = fixture(dialect);
        let source: String = render(dialect, &bytes, &layout)
            .into_iter()
            .map(|row| row.source)
            .collect();
        assert_eq!(statement_bytes(dialect, &source), bytes);
        assert!(source.contains("_inside:\n"));
        let (_, comment, _) = framing(dialect);
        let note = format!("{comment} note_\n{comment}  dc.b $FF _*\n");
        assert!(source.contains(&note), "{source}");
        let data = match dialect {
            Dialect::AslM68k | Dialect::Asm68k => {
                "    dc.w $0001,$FFFE\n    dc.l $FEDCBA98\n    dc.b $00\n"
            }
            Dialect::GnuM68k => "    .word 0x0001,0xFFFE\n    .long 0xFEDCBA98\n    .byte 0x00\n",
            Dialect::GnuSh2 => {
                "    .uaword 0x0001,0xFFFE\n    .ualong 0xFEDCBA98\n    .byte 0x00\n"
            }
            _ => "    db 000h,001h,0FFh,0FEh\n    db 0FEh,0DCh,0BAh,098h\n    db 000h\n",
        };
        assert!(source.contains(data), "{source}");
    }
}

#[test]
fn asl_z80_units_end_with_the_address_space() {
    let bytes = vec![0; 0x1_0001];
    let full = layout(&bytes[..0x1_0000], Vec::new());
    assert!(Source::new(&full, &bytes[..0x1_0000], Dialect::AslZ80).is_ok());
    let long = layout(&bytes, Vec::new());
    let error = Source::new(&long, &bytes, Dialect::AslZ80).err().unwrap();
    assert_eq!(
        error.to_string(),
        "asl_z80 units hold at most 65536 bytes, not 65537"
    );
    for dialect in [
        Dialect::AslM68k,
        Dialect::Z80Std,
        Dialect::Asm68k,
        Dialect::GnuM68k,
        Dialect::GnuSh2,
    ] {
        assert!(Source::new(&long, &bytes, dialect).is_ok());
    }
}

/// Run one assembler step. `None` means that the program is not installed.
fn run(dir: &Path, program: &str, args: &[&str], source: &str) -> Option<()> {
    match Command::new(program).current_dir(dir).args(args).output() {
        Err(error) if error.kind() == ErrorKind::NotFound => {
            eprintln!("Skipping the {program} round trip: not on PATH");
            None
        }
        Err(error) => panic!("{program}: {error}"),
        Ok(output) => {
            assert!(
                output.status.success(),
                "{program}: {}{}\n{source}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            Some(())
        }
    }
}

/// The pinned Binutils of CI are in `TOP_X32_SDK`, not on PATH.
fn run_gnu(dir: &Path, dialect: Dialect, source: &str) -> Option<()> {
    let (installed, flags): (&[&str], &[&str]) = match dialect {
        Dialect::GnuSh2 => (&["sh-elf-"], &["-big", "-isa=sh2", "--fatal-warnings"]),
        _ => (&["m68k-elf-", "m68k-linux-gnu-"], &["-m68000"]),
    };
    let sdk = std::env::var("TOP_X32_SDK").map(|sdk| format!("{sdk}/bin/{}", installed[0]));
    let installed = installed.iter().map(|&prefix| prefix.to_owned());
    let args = [flags, &["-o", "test.o", "test.s"][..]].concat();
    let prefix = sdk
        .into_iter()
        .chain(installed)
        .find(|prefix| run(dir, &format!("{prefix}as"), &args, source).is_some())?;
    // Both programs come in one package, so this one must exist.
    let args = ["-O", "binary", "test.o", "test.bin"];
    run(dir, &format!("{prefix}objcopy"), &args, source).expect("as is installed without objcopy");
    Some(())
}

/// `.word` and `.long` align the section, and `sh-elf-as` then pads its end.
#[test]
fn sh2_data_keeps_the_length_of_the_unit() {
    let image = hex("0009FEDCBA9812340000000000");
    for len in 8..=image.len() {
        let bytes = &image[..len];
        let mut long = SpanSpec::new(2, 6, SpanKind::TypedData, Provenance::User);
        long.data_type = Some(DataType::Long);
        let mut word = SpanSpec::new(6, 8, SpanKind::TypedData, Provenance::User);
        word.data_type = Some(DataType::Word);
        let layout = layout(bytes, vec![code(0, 2), long, word]);
        let source: String = render(Dialect::GnuSh2, bytes, &layout)
            .into_iter()
            .map(|row| row.source)
            .collect();
        assert!(source.contains("    nop\n    .ualong 0xFEDCBA98\n    .uaword 0x1234\n"));

        let name = format!("topemu-sh2-length-{len}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("test.s"), &source).unwrap();
        let assembled = run_gnu(&dir, Dialect::GnuSh2, &source);
        let binary = fs::read(dir.join("test.bin"));
        fs::remove_dir_all(&dir).unwrap();
        if assembled.is_some() {
            assert_eq!(binary.unwrap(), bytes);
        }
    }
}

/// Each opcode is either spelled out or literal with a reason. The numbers
/// come from the opcode table: 17,664 opcodes hold a distance from the PC and
/// 11,784 are undefined.
#[test]
fn every_sh2_opcode_keeps_its_encoding() {
    let bytes: Vec<u8> = (0..=u16::MAX).flat_map(u16::to_be_bytes).collect();
    let layout = layout(&bytes, vec![code(0, bytes.len() as u64)]);
    let (mut text, mut exact, mut literal) = (String::new(), 0, 0);
    let source = Source::new(&layout, &bytes, Dialect::GnuSh2).unwrap();
    for row in source.rows_from(0) {
        assert_eq!(row.end - row.start, 2);
        match row.fallback {
            None => exact += 1,
            Some(Fallback::UnverifiedEncoding) => literal += 1,
            Some(other) => panic!("{other:?}: {row:?}"),
        }
        text.push_str(&row.source);
    }
    assert_eq!((exact, literal), (36_088, 17_664 + 11_784));

    let dir = std::env::temp_dir().join(format!("topemu-sh2-opcodes-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("test.s"), &text).unwrap();
    // The source is too long for a failure message.
    let assembled = run_gnu(&dir, Dialect::GnuSh2, "");
    let binary = fs::read(dir.join("test.bin"));
    fs::remove_dir_all(&dir).unwrap();
    if assembled.is_some() {
        assert!(binary.unwrap() == bytes, "sh-elf-as changed an opcode");
    }
}

#[test]
fn round_trip_each_installed_assembler() {
    for dialect in Dialect::ALL {
        let (bytes, layout) = fixture(dialect);
        let source: String = render(dialect, &bytes, &layout)
            .into_iter()
            .map(|r| r.source)
            .collect();
        let dir =
            std::env::temp_dir().join(format!("topemu-{}-{}", dialect.name(), std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("test.s"), &source).unwrap();
        let assembled = match dialect {
            Dialect::M68kMot => {
                let args = ["-m68000", "-Fbin", "-o", "test.bin", "test.s"];
                run(&dir, dialect.name(), &args, &source)
            }
            Dialect::Z80Std => {
                let args = ["-Fbin", "-o", "test.bin", "test.s"];
                run(&dir, dialect.name(), &args, &source)
            }
            Dialect::AslM68k | Dialect::AslZ80 => {
                run(&dir, "asl", &["-q", "-o", "test.p", "test.s"], &source).map(|()| {
                    // Both programs come in one package, so this one must exist.
                    run(&dir, "p2bin", &["-q", "test.p", "test.bin"], &source)
                        .expect("asl is installed without p2bin");
                })
            }
            // `clownassembler` warns about options that only ASM68K has.
            Dialect::Asm68k => {
                let args = ["-w", "-i", "test.s", "-o", "test.bin"];
                run(&dir, "clownassembler", &args, &source)
                    .or_else(|| run(&dir, "asm68k", &["/p", "test.s,test.bin"], &source))
            }
            Dialect::GnuM68k | Dialect::GnuSh2 => run_gnu(&dir, dialect, &source),
        };
        let binary = fs::read(dir.join("test.bin"));
        fs::remove_dir_all(&dir).unwrap();
        if assembled.is_some() {
            let binary = binary.unwrap();
            assert!(binary == bytes, "{} changed the unit", dialect.name());
            layout.verify_image(&binary).unwrap();
        }
    }
}
