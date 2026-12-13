| SPDX-License-Identifier: 0BSD
| Standalone TopSound cartridge. Runs the player with the 68000 stopped.
        .text
        .equ PLAYER_SIZE,0x1ffe
        .equ PLAYER,0x2000
        .long 0xfffff0,boot
        .ifdef MODE1
        .rept 28
        .long sleep
        .endr
        .long vblank,sleep
        .rept 32
        .long sleep
        .endr
        .else
        .rept 62
        .long sleep
        .endr
        .endif
        .ascii "SEGA MEGA DRIVE "
        .ascii "(C)TOP  2026.DEC"
title:
        .org 0x150,0x20          | domestic and overseas title, filled by exporter
        .org 0x180,0x20
        .ascii "GM 00000014-10"
        .word 0                  | checksum
        .ascii "J"
        .org 0x1a0,0x20
        .long 0,0,0xff0000,0xffffff
        .org 0x1f0,0x20          | region
        .org 0x200,0x20

boot:
        move.w  #0x2700,%sr
        move.b  0xa10001,%d0
        andi.b  #15,%d0
        beq.s   unlocked
        move.l  #0x53454741,0xa14000
unlocked:
        .ifdef MODE1
        bsr     load_sub
        .endif
        lea     0xc00000,%a5
        lea     4(%a5),%a4
        tst.w   (%a4)            | reset VDP command latch
        lea     video(%pc),%a0
        moveq   #(video_end-video)/2-1,%d0
1:      move.w  (%a0)+,(%a4)
        dbra    %d0,1b
        move.l  #0xc0000000,(%a4) | palette: dark blue background, white type
        move.l  #0x02000eee,(%a5)
        moveq   #0,%d1
        move.l  #0x40000010,(%a4) | vertical scroll
        move.l  %d1,(%a5)
        move.l  #0x5c000003,(%a4) | horizontal scroll at $DC00
        move.l  %d1,(%a5)
        move.l  #0x58000003,(%a4) | terminate sprite list at $D800
        move.l  %d1,(%a5)
        move.l  %d1,(%a5)
        move.l  #0x40000003,(%a4) | plane A at $C000
        .ifdef MODE1
        bsr.w   clear_plane
        .else
        bsr.s   clear_plane
        .endif
        move.l  #0x60000003,(%a4) | plane B at $E000
        bsr.s   clear_plane
        move.l  #0x40000000,(%a4) | tiles starting at zero
        lea     tiles(%pc),%a0
        move.w  #(tiles_end-tiles)/4-1,%d0
2:      move.l  (%a0)+,(%a5)
        dbra    %d0,2b
        lea     title(%pc),%a0
        move.l  #0x43080003,(%a4) | plane A, row 12, column 4
        bsr.s   title_line
        move.l  #0x43880003,(%a4) | plane A, row 14, column 4
        bsr.s   title_line

        lea     0xa11100,%a3
        move.w  #0x100,(%a3)
        move.w  #0x100,0xa11200
grant:
        btst    #0,(%a3)
        bne.s   grant
        lea     PLAYER,%a0
        lea     0xa00000,%a1
        move.w  PLAYER_SIZE,%d0
        subq.w  #1,%d0
copy:
        move.b  (%a0)+,(%a1)+
        dbra    %d0,copy
        move.w  #0,0xa11200     | reset PC before starting the installed player
        move.w  #0x8164,(%a4)    | enable display and VBlank service for Z80
        move.w  #0,(%a3)
        move.w  #0x100,0xa11200
        .ifdef MODE1
wait_field:
        stop    #0x2500
        bra.s   wait_field
        .endif
sleep:
        stop    #0x2700
        bra.s   sleep

clear_plane:
        move.w  #511,%d0
3:      move.l  %d1,(%a5)
        dbra    %d0,3b
        rts

title_line:
        moveq   #23,%d0
4:      moveq   #0,%d1
        move.b  (%a0)+,%d1
        cmpi.b  #'A',%d1
        bcs.s   digit
        subi.b  #'A'-1,%d1
        bra.s   draw
digit:
        cmpi.b  #'0',%d1
        bcs.s   punctuation
        cmpi.b  #'9',%d1
        bhi.s   punctuation
        subi.b  #'0'-27,%d1
        bra.s   draw
punctuation:
        cmpi.b  #' ',%d1
        beq.s   blank
        cmpi.b  #'-',%d1
        beq.s   dash
        moveq   #38,%d1
        bra.s   draw
dash:
        moveq   #37,%d1
        bra.s   draw
