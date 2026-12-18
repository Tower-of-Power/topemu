; Exported by TopEmu from the code and data logger.
; 8192 bytes: 80 executed, 21 read or written as data, 8091 unexplored.
; Reassemble with `dasm <file> -f3 -o<image>` for the same bytes.
        processor 6502

VSYNC        = $00
WSYNC        = $02
COLUBK       = $09
TEMP         = $80
FRAME        = $81
POINTER      = $82
SWCHA        = $0280

; ---- bank 0 (image offset $0) ----
        org  $1000
        rorg $F000
Reset
        sei
        cld
        ldx #$FF
        txs
        lda #$00
Clear
        sta VSYNC,x
        dex
        bne Clear
        lda $1FF8
Main
        jsr Draw
        lda.w TEMP
        sta.w WSYNC
        ldy #$03
        ldx.w COLUBK,y
        lda (POINTER,x)
        sta (POINTER),y
        lda Table,y
        bit SWCHA
        bmi Skip
        .byte $87,$80       ; sax $80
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
        lda $1FF9
        jmp Reset
Table
        .byte $00,$02,$04,$06
Same
        ; unexplored
        ds.b 24,$AA
Spare
        ; unexplored
        .byte $11,$22,$33
        ds.b 3995,$FF
        .word Reset
        .word Reset
        .word Reset

; ---- bank 1 (image offset $1000) ----
        org  $2000
        rorg $F000
Bank1Entry
        ldx #$04
Code1_F002
        lda Bank1Table,x
        sta COLUBK
        dex
        bpl Code1_F002
        lda $1FF8
        jmp $F00F
Bank1Table
        .byte $00,$02,$04,$06,$08
        ; unexplored
        ds.b 4069,$FF
        .word Bank1Entry
        .word Bank1Entry
        .word Bank1Entry
