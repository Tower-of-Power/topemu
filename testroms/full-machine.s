| SPDX-License-Identifier: MPL-2.0
| Synthetic cartridge used by the machine cut/AV gate and md-bench.
.equ CTRL, 0xc00004
.equ DATA, 0xc00000
.equ PSG,  0xc00011
.equ BUS,  0xa11100
.equ RST,  0xa11200
.equ ZRAM, 0xa00000

.org 0
.long 0x00fffff0, reset
.org 30*4
.long vint
.org 0x100
.ascii "SEGA GENESIS    "
.org 0x200

.macro ctrl value
    move.w #\value,CTRL
.endm

.macro command first,last
    ctrl \first
    ctrl \last
.endm

.global reset
reset:
    move.w #0x2700,sr
    move.w #0x0100,BUS
    move.w #0x0100,RST
1:  btst #0,BUS
    bne.s 1b
    lea z80_start,a0
    lea ZRAM,a1
    move.w #z80_end-z80_start-1,d0
2:  move.b (a0)+,(a1)+
    dbra d0,2b
    move.w #0,BUS

    ctrl 0x8114                  | mode 5, DMA, display off
    ctrl 0x8230                  | plane A at $C000
    ctrl 0x8407                  | plane B at $E000
    ctrl 0x8578                  | sprite table at $F000
    ctrl 0x8d3f                  | H scroll at $FC00
    ctrl 0x8f02                  | word increment
    ctrl 0x9000                  | 32 by 32 tile maps
    ctrl 0x8c81                  | H40 EDCLK

    command 0xc000,0
    move.w #0x0000,DATA
    move.w #0x000e,DATA
    move.w #0x00e0,DATA
    move.w #0x0e00,DATA

    ctrl 0x9320                  | 32 words from cart to VRAM
    ctrl 0x9400
    ctrl 0x9500+((patterns/2)&255)
    ctrl 0x9600+((patterns/2)>>8)
    ctrl 0x9700
    command 0x4000,0x0080

    | The source bus may release with destination words still queued.
    | This read waits for commit and read-ahead.
    command 0,0
    move.w DATA,d0
    move.w d0,0xff0000

    command 0x4000,3             | fill plane A with tile 0
    move.w #1023,d0
3:  move.w #0,DATA
    dbra d0,3b
    command 0x6000,3             | plane B tile 0 as well
    move.w #1023,d0
4:  move.w #0,DATA
    dbra d0,4b
    command 0x7000,3             | sprite uses tile 1 at (64,48)
    move.w #176,DATA
    move.w #0,DATA
    move.w #0x8001,DATA
    move.w #192,DATA
    command 0x7c00,3
    move.w #0,DATA
    move.w #0,DATA

    move.b #0x86,PSG             | tone 0, period 166
    move.b #0x0a,PSG
    move.b #0x92,PSG
    ctrl 0x8174                  | mode 5, DMA and VINT enabled, display on
    move.w #0x1234,0xff0002
    stop #0x2000                 | first VINT wakes a dormant 68000
.ifdef ORDINARY
    lea ram_loop,a0
    lea 0xff0100,a1
    moveq #(ram_loop_end-ram_loop)/2-1,d0
5:  move.w (a0)+,(a1)+
    dbra d0,5b
    jmp 0xff0100

ram_loop:
    addq.w #1,0xff0006
    bra.s ram_loop
ram_loop_end:

vint:
    move.w d0,-(sp)
    command 0x7c00,3
    move.w 0xff0006,d0
    andi.w #31,d0
    move.w d0,DATA
    move.w (sp)+,d0
    rte
.else
    moveq #0,d0
5:  command 0x7c00,3             | update plane A H-scroll while drawing
    move.w d0,DATA
    addq.w #1,d0
    andi.w #31,d0
    bra.s 5b

vint:
    move.w #0x5678,0xff0004
    rte
.endif

| The source address is fixed so the immediate DMA register bytes are
| absolute constants for both the assembler and the double-word command.
.equ patterns,0x800
.org patterns
.rept 8
.word 0x1100,0x2210
.endr
.rept 8
.word 0x3333,0x3333
.endr

.macro fm reg,value
    .byte 0x3e,\reg,0x32,0x00,0x40
    .rept 4
    .byte 0                     | allow both host strobes to rearm
    .endr
    .byte 0x3e,\value,0x32,0x01,0x40
    .rept 40
    .byte 0
    .endr
.endm

z80_start:
    .byte 0xc3,(z80_init-z80_start)&255,(z80_init-z80_start)>>8
    .space 0x38-3
    .byte 0x3e,0xa5,0x32,0x00,0x10,0xed,0x4d | IRQ: LD ($1000),$A5 / RETI
z80_init:
    .byte 0xf3,0x31,0xf0,0x1f,0xed,0x56 | DI / LD SP,$1FF0 / IM 1
    fm 0x30,0x01
    fm 0x40,0x08
    fm 0x50,0x1f
    fm 0x80,0x0f
    fm 0xa4,0x22
    fm 0xa0,0x69
    fm 0xb0,0x07
    fm 0xb4,0x80
    fm 0x28,0x10
.ifdef ORDINARY
    .byte 0xfb,0x21,0x01,0x10   | EI / LD HL,$1001
z80_loop:
    .byte 0x34,0x20,0xfd        | INC (HL) / JR NZ,z80_loop
    .byte 0x3a,0x00,0x40        | read YM status on wraparound
    .byte 0xc3,(z80_loop-z80_start)&255,(z80_loop-z80_start)>>8
.else
    .byte 0xfb                  | EI
z80_loop:
    .byte 0x3a,0x00,0x40        | repeatedly read YM busy/status
    .byte 0xc3,(z80_loop-z80_start)&255,(z80_loop-z80_start)>>8
.endif
z80_end:
