; Single-sector boot probe. The OS loads it at $0700 and calls $0706.
; Read sector 2 through the OS SIO vector before taking over ANTIC and POKEY.
.segment "CODE"
    .byte 0, 1
    .word $0700, boot
boot:
    ldx #11
copy_dcb:
    lda dcb,x
    sta $0300,x
    dex
    bpl copy_dcb
    jsr $e459
    lda $0303
    sta $0680
    lda $1000
    sta $0681
    lda $107f
    sta $0682
    sei
    lda #0
    sta $d40e
    sta $d400
    sta $d208
    lda #$28
    sta $d200
    lda #$a8
    sta $d201
    lda #$26
    sta $d016
    lda #$48
    sta $d017
    lda #$02
    sta $d01a
    lda #<display_list
    sta $d402
    lda #>display_list
    sta $d403
    lda #$22
    sta $d400
    lda #$5a
    sta $0683
idle:
    jmp idle

dcb:
    .byte $31, 1, $52, $40
    .word $1000
    .byte 2, 0
    .word 128, 2
display_list:
    .byte $70, $48
    .word $1000
    .repeat 11
        .byte $08
    .endrepeat
    .byte $41
    .word display_list
