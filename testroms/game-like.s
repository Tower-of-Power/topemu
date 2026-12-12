| SPDX-License-Identifier: MPL-2.0
| Game-shaped benchmark. VRAM layout (byte addresses):
| $0000 tiles, $2000-$27ff fill/copy arena, $4000 DMA stress arena,
| $a000 window, $c000 A, $e000 B, $f000 SAT, $fc00 scroll.
.equ CTRL,0xc00004
.equ DATA,0xc00000
.equ BUS,0xa11100
.equ ZRAM,0xa00000
.equ FRAMES,0xff0040
.equ RASTERS,0xff0042
.equ PAD,0xff0044
.equ RESULTS,0xff0000
.equ SRAM_CTRL,0xa130f1
.equ SRAM_RECORD,0x200003
.equ SAVE_SIZE,32
.equ PATTERNS,0x1000
.equ SPRITES,0x2000
.equ SAMPLES,0x3000
.ifdef H32
.equ PER_LINE,16
.else
.equ PER_LINE,20
.endif

.org 0
.long 0x1000000,reset
.org 28*4
.long hint
.org 30*4
.long vint
.org 0x100
.ascii "SEGA MEGA DRIVE "
.org 0x120,0x20
.ascii "TOWER OF POWER GAME WORKLOAD"
.org 0x150,0x20
.ascii "TOWER OF POWER GAME WORKLOAD"
.org 0x180,0x20
.ascii "GM 00093004-00"
.word 0
.ascii "J"
.org 0x1a0,0x20
.long 0,0x7fff,0xff0000,0xffffff
.ascii "RA"
.byte 0xf8,0x20
.long 0x200001,0x20ffff
.org 0x1f0,0x20
.ifdef PAL
.ascii "E"
.else
.ascii "JU"
.endif
.org 0x200,0x20

.macro reg value
    move.w #\value,CTRL
.endm
.macro length count
    reg 0x9300+(\count&255)
    reg 0x9400+(\count>>8)
.endm
.macro upload source,count,command
    length \count
    reg 0x9500+((\source/2)&255)
    reg 0x9600+((\source/2)>>8)
    reg 0x9700
    move.l #\command,CTRL
.endm

.global reset
reset:
    move.w #0x2700,sr
    move.w #0x100,BUS
    move.w #0x100,0xa11200
1:  btst #0,BUS
    bne.s 1b
    lea sound,a0
    lea ZRAM,a1
    move.w #sound_end-sound-1,d0
2:  move.b (a0)+,(a1)+
    dbra d0,2b
    clr.b ZRAM+0x1000
    move.w #0,0xa11200
    moveq #31,d0
3:  dbra d0,3b
    move.w #0,BUS
    move.w #0x100,0xa11200

    reg 0x8114
    reg 0x8230
    reg 0x8328
    reg 0x8407
    reg 0x8578
    reg 0x8d3f
    reg 0x8f02
    reg 0x9001                   | 64 x 32 cells
.ifdef H32
    reg 0x8c00
.else
    reg 0x8c81
.endif
    reg 0x8a07
    reg 0x9202                   | window occupies the top two rows
    move.l #0xc0000000,CTRL
    lea colors,a0
    moveq #15,d0
3:  move.w (a0)+,DATA
    dbra d0,3b
    move.l #0x40000010,CTRL
    move.w #0,DATA
    move.w #0,DATA
    upload PATTERNS,512,0x40000080
    move.l #0x60000002,CTRL       | window
    moveq #7,d1
    bsr plane
    move.l #0x40000003,CTRL       | A and B have different tile phases
    moveq #1,d1
    bsr plane
    move.l #0x60000003,CTRL
    moveq #3,d1
    bsr plane
    moveq #0,d6
    moveq #0,d5
    clr.l FRAMES
    move.b #0x40,0xa10009
    move.b #0x40,0xa10003
    reg 0x8014
    reg 0x8174
    move.w #0x2000,sr
main_loop:
.ifdef DMA
    | Mask both IRQs around the two-word command and the transfer.
    | Pending raster/frame handlers run between 128-word bursts.
    move.w #0x2700,sr
    upload PATTERNS,128,0x40000081
    bsr dma_done
    move.w #0x2000,sr
.else
    | Small fixed-point motion update between interrupts.
    addi.l #0x018000,d6
    move.l d6,d5
    swap d5
.endif
    bra.s main_loop

plane:
    move.w #2047,d0
1:  move.w d0,d2
    add.w d1,d2
    andi.w #31,d2
    move.w d2,DATA
    dbra d0,1b
    rts

hint:
    | Keep the scroll pair atomic even if VINT arrives during this line.
    move.w #0x2700,sr
    move.l d0,-(sp)
    | Place the port writes inside the scanline even when a DMA burst
    | delayed interrupt acceptance past the previous horizontal blank.
