; SPDX-License-Identifier: MPL-2.0
VSYNC = $00
VBLANK = $01
WSYNC = $02
RSYNC = $03

.segment "CODE"
reset:
    lda #$00
    sta WSYNC               ; hold the next opcode fetch to line 1
    lda #$02
    sta VSYNC
    sta VBLANK
    inc WSYNC               ; read, dummy write, real write, then RDY wait
    sta WSYNC               ; second high wrap
    lda #$00
    sta VSYNC               ; qualified mid-line fall
    sta VBLANK
    sta RSYNC               ; shorten the line to a three-clock tail
    lda #$02
    sta VSYNC               ; stuck high, including across successive cuts
done:
    jmp done

.segment "VECTORS"
    .word reset, reset, reset
