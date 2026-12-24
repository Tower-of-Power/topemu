// SPDX-License-Identifier: MPL-2.0

extern crate std;

use super::{Disassembly, disassemble};
use crate::decode::{Mnemonic, decode};

fn bytes(words: &[u16]) -> std::vec::Vec<u8> {
    words.iter().flat_map(|word| word.to_be_bytes()).collect()
}

#[test]
fn instruction_encodings() {
    // Words are shown in fetch order. The expected length follows directly
    // from the supplied encoding, independently of the listing reader.
    let cases: &[(&[u16], &str)] = &[
        (&[0x0080, 0x1234, 0x5678], "ori.l #$12345678,d0"),
        (&[0x003c, 0x00fe], "ori.b #$fe,ccr"),
        (&[0x007c, 0x2700], "ori.w #$2700,sr"),
        (&[0x0250, 0x0001], "andi.w #$0001,(a0)"),
        (&[0x023c, 0x00fe], "andi.b #$fe,ccr"),
        (&[0x027c, 0x2700], "andi.w #$2700,sr"),
        (&[0x0a00, 0x0012], "eori.b #$12,d0"),
        (&[0x0a3c, 0x00fe], "eori.b #$fe,ccr"),
        (&[0x0a7c, 0x2700], "eori.w #$2700,sr"),
        (&[0x0440, 0x0001], "subi.w #$0001,d0"),
        (&[0x0680, 0x0000, 0x0001], "addi.l #$00000001,d0"),
        (&[0x0c7a, 0x1234, 0xfffc], "cmpi.w #$1234,($001000,pc)"),
        (&[0x0f00], "btst.l d7,d0"),
        (&[0x0850, 0x0003], "bchg.b #$03,(a0)"),
        (&[0x0180], "bclr.l d0,d0"),
        (&[0x08d0, 0x0007], "bset.b #$07,(a0)"),
        (&[0x01c8, 0xfffe], "movep.l d0,(-2,a0)"),
        (&[0x02d0, 0x1800], "chk2.w (a0),d1"),
        (&[0x04d0, 0xa000], "cmp2.l (a0),a2"),
        (&[0x06d0, 0x0003], "callm #3,(a0)"),
        (&[0x06c9], "rtm a1"),
        (&[0x0ad0, 0x0081], "cas.b d1,d2,(a0)"),
        (&[0x0ed0, 0x0081], "cas.l d1,d2,(a0)"),
        (&[0x0cfc, 0x8081, 0x20c4], "cas2.w d1:d4,d2:d3,(a0):(d2)"),
        (&[0x0e50, 0x9000], "moves.w (a0),a1"),
        (&[0x0e90, 0x2800], "moves.l d2,(a0)"),
        (&[0x31f8, 0x8000, 0xff00], "move.w $8000.w,$ff00.w"),
        (&[0x207c, 0x1234, 0x5678], "movea.l #$12345678,a0"),
        (&[0x40a8, 0x0010], "negx.l (16,a0)"),
        (&[0x40c0], "move.w sr,d0"),
        (&[0x4210], "clr.b (a0)"),
        (&[0x42c0], "move.w ccr,d0"),
        (&[0x4440], "neg.w d0"),
        (&[0x44fc, 0x0015], "move.w #$0015,ccr"),
        (&[0x4681], "not.l d1"),
        (&[0x46fc, 0x2700], "move.w #$2700,sr"),
        (&[0x4810], "nbcd (a0)"),
        (&[0x480e, 0xffff, 0xfff0], "link.l a6,#-16"),
        (&[0x4841], "swap d1"),
        (&[0x484d], "bkpt #5"),
        (&[0x4850], "pea (a0)"),
        (&[0x4880], "ext.w d0"),
        (&[0x48c1], "ext.l d1"),
        (&[0x49c1], "extb.l d1"),
        (&[0x48e7, 0xfffe], "movem.l d0-d7/a0-a6,-(a7)"),
        (&[0x4cba, 0x0001, 0x0002], "movem.w ($001006,pc),d0"),
        (&[0x4c9f, 0x0105], "movem.w (a7)+,d0/d2/a0"),
        (&[0x4a88], "tst.l a0"),
        (&[0x4afc], "illegal"),
        (&[0x4ad0], "tas (a0)"),
        (&[0x4c10, 0x1000], "mulu.l (a0),d1"),
        (&[0x4c10, 0x1c02], "muls.l (a0),d2:d1"),
        (&[0x4c50, 0x1001], "divu.l (a0),d1"),
        (&[0x4c50, 0x1002], "divul.l (a0),d2:d1"),
        (&[0x4c50, 0x1802], "divsl.l (a0),d2:d1"),
        (&[0x4c50, 0x1c02], "divs.l (a0),d2:d1"),
        (&[0x4e4f], "trap #15"),
        (&[0x4e56, 0xfff0], "link.w a6,#-16"),
        (&[0x4e5e], "unlk a6"),
        (&[0x4e60], "move.l a0,usp"),
        (&[0x4e6f], "move.l usp,a7"),
        (&[0x4e70], "reset"),
        (&[0x4e71], "nop"),
        (&[0x4e72, 0x2700], "stop #$2700"),
        (&[0x4e73], "rte"),
        (&[0x4e74, 0xfffe], "rtd #-2"),
        (&[0x4e75], "rts"),
        (&[0x4e76], "trapv"),
        (&[0x4e77], "rtr"),
        (&[0x4e7a, 0x4801], "movec vbr,d4"),
        (&[0x4e7b, 0xf804], "movec a7,isp"),
        (&[0x4e90], "jsr (a0)"),
        (&[0x4ef9, 0x00ff, 0x1234], "jmp $00ff1234.l"),
        (&[0x4190], "chk.w (a0),d0"),
        (&[0x4110], "chk.l (a0),d0"),
        (&[0x41fa, 0xfffe], "lea ($001000,pc),a0"),
        (&[0x5249], "addq.w #1,a1"),
        (&[0x5f88], "subq.l #7,a0"),
        (&[0x57f9, 0x00ff, 0x0000], "seq $00ff0000.l"),
        (&[0x51c8, 0xfffe], "dbf d0,$001000"),
        (&[0x57fa, 0x1234], "trapeq.w #$1234"),
        (&[0x57fb, 0x1234, 0x5678], "trapeq.l #$12345678"),
        (&[0x57fc], "trapeq"),
        (&[0x6002], "bra.b $001004"),
        (&[0x6100, 0x0010], "bsr.w $001012"),
        (&[0x6eff, 0xffff, 0xfffe], "bgt.l $001000"),
        (&[0x70ff], "moveq #-1,d0"),
        (&[0x8050], "or.w (a0),d0"),
        (&[0x8150], "or.w d0,(a0)"),
        (&[0x80d0], "divu.w (a0),d0"),
        (&[0x81d0], "divs.w (a0),d0"),
        (&[0x8101], "sbcd d1,d0"),
        (&[0x8340, 0x0102], "pack d0,d1,#$0102"),
        (&[0x8388, 0x0102], "unpk -(a0),-(a1),#$0102"),
        (&[0x9450], "sub.w (a0),d2"),
        (&[0x94d0], "suba.w (a0),a2"),
        (&[0x9540], "subx.w d0,d2"),
        (&[0xb450], "cmp.w (a0),d2"),
        (&[0xb4d0], "cmpa.w (a0),a2"),
        (&[0xb34f], "cmpm.w (a7)+,(a1)+"),
        (&[0xb550], "eor.w d2,(a0)"),
        (&[0xc450], "and.w (a0),d2"),
        (&[0xc4d0], "mulu.w (a0),d2"),
        (&[0xc5d0], "muls.w (a0),d2"),
        (&[0xc109], "abcd -(a1),-(a0)"),
        (&[0xc342], "exg d1,d2"),
        (&[0xc34a], "exg a1,a2"),
        (&[0xc38a], "exg d1,a2"),
        (&[0xd450], "add.w (a0),d2"),
        (&[0xd5d0], "adda.l (a0),a2"),
        (&[0xd548], "addx.w -(a0),-(a2)"),
        (&[0xe549], "lsl.w #2,d1"),
        (&[0xe3a8], "lsl.l d1,d0"),
        (&[0xe2d0], "lsr.w (a0)"),
        (&[0xe8c0, 0x0000], "bftst d0{0:32}"),
        (&[0xe9c0, 0x1862], "bfextu d0{d1:d2},d1"),
        (&[0xeac0, 0x0045], "bfchg d0{1:5}"),
        (&[0xebc0, 0x20c4], "bfexts d0{3:4},d2"),
        (&[0xecc0, 0x0004], "bfclr d0{0:4}"),
        (&[0xedc0, 0x3008], "bfffo d0{0:8},d3"),
        (&[0xeec0, 0x0008], "bfset d0{0:8}"),
        (&[0xefc0, 0x4011], "bfins d4,d0{0:17}"),
        (&[0x5108], "dc.w $5108"),
        (&[0xa123], "dc.w $a123"),
        (&[0xf280], "dc.w $f280"),
    ];
    for &(words, expected) in cases {
        let line = disassemble(&bytes(words), 0x1000);
        assert_eq!(line.text, expected, "{words:04x?}");
        assert_eq!(line.len, words.len() * 2, "{words:04x?}");
    }
}

