; SPDX-License-Identifier: MPL-2.0
; Event viewer fixture (issue #399). One frame: three VSYNC lines, a line that
; holds the VSYNC fall (which ends the field), four more blank lines, ten
; kernel lines and four overscan lines. Every kernel line after the first
; starts with the branch of the loop and then makes the same five chip
; accesses at the same colour clocks:
;
;   cycle  instruction      access              lands on clock
;     0-2  bne kernel
;     3-5  sta COLUBK       TIA write COLUBK    18
;     6-7  nop
;    8-10  sta COLUPF       TIA write COLUPF    33
;   11-14  lda SWCHB        RIOT read SWCHB     45
;   15-18  sta TIM64T       RIOT write TIM64T   57
;   19-20  dex
;   21-23  sta WSYNC        TIA write WSYNC     72
;
; A write lands on the colour clock after its CPU cycle (3 clocks per cycle).
; The line then holds 24 of its 76 cycles and WSYNC holds the other 52.
VSYNC   = $00
VBLANK  = $01
WSYNC   = $02
COLUPF  = $08
COLUBK  = $09
SWCHB   = $0282
TIM64T  = $0296

.segment "CODE"
reset:
    sei
    cld
    ldx #$ff
    txs
frame:
    lda #$02
    sta VSYNC
    sta WSYNC
    sta WSYNC
    sta WSYNC
    lda #$00
    sta VSYNC               ; qualified fall at clock 15: the field ends here
    lda #$02
    sta VBLANK
    ldx #$05
blank:
    sta WSYNC
    dex
    bne blank
    lda #$00
    sta VBLANK              ; the picture starts
    ldx #$0a
kernel:
    sta COLUBK
    nop
    sta COLUPF
    lda SWCHB
    sta TIM64T
    dex
    sta WSYNC
    bne kernel
    lda #$02
    sta VBLANK              ; overscan
    ldx #$04
over:
    sta WSYNC
    dex
    bne over
    jmp frame

.segment "VECTORS"
    .word reset, reset, reset
