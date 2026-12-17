; SPDX-License-Identifier: MPL-2.0
SWCHA = $0280
WSYNC = $02

.segment "CODE"
reset:
    ldx #0
sample:
    sta WSYNC
    lda SWCHA
    and #$30
    sta $80,x
    inx
    cpx #5
    bne sample
done:
    jmp done

.segment "VECTORS"
    .word reset, reset, reset
