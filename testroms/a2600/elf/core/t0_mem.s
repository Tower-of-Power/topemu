@ SPDX-License-Identifier: MPL-2.0
@ T0 loads, stores, literal loads, PUSH, POP, LDM and STM, PC reads. Assembled for Armv6-M.
@ The data area starts at 0x20000400 (the test bus zero-fills its RAM).
    .syntax unified
    .thumb
    .text
    .include "macros.inc"

    ldr r4, =0x20000400
    ldr r0, =0xA1B2C3D4
    str r0, [r4, #0]
    ldr r1, [r4, #0]
    out r1            @ =0xA1B2C3D4
    ldrb r1, [r4, #0]
    out r1            @ =0x000000D4
    ldrb r1, [r4, #3]
    out r1            @ =0x000000A1
    ldrh r1, [r4, #0]
    out r1            @ =0x0000C3D4
    ldrh r1, [r4, #2]
    out r1            @ =0x0000A1B2
    movs r2, #1
    ldrsb r1, [r4, r2]
    out r1            @ =0xFFFFFFC3
    movs r2, #2
    ldrsh r1, [r4, r2]
    out r1            @ =0xFFFFA1B2
    movs r2, #0
    ldrb r1, [r4, r2]
    out r1            @ =0x000000D4
    ldrh r1, [r4, r2]
    out r1            @ =0x0000C3D4
    ldr r1, [r4, r2]
    out r1            @ =0xA1B2C3D4
    pool

@ ---- stores: byte, halfword and word with immediate and register offsets ----
    ldr r0, =0xFFFFFFFF
    str r0, [r4, #8]
    ldr r0, =0x11223344
    strb r0, [r4, #8]
    strh r0, [r4, #10]
    ldr r1, [r4, #8]
    out r1            @ =0x3344FF44
    movs r2, #16
    str r0, [r4, r2]
    movs r2, #20
    strh r0, [r4, r2]
    movs r2, #22
    strb r0, [r4, r2]
    ldr r1, [r4, #16]
    out r1            @ =0x11223344
    ldr r1, [r4, #20]
    out r1            @ =0x00443344
    str r0, [r4, #124]
    ldr r1, [r4, #124]
    out r1            @ =0x11223344
    strh r0, [r4, #62]
    ldrh r1, [r4, #62]
    out r1            @ =0x00003344
    strb r0, [r4, #31]
    ldrb r1, [r4, #31]
    out r1            @ =0x00000044

@ ---- SP-relative and literal loads ----
    sub sp, sp, #16
    str r0, [sp, #4]
    ldr r1, [sp, #4]
    out r1            @ =0x11223344
    add sp, sp, #16
    ldr r1, lit
    out r1            @ =0xCAFEBABE
    b over
    .balign 4
lit:
    .word 0xCAFEBABE
over:

@ ---- PUSH and POP ----
    movs r0, #0x11
    movs r1, #0x22
    movs r2, #0x33
    push {r0, r1, r2}
    mov r3, sp
    out r3            @ =0x2000EFF4
    ldr r3, [sp, #0]
    out r3            @ =0x00000011
    ldr r3, [sp, #4]
    out r3            @ =0x00000022
    ldr r3, [sp, #8]
    out r3            @ =0x00000033
    movs r0, #0
    movs r1, #0
    movs r2, #0
    pop {r0, r1, r2}
    out r0            @ =0x00000011
    out r1            @ =0x00000022
    out r2            @ =0x00000033
    mov r3, sp
    out r3            @ =0x2000F000
    movs r1, #0x5A
    mov lr, r1
    movs r1, #0x77
    push {r1, lr}
    movs r1, #0
    mov lr, r1
    pop {r2, r3}
    out r2            @ =0x00000077
    out r3            @ =0x0000005A
    mov r3, sp
    out r3            @ =0x2000F000

@ ---- POP into PC (the target must carry the Thumb bit) ----
    adr r0, tgt
    adds r0, #1
    push {r0}
    movs r4, #1
    pop {pc}
    movs r4, #3
    .balign 4
tgt:
    adds r4, #2
    out r4            @ =0x00000003
    pool

@ ---- LDM and STM ----
    ldr r4, =0x20000500
    movs r0, #1
    movs r1, #2
    movs r2, #3
    stmia r4!, {r0, r1, r2}
    mov r3, r4
    out r3            @ =0x2000050C
    subs r4, #12
    ldr r1, [r4, #4]
    out r1            @ =0x00000002
    ldmia r4!, {r0, r1, r2}
    out r0            @ =0x00000001
    out r1            @ =0x00000002
    out r2            @ =0x00000003
    mov r3, r4
    out r3            @ =0x2000050C
    subs r4, #12
    ldmia r4, {r1, r4}
    out r1            @ =0x00000001
    out r4            @ =0x00000002
    ldr r0, =0x20000600
    movs r1, #9
    stmia r0!, {r0, r1}
    out r0            @ =0x20000608
    ldr r2, =0x20000600
    ldr r3, [r2, #0]
    out r3            @ =0x20000600
    ldr r3, [r2, #4]
    out r3            @ =0x00000009

@ ---- PC reads: a plain MOV sees the address + 4, ADR aligns ----
    .balign 4
    mov r0, pc
    mov r1, pc
    subs r3, r1, r0
    out r3            @ =0x00000002
    adr r2, tgt2
    mov r4, r2
tgt2:
    subs r3, r2, r0
    out r3            @ =0x00000008
    bkpt #0
    .ltorg
