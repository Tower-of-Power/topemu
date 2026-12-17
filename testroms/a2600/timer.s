; SPDX-License-Identifier: MPL-2.0
INTIM = $0284
TIMINT = $0285
TIM1T = $0294
TIM8T = $0295

.segment "CODE"
reset:
    lda #4
    sta TIM1T
    lda INTIM               ; one cycle before underflow
    sta $80
    lda TIMINT              ; underflow happened after the INTIM read
    sta $81

    lda #3
    sta TIM1T
    lda INTIM               ; on underflow, read preserves the flag
    sta $82
    lda TIMINT
    sta $83

    lda #2
    sta TIM1T
    lda INTIM               ; one cycle after underflow, clears the flag
    sta $84
    lda TIMINT
    sta $85

    lda #3
    ldx #$55
    sta TIM1T
    stx TIM8T               ; on wrap, new count with the old flag
    lda TIMINT
    sta $86
    lda INTIM               ; $55 - 11 free-running cycles
    sta $87
done:
    jmp done

.segment "VECTORS"
    .word reset, reset, reset
