| SPDX-License-Identifier: MPL-2.0
| Mega Drive TMSS startup, from crates/top-core/src/md/board.rs.
        .text
        .long   0x00ffff00, reset
        .rept   62
        .long   halt
        .endr
        .ascii  "Tower of Power open boot"
        .org    0x200

reset:
        lea     0xa10001,%a6
        lea     0xa14000,%a2
        lea     0xa14101,%a3
        lea     0xc00000,%a5
        lea     4(%a5),%a4
        move.l  #0x53454741,%d7
        move.l  #0x20534547,%d4
        move.b  (%a6),%d0
        andi.b  #15,%d0
        beq.s   setup
        move.l  %d7,(%a2)
setup:
        tst.w   (%a4)
        suba.l  %a0,%a0
        move.l  %a0,%usp
        lea     registers(%pc),%a1
        moveq   #23,%d0
1:      move.w  (%a1)+,(%a4)
        dbra    %d0,1b
        move.l  #0x40000080,(%a4)
        moveq   #0,%d0
        move.w  %d0,(%a5)
2:      move.w  (%a4),%d1
        btst    #1,%d1
        bne.s   2b
        move.w  #0x8104,(%a4)
        move.w  #0x8f02,(%a4)
        move.l  #0xc0000000,(%a4)
        moveq   #31,%d3
3:      move.l  %d0,(%a5)
        dbra    %d3,3b
        move.l  #0x40000010,(%a4)
        moveq   #19,%d1
4:      move.l  %d0,(%a5)
        dbra    %d1,4b
        lea     17(%a5),%a0
        move.b  #0x9f,(%a0)
        move.b  #0xbf,(%a0)
        move.b  #0xdf,(%a0)
        move.b  #0xff,(%a0)
        lea     ram_code(%pc),%a1
        lea     0xffffc000.w,%a0
        moveq   #63,%d0
5:      move.w  (%a1)+,(%a0)+
        dbra    %d0,5b
        jsr     0xffffc000.w
halt:   bra.s   halt

| Only this block executes while the external cartridge is selected.
ram_code:
        bset    #0,(%a3)
        move.l  0x100.w,%d0
        cmp.l   %d7,%d0
        beq.s   accepted
        cmp.l   %d4,%d0
        bne.s   refused
        cmpi.b  #0x41,0x104.w
        bne.s   refused
        nop
        nop
accepted:
        bclr    #0,(%a3)
        jsr     draw.w
        | Allow for the palette restore in the hand-off timing budget.
        move.w  #141,%d0
settle: dbra    %d0,settle
        move.w  #0x8144,(%a4)
        bsr.s   delay
        move.w  #0x8104,(%a4)
        jsr     restore_palette.w
        move.b  (%a6),%d0
        andi.b  #15,%d0
        beq.s   enter
        moveq   #0,%d0
        move.l  %d0,(%a2)
enter:  bset    #0,(%a3)
        moveq   #0,%d0
        movea.l 0.w,%sp
        movea.l 4.w,%a0
        jmp     (%a0)
refused:
        bclr    #0,(%a3)
        move.b  (%a6),%d0
        andi.b  #15,%d0
        beq.s   6f
        moveq   #0,%d0
        move.l  %d0,(%a2)
6:      rts
delay:
        moveq   #60,%d0
        moveq   #0,%d1
7:      move.w  #38350,%d1
8:      dbra    %d1,8b
        dbra    %d0,7b
        rts
        .org    ram_code+128

draw:
        move.l  #0xc0020000,(%a4)
        move.l  #0x0eee044e,(%a5)
        move.l  #0x4c200000,(%a4)
        lea     tiles(%pc),%a0
        move.l  #247,%d6
9:      move.l  (%a0)+,(%a5)
        dbra    %d6,9b
        lea     lines(%pc),%a1
        move.l  #0x45960003,%d5     | Row 11, column 11
        moveq   #17,%d1
row:    move.l  %d5,(%a4)
        moveq   #0,%d0
cell:   move.b  (%a1)+,%d0
        move.w  %d0,(%a5)
        dbra    %d1,cell
        cmpi.l  #0x47940003,%d5
        beq.s   drawn
        addi.l  #0x01000000,%d5
        moveq   #17,%d1
        cmpi.l  #0x46960003,%d5
        beq.s   row
        subi.l  #0x00020000,%d5    | Row 15, column 10 for the 21-cell line
        moveq   #20,%d1
        bra.s   row
