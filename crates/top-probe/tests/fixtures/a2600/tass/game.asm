; TopEmu debugger fixture, 64tass dialect. Original source for this repository.
; Two 4 KiB banks (F8 layout); a stub program for the symbol importers.
        .cpu "6502"
        .include "equates.inc"

VSYNC   = $00
VBLANK  = $01
WSYNC   = $02
COLUBK  = $09
FRAME   = $80

; ---- bank 0 ----
        * = $1000
        .logical $F000
Reset
        sei
        cld
        ldx #$ff
        txs
        lda #0
_clear  sta 0,x
        dex
        bne _clear
MainLoop
        jsr Bank0Sub
        jmp SwitchToBank1
Bank0Sub
        lda #$0e
        sta COLUBK
        sta WSYNC
        inc FRAME
        rts
SwitchToBank1
        lda $1ff9
        jmp Bank1Entry
        .here
        * = $1ffc
        .logical $fffc
        .word Reset, Reset
        .here

; ---- bank 1 ----
        * = $2000
        .logical $F000
Bank1Entry
        ldx #4
_again  lda Bank1Table,x
        sta COLUBK
        dex
        bpl _again
        lda $1ff8
        jmp MainLoop
Bank1Table
        .byte $00, $02, $04, $06, $08
        .here
        * = $2ffc
        .logical $fffc
        .word Bank1Entry, Bank1Entry
        .here
