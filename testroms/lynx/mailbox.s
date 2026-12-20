; SPDX-License-Identifier: MPL-2.0
        .setcpu "65SC02"

mailbox = $80

        .ifdef CART
        .import __BANK0BLOCKSIZE__, __PAYLOAD_LOAD__

        .segment "EXEHDR"
        .byte   "LYNX"
        .word   __BANK0BLOCKSIZE__, 0, 1
cart_name:
        .byte   "TopEmu mailbox"
        .res    32 - (* - cart_name), 0
maker:
        .byte   "TopEmu"
        .res    16 - (* - maker), 0
        .byte   0                       ; Default orientation.
        .res    5, 0

        .segment "DIRECTORY"
        .assert __PAYLOAD_LOAD__ + payload_end - entry <= __BANK0BLOCKSIZE__, lderror, "Payload must fit in the first block"
        .byte   0                       ; Block number.
        .word   __PAYLOAD_LOAD__         ; Offset within block 0.
        .byte   $88                     ; Executable entry.
        .word   entry, payload_end - entry
        .else
        .segment "BLLHDR"
header:
        .word   $0880
        .dbyt   entry
        .dbyt   header_end - header + payload_end - entry
        .byte   "BS93"
header_end:
        .endif

        .segment "PAYLOAD"
entry:
        sei
        cld
        stz     mailbox                 ; Clear any prior completion marker.
        lda     #'O'
        sta     mailbox+1
        lda     #'P'
        sta     mailbox+2
        lda     #1
        sta     mailbox+3               ; Mailbox version.
        clc
        lda     #$17
        adc     #$2B
        sta     mailbox+4               ; Binary arithmetic result.
        lda     #'T'
        sta     mailbox                 ; Publish the marker last.
@park:  bra     @park
payload_end:
