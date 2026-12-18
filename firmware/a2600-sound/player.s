; SPDX-License-Identifier: 0BSD
; TopSound player for the Atari 2600 TIA.
;
; One field is one video frame with a fixed number of scanlines. Six
; consecutive scanlines each write one audio register, so every write lands
; at the same colour clock of its line (see README.md). The stream is read
; from cartridge ROM, 4 KiB at $F000, with the F8, F6 or F4 bank hot spots.
;
; Stream records, one per field:
;   $00..$06   n register writes follow as (index, value) pairs. The index is
;              the offset from AUDC0 ($15): AUDC0, AUDC1, AUDF0, AUDF1, AUDV0,
;              AUDV1.
;   $80|k      k idle fields (k = 1..$7D), one byte for the whole run.
;   $FE h l H  jump: read hot spot $FFF4+h, then continue at $Hl. It takes no
;              field of its own and is never the first byte of a second jump.
;   $FF        stop: idle fields forever.

.p02

VSYNC  = $00
VBLANK = $01
WSYNC  = $02
AUDC0  = $15

; Zero page ($80..$FF is RAM).
ptr    = $80            ; stream pointer, two bytes
nw     = $82            ; writes in this field
run     = $83           ; idle fields still to run
slot    = $84           ; write slot of this line
tmp     = $85
junk    = $90           ; target of a write slot with nothing to write
DUMMY   = junk - AUDC0  ; X that aims the register write at junk

; Written by the exporter into every bank.
CONFIG  = $F0F0         ; +0 stream low, +1 stream high, +2 boot hot spot, +3 pad pairs

.segment "CODE"

reset:
    sei
    cld
    ldx #$FF
    txs
    ldx CONFIG+2        ; select bank 0 (a read of $FFF4 on a 4 KiB cartridge)
    lda $FFF4,x
    lda CONFIG+0
    sta ptr
    lda CONFIG+1
    sta ptr+1
    lda #0
    sta nw
    sta run
    ldx #5
@silence:
    sta AUDC0,x         ; AUDC, AUDF and AUDV of both channels are zero
    dex
    bpl @silence
    lda #2
    sta VBLANK          ; blank picture
    sta WSYNC           ; field line 0 starts after the first release

field:
    lda #2
    sta VSYNC           ; line 0: VSYNC on
    sta WSYNC
    ; line 1: a jump record goes first, and takes no field
    ldy #0
    lda (ptr),y
    cmp #$FE
    bne @nojump
    iny
    lda (ptr),y
    tax                 ; hot spot offset
    iny
    lda (ptr),y
    sta tmp             ; target low
    iny
    lda (ptr),y
    sta ptr+1           ; target high
    lda tmp
    sta ptr
    lda $FFF4,x         ; bank switch: the next instruction is in the new bank
@nojump:
    sta WSYNC           ; ends line 1
    ; line 2: decode this field's header (VSYNC stays on)
    ldy #0
    lda run
    beq @fetch
    dec run
    sty nw
    jmp @begin
@fetch:
    lda (ptr),y
    iny
    cmp #$80
    bcc @count
    cmp #$FF
    beq @stop
    and #$7F            ; idle run of k fields: this one and k-1 more
    tax
    dex
    stx run
    ldx #0
    stx nw
    jmp @begin
@count:
    sta nw
    jmp @begin
@stop:
    ldy #0              ; keep the pointer on the stop record
    sty nw
@begin:
    sta WSYNC           ; ends line 2
    ; line 3: VSYNC off, then prepare slot 0
    lda #0
    sta VSYNC
    sta slot
@slot:
    lda slot            ; prepare the register and value of this slot
    cmp nw
    bcs @none
    lda (ptr),y
    tax
    iny
    lda (ptr),y
    iny
    jmp @write
@none:
    ldx #DUMMY
    lda #0
@write:
    sta WSYNC
    sta AUDC0,x         ; the first instruction of the line: effect at colour clock 12
    inc slot
    lda slot
    cmp #6
    bcc @slot
    tya                 ; advance the stream by what this field consumed
    clc
    adc ptr
    sta ptr
    bcc @pad
    inc ptr+1
@pad:
    sta WSYNC           ; ends line 9
    ldx CONFIG+3
@wait:
    sta WSYNC
    sta WSYNC
    dex
    bne @wait
    jmp field

