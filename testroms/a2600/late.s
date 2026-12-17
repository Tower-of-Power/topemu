; SPDX-License-Identifier: MPL-2.0
VSYNC = $00
WSYNC = $02
COLUPF = $08
RESBL = $14
ENABL = $1f
HMBL = $24
HMOVE = $2a

.segment "CODE"
reset:
    lda #$4e
    sta COLUPF
    lda #0
    sta HMBL
field:
    sta WSYNC
    lda #2
    sta VSYNC
    sta WSYNC
    sta WSYNC
    lda #0
    sta VSYNC               ; cut at h=15
    ldx #128
pair:
    sta WSYNC
    sta RESBL               ; first line, x=2
    lda #2
    sta ENABL
    .repeat 31
        nop
    .endrepeat
    sta HMOVE               ; t=219, first comparison next line h=0
    sta WSYNC               ; t=0, no wait
    dex                     ; second line, x=154
    bne pair
    sta WSYNC
    lda #0
    sta ENABL
    sta WSYNC
    sta WSYNC
    jmp field

.segment "VECTORS"
    .word reset, reset, reset
