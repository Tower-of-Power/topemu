; SPDX-License-Identifier: MPL-2.0
; Unsigned, project-authored MARIA timing witness. The board test uses a
; synthetic 7800-mode slot; the timing program has no firmware dependencies.

BACKGRND = $20
P0C1     = $21
P0C2     = $22
P0C3     = $23
WSYNC    = $24
DPPH     = $2C
DPPL     = $30
CHARBASE = $34
CTRL     = $3C
MARKER   = $40
DLL      = $1800
DL       = $1840

.segment "CODE"
reset:
        sei
        cld
        ldx #$FF
        txs
        lda #0
        sta MARKER
        lda #$60
        sta CTRL
        lda #$36
        sta BACKGRND
        lda #$C6
        sta P0C1
        lda #$58
        sta P0C2
        lda #$96
        sta P0C3
        ldx #(lists_end-lists-1)
copy:
        lda lists,x
        sta DLL,x
        dex
        bpl copy
        lda #>DLL
        sta DPPH
        lda #<DLL
        sta DPPL
        lda #$D0
        sta CHARBASE
        lda #$40
        sta CTRL
loop:
        jmp loop

nmi:
        pha
        txa
        pha
        inc MARKER
        ; DLI marks the incoming zone at the end of the prior pass.
        ; Start the next line, then change live DAC inputs in its active part.
        sta WSYNC
        ldx #15
delay:
        dex
        bne delay
        lda #$46
        sta BACKGRND
        lda #$C8
        sta P0C1
        lda #$C0
        sta CTRL
        pla
        tax
        pla
        rti

irq:
        rti

lists:
        .byte $47, >DL, <DL
        .byte $C7, >DL, <DL
        .byte $0F, >(DL+$10), <(DL+$10)
.repeat 14
        .byte $0F, >(DL+$10), <(DL+$10)
.endrepeat
        .res $40-(*-lists), 0

        ; H16 suppresses the two bytes above $D000.
        .byte $FF, $3D, $CF, 0
        ; The map reads remain visible even as both patterns are in holes.
        .byte <map, $60, >map, $3E, 16
        .byte 0, 0
        .res $50-(*-lists), 0

        ; Twenty header bytes, 125 admitted graphics reads and a cutoff.
.repeat 5, I
        .byte <pattern, $21, >pattern, I*28
.endrepeat
        .byte 0, 0
lists_end:

map:    .byte $11, $22

.segment "WITNESS"
        .byte $55              ; $CFFF, the last non-hole before $D000

.segment "PATTERN"
pattern:
        .res $1000, $55

.segment "SIGNATURE"
        .res 120, 0

.segment "FOOTER"
        .byte $FF, $C7
        .word nmi, reset, irq
