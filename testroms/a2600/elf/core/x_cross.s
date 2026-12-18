@ SPDX-License-Identifier: MPL-2.0
@ Self-checking cross tests: every result is computed by two independent paths and compared.
@ MUL against shift-and-add, UDIV and SDIV against a restoring division loop (including the
@ zero divisor and INT_MIN / -1), the 16-bit forms against the 32-bit forms with identical
@ flags, shift carries against a bit-by-bit model, and REV, SXT, UXT, UBFX, SBFX, RBIT and CLZ
@ against shifts and loops. R0 counts mismatches (expected 0), R6 counts the checks made.
@ Assembled for Armv7-M.
    .syntax unified
    .thumb
    .text
    .include "macros.inc"

    .macro check a, b
    cmp \a, \b
    it ne
    addne r0, r0, #1
    add r6, r6, #1
    .endm

    @ 16-bit and 32-bit flag-setting forms from the same entry flags.
    .macro form op
    msr apsr_nzcvq, r10
    mov r3, r1
    \op\()s r3, r3, r2
    mrs r8, apsr
    msr apsr_nzcvq, r10
    mov r4, r1
    \op\()s.w r4, r4, r2
    mrs r9, apsr
    cmp r3, r4
    it ne
    addne r0, r0, #1
    cmp r8, r9
    it ne
    addne r0, r0, #1
    add r6, r6, #2
    .endm

    @ A shift by the hardware against a bit-by-bit model of result and carry.
    .macro shiftcase kind
    msr apsr_nzcvq, r10
    \kind\()s.w r3, r1, r2
    mrs r8, apsr
    mov r4, r1
    mov.w r5, #1
    and r9, r2, #0xFF
    cmp r9, #0
    beq 2f
1:
    .ifc \kind, lsl
    lsr r5, r4, #31
    lsl r4, r4, #1
    .endif
    .ifc \kind, lsr
    and r5, r4, #1
    lsr r4, r4, #1
    .endif
    .ifc \kind, asr
    and r5, r4, #1
    asr r4, r4, #1
    .endif
    .ifc \kind, ror
    and r5, r4, #1
    lsr r4, r4, #1
    orr r4, r4, r5, lsl #31
    lsr r5, r4, #31
    .endif
    subs r9, r9, #1
    bne 1b
2:
    cmp r3, r4
    it ne
    addne r0, r0, #1
    ubfx r8, r8, #29, #1
    cmp r8, r5
    it ne
    addne r0, r0, #1
    add r6, r6, #2
    .endm

    b.w main
    .balign 4
tab:
    .word 7, 6
    .word 0xFFFFFFFF, 3
    .word 0x12345678, 0x9ABCDEF0
    .word 0x80000000, 2
    .word 0x7FFFFFFF, 0x7FFFFFFF
    .word 0xDEADBEEF, 0
    .word 0x00010001, 0x00010001
    .word 100, 0xFFFFFF9C
    .word 0x80000000, 0xFFFFFFFF
    .word 1, 0x80000000
    .set NPAIRS, 10
shifts:
    .word 0x80000001, 0
    .word 0x80000001, 1
    .word 0x80000001, 4
    .word 0x80000001, 31
    .word 0x80000001, 32
    .word 0x80000001, 33
    .word 0x80000001, 64
    .word 0x80000001, 255
    .word 0x80000001, 256
    .word 0x80000001, 257
    .word 0x12345678, 0
    .word 0x12345678, 1
    .word 0x12345678, 4
    .word 0x12345678, 31
    .word 0x12345678, 32
    .word 0x12345678, 33
    .word 0x12345678, 64
    .word 0x12345678, 255
    .word 0x12345678, 256
    .word 0x12345678, 257
    .word 0xF0F0F0F1, 0
    .word 0xF0F0F0F1, 1
    .word 0xF0F0F0F1, 4
    .word 0xF0F0F0F1, 31
    .word 0xF0F0F0F1, 32
    .word 0xF0F0F0F1, 33
    .word 0xF0F0F0F1, 64
    .word 0xF0F0F0F1, 255
    .word 0xF0F0F0F1, 256
    .word 0xF0F0F0F1, 257
    .set NSHIFTS, 30

    @ Restoring unsigned division. In: R1 dividend, R2 divisor (non-zero). Out: R4 quotient,
    @ R5 remainder. Clobbers R8 and R9.
udivloop:
    mov.w r4, #0
    mov.w r5, #0
    mov r8, r1
    mov.w r9, #32
1:
    lsls.w r8, r8, #1
    adc.w r5, r5, r5
    lsl r4, r4, #1
    cmp r5, r2
    itt hs
    subhs r5, r5, r2
    orrhs r4, r4, #1
    subs r9, r9, #1
    bne 1b
    bx lr

main:
    mov.w r0, #0
    mov.w r6, #0
    mov.w r10, #0x30000000

@ ---- MUL against shift-and-add ----
    adr.w r11, tab
    mov.w r12, #NPAIRS
la:
    ldmia r11!, {r1, r2}
    mul r3, r1, r2
    mov.w r4, #0
    mov r5, r1
    mov r8, r2
