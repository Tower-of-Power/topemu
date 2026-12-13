| SPDX-License-Identifier: MPL-2.0
| SP at PRG RAM $6000. The Main cart uploads the same bytes in Mode 1.
.include "layout.inc"
.equ SUB_GATE, 0xff8000

    move.w #0x2700,sr
wait_command:
    cmpi.w #STREAM_CMD,SUB_GATE+0x10
    bne.s wait_command
.ifdef TIMER_PAD
    move.b #8,SUB_GATE+0x33
    move.b #1,SUB_GATE+0x31
.endif
.ifndef BLOCKED
wait_word_ram:
    btst #1,SUB_GATE+3
    beq.s wait_word_ram
.endif
    lea stream(pc),a0
    lea SUB_WORD,a1
    moveq #STREAM_WORDS-1,d0
copy_words:
    move.w (a0)+,(a1)+
    dbra d0,copy_words
    move.b #1,SUB_GATE+3            | RET in 2M, before publishing status
    move.w #STREAM_CMD,SUB_GATE+0x20
idle:
    bra.s idle

    .org STREAM_OFFSET
stream:
    .set sample,0x8123
    .rept STREAM_WORDS
    .word sample
    .set sample,sample+257
    .endr
    .even
