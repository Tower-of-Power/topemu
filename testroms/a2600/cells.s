; SPDX-License-Identifier: MPL-2.0
VSYNC = $00
WSYNC = $02
COLUPF = $08
PF2 = $0f

.segment "CODE"
reset:
    lda #$4f
    sta COLUPF
field:
    sta WSYNC
    lda #2
    sta VSYNC
    sta WSYNC
    sta WSYNC
    lda #0
    sta VSYNC               ; cut at h=15
    ldx #0
row:
    sta WSYNC
    lda #0
    sta PF2
    lda #$ff
    .repeat 14
        nop
    .endrepeat
    sta PF2                 ; t=114, visible from x=48, repeated at x=128
    dex
    bne row
    sta WSYNC
    lda #0
    sta PF2
    sta WSYNC
    sta WSYNC
    jmp field

.segment "VECTORS"
    .word reset, reset, reset
