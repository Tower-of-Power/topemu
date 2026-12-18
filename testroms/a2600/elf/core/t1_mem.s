@ SPDX-License-Identifier: MPL-2.0
@ T1 loads and stores: wide immediate, negative, pre-indexed, post-indexed, register and literal
@ forms, LDRD and STRD, wide LDM, STM, PUSH and POP, unaligned single accesses, exclusives,
@ TBB, TBH and LDR into PC. Assembled for Armv7-M. The test bus zero-fills its RAM.
    .syntax unified
    .thumb
    .text
    .include "macros.inc"

@ ---- wide immediate forms (base 0x20000410) ----
    ldr r4, =0x20000410
    ldr r0, =0xA1B2C3D4
    str.w r0, [r4, #4]
    ldr.w r1, [r4, #4]
    out r1            @ =0xA1B2C3D4
    str r0, [r4, #-4]
    ldr r1, [r4, #-4]
    out r1            @ =0xA1B2C3D4
    str r0, [r4, #2048]
    ldr r1, [r4, #2048]
    out r1            @ =0xA1B2C3D4
    ldrb.w r1, [r4, #7]
    out r1            @ =0x000000A1
    ldrsb.w r1, [r4, #7]
    out r1            @ =0xFFFFFFA1
    ldrh.w r1, [r4, #6]
    out r1            @ =0x0000A1B2
    ldrsh.w r1, [r4, #6]
    out r1            @ =0xFFFFA1B2
    strb.w r0, [r4, #200]
    strh.w r0, [r4, #202]
    ldr r1, [r4, #200]
    out r1            @ =0xC3D400D4
    pool

@ ---- pre-indexed and post-indexed forms (base 0x20000900) ----
    ldr r4, =0x20000900
    ldr r0, =0x11223344
    str r0, [r4, #16]!
    mov r1, r4
    out r1            @ =0x20000910
    ldr r1, [r4], #4
    out r1            @ =0x11223344
    mov r1, r4
    out r1            @ =0x20000914
    ldr r1, [r4, #-4]!
    out r1            @ =0x11223344
    mov r1, r4
    out r1            @ =0x20000910
    mov.w r2, #0xAA
    strb r2, [r4], #-4
    mov r1, r4
    out r1            @ =0x2000090C
    ldr r1, [r4, #4]
    out r1            @ =0x112233AA

@ ---- register offset with shift (base 0x20000A00) ----
    ldr r4, =0x20000A00
    mov.w r2, #3
    ldr r0, =0xCAFEBABE
    str r0, [r4, #12]
    ldr.w r1, [r4, r2, lsl #2]
    out r1            @ =0xCAFEBABE
    str.w r0, [r4, r2, lsl #3]
    ldr r1, [r4, #24]
    out r1            @ =0xCAFEBABE
    pool

@ ---- literal loads, forward and backward ----
    ldr.w r1, litw
    out r1            @ =0x0BADF00D
    ldr.w r1, litb
    out r1            @ =0x0BADCAFE
    ldrsb.w r1, litc
    out r1            @ =0xFFFFFF85
    ldrh.w r1, litc
    out r1            @ =0x00009185
    ldrd r2, r3, litd
    out r2            @ =0x01020304
    out r3            @ =0x05060708
    b.w after_lits
    .balign 4
litb:
    .word 0x0BADCAFE
litw:
    .word 0x0BADF00D
litc:
    .byte 0x85, 0x91
    .balign 4
litd:
    .word 0x01020304, 0x05060708
after_lits:

@ ---- LDRD and STRD (base 0x20000B00) ----
    ldr r4, =0x20000B00
    ldr r0, =0x11111111
    ldr r1, =0x22222222
    strd r0, r1, [r4, #8]
    ldrd r2, r3, [r4, #8]
    out r2            @ =0x11111111
    out r3            @ =0x22222222
    strd r0, r1, [r4, #16]!
    mov r2, r4
    out r2            @ =0x20000B10
    ldrd r2, r3, [r4], #-16
    out r2            @ =0x11111111
    out r3            @ =0x22222222
    mov r2, r4
    out r2            @ =0x20000B00
    ldrd r2, r3, [r4, #8]
    out r3            @ =0x22222222
    pool

@ ---- wide multiple-register forms (base 0x20000D00) ----
    ldr r4, =0x20000D00
    mov.w r0, #0x10
    mov.w r1, #0x20
    mov.w r8, #0x30
    push.w {r0, r1, r8}
    mov r2, sp
    out r2            @ =0x2000EFF4
    ldr r3, [sp, #8]
    out r3            @ =0x00000030
    pop.w {r2, r3, r9}
    out r2            @ =0x00000010
    out r3            @ =0x00000020
    mov r2, r9
    out r2            @ =0x00000030
    mov r2, sp
    out r2            @ =0x2000F000
    stm.w r4!, {r0, r1, r8}
    mov r2, r4
    out r2            @ =0x20000D0C
    ldmdb r4!, {r2, r3, r10}
    out r2            @ =0x00000010
    out r3            @ =0x00000020
    mov r2, r10
    out r2            @ =0x00000030
    mov r2, r4
    out r2            @ =0x20000D00
    stmdb r4!, {r0, r1}
    ldr r2, [r4, #4]
    out r2            @ =0x00000020
    mov r2, r4
    out r2            @ =0x20000CF8
    ldm.w r4, {r2, r3}
    out r2            @ =0x00000010
    out r3            @ =0x00000020
    mov r2, r4
    out r2            @ =0x20000CF8

@ ---- POP with PC (wide) ----
    mov.w r0, #0x55
    adr.w r1, tgt5
    orr r1, r1, #1
    push.w {r0, r1}
    pop.w {r2, pc}
    mov.w r2, #0x99
    .balign 4
tgt5:
    out r2            @ =0x00000055
    pool

@ ---- unaligned single accesses (base 0x20000E00) ----
    ldr r4, =0x20000E00
    ldr r0, =0x44332211
    str r0, [r4, #0]
    ldr r0, =0x88776655
    str r0, [r4, #4]
    mov.w r0, #0xF1
    str r0, [r4, #8]
    ldr r1, [r4, #1]
    out r1            @ =0x55443322
    ldr r1, [r4, #2]
    out r1            @ =0x66554433
    ldr r1, [r4, #3]
    out r1            @ =0x77665544
    ldrh r1, [r4, #1]
    out r1            @ =0x00003322
    ldrh r1, [r4, #3]
    out r1            @ =0x00005544
    ldrsh r1, [r4, #7]
    out r1            @ =0xFFFFF188
    ldr r0, =0xAABBCCDD
    str r0, [r4, #17]
    ldr r1, [r4, #16]
    out r1            @ =0xBBCCDD00
    ldr r1, [r4, #20]
    out r1            @ =0x000000AA
    strh r0, [r4, #25]
    ldr r1, [r4, #24]
    out r1            @ =0x00CCDD00
    str r0, [r4, #34]
    ldr r1, [r4, #32]
    out r1            @ =0xCCDD0000
    ldr r1, [r4, #36]
    out r1            @ =0x0000AABB
    pool

@ ---- exclusives (base 0x20000F00) ----
@ Any store disarms the monitor, including the result stores of `out`, so each pair is
@ followed by its outputs.
    ldr r4, =0x20000F00
    movw r0, #0x1234
    mov.w r1, #0x77
    str r1, [r4]
    ldrex r2, [r4]
    strex r3, r0, [r4]
    out r2            @ =0x00000077
    out r3            @ =0x00000000
    ldr r2, [r4]
    out r2            @ =0x00001234
    strex r3, r1, [r4]
    out r3            @ =0x00000001
    ldr r2, [r4]
    out r2            @ =0x00001234
    ldrex r2, [r4]
    clrex
    strex r3, r1, [r4]
    out r3            @ =0x00000001
    ldrex r2, [r4]
    str r0, [r4, #8]
    strex r3, r1, [r4]
    out r3            @ =0x00000001
    ldrex r2, [r4]
    strex r3, r1, [r4, #4]
    out r3            @ =0x00000001
    ldr r2, [r4, #4]
    out r2            @ =0x00000000
    ldrexb r2, [r4]
    out r2            @ =0x00000034
    ldrexb r2, [r4]
    strexb r3, r1, [r4]
    out r3            @ =0x00000000
    ldr r2, [r4]
    out r2            @ =0x00001277
    ldrexh r2, [r4]
    strexh r3, r0, [r4]
    out r2            @ =0x00001277
    out r3            @ =0x00000000
    ldr r2, [r4]
    out r2            @ =0x00001234

@ ---- TBB and TBH ----
    mov.w r0, #0
    bl disp_b
    out r2            @ =0x0000000A
    mov.w r0, #1
    bl disp_b
    out r2            @ =0x0000000B
    mov.w r0, #2
    bl disp_b
    out r2            @ =0x0000000C
    mov.w r0, #0
    bl disp_h
    out r2            @ =0x00000014
    mov.w r0, #1
    bl disp_h
    out r2            @ =0x00000015
    mov.w r0, #2
    bl disp_h
    out r2            @ =0x00000016
    b.w past_disp
disp_b:
    tbb [pc, r0]
tb1:
    .byte (cb0 - tb1) / 2, (cb1 - tb1) / 2, (cb2 - tb1) / 2
    .balign 2
cb0:
    mov.w r2, #10
    bx lr
cb1:
    mov.w r2, #11
    bx lr
cb2:
    mov.w r2, #12
    bx lr
disp_h:
    tbh [pc, r0, lsl #1]
tb2:
    .hword (ch0 - tb2) / 2, (ch1 - tb2) / 2, (ch2 - tb2) / 2
ch0:
    mov.w r2, #20
    bx lr
ch1:
    mov.w r2, #21
    bx lr
    .space 700
ch2:
    mov.w r2, #22
    bx lr
past_disp:

@ ---- LDR into PC ----
    adr.w r0, tgt6
    orr r0, r0, #1
    ldr r4, =0x20001000
    str r0, [r4]
    mov.w r2, #1
    ldr pc, [r4]
    mov.w r2, #99
    .balign 4
tgt6:
    add r2, r2, #1
    out r2            @ =0x00000002
    bkpt #0
    .ltorg
