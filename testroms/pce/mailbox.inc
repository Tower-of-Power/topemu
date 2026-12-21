; SPDX-License-Identifier: MPL-2.0

.export result_mailbox
result_mailbox = $2200             ; Physical bank $F8, offset $0200

.macro mailbox_payload result
    .byte "TOP", $01, result
.endmacro

.macro publish_mailbox payload
    .local copy

    sei
    cld
    lda #$F8
    tam #$02                       ; Map work RAM through MPR1
    ldx #$FF
    txs

    stz result_mailbox
    ldx #4
copy:
    lda payload,x
    sta result_mailbox,x
    dex
    bpl copy                       ; Publish the leading 'T' last
.endmacro
