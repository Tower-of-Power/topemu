@ SPDX-License-Identifier: MPL-2.0
@ Timing program for the M4 profile (P = 3, zero wait states). The Rust test lists the address
@ and the cycles of every executed instruction in execution order; the counts come from the
@ table of the top-cortexm header. Assembled for Armv7-M. No macros: one line, one instruction.
    .syntax unified
    .thumb
    .text

@ ---- load pipelining ----
    ldr r4, =0x20000400
    movs r0, #1
    ldr r1, [r4]
    ldr r2, =0x20000400
    ldr r3, [r2]
    str r0, [r4, #8]
    ldr r1, [r4, #12]
    ldrb r2, [r4, r1]
    ldrh r3, [r4, #2]
    ldm r4, {r1, r2}
    ldr r1, [r4]
    ldrd r2, r3, [r4]
    ldr r1, [r4]
    nop
    ldr r1, [r4]

@ ---- unaligned single accesses ----
    nop
    ldr r1, [r4, #2]
    nop
    ldr r1, [r4, #1]
    nop
    ldrh r1, [r4, #1]
    nop
    str r0, [r4, #1]
    nop
    strh r0, [r4, #3]
    ldr r1, [r4]
    ldr r2, [r4, #2]

@ ---- branches ----
    b 1f
    nop
1:
    cmp r0, r0
    beq 2f
    nop
2:
    bne 3f
    adr r5, fn1
    adds r5, #1
    blx r5
    b 4f
fn1:
    push {r4, lr}
    pop {r4, pc}
3:
4:
    movs r1, #0
    cbz r1, 5f
    nop
5:
    cbnz r1, 6f
    adr r0, 7f
    adds r0, #1
    str r0, [r4, #16]
    ldr pc, [r4, #16]
    nop
    .balign 4
6:
7:
    movs r0, #1
    adr r5, 8f
    mov pc, r5
    nop
    .balign 4
8:
    tbb [pc, r0]
    .byte (9f - 8b - 4) / 2, (9f - 8b - 4) / 2
    .balign 2
    nop
9:
    tbh [pc, r0, lsl #1]
    .hword (10f - 9b - 4) / 2, (10f - 9b - 4) / 2
    nop
10:

@ ---- multiples ----
    stmia r4!, {r0, r1, r2}
    ldmdb r4!, {r0, r1, r2}
    push {r0, r1, r2, r3}
    pop {r0, r1, r2, r3}
    push.w {r0, r8}
    pop.w {r0, r8}

@ ---- data processing, multiplies, divides ----
    mul r1, r0, r0
    umull r2, r3, r0, r0
    smlal r2, r3, r0, r0
    mla r1, r0, r0, r0
    udiv r1, r0, r0
    sdiv r1, r0, r0
    add.w r1, r0, #1
    movw r1, #0x1234
    ubfx r1, r0, #0, #1
    clz r1, r0

@ ---- exclusives, system, barriers ----
    ldrex r1, [r4]
    strex r2, r0, [r4]
    clrex
    mrs r1, apsr
    msr apsr_nzcvq, r1
    cpsid i
    wfi
    dmb sy
    dsb sy
    isb sy

@ ---- IT: a skipped slot costs one cycle, narrow or wide ----
    cmp r0, r0
    it ne
    movne r1, #1
    it ne
    movwne r1, #0x1234
    it eq
    moveq r1, #2
    bkpt #0
    .ltorg