blank:
        moveq   #0,%d1
draw:
        move.w  %d1,(%a5)
        dbra    %d0,4b
        rts

video:
        .word 0x8004,0x8104,0x8230,0x833c,0x8407,0x856c,0x8600,0x8700
        .word 0x8800,0x8900,0x8aff,0x8b00,0x8c00,0x8d37,0x8e00,0x8f02
        .word 0x9000,0x9100,0x9200
video_end:

| Original 5-by-7 glyphs. Each hex nibble is a pixel of one VRAM row.
        .macro glyph a,b,c,d,e,f,g
        .long 0x0\a\()00,0x0\b\()00,0x0\c\()00,0x0\d\()00
        .long 0x0\e\()00,0x0\f\()00,0x0\g\()00,0
        .endm
tiles:
        .space 32
        glyph 01110,10001,10001,11111,10001,10001,10001 | A
        glyph 11110,10001,10001,11110,10001,10001,11110
        glyph 01111,10000,10000,10000,10000,10000,01111
        glyph 11110,10001,10001,10001,10001,10001,11110
        glyph 11111,10000,10000,11110,10000,10000,11111
        glyph 11111,10000,10000,11110,10000,10000,10000
        glyph 01111,10000,10000,10111,10001,10001,01111
        glyph 10001,10001,10001,11111,10001,10001,10001
        glyph 01110,00100,00100,00100,00100,00100,01110
        glyph 00111,00010,00010,00010,00010,10010,01100
        glyph 10001,10010,10100,11000,10100,10010,10001
        glyph 10000,10000,10000,10000,10000,10000,11111
        glyph 10001,11011,10101,10101,10001,10001,10001
        glyph 10001,11001,10101,10011,10001,10001,10001
        glyph 01110,10001,10001,10001,10001,10001,01110
        glyph 11110,10001,10001,11110,10000,10000,10000
        glyph 01110,10001,10001,10001,10101,10010,01101
        glyph 11110,10001,10001,11110,10100,10010,10001
        glyph 01111,10000,10000,01110,00001,00001,11110
        glyph 11111,00100,00100,00100,00100,00100,00100
        glyph 10001,10001,10001,10001,10001,10001,01110
        glyph 10001,10001,10001,10001,10001,01010,00100
        glyph 10001,10001,10001,10101,10101,11011,10001
        glyph 10001,10001,01010,00100,01010,10001,10001
        glyph 10001,10001,01010,00100,00100,00100,00100
        glyph 11111,00001,00010,00100,01000,10000,11111 | Z
        glyph 01110,10001,10011,10101,11001,10001,01110 | 0
        glyph 00100,01100,00100,00100,00100,00100,01110
        glyph 01110,10001,00001,00010,00100,01000,11111
        glyph 11110,00001,00001,01110,00001,00001,11110
        glyph 00010,00110,01010,10010,11111,00010,00010
        glyph 11111,10000,10000,11110,00001,00001,11110
        glyph 01110,10000,10000,11110,10001,10001,01110
        glyph 11111,00001,00010,00100,01000,01000,01000
        glyph 01110,10001,10001,01110,10001,10001,01110
        glyph 01110,10001,10001,01111,00001,00001,01110 | 9
        glyph 00000,00000,00000,01110,00000,00000,00000 | -
        glyph 01110,10001,00001,00110,00100,00000,00100 | ?
tiles_end:

        .ifdef MODE1
vblank:
        move.w  %d0,-(%sp)
        move.w  0xc00004,%d0
        eori.b  #1,0xa1200e
        move.w  (%sp)+,%d0
        rte

load_sub:
        cmpi.l  #0x53454741,0x400100  | require the attached CD BIOS mapping
        bne.w   sleep
        move.w  #0xff00,0xa12002
        move.b  #3,0xa12001
        move.b  #2,0xa12001
        move.b  #0,0xa12001
        move.b  #2,0xa12001
sub_grant:
        btst    #1,0xa12001
        beq.s   sub_grant
        move.w  #0,0xa12002     | PRG bank 0, write protection off
        movea.l 0x1fe0,%a0
        move.w  0x1fe4,%d0
        lea     0x420000,%a1
sub_copy:
        move.w  (%a0)+,(%a1)+
        dbra    %d0,sub_copy
        move.b  #3,0xa12001
        move.b  #2,0xa12001
        move.b  #1,0xa12001
sub_ready:
        btst    #0,0xa1200f
        beq.s   sub_ready
        rts
        .endif