#[test]
fn effective_address_forms() {
    let cases: &[(&[u16], &str)] = &[
        (&[0x3000], "move.w d0,d0"),
        (&[0x3008], "move.w a0,d0"),
        (&[0x3010], "move.w (a0),d0"),
        (&[0x3019], "move.w (a1)+,d0"),
        (&[0x3022], "move.w -(a2),d0"),
        (&[0x302b, 0xfffe], "move.w (-2,a3),d0"),
        (&[0x3030, 0x9c80], "move.w (-128,a0,a1.l*4),d0"),
        (&[0x3038, 0xff00], "move.w $ff00.w,d0"),
        (&[0x3039, 0x1234, 0x5678], "move.w $12345678.l,d0"),
        (&[0x303a, 0xfffe], "move.w ($001000,pc),d0"),
        (&[0x303b, 0x12fe], "move.w ($001000,pc,d1.w*2),d0"),
        (&[0x303c, 0xcafe], "move.w #$cafe,d0"),
        (&[0x3030, 0x1120, 0xfffc], "move.w (-4.w,a0,d1.w),d0"),
        (
            &[0x3030, 0x1130, 0x0000, 0x0400],
            "move.w (1024.l,a0,d1.w),d0",
        ),
        (&[0x303b, 0x1120, 0x0006], "move.w ($001008,pc,d1.w),d0"),
        (&[0x303b, 0x11a0, 0x0006], "move.w (6.w,d1.w),d0"),
        (&[0x3030, 0x1150], "move.w (a0),d0"),
        (&[0x3030, 0x1111], "move.w ([a0,d1.w]),d0"),
        (
            &[0x3030, 0x1122, 0x0003, 0xfffe],
            "move.w ([3.w,a0,d1.w],-2.w),d0",
        ),
        (
            &[0x3030, 0x1123, 0x0003, 0x0000, 0x1234],
            "move.w ([3.w,a0,d1.w],4660.l),d0",
        ),
        (&[0x3030, 0x1125, 0x0003], "move.w ([3.w,a0],d1.w),d0"),
        (
            &[0x3030, 0x1126, 0x0003, 0xfffe],
            "move.w ([3.w,a0],d1.w,-2.w),d0",
        ),
        (
            &[0x3030, 0x1127, 0x0003, 0x0000, 0x1234],
            "move.w ([3.w,a0],d1.w,4660.l),d0",
        ),
        (
            &[0x3030, 0x1162, 0x0003, 0xfffe],
            "move.w ([3.w,a0],-2.w),d0",
        ),
    ];
    for &(words, expected) in cases {
        let line = disassemble(&bytes(words), 0x1000);
        assert_eq!(
            (line.text.as_str(), line.len),
            (expected, words.len() * 2),
            "{words:04x?}"
        );
    }
    assert_eq!(
        disassemble(&bytes(&[0x6002]), 0x00ff_fffc).text,
        "bra.b $000000"
    );
}

