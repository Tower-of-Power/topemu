; SPDX-License-Identifier: MPL-2.0
.setcpu "6502"

.segment "CODE"
entry:
    lda #$a5
    sta $80
done:
    jmp done

.segment "TRAILER"
    .byte $00 ; NTSC
    .byte $34,$2f,$30,$25,$2d,$35,$00,$34,$25,$33,$34 ; TOPEMU TEST
    .res 9, $00
    .byte $12,$16 ; year digits 2 and 6
    .word entry
