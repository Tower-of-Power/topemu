; SPDX-License-Identifier: MPL-2.0
; Guest-fault detector fixtures (issue #409). One source, one image per rule,
; chosen with `-D FAULT=n` (see the Makefile):
;
;    0  The idioms that must never report: the clearing loop with TXS and PHA,
;       BIT and LDA on a TIA input read for bit 7 only, the TXS and PHP write
;       to the TIA, HMOVE then HMxx a line later, and a timer wait on INTIM.
;       A steady 262-line field with a three-line VSYNC.
;    1  A steady field of 263 lines.
;    2  A VSYNC pulse of two lines.
;    3  LDA CXM0P then BEQ: the zero flag depends on the undriven bits.
;    4  LDA $80 before anything wrote RAM.
;    5  LDA $FFF8,X on an F8 cartridge: an indexed bank switch.
;    6  A KIL opcode.
;    7  Three pushes from $82: the third takes the stack pointer to $7F.
;    8  INTIM read in the cycle where the counter wraps.
;    9  HMP0 written five cycles after HMOVE.
;   10  A NOP at $FFF7 whose dummy read is the F8 hotspot at $FFF8.
;   11  A JSR from $80: its first push takes the stack pointer to $7F.
;
; Variants 5 and 10 are 8 KiB: two copies of the same 4 KiB bank.
.ifndef FAULT
FAULT = 0
.endif

VSYNC   = $00
VBLANK  = $01
WSYNC   = $02
HMP0    = $20
HMOVE   = $2a
HMCLR   = $2b
CXM0P   = $00
INPT4   = $0c
INTIM   = $0284
TIM1T   = $0294
TIM64T  = $0296

; Lines of each part of the field. The frame always adds up to 262, or to 263
; for variant 1.
VLINES  .set 3
BLINES  .set 37
OLINES  .set 30
EXTRA   .set 0
.if FAULT = 0
EXTRA   .set 5
.endif
.if FAULT = 1
OLINES  .set 31
.endif
.if FAULT = 2
VLINES  .set 2
BLINES  .set 38
.endif
.if FAULT = 3
EXTRA   .set 1
.endif
.if FAULT = 9
EXTRA   .set 2
.endif
KLINES  = 192 - EXTRA

.segment "CODE"
reset:
.if FAULT = 0 || FAULT = 1 || FAULT = 2 || FAULT = 3 || FAULT = 9
    ; The clearing loop of every kernel: X counts down, TXS sets the stack
    ; pointer from it, and PHA clears the byte at $0100+X. It runs the stack
    ; through $80, and it writes the TIA through its mirror at $0100 to $017F.
    sei
    cld
    ldx #0
    txa
    tay
@clear:
    dex
    txs
    pha
    bne @clear
.else
    sei
    cld
    ldx #$ff
    txs
.endif

.if FAULT = 4
    lda $80
.endif

.if FAULT = 5
    ldx #0
    lda $fff8,x
.endif

.if FAULT = 6
    .byte $02
.endif

.if FAULT = 7
    ldx #$82
    txs
    pha
    pha
    pha
@hold:
    jmp @hold
.endif

.if FAULT = 11
    ; Two nested calls from $82. The first leaves the pointer at $80 and ends
    ; the TXS exemption, the second one pushes at $0180 and $017F. $017F is the
    ; TIA mirror, so the low return byte is lost: inner holds instead of
    ; returning through it (a return would run garbage and trip the JAM rule).
    ldx #$82
    txs
    jsr outer
@hold:
    jmp @hold
outer:
    jsr inner
    rts
inner:
    jmp inner
.endif

.if FAULT = 8
    lda #13
    sta TIM1T
    nop
    nop
    nop
    nop
    nop
    lda INTIM
@stay:
    jmp @stay
.endif

.if FAULT = 10
    jmp hot
back:
.endif

frame:
    lda #2
    sta VSYNC
    ldx #VLINES
@vsync:
    sta WSYNC
    dex
    bne @vsync
    lda #0
    sta VSYNC
    ldx #BLINES
@blank:
    sta WSYNC
    dex
    bne @blank

.if FAULT = 0
    ; Bit 7 of an input is driven. BIT, LDA then BPL, and AND with the driven
    ; mask all read it and nothing else.
    lda #0
    bit INPT4
    bmi @a
@a: lda INPT4
    bpl @b
@b: lda INPT4
    and #$80
    beq @c
@c: lda CXM0P
    and #$c0
    bne @d
@d: lda #0
    sta WSYNC
    ; The TIA written through the stack page: TXS to $1D, PHP, then back.
    ldx #$1d
    txs
    php
    ldx #$ff
    txs
    lda #0
    sta WSYNC
    ; HMOVE, then a motion value a whole line later.
    sta HMOVE
    sta HMCLR
    sta WSYNC
    lda #$10
    sta HMP0
    lda #0
    sta WSYNC
    ; A subroutine and its return, then the timer.
    jsr sub
    sta WSYNC
.endif

.if FAULT = 3
    lda CXM0P
    beq @same
@same:
    lda #0
    sta WSYNC
.endif

.if FAULT = 9
    sta WSYNC
    lda #0
    sta HMOVE
    lda #$10
    sta HMP0
    lda #0
    sta WSYNC
.endif

    ldx #KLINES
@kernel:
    sta WSYNC
    dex
    bne @kernel

    lda #2
    sta VBLANK
.if FAULT = 0
    ; Overscan from the timer: 34 x 64 cycles end in line 28, and two
    ; WSYNC strobes complete the 30 lines.
    lda #34
    sta TIM64T
@wait:
    lda INTIM
    bne @wait
    sta WSYNC
    sta WSYNC
.else
    ldx #OLINES
@over:
    sta WSYNC
    dex
    bne @over
.endif
    lda #0
    sta VBLANK
    jmp frame

.if FAULT = 0
sub:
    lda #1
    pha
    pla
    rts
.endif

.if FAULT = 10
.segment "HOT"
hot:
    nop
    nop
    .byte $4c
.endif

.segment "VECTORS"
.if FAULT = 10
    .word back, reset, reset
.else
    .word reset, reset, reset
.endif
