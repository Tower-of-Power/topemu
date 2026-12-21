; SPDX-License-Identifier: MPL-2.0
.setcpu "6502"

.segment "CODE"
reset:
    sei
    cld
    ldx #$ff
    txs
    lda #$00
    sta $80
    jmp ($bffe)

trap:
    jmp trap

.segment "VECTORS"
    .word trap, reset, trap
