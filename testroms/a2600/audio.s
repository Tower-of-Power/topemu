; SPDX-License-Identifier: MPL-2.0
; Both TIA audio channels on a line-locked kernel. Channel 0 runs the
; divide-by-two waveform and changes its divider every line. A mid-line
; AUDV write toggles its volume between $00 and $0F. Channel 1 runs the
; joined poly9 waveform and ramps its volume from the line count.
WSYNC = $02
AUDC0 = $15
AUDC1 = $16
AUDF0 = $17
AUDF1 = $18
AUDV0 = $19
AUDV1 = $1A

.segment "CODE"
reset:
    lda #$04
    sta AUDC0               ; divide by two
    lda #$08
    sta AUDC1               ; joined poly9
    lda #$01
    sta AUDF1
    lda #$0F
    sta AUDV0
    ldx #$00
    ldy #$00
    sta WSYNC               ; start the kernel on line 1
line:
    sta WSYNC
    inx
    stx AUDF0               ; new divider at the start of each line
    stx AUDV1               ; volume ramp, low nibble
    .repeat 22
    nop
    .endrepeat
    sty AUDV0               ; mid-line volume write
    tya
    eor #$0F
    tay
    jmp line

.segment "VECTORS"
    .word reset, reset, reset
