; SPDX-License-Identifier: MPL-2.0
.setcpu "6502"

.import __CODE_LOAD__, __CODE_SIZE__

RUNAD = $02E0

.segment "HEADER"
    .word $FFFF, __CODE_LOAD__, __CODE_LOAD__ + __CODE_SIZE__ - 1

.segment "CODE"
entry:
    lda #$A5
    sta $0600
loop:
    jmp loop

.segment "VECTOR"
    .word RUNAD, RUNAD + 1, entry
