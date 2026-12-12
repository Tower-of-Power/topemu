| SPDX-License-Identifier: MPL-2.0
.equ ROM_ID,    3
.equ TEST_ID,   1
.equ ROW_COUNT, 6
.macro serial
    .ascii "GM 00093003-00"
.endm
.macro title
    .asciz "VDP DISPLAY STATUS"
.endm
.include "common.inc"

.equ FIFO_AND_BLANK, 16
.equ FIFO_AND_ACTIVE, 32

probe:
    measure 0,nop_callback
    measure 1,observe_on,prepare_on
    measure 2,turn_off,prepare_on
    measure 3,turn_on,prepare_on
    measure 4,turn_on_loaded,prepare_loaded
    move.w #0x8104,VDP_CTRL
    measure 5,observe_off
    rts

prepare_on:
    lea VDP_CTRL,a0
    move.w #0x8144,(a0)
    move.w (a0),d0
    andi.w #0x0208,d0             | empty FIFO and bit 3 clear
    cmpi.w #0x0200,d0
    beq.s 1f
    ori.w #BAD_STATE,d2
1:
    rts

prepare_loaded:
    bsr prepare_on
    move.l #0x70000000,(a0)       | VRAM write to unused $3000
    lea VDP_DATA,a1
    rts

observe_on:
    move.w #0x8144,(a0)
    move.w (a0),d0
    btst #3,d0
    beq.s 1f
    ori.w #BAD_STATE,d2
1:
    rts

observe_off:
    move.w VDP_CTRL,d0
    btst #3,d0
    bne.s 1f
    ori.w #BAD_STATE,d2
1:
    rts

turn_off:
    move.w #0x8104,(a0)
    moveq #63,d1
1:
    move.w (a0),d0
    btst #3,d0
    dbne d1,1b
    bne.s 2f
    ori.w #NO_EDGE,d2
2:
    rts

turn_on_loaded:
    moveq #0,d0
    move.w d0,(a1)
    move.w d0,(a1)
    move.w d0,(a1)
    move.w d0,(a1)
turn_on:
    move.w (a6),d3                | same timing origin with and without preload
    move.w #0x8104,(a0)
    move.w #0x8144,(a0)
    move.w (a0),d0
    move.w (a6),d1                | capture before processing FIFO/status flags
    btst #9,d0                    | FIFO still nonempty at first status sample?
    bne.s 1f
    btst #3,d0
    beq.s 5f
    ori.w #AUX_SEEN+FIFO_AND_BLANK,d2
    bra.s 1f
5:
    ori.w #AUX_SEEN+FIFO_AND_ACTIVE,d2
1:
    btst #3,d0
    beq.s 4f
    moveq #62,d1
2:
    move.w (a0),d0
    btst #3,d0
    dbeq d1,2b
    beq.s 3f
    ori.w #NO_EDGE,d2
3:
    move.w (a6),d1
4:
    move.w d1,d0
    bset #END_CAPTURED_BIT,d2
    rts
.org 0x8000