wait_visible:
    move.b 0xc00009,d0
    cmpi.b #0x30,d0
    blo.s wait_visible
    cmpi.b #0x50,d0
    bhi.s wait_visible
    addq.w #1,RASTERS
    move.w RASTERS,d0
    add.w FRAMES,d0
    add.w d5,d0
    move.l #0x7c000003,CTRL
    move.w d0,DATA
    lsr.w #1,d0
    move.w d0,DATA
    andi.w #7,d0
    ori.w #0x9101,d0
    move.w d0,CTRL
    move.l (sp)+,d0
    rte

vint:
    movem.l d0-d3/a0-a1,-(sp)
    addq.w #1,FRAMES
    move.b 0xa10003,PAD
    move.b #0,0xa10003
    nop
    nop
    move.b 0xa10003,PAD+1
    move.b #0x40,0xa10003

    | Animate the SAT by alternating two complete linked lists.
    btst #0,FRAMES+1
    beq.s even_sat
    upload SPRITES,PER_LINE*16,0x70000083
    bra.s sat_done
even_sat:
    upload (SPRITES+0x400),PER_LINE*16,0x70000083
sat_done:
    bsr dma_done
    reg 0x8f01
    length 256
    reg 0x9780
    move.l #0x60000080,CTRL      | fill $2000, then copy 256 bytes to $2400
    move.w #0x5555,d1
    btst #0,FRAMES+1
    beq.s 1f
    not.w d1
1:  move.w d1,DATA
    bsr dma_done
    length 256
    reg 0x9500
    reg 0x9620
    reg 0x97c0
    move.l #0x240000c0,CTRL
    bsr dma_done
    reg 0x8f02
    cmpi.w #8,FRAMES
    bne.s 2f
    bsr self_check
2:  movem.l (sp)+,d0-d3/a0-a1
    rte

dma_done:
    move.w CTRL,d0
    btst #1,d0
    bne.s dma_done
    rts

| Checks use source values. Row ID identifies the first failure.
self_check:
    moveq #1,d3
    move.l #0x30000003,CTRL      | first Y in even SAT
    move.w DATA,d0
    cmpi.w #153,d0
    bne record
    addq.w #1,d3
    move.l #0x20800000,CTRL      | interior fill and copy words
    move.w DATA,d0
    cmp.w d1,d0
    bne record
    addq.w #1,d3
    move.l #0x24800000,CTRL
    move.w DATA,d0
    cmp.w d1,d0
    bne record
    addq.w #1,d3
    tst.w RASTERS
    beq record
    addq.w #1,d3
    move.w #0x100,BUS
1:  btst #0,BUS
    bne.s 1b
    move.b ZRAM+0x1000,d0
    move.w #0,BUS
    cmpi.b #0x53,d0
    bne record
    addq.w #1,d3
    btst #6,PAD                  | TH is driven high, then low, for either pad
    beq record
    btst #6,PAD+1
    bne record
.ifdef DMA
    addq.w #1,d3
    move.l #0x00000001,CTRL      | active-display burst destination $4000
    move.w DATA,d0
    cmpi.w #0x0123,d0
    bne record
.endif
    moveq #0,d3
record:
    lea RESULTS,a0
    moveq #7,d0
1:  clr.l (a0)+
    dbra d0,1b
    move.l #0x544f5052,RESULTS
    move.b #1,RESULTS+4
    move.b 0xa10001,RESULTS+5
    move.l #0x00040001,RESULTS+6
    move.l #0x00200001,RESULTS+10
    move.w d3,RESULTS+16
    beq.s 2f
    move.w #2,RESULTS+28         | E1.7 BAD_STATE
2:  bsr save_results
    rts
.include "save-results.inc"

colors:
.word 0,0x00e,0x0e0,0xe00,0x0ee,0xee0,0xe0e,0xeee
.word 0x444,0x008,0x080,0x800,0x088,0x880,0x808,0x888
sound:
.incbin "game-sound.bin"
sound_end:

.org PATTERNS
.set row,0
.rept 256
    .long (0x01230123^(row*0x010101)) & 0xffffffff
    .set row,row+1
.endr

.macro sat phase
    .set i,0
    .rept PER_LINE*4
        .word 152+\phase+(i/PER_LINE)*48
        .word 0x0700+((i+1)%(PER_LINE*4))  | 2 x 4 cells
        .word 0x8000+((i&3)*8)
        .word 128+\phase+(i%PER_LINE)*16
        .set i,i+1
    .endr
.endm
.org SPRITES
sat 0
.org SPRITES+0x400
sat 1
.org SAMPLES
.set i,0
.rept 256
    .byte (0x53+i*13)&255
    .set i,i+1
.endr
.org 0x8000