1:
    cmp r8, #0
    beq 2f
    tst r8, #1
    it ne
    addne r4, r4, r5
    lsl r5, r5, #1
    lsr r8, r8, #1
    b 1b
2:
    check r3, r4
    subs r12, r12, #1
    bne la
    out r0            @ =0x00000000
    out r6            @ =0x0000000A

@ ---- UDIV against the restoring loop; the quotient and the remainder (via MLS) ----
    adr.w r11, tab
    mov.w r12, #NPAIRS
lb:
    ldmia r11!, {r1, r2}
    udiv r3, r1, r2
    cmp r2, #0
    bne 3f
    check r3, r2
    b 5f
3:
    bl udivloop
    check r3, r4
    mls r8, r3, r2, r1
    check r8, r5
5:
    subs r12, r12, #1
    bne lb
    out r0            @ =0x00000000
    out r6            @ =0x0000001D

@ ---- SDIV against sign and magnitude ----
    adr.w r11, tab
    mov.w r12, #NPAIRS
lc:
    ldmia r11!, {r1, r2}
    sdiv r3, r1, r2
    cmp r2, #0
    bne 4f
    check r3, r2
    b 6f
4:
    eor r10, r1, r2
    cmp r1, #0
    it lt
    rsblt r1, r1, #0
    cmp r2, #0
    it lt
    rsblt r2, r2, #0
    bl udivloop
    cmp r10, #0
    it lt
    rsblt r4, r4, #0
    check r3, r4
6:
    subs r12, r12, #1
    bne lc
    out r0            @ =0x00000000
    out r6            @ =0x00000027

@ ---- 16-bit forms against 32-bit forms: results and flags ----
    mov.w r10, #0x30000000
    adr.w r11, tab
    mov.w r12, #NPAIRS
ld:
    ldmia r11!, {r1, r2}
    form add
    form sub
    form and
    form orr
    form eor
    form bic
    form adc
    form sbc
    form lsl
    form lsr
    form asr
    form ror
    mov r3, r1
    muls r3, r2, r3
    mul r4, r1, r2
    check r3, r4
    subs r12, r12, #1
    bne ld
    out r0            @ =0x00000000
    out r6            @ =0x00000121

@ ---- shift carries against a bit-by-bit model ----
    adr.w r11, shifts
    mov.w r12, #NSHIFTS
le:
    ldmia r11!, {r1, r2}
    shiftcase lsl
    shiftcase lsr
    shiftcase asr
    shiftcase ror
    subs r12, r12, #1
    bne le
    out r0            @ =0x00000000
    out r6            @ =0x00000211

@ ---- byte reversal, extends, bit fields, RBIT and CLZ against shifts and loops ----
    adr.w r11, tab
    mov.w r12, #NPAIRS
lf:
    ldmia r11!, {r1, r2}
    rev r3, r1
    lsl r4, r1, #24
    and r8, r1, #0xFF00
    lsl r8, r8, #8
    orr r4, r4, r8
    lsr r8, r1, #8
    and r8, r8, #0xFF00
    orr r4, r4, r8
    lsr r8, r1, #24
    orr r4, r4, r8
    check r3, r4
    sxtb r3, r1
    lsl r4, r1, #24
    asr r4, r4, #24
    check r3, r4
    sxth r3, r1
    lsl r4, r1, #16
    asr r4, r4, #16
    check r3, r4
    uxtb r3, r1
    lsl r4, r1, #24
    lsr r4, r4, #24
    check r3, r4
    uxth r3, r1
    lsl r4, r1, #16
    lsr r4, r4, #16
    check r3, r4
    ubfx r3, r1, #4, #8
    lsl r4, r1, #20
    lsr r4, r4, #24
    check r3, r4
    sbfx r3, r1, #4, #8
    lsl r4, r1, #20
    asr r4, r4, #24
    check r3, r4
    rev16 r3, r1
    and r4, r1, #0x00FF00FF
    lsl r4, r4, #8
    lsr r8, r1, #8
    and r8, r8, #0x00FF00FF
    orr r4, r4, r8
    check r3, r4
    revsh r3, r1
    and r4, r1, #0xFF
    lsl r4, r4, #8
    lsr r8, r1, #8
    and r8, r8, #0xFF
    orr r4, r4, r8
    lsl r4, r4, #16
    asr r4, r4, #16
    check r3, r4
    rbit r3, r1
    mov.w r4, #0
    mov r8, r1
    mov.w r9, #32
7:
    lsl r4, r4, #1
    and r5, r8, #1
    orr r4, r4, r5
    lsr r8, r8, #1
    subs r9, r9, #1
    bne 7b
    check r3, r4
    clz r3, r1
    mov.w r4, #0
    mov r8, r1
8:
    cmp r4, #32
    beq 9f
    tst r8, #0x80000000
    bne 9f
    lsl r8, r8, #1
    add r4, r4, #1
    b 8b
9:
    check r3, r4
    subs r12, r12, #1
    bne lf
    out r0            @ =0x00000000
    out r6            @ =0x0000027F
    bkpt #0
    .ltorg
