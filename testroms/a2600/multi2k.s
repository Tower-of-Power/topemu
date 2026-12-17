; SPDX-License-Identifier: MPL-2.0
; Multicart slice. Assemble one 2 KiB copy per game with -D GAME=n and
; concatenate. Each run records the game number at $80 and counts passes at
; $81 so a host power cycle shows which slice booted.
.segment "CODE"
reset:
    lda #GAME
    sta $80
    inc $81
done:
    jmp done

.segment "VECTORS"
    .word reset, reset, reset
