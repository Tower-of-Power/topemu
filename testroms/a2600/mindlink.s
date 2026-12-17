; SPDX-License-Identifier: MPL-2.0
; MindLink on the left jack. Pin 1 (D4) is driven high, so every SWCHA write
; presents one more bit of the sensor word on pin 4 (D7) and drops pin 3 (D6).
; RAM $80-$93 holds SWCHA & $C0 before the first write and after each of the
; next 19 writes.
SWCHA = $0280
SWACNT = $0281

.segment "CODE"
reset:
    lda #$10
    sta SWACNT
    ldx #0
clock:
    lda SWCHA
    and #$C0
    sta $80,x
    lda #$10
    sta SWCHA
    inx
    cpx #20
    bne clock
done:
    jmp done

.segment "VECTORS"
    .word reset, reset, reset
