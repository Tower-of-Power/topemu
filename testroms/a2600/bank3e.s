; SPDX-License-Identifier: MPL-2.0
; 3E / 3E+ walker. Code lives in the fixed upper half ($F800 for 3E, the
; segment 3 at $FC00 for 3E+, ROM bank 0 at power-on). Build with
; -D SCHEME_3E or -D SCHEME_3EPLUS; the image is a sequence of banks whose
; first byte is the bank number. Results land at $80+.
.ifdef SCHEME_3E
; ROM bank 3 is selected into the low window, then RAM bank 9 is written
; through the write port and read through the read port.
.segment "HIGH"
reset:
    lda #3
    sta $3F                     ; low window <- ROM bank 3
    lda $F000
    sta $80
    lda #1
    sta $3F                     ; low window <- ROM bank 1
    lda $F000
    sta $81
    lda #9
    sta $3E                     ; low window <- RAM bank 9
    lda #$5A
    sta $F400                   ; write port
    lda $F000                   ; read port
    sta $82
    lda #10
    sta $3E                     ; a different RAM bank
    lda #$A5
    sta $F7FF
    lda #9
    sta $3E                     ; back to bank 9: still $5A
    lda $F000
    sta $83
    lda #2
    sta $3F
    lda $F000
    sta $84
done:
    jmp done
.segment "VECTORS"
    .word reset, reset, reset
.endif
.ifdef SCHEME_3EPLUS
.segment "HIGH"
reset:
    lda #(0 << 6 | 5)
    sta $3F                     ; segment 0 <- ROM bank 5
    lda $F000
    sta $80
    lda #(1 << 6 | 6)
    sta $3F                     ; segment 1 <- ROM bank 6
    lda $F400
    sta $81
    lda #(2 << 6 | 4)
    sta $3E                     ; segment 2 <- RAM bank 4
    lda #$5A
    sta $FBFF                   ; write port, high 512 bytes
    lda $F9FF                   ; read port, low 512 bytes, same cell
    sta $82
    lda #(1 << 6 | 4)
    sta $3E                     ; segment 1 <- the same RAM bank
    lda $F5FF
    sta $83
done:
    jmp done
.segment "VECTORS"
    .word reset, reset, reset
.endif
