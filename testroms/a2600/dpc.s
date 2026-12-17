; SPDX-License-Identifier: MPL-2.0
; DPC chip, bank 1 of a 10 KiB image. Fetcher 0 counts down through its top
; and bottom thresholds and its flag is read four times. The generator is
; reseeded and read twice. Music fetcher 5 is enabled with a top of three,
; its counter loads the top value, and the first music read gives the level.
; RIOT RAM $80-$86 ends as FF FF FF 00 03 07 04.
.segment "CODE"
reset:
    sei
    cld
    ldx #$FF
    txs
    lda #$05
    sta $F040               ; fetcher 0 top, clears its flag
    lda #$02
    sta $F048               ; fetcher 0 bottom
    lda #$05
    sta $F050               ; counter low
    lda #$01
    sta $F058               ; counter high: $105
    lda $F038
    sta $80                 ; low 5 equals top: flag set
    lda $F038
    sta $81                 ; low 4
    lda $F038
    sta $82                 ; low 3
    lda $F038
    sta $83                 ; low 2 equals bottom: flag clear
    sta $F070               ; reseed the generator
    lda $F000
    sta $84                 ; first clock after the seed
    lda $F001
    sta $85
    lda #$03
    sta $F045               ; fetcher 5 top
    lda #$00
    sta $F04D               ; fetcher 5 bottom
    lda #$10
    sta $F05D               ; music mode on
    lda #$00
    sta $F055               ; counter low: the top value in music mode
    lda $F004
    sta $86                 ; fetcher 5 gated: weight 4
                            ; (about 60 CPU cycles in: one clock or fewer, so the
                            ; low count is 3, 2 or 1, all above the bottom of 0)
spin:
    jmp spin

.segment "VECTORS"
    .word reset, reset, reset
