; SPDX-License-Identifier: MPL-2.0
; 4A50 walker. The low 64 KiB holds page p filled with p, the high 64 KiB page
; p filled with 255 - p, except the fixed last page, which holds the code.
; Bank switches are console reads at $6xxx so that the operand high byte,
; the cycle before the access, has D7-D5 = 011.
.segment "LO"
.repeat 256, I
    .res 256, I
.endrepeat

.segment "HI"
.repeat 255, I
    .res 256, 255 - I
.endrepeat

.segment "FIXED"
reset:
    lda $F000                   ; low slice 0 of L, page 0
    sta $80
    lda $F800                   ; middle H page 0
    sta $81
    lda $6E03                   ; low slice 3 of L: pages 24..31
    lda $F000
    sta $82                     ; 24
    lda $6C05                   ; high page 5 of H
    lda $FE00
    sta $83                     ; 250
    lda $6F02                   ; middle slice 2 of H: page 16
    lda $F800
    sta $84                     ; 239
    lda $6E43                   ; low RAM slice 3
    lda #$97
    sta $F005
    lda $F005
    sta $85                     ; 97
    lda $6D05                   ; high RAM page 5
    lda #$31
    sta $FE10
    lda $FE10
    sta $86                     ; 31
    lda $6E00                   ; low slice 0 of L again
    lda $F000
    sta $87                     ; 0
    lda $6E43                   ; the low RAM slice kept its data
    lda $F005
    sta $88                     ; 97
done:
    jmp done
    .res $FA - (* - reset), $EA
    .word reset, reset, reset
