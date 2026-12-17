; SPDX-License-Identifier: MPL-2.0
.segment "CODE"
reset:
    lda #$5A
    sta $80
    lda $0D80               ; A12 low, A7 high, A9 low, cell zero
    sta $81
    ldx #$90
    txs
    pha
    lda $90                 ; stack $0190 shares the zero-page RAM
    sta $82
    lda $0FE2               ; SWCHB mirror, including A6 and A5
    sta $83
    lda #$A5
    sta $02E3               ; mirrored DDRB
    lda #$00
    sta $029A               ; mirrored port B latch
    lda $0282
    sta $84
    lda $6E                 ; TIA read mirror, operand drives the low bits
    sta $85
    lda $0C                 ; released INPT4 with open bus in D5–D0
    sta $86
    lda table - $0800       ; second view of a byte in the 2 KiB ROM
    sta $87
done:
    jmp done
table:
    .byte $36

.segment "VECTORS"
    .word reset, reset, reset
