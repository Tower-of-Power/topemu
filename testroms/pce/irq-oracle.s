; SPDX-License-Identifier: MPL-2.0

.include "mailbox.inc"

.segment "CODE"
reset:
    sei
    cld
    csh
    lda #$F8
    tam #$02
    lda #$FF
    tam #$01
    ldx #$FF
    txs

    ; Start a one-period timer and let it expire during a 256-byte TIN.
    stz $1402
    stz $0C00
    lda #$01
    sta $0C01
    cli
    tin delay_data,$2300,256
    sei

    ; Hold both VDC and timer requests with I set. The low-speed
    ; transfer is long enough to span an entire display frame.
    st0 #$05
    st1 #$08
    st2 #$00
    lda #$01
    sta $0C01
    csl
    tin delay_data,$2301,$2000
    csh
    lda $1403
    sta $2260
    cli
    nop
    nop
    sei

    publish_mailbox result
idle:
    bra idle

timer_handler:
    stz $0C01
    stz $1403
    inc $2261
    rti

vdc_handler:
    pha
    lda a:$0000
    sta $2262
    pla
    rti

delay_data = $E000
result:
    mailbox_payload $45

.segment "VECTORS"
    .word idle, vdc_handler, timer_handler, idle, reset
