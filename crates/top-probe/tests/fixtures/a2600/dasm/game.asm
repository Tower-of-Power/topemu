; TopEmu debugger fixture, DASM dialect. Original source for this repository.
; Two 4 KiB banks (F8 layout). The program is a stub: it only has to give the
; symbol and source importers labels, local labels and a bank boundary.
        processor 6502

VSYNC   = $00
VBLANK  = $01
WSYNC   = $02
COLUBK  = $09
SWCHA   = $0280
FRAME   = $80           ; RIOT RAM

        include "equates.inc"

; ---- bank 0 ----------------------------------------------------------
        seg code
        org  $1000
        rorg $F000
Reset
        sei
        cld
        ldx #$FF
        txs
        lda #0
ClearLoop
        sta 0,x
        dex
        bne ClearLoop
        lda $1FF8       ; hotspot: select bank 0 (idempotent)
MainLoop
        jsr Bank0Sub
        jmp SwitchToBank1
Bank0Sub
        lda #$0E
        sta COLUBK
        sta WSYNC
        inc FRAME
        rts
SwitchToBank1
        lda $1FF9       ; hotspot: select bank 1
        jmp Bank1Entry
        org  $1FFC
        rorg $FFFC
        .word Reset
        .word Reset

; ---- bank 1 ----------------------------------------------------------
        org  $2000
        rorg $F000
Bank1Entry
        ldx #4
.again
        lda Bank1Table,x
        sta COLUBK
        dex
        bpl .again
        lda $1FF8       ; hotspot: back to bank 0
        jmp MainLoop
Bank1Table
        .byte $00,$02,$04,$06,$08
        org  $2FFC
        rorg $FFFC
        .word Bank1Entry
        .word Bank1Entry
