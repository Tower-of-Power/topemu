; SPDX-License-Identifier: MPL-2.0
; Pointing devices on the left jack: Trak-Ball, Atari mouse, Amiga mouse.
; Each line records the four encoder pins (SWCHA D7-D4) and, in bit 0, the
; pin-6 fire level (1 = released).
SWCHA = $0280
WSYNC = $02
INPT4 = $0C

.segment "CODE"
reset:
    ldx #0
sample:
    sta WSYNC
    lda INPT4
    asl a
    lda SWCHA
    and #$F0
    bcc pressed
    ora #$01
pressed:
    sta $80,x
    inx
    cpx #12
    bne sample
done:
    jmp done

.segment "VECTORS"
    .word reset, reset, reset
