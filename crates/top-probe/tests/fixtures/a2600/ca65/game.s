; TopEmu debugger fixture, ca65 dialect. Original source for this repository.
; Two 4 KiB banks (F8 layout); a stub program for the symbol importers.
        .setcpu "6502"
        .include "equates.inc"

VSYNC   = $00
VBLANK  = $01
WSYNC   = $02
COLUBK  = $09
FRAME   = $80

        .segment "CODE0"
Reset:
        sei
        cld
        ldx #$ff
        txs
        lda #0
@clear: sta 0,x
        dex
        bne @clear
MainLoop:
        jsr Bank0Sub
        jmp SwitchToBank1
Bank0Sub:
        lda #$0e
        sta COLUBK
        sta WSYNC
        inc FRAME
        rts
SwitchToBank1:
        lda $1ff9
        jmp Bank1Entry

        .segment "VECTORS0"
        .word Reset, Reset

        .segment "CODE1"
Bank1Entry:
        ldx #4
@again: lda Bank1Table,x
        sta COLUBK
        dex
        bpl @again
        lda $1ff8
        jmp MainLoop
Bank1Table:
        .byte $00, $02, $04, $06, $08

        .segment "VECTORS1"
        .word Bank1Entry, Bank1Entry
