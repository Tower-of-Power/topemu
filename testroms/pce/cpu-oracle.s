; SPDX-License-Identifier: MPL-2.0

.include "mailbox.inc"

.segment "CODE"
reset:
    sei
    cld
    csl
    nop
    csh
    nop
    csh
    lda #$F8
    tam #$02
    lda #$FF
    tam #$01
    ldx #$FF
    txs

    ; Select multiple MPRs, then read one, several, and none.
    lda #$37
    tam #$54
    lda #$91
    tam #$08
    tma #$04
    .byte $43,$0C ; TMA with two selected registers
    .byte $43,$00 ; TMA with an empty mask
    tma #$80

    ; Direct page, indirect pointer wrap, and indexed page crossing.
    lda #$FF
    sta $FF
    lda #$22
    sta $00
    ldy #1
    lda #$81
    sta $2300
    cla
    lda ($FF),y
    cla
    lda $22FF,y
    sta $60
    asl $60
    ror a
    bit $60
    tst #$03,$60
    smb2 $60
    bbs2 $60, bit_set
    nop
bit_set:
    rmb2 $60
    bbr2 $60, bit_clear
    nop
bit_clear:
    tsb $60
    trb $60
    phx
    phy
    pha
    pla
    ply
    plx
    jsr subroutine
    bsr subroutine
    bra after_subroutine
subroutine:
    sax
    say
    sxy
    cla
    inc a
    rts
after_subroutine:
    brk
    nop

    ; T mode redirects the next supported ALU operation through DP[X].
    ldx #$60
    lda #$09
    sta $60
    lda #$55
    set
    ora #$80
    set
    and #$0F
    set
    eor #$01
    clc
    sed
    set
    adc #$92
    nop
    set
    lda #$49
    clc
    adc #$51
    sec
    sbc #$01
    cld
    lda #$7F
    clc
    adc #$01
    sec
    set
    sbc #$01
    cmp #$7F

    ; Compare equal addressing forms on RAM and the three I/O targets.
    sta $2261
    sta a:$0000
    sta $0400
    sta $0800
    lda $2261
    lda a:$0000
    lda $0400
    lda $0800
    st0 #$05
    st1 #$00
    st2 #$00
    csl
    lda $0400
    csh

    ; Distinct bytes make every source/destination sequence visible.
    tii pattern,$2280,4
    tdd pattern+3,$2287,4
    tin pattern,$2288,4
    tia pattern,$2289,4
    tai pattern,$228B,4
    tia pattern,$0402,4
    lda #$A5
    sta $0800
    tii $0800,$2290,2

    publish_mailbox result
idle:
    bra idle

software_irq:
    rti

pattern:
    .byte $11,$22,$33,$44
result:
    mailbox_payload $44

.segment "VECTORS"
    .word software_irq, idle, idle, idle, reset
