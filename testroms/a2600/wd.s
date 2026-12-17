; SPDX-License-Identifier: MPL-2.0
; WD layout walker. The code sits in ROM bank 3, which holds window 3 in
; layouts 0, 1 and 3. Window 1 ($F400) and window 2 ($F800) show the other
; banks, whose first byte is their number. Results land at $80+.
.segment "CODE"
reset:
    lda $F400                   ; layout 0: bank 0
    sta $80
    lda $F800                   ; layout 0: bank 1
    sta $81
    lda #$5A
    sta $F040                   ; RAM write port, over window 0
    lda $F000                   ; RAM read port
    sta $82
    lda $31                     ; hotspot read: layout 1 after three cycles
    nop
    nop
    nop
    lda $F400                   ; layout 1: bank 1
    sta $83
    lda $F800                   ; layout 1: bank 2
    sta $84
    lda $33                     ; layout 3
    nop
    nop
    nop
    lda $F400                   ; layout 3: bank 4
    sta $85
    lda $F000                   ; RAM again, whatever the layout
    sta $86
    lda $F080                   ; layout 3: window 0 is bank 7 (first byte past the RAM)
    sta $87
done:
    jmp done

.segment "VECTORS"
    .word reset, reset, reset
