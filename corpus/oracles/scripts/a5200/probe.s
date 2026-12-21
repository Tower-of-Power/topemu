.setcpu "6502"

.segment "CODE"
entry:
    sei
    cld
    ldx #$ff
    txs
    lda #0
    sta $d40e       ; Disable ANTIC interrupts.
    sta $e80e       ; Disable POKEY interrupts.
    sta $d400
    sta $c01b
    sta $c01d
    sta $e808
    lda #$04
    sta $c01f       ; Enable analog controller power, select port 1.
    lda #$03
    sta $e80f       ; Enable POKEY clocks and key scan.
    lda #$28
    sta $e800
    lda #$a8
    sta $e801       ; Channel 1 pure tone.
    lda #$26
    sta $c01a       ; Background.
    lda #$4c
    sta $c016       ; Playfield 0.
    ldx #39
    lda #$55
fill_line:
    sta $1000,x
    dex
    bpl fill_line
    ldx #display_end-display-1
copy_list:
    lda display,x
    sta $1100,x
    dex
    bpl copy_list
    lda #$00
    sta $d402
    lda #$11
    sta $d403
    lda #$22
    sta $d400
    lda #$a5
    sta $0080       ; Cartridge reached its test loop.
sample:
    lda $d40b
    bne sample
    sta $e80b       ; Start one pot conversion per frame.
wait_line:
    lda $d40b
    beq wait_line
    jmp sample

display:
    .byte $70, $4e, $00, $10, $41, $00, $11
display_end:

.segment "FOOTER"
    .byte $ff
    .addr entry
