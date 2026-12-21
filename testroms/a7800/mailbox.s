; SPDX-License-Identifier: MPL-2.0
; Atari 7800 cartridge template: 16 KiB at $C000. It locks the console into
; 7800 mode, publishes a mailbox at $1800 and shows a solid green screen.
; Register and footer facts: crates/top-core/src/a7800/board.rs.

INPTCTRL = $01
BACKGRND = $20
CTRL     = $3C
MAILBOX  = $1800

.segment "CODE"

reset:
        sei
        cld                     ; the BIOS hands off in decimal mode
        lda #$17                ; lock, MARIA on, BIOS off
        sta INPTCTRL
        ldx #$FF
        txs
        lda #$60                ; MARIA DMA off
        sta CTRL
        lda #$C8                ; green
        sta BACKGRND

        lda #$01
        sta MAILBOX+4           ; schema version
        lda #'O'
        sta MAILBOX+1
        lda #'P'
        sta MAILBOX+2
        lda #'S'
        sta MAILBOX+3
        lda #'T'                ; written last: the mailbox is complete
        sta MAILBOX
forever:
        jmp forever

interrupt:
        rti

; $FF80-$FFF7 is the signature, left zero for tools/a7800_sign.py.
.segment "SIGNATURE"
        .res 120, 0

.segment "FOOTER"
        .byte $FF               ; $FFF8
        .byte $C7               ; $FFF9: covered from page $C0, logo on
        .word interrupt         ; NMI
        .word reset             ; RESET
        .word interrupt         ; IRQ
