; SPDX-License-Identifier: MPL-2.0
; Tier-2 4 KiB bank walker. Assemble one copy per bank with -D BANKID=n; the
; Makefile concatenates the copies. Every bank holds the same code, so the
; fetch after a hotspot access continues in the newly selected bank. Each step
; stores the identity byte of the bank it runs in at $80+n, then selects the
; next bank. A scheme is chosen with -D SCHEME_xx.
.ifdef SCHEME_EF
HOT = $FFE0
.endif
.ifdef SCHEME_DF
HOT = $FFC0
.endif
.ifdef SCHEME_BF
HOT = $FF80
.endif

.macro HOP target
.if .defined(HOT)
    lda HOT + target
.elseif .defined(SCHEME_F0)
    lda $FFF0                   ; every access advances one bank
.elseif .defined(SCHEME_SB)
    lda $0800 + target
.elseif .defined(SCHEME_X07)
    lda $080D + (target * 16)
.elseif .defined(SCHEME_MDM)
    lda $0800 + target
.elseif .defined(SCHEME_FC)
    lda #(target & 3)
    sta $FFF8
    lda #(target / 4)
    sta $FFF9
    lda $FFFC                   ; commit
.endif
.endmacro

.segment "CODE"
reset:
    lda idbyte
    sta $80
    HOP T1
    lda idbyte
    sta $81
    HOP T2
    lda idbyte
    sta $82
    HOP T3
    lda idbyte
    sta $83
.ifdef SCHEME_MDM
    lda $0880 + T1              ; selects bank T1 and locks the selector
    lda idbyte
    sta $84
    lda $0800 + T3              ; ignored while locked
    lda idbyte
    sta $85
.endif
done:
    jmp done
idbyte:
    .byte BANKID

.segment "VECTORS"
    .word reset, reset, reset
