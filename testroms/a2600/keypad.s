; SPDX-License-Identifier: MPL-2.0
SWCHA = $0280
SWACNT = $0281
INPT0 = $08
INPT1 = $09
INPT4 = $0C

.segment "CODE"
reset:
    lda #$F0
    sta SWACNT
    ldx #0
row:
    lda rows,x
    sta SWCHA
    ldy #210
settle:
    dey
    bne settle
    lda #0
    sta $80,x
    lda INPT0
    asl a
    rol $80,x
    lda INPT1
    asl a
    rol $80,x
    lda INPT4
    asl a
    rol $80,x
    inx
    cpx #4
    bne row
done:
    jmp done

rows:
    .byte $EF, $DF, $BF, $7F

.segment "VECTORS"
    .word reset, reset, reset
