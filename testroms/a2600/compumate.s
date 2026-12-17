; SPDX-License-Identifier: MPL-2.0
; CompuMate keyboard on both jacks. SWCHA D5 resets the column counter and a
; rising edge on D6 advances it (the I/O side of CM; no cartridge banking).
; $A0-$A3: INPT0..INPT3 bit 7 (Function, idle, idle, Shift), read once.
; $80-$89: SWCHA & $0C for columns 0-9 (D2 = row 1, D3 = row 3).
; $90-$99: INPT4 bit 7 (row 0, $80) and INPT5 bit 7 (row 2, $40) per column.
SWCHA = $0280
SWACNT = $0281
INPT0 = $08
INPT4 = $0C

.segment "CODE"
reset:
    lda #$70
    sta SWACNT
    lda #$20
    sta SWCHA
    lda #$00
    sta SWCHA
    ldy #210
settle:
    dey
    bne settle
    ldx #0
analog:
    lda INPT0,x
    and #$80
    sta $A0,x
    inx
    cpx #4
    bne analog
    ldx #0
column:
    lda SWCHA
    and #$0C
    sta $80,x
    lda INPT4
    and #$80
    sta $90,x
    lda INPT4+1
    and #$80
    lsr a
    ora $90,x
    sta $90,x
    lda #$40
    sta SWCHA
    lda #$00
    sta SWCHA
    inx
    cpx #10
    bne column
done:
    jmp done

.segment "VECTORS"
    .word reset, reset, reset