drawn:  lea     0x078c.w,%a1
        rts

restore_palette:
        move.l  #0xc0040000,(%a4)
        move.w  #0x0ee8,(%a5)
        move.l  #0x47be0003,(%a4)
        rts

registers:
        .word   0x8004,0x8114,0x8230,0x833c,0x8407,0x856c,0x8600,0x8700
        .word   0x8800,0x8900,0x8aff,0x8b00,0x8c81,0x8d37,0x8e00,0x8f01
        .word   0x9001,0x9100,0x9200,0x93ff,0x94ff,0x9500,0x9600,0x9780
lines:  | Lowercase ASCII indexes the uppercase tiles; tile $20 is blank.
        .byte   0x7c,0x7d,0x7e     | Slanted red N, O and T
        .ascii  " produced by or"
        .ascii  "under license from"
        .ascii  "sega enterprises ltd"
        .byte   0x7b               | Period tile
        .even

| Expand each authored 1-bpp row to eight VDP pixels.
        .macro  glyph tile,r0,r1,r2,r3,r4,r5,r6,r7,colour=1
        .org    tiles+32*(\tile-0x61)
        .irp    row,\r0,\r1,\r2,\r3,\r4,\r5,\r6,\r7
        .set    .Lbits,\row
        .set    .Lpixels,0
        .rept   8
        .set    .Lpixels,(.Lpixels<<4)+(((.Lbits>>7)&1)*\colour)
        .set    .Lbits,.Lbits<<1
        .endr
        .long   .Lpixels
        .endr
        .endm

tiles:
        | One blank top row, six-pixel bodies, and paired vertical strokes.
        glyph   0x61,0,0x3c,0x66,0x66,0x7e,0x66,0x66,0x66 | A
        glyph   0x62,0,0x7c,0x66,0x66,0x7c,0x66,0x66,0x7c | B
        glyph   0x63,0,0x3e,0x60,0x60,0x60,0x60,0x60,0x3e | C
        glyph   0x64,0,0x7c,0x66,0x66,0x66,0x66,0x66,0x7c | D
        glyph   0x65,0,0x7e,0x60,0x60,0x7c,0x60,0x60,0x7e | E
        glyph   0x66,0,0x7e,0x60,0x60,0x7c,0x60,0x60,0x60 | F
        glyph   0x67,0,0x3e,0x60,0x60,0x6e,0x66,0x66,0x3e | G
        glyph   0x69,0,0x3c,0x18,0x18,0x18,0x18,0x18,0x3c | I
        glyph   0x6c,0,0x60,0x60,0x60,0x60,0x60,0x60,0x7e | L
        glyph   0x6d,0,0x66,0x7e,0x7e,0x66,0x66,0x66,0x66 | M
        glyph   0x6e,0,0x66,0x76,0x76,0x7e,0x6e,0x6e,0x66 | N
        glyph   0x6f,0,0x3c,0x66,0x66,0x66,0x66,0x66,0x3c | O
        glyph   0x70,0,0x7c,0x66,0x66,0x7c,0x60,0x60,0x60 | P
        glyph   0x72,0,0x7c,0x66,0x66,0x7c,0x6c,0x66,0x66 | R
        glyph   0x73,0,0x3e,0x60,0x60,0x3c,0x06,0x06,0x7c | S
        glyph   0x74,0,0x7e,0x18,0x18,0x18,0x18,0x18,0x18 | T
        glyph   0x75,0,0x66,0x66,0x66,0x66,0x66,0x66,0x3c | U
        glyph   0x79,0,0x66,0x66,0x66,0x3c,0x18,0x18,0x18 | Y
        glyph   0x7b,0,0,0,0,0,0,0x60,0x60                 | .
        | Lean the tops right and the bottoms left within each tile.
        glyph   0x7c,0,0x33,0x3b,0x76,0x7e,0x6e,0xdc,0xcc,2 | N
        glyph   0x7d,0,0x1e,0x33,0x66,0x66,0x66,0xcc,0x78,2 | O
        glyph   0x7e,0,0x3f,0x0c,0x18,0x18,0x18,0x30,0x30,2 | T
        .org    tiles+992
        .org    2048
