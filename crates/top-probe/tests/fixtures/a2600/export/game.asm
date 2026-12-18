; TopEmu disassembly export fixture, DASM dialect. Original source for this
; repository. Two 4 KiB banks laid out like an F8 cartridge. The program is a
; stub that no console runs: it only has to hold the constructs the exporter
; must keep byte for byte (zero-page names, forced absolute forms, an
; undocumented encoding, indirect jumps, bank-switch hotspots, vectors).
        processor 6502

VSYNC   = $00
WSYNC   = $02
COLUBK  = $09
SWCHA   = $0280
TEMP    = $80
FRAME   = $81
POINTER = $82           ; two bytes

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
Clear
        sta 0,x
        dex
        bne Clear
        lda $1FF8       ; hotspot: select bank 0
Main
        jsr Draw
        lda.w TEMP      ; the absolute form of a zero-page address
        sta.w WSYNC
        ldy #3
        ldx.w COLUBK,y
        lda (POINTER,x)
        sta (POINTER),y
        lda Table,y
        bit SWCHA
        bmi Skip
        .byte $87,TEMP  ; SAX TEMP, an undocumented encoding
Skip
        jmp (POINTER)
Draw
        lda #$0E
        sta COLUBK
        sta WSYNC
        inc FRAME
        asl
        rol TEMP
        rts
Switch
        lda $1FF9       ; hotspot: select bank 1
        jmp Bank1Entry
Table
        .byte $00,$02,$04,$06
Same
        ds.b 24,$AA
Spare
        .byte $11,$22,$33
        org  $1FFA
        rorg $FFFA
        .word Reset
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
        jmp Main
Bank1Table
        .byte $00,$02,$04,$06,$08
        org  $2FFA
        rorg $FFFA
        .word Bank1Entry
        .word Bank1Entry
        .word Bank1Entry
