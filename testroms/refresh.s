| SPDX-License-Identifier: MPL-2.0
.equ ROM_ID,    1
.equ TEST_ID,   5
.equ ROW_COUNT, 4
.macro serial
    .ascii "GM 00093001-00"
.endm
.macro title
    .asciz "68000 REFRESH"
.endm
.include "common.inc"

probe:
    lea ram_bodies,a0
    lea RAM_CODE,a1
    move.w #(ram_bodies_end-ram_bodies)/2-1,d0
1:
    move.w (a0)+,(a1)+
    dbra d0,1b
    clr.w WORK_WORD
    measure 0,RAM_CODE
    measure 1,RAM_CODE+(no_data-ram_bodies)
    measure 2,RAM_CODE+(reads-ram_bodies),select_rom
    measure 3,RAM_CODE+(reads-ram_bodies),select_ram
    rts

select_rom:
    lea rom_word,a0
    rts

select_ram:
    lea WORK_WORD,a0
    rts

| Position-independent bodies. Instruction fetches are always from work RAM.
ram_bodies:
    rts
no_data:
    .rept 256
    lsl.w #1,d0                  | 8 CPU clocks, one prefetch, no data read
    .endr
    rts
reads:
    .rept 256
    move.w (a0),d0               | 8 CPU clocks before waits, one prefetch and read
    .endr
    rts
ram_bodies_end:
rom_word:
    .word 0
.org 0x8000