#[test]
fn reserved_extensions_resynchronize_and_short_slices_are_marked() {
    for words in [
        &[0x3030, 0x0100][..],
        &[0x3030, 0x0114],
        &[0x4e7a, 0x0fff],
        &[0x4c10, 0x8000],
        &[0x0ad0, 0x1000],
        &[0xe9c0, 0x1870],
        &[0x06d0, 0x1001],
    ] {
        let line = disassemble(&bytes(words), 0);
        assert_eq!(line.text, std::format!("dc.w ${:04x}", words[0]));
        assert_eq!(line.len, 2);
    }

    // MOVE.L with a full displacement and outer displacement in both EAs
    // consumes eleven words, including the opcode.
    let input = bytes(&[0x21b0, 0x1133, 0, 4, 0, 6, 0x1137, 0, 8, 0, 10]);
    assert_eq!(disassemble(&input, 0).len, 22);
    for end in 0..input.len() {
        assert_eq!(
            disassemble(&input[..end], 0),
            Disassembly {
                text: "<truncated>".into(),
                len: end
            }
        );
    }
}

#[test]
fn all_first_words_and_every_truncated_prefix_are_bounded() {
    let mut input = [0; 22];
    for opcode in 0..=u16::MAX {
        input[..2].copy_from_slice(&opcode.to_be_bytes());
        let full = disassemble(&input, u32::MAX);
        assert!((2..=input.len()).contains(&full.len), "{opcode:04x}");
        assert_eq!(full.len % 2, 0, "{opcode:04x}");
        let reserved = matches!(
            decode(opcode),
            Mnemonic::Undefined | Mnemonic::LineA | Mnemonic::LineF
        );
        assert_eq!(full.text.starts_with("dc.w"), reserved, "{opcode:04x}");
        for end in 2..full.len {
            let prefix = disassemble(&input[..end], u32::MAX);
            assert_eq!(prefix.text, "<truncated>", "{opcode:04x}/{end}");
            assert_eq!(prefix.len, end, "{opcode:04x}/{end}");
        }
        assert_eq!(
            disassemble(&input[..full.len], u32::MAX),
            full,
            "{opcode:04x}"
        );
    }
}
