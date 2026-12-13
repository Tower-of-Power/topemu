| SPDX-License-Identifier: MPL-2.0
.equ ROM_ID,    2
.equ TEST_ID,   5
.equ ROW_COUNT, 3
.macro serial
    .ascii "GM 00093002-00"
.endm
.macro title
    .asciz "Z80 BANK WINDOW"
.endm
.include "common.inc"

.equ DONE, 0xff8000              | Z80 $8000 after bank $1ff is selected

probe:
    measure 0,run_z80,prepare_empty
    measure 1,run_z80,prepare_local
    measure 2,run_z80,prepare_bank
    bsr z80_acquire
    rts

prepare_empty:
    lea empty_start,a0
    move.w #empty_end-empty_start,d1
    bra.s prepare
prepare_local:
    lea local_start,a0
    move.w #local_end-local_start,d1
    bra.s prepare
prepare_bank:
    lea bank_start,a0
    move.w #bank_end-bank_start,d1
prepare:
    bsr z80_acquire
    tst.b d0
    beq.s 3f
    lea ZRAM,a1
    subq.w #1,d1
1:
    move.b (a0)+,(a1)+
    dbra d1,1b
    lea ZRAM+0x6000,a1
    moveq #8,d0
2:
    move.b #0,(a1)               | set all nine bits of bank zero
    dbra d0,2b
    move.b #0,DONE
    bra z80_reset_held
3:
    ori.w #BAD_STATE,d2
    rts

run_z80:
    bsr z80_launch
    lea DONE,a0
    move.w #4095,d0
1:
    tst.b (a0)
    dbne d0,1b
    bne.s 2f
    ori.w #BAD_TIMER,d2
2:
    rts

| Z80 byte encodings from crates/top-z80/src/lib.rs. No second assembler needed.
| Identical launch, setup instruction and mailbox protocol for all cases.
.macro z80_program address, reads
    .byte 0xf3                   | DI
    .byte 0x21,\address&0xff,\address>>8  | LD HL,address (Z80 little endian)
    .rept \reads
    .byte 0x7e                   | LD A,(HL)
    .endr
    .byte 0x3e,1                 | LD A,1
    .rept 9
    .byte 0x32,0x00,0x60         | LD ($6000),A
    .endr
    .byte 0x32,0x00,0x80         | LD ($8000),A (completion flag)
    .byte 0x76                   | HALT
.endm

empty_start:
    z80_program 0x0100,0
empty_end:
local_start:
    z80_program 0x0100,128
local_end:
bank_start:
    z80_program 0x8200,128       | cart byte $000200, same address for all reads
bank_end:
.org 0x8000
