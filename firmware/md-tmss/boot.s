| SPDX-License-Identifier: MPL-2.0
| Mega Drive TMSS startup, from docs/specs/md/tmss-boot-rom.md.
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
        | Match the setup time of the two screen uploads. A RAM DBRA
        | here is independent of cartridge refresh and VDP FIFO latency.
        move.w  #151,%d0
settle: dbra    %d0,settle
        move.w  #0x8144,(%a4)
        bsr.s   delay
        move.w  #0x8104,(%a4)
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
        move.l  #0x0eee0ee8,(%a5)
        move.l  #0x4c200000,(%a4)
        lea     tiles(%pc),%a0
        move.l  #247,%d6
9:      move.l  (%a0)+,(%a5)
        dbra    %d6,9b
        lea     lines(%pc),%a1
        move.l  #0x45940003,%d5
        moveq   #16,%d1
row:    move.l  %d5,(%a4)
        moveq   #0,%d0
cell:   move.b  (%a1)+,%d0
        move.w  %d0,(%a5)
        dbra    %d1,cell
        cmpi.l  #0x47940003,%d5
        beq.s   drawn
        addi.l  #0x01000000,%d5
        moveq   #18,%d1
        cmpi.l  #0x46940003,%d5
        beq.s   row
        moveq   #20,%d1
        bra.s   row
drawn:  lea     0x078c.w,%a1
        rts

registers:
        .word   0x8004,0x8114,0x8230,0x833c,0x8407,0x856c,0x8600,0x8700
        .word   0x8800,0x8900,0x8aff,0x8b00,0x8c81,0x8d37,0x8e00,0x8f01
        .word   0x9001,0x9100,0x9200,0x93ff,0x94ff,0x9500,0x9600,0x9780
lines:  | ASCII lowercase maps directly to our tile indices; zero is blank.
        .space  7
        .ascii  "tower"
        .space  5
        .space  9
        .ascii  "of"
        .space  8
        .space  7
        .ascii  "power"
        .space  9
        .even
tiles:
        .org    tiles+32*(101-0x61)  | E
        .long   0x00000000,0x01111100,0x01000000,0x01000000
        .long   0x01111000,0x01000000,0x01000000,0x01111100
        .org    tiles+32*(102-0x61)  | F
        .long   0x00000000,0x01111100,0x01000000,0x01000000
        .long   0x01111000,0x01000000,0x01000000,0x01000000
        .org    tiles+32*(111-0x61)  | O
        .long   0x00000000,0x00111000,0x01101100,0x01000100
        .long   0x01000100,0x01000100,0x01101100,0x00111000
        .org    tiles+32*(112-0x61)  | P
        .long   0x00000000,0x01111000,0x01000100,0x01000100
        .long   0x01111000,0x01000000,0x01000000,0x01000000
        .org    tiles+32*(114-0x61)  | R
        .long   0x00000000,0x01111000,0x01000100,0x01000100
        .long   0x01111000,0x01010000,0x01001000,0x01000100
        .org    tiles+32*(116-0x61)  | T
        .long   0x00000000,0x01111100,0x00010000,0x00010000
        .long   0x00010000,0x00010000,0x00010000,0x00010000
        .org    tiles+32*(119-0x61)  | W
        .long   0x00000000,0x01000100,0x01000100,0x01000100
        .long   0x01010100,0x01010100,0x01101100,0x00101000
        .org    tiles+992
        .org    2048
