; SPDX-License-Identifier: MPL-2.0
SWCHA = $0280
SWACNT = $0281
SDA = $04
SCL = $08
SHIFT = $88
ACK = $89

.macro lines value
    lda #value
    sta SWCHA
.endmacro

.macro send value
    lda #value
    jsr tx
    bcc :+
    jmp fail
:
.endmacro

.segment "CODE"
reset:
    ldx #$FF
    txs
    lines SDA|SCL
    lda #SDA|SCL
    sta SWACNT

    jsr start
    send $A0
    lda ACK
    sta $80                 ; ACK low before and during ninth high, high after
    send 0
    send $3D
    send $A5
    jsr stop
    jsr ready

    jsr start
    send $A0
    send 0
    send $3F
    send $81
    send $3C               ; wraps to $0000
    send $7E               ; next byte at $0001
    jsr stop
    jsr ready

    jsr start
    send $A0
    send 0
    send $3D
    jsr start
    send $A1
    jsr rx_ack
    sta $81                 ; $003D
    jsr rx_ack
    sta $82                 ; $003E erased
    jsr rx
    sta $83                 ; $003F
    jsr stop

    jsr start
    send $A0
    send 0
    send 0
    jsr start
    send $A1
    jsr rx_ack
    sta $84                 ; $0000
    jsr rx
    sta $85                 ; $0001
    jsr stop
    lda #$42
    sta $86
done:
    jmp done
fail:
    lda #$FF
    sta $86
    jmp done

start:
    lines SDA
    lines SDA|SCL
    lines SCL
    lines 0
    rts
stop:
    lines 0
    lines SCL
    lines SDA|SCL
    rts

ready:
    lda #0
    sta $87
poll:
    jsr start
    lda #$A0
    jsr tx
    php
    jsr stop
    plp
    bcc ready_done
    inc $87
    bne poll
    jmp fail
ready_done:
    rts

tx:
    sta SHIFT
    ldx #8
bit_out:
    asl SHIFT
    lda #0
    bcc :+
    lda #SDA
:
    sta SWCHA
    ora #SCL
    sta SWCHA
    and #SDA
    sta SWCHA
    dex
    bne bit_out
    lines SDA
    lda SWCHA
    and #SDA
    sta ACK
    lines SDA|SCL
    lda SWCHA
    and #SDA
    asl a
    ora ACK
    sta ACK
    lines SDA
    lda SWCHA
    and #SDA
    asl a
    asl a
    ora ACK
    sta ACK
    lsr a
    lsr a
    lsr a
    lsr a                  ; carry = high SDA during ninth clock
    rts

rx_ack:
    ldy #0
    beq rx_bits
rx:
    ldy #SDA                ; NAK the last byte
rx_bits:
    ldx #8
bit_in:
    lines SDA|SCL
    lda SWCHA
    and #SDA
    cmp #SDA
    rol SHIFT
    lines SDA
    dex
    bne bit_in
    sty SWCHA
    tya
    ora #SCL
    sta SWCHA
    sty SWCHA
    lines SDA               ; release while SCL remains low
    lda SHIFT
    rts

.segment "VECTORS"
    .word reset, reset, reset
