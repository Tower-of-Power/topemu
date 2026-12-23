| SPDX-License-Identifier: MPL-2.0
| Cartridge that checks what a boot ROM leaves behind. README.md has the
| variants and the result block. Symbols from build.sh:
|   WIDTH  header byte, FLAGS  header flags, ENTRY  start address
|   IRQ    0 none, 1 own handler, 2 the handler the boot ROM left

    .equ RESULT, 0x100000         | marker, failures, then the raw values
    .equ RAW,    RESULT+8
    .equ VC,     0xF00006
    .equ INT1,   0xF000E0
    .equ INT2,   0xF000E2
    .equ FIELDS, 60

    .text
base:
    .fill 0x400, 1, 0xFF          | no startup block
    .long WIDTH*0x01010101
    .long ENTRY
    .long FLAGS
    .fill base+ENTRY-0x800000-., 1, 0xFF

    | Nothing may change before the registers are stored.
    movem.l %d0-%d7/%a0-%a7,RAW
    move.w  %sr,RAW+64
    move.l  %usp,%a1
    move.l  %a1,RAW+68
    move.l  0x100.w,RAW+72
    move.l  0x1000.w,RAW+76
    move.l  0x1004.w,RAW+80
    moveq   #0,%d7                | failed checks

    cmp.l   #ENTRY,RAW+32         | A0
    beq.s   1f
    addq.l  #1,%d7
1:  cmp.l   #0x4000,RAW+60        | SSP
    beq.s   2f
    addq.l  #1,%d7
2:  move.w  RAW+64,%d0            | supervisor, no trace, mask 0
    and.w   #0xA700,%d0
    cmp.w   #0x2000,%d0
    beq.s   3f
    addq.l  #1,%d7
3:  move.l  RAW+72,%d0            | a handler in low DRAM
    beq.s   4f
    cmp.l   #0x4000,%d0
    bcs.s   5f
4:  addq.l  #1,%d7
5:  tst.l   RAW+76                | the STOP object
    bne.s   6f
    cmp.l   #4,RAW+80
    beq.s   7f
6:  addq.l  #1,%d7

    | The bus reads this cartridge correctly at the width it asked for.
7:  lea     pattern(%pc),%a0
    move.w  #255,%d0
    moveq   #0,%d1
8:  rol.w   #1,%d1
    moveq   #0,%d2
    move.b  (%a0)+,%d2
    add.w   %d2,%d1
    dbra    %d0,8b
    move.w  %d1,RAW+84
    lea     pattern(%pc),%a0
    moveq   #63,%d0
    moveq   #0,%d2
9:  add.l   (%a0)+,%d2
    dbra    %d0,9b
    move.l  %d2,RAW+88
    cmp.w   #BYTESUM,%d1
    bne.s   10f
    cmp.l   #LONGSUM,%d2
    beq.s   11f
10: addq.l  #1,%d7
11:
    .if IRQ
    clr.l   RAW+92
    .if IRQ == 1
    lea     handler(%pc),%a0      | cartridge code can serve it directly
    move.l  %a0,0x100.w
    .endif
    move.w  #1,INT1               | video only; VI and SR stay as they were
    move.w  #FIELDS-1,%d0
12: move.w  VC,%d1                | wait for the bottom, then for the top
    and.w   #0x7FF,%d1
    cmp.w   #0x1F0,%d1
    bcs.s   12b
13: move.w  VC,%d1
    and.w   #0x7FF,%d1
    cmp.w   #0x1F0,%d1
    bcc.s   13b
    dbra    %d0,12b
    .if IRQ == 1
    move.w  #0x0100,INT1
    move.l  RAW+92,%d0            | one interrupt per field, one at the edge
    sub.l   #FIELDS-1,%d0
    cmp.l   #2,%d0
    bls.s   14f
    addq.l  #1,%d7
14:
    .endif
    .endif
    move.l  %d7,RESULT+4
    move.l  #0x4A544F4B,RESULT    | "JTOK"
15: bra.s   15b

handler:
    addq.l  #1,RAW+92
    move.w  #0x0101,INT1
    move.w  #0,INT2
    rte

    .balign 4
pattern:
    .set seed, 0x5A
    .set bytesum, 0
    .set longsum, 0
    .rept 64
    .set word, 0
    .rept 4
    .set seed, (seed*5+0x3B)&0xFF
    .set bytesum, ((bytesum<<1)+(bytesum>>15))&0xFFFF
    .set bytesum, (bytesum+seed)&0xFFFF
    .set word, (word<<8)+seed
    .byte seed
    .endr
    .set longsum, (longsum+word)&0xFFFFFFFF
    .endr
    .equ BYTESUM, bytesum
    .equ LONGSUM, longsum
