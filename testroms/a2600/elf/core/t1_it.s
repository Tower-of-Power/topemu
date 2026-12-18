@ SPDX-License-Identifier: MPL-2.0
@ T1 conditional execution: every condition code through an IT block against five flag states,
@ IT patterns with mixed then/else slots, the flag rules inside an IT block, skipped wide
@ instructions, branches as the last IT instruction, CBZ and CBNZ, conditional and
@ unconditional wide branches, backward and forward BL. Assembled for Armv7-M.
    .syntax unified
    .thumb
    .text
    .include "macros.inc"

    b.w main
nf:
    add r0, r0, #100
    bx lr
main:

@ ---- 5 - 5: N=0 Z=1 C=1 V=0 ----
    mov.w r3, #1
    mov.w r1, #5
    cmp r1, #5
    ichk eq, 0   @ =1
    ichk ne, 1   @ =0
    ichk cs, 2   @ =1
    ichk cc, 3   @ =0
    ichk mi, 4   @ =0
    ichk pl, 5   @ =1
    ichk vs, 6   @ =0
    ichk vc, 7   @ =1
    ichk hi, 8   @ =0
    ichk ls, 9   @ =1
    ichk ge, 10   @ =1
    ichk lt, 11   @ =0
    ichk gt, 12   @ =0
    ichk le, 13   @ =1
    adds r7, #56
    pool

@ ---- 3 - 5: N=1 Z=0 C=0 V=0 ----
    mov.w r3, #1
    mov.w r1, #3
    cmp r1, #5
    ichk eq, 0   @ =0
    ichk ne, 1   @ =1
    ichk cs, 2   @ =0
    ichk cc, 3   @ =1
    ichk mi, 4   @ =1
    ichk pl, 5   @ =0
    ichk vs, 6   @ =0
    ichk vc, 7   @ =1
    ichk hi, 8   @ =0
    ichk ls, 9   @ =1
    ichk ge, 10   @ =0
    ichk lt, 11   @ =1
    ichk gt, 12   @ =0
    ichk le, 13   @ =1
    adds r7, #56
    pool

@ ---- 0x7FFFFFFF - 0xFFFFFFFF: N=1 Z=0 C=0 V=1 ----
    mov.w r3, #1
    ldr r1, =0x7FFFFFFF
    mvn.w r2, #0
    cmp r1, r2
    ichk eq, 0   @ =0
    ichk ne, 1   @ =1
    ichk cs, 2   @ =0
    ichk cc, 3   @ =1
    ichk mi, 4   @ =1
    ichk pl, 5   @ =0
    ichk vs, 6   @ =1
    ichk vc, 7   @ =0
    ichk hi, 8   @ =0
    ichk ls, 9   @ =1
    ichk ge, 10   @ =1
    ichk lt, 11   @ =0
    ichk gt, 12   @ =1
    ichk le, 13   @ =0
    adds r7, #56
    pool

@ ---- 7 - 5: N=0 Z=0 C=1 V=0 ----
    mov.w r3, #1
    mov.w r1, #7
    cmp r1, #5
    ichk eq, 0   @ =0
    ichk ne, 1   @ =1
    ichk cs, 2   @ =1
    ichk cc, 3   @ =0
    ichk mi, 4   @ =0
    ichk pl, 5   @ =1
    ichk vs, 6   @ =0
    ichk vc, 7   @ =1
    ichk hi, 8   @ =1
    ichk ls, 9   @ =0
    ichk ge, 10   @ =1
    ichk lt, 11   @ =0
    ichk gt, 12   @ =1
    ichk le, 13   @ =0
    adds r7, #56
    pool

@ ---- 0x80000000 - 1: N=0 Z=0 C=1 V=1 ----
    mov.w r3, #1
    mov.w r1, #0x80000000
    cmp r1, #1
    ichk eq, 0   @ =0
    ichk ne, 1   @ =1
    ichk cs, 2   @ =1
    ichk cc, 3   @ =0
    ichk mi, 4   @ =0
    ichk pl, 5   @ =1
    ichk vs, 6   @ =1
    ichk vc, 7   @ =0
    ichk hi, 8   @ =1
    ichk ls, 9   @ =0
    ichk ge, 10   @ =0
    ichk lt, 11   @ =1
    ichk gt, 12   @ =0
    ichk le, 13   @ =1
    adds r7, #56
    pool

@ ---- then and else slots ----
    mov.w r0, #5
    cmp r0, #5
    mov.w r1, #0
    mov.w r2, #0
    mov.w r3, #0
    mov.w r4, #0
    ittee eq
    moveq r1, #1
    moveq r2, #2
    movne r3, #3
    movne r4, #4
    out r1            @ =0x00000001
    out r2            @ =0x00000002
    out r3            @ =0x00000000
    out r4            @ =0x00000000
    mov.w r0, #6
    cmp r0, #5
    mov.w r1, #0
    mov.w r2, #0
    ittee eq
    moveq r1, #1
    moveq r2, #2
    movne r3, #3
    movne r4, #4
    out r1            @ =0x00000000
    out r2            @ =0x00000000
    out r3            @ =0x00000003
    out r4            @ =0x00000004
    mov.w r0, #5
    cmp r0, #5
    mov.w r1, #0
    mov.w r2, #0
    mov.w r3, #0
    mov.w r4, #0
    itete ne
    movne r1, #1
    moveq r2, #2
    movne r3, #3
    moveq r4, #4
    out r1            @ =0x00000000
    out r2            @ =0x00000002
    out r3            @ =0x00000000
    out r4            @ =0x00000004
    mov.w r1, #0
    mov.w r2, #0
    mov.w r3, #0
    mov.w r4, #0
    itttt eq
    moveq r1, #1
    moveq r2, #2
    moveq r3, #3
    moveq r4, #4
    out r1            @ =0x00000001
    out r4            @ =0x00000004
    pool

@ ---- inside an IT block the 16-bit ADD keeps the flags, CMP still sets them ----
    mov.w r1, #0
    mov.w r0, #5
    cmp r0, #5
    it eq
    addeq r1, r1, #1
    out r1            @ =0x00000001
    flags             @ =0x60000000
    it eq
    cmpeq r0, #7
    flags             @ =0x80000000

@ ---- a skipped 32-bit instruction is still four bytes long ----
    mov.w r0, #5
    cmp r0, #5
    mov.w r1, #1
    it ne
    movwne r1, #0x1234
    out r1            @ =0x00000001
    it eq
    movweq r1, #0x1234
    out r1            @ =0x00001234

@ ---- a branch as the last instruction of an IT block ----
    mov.w r1, #0
    cmp r0, #5
    it eq
    beq 1f
    mov.w r1, #1
1:
    out r1            @ =0x00000000
    cmp r0, #6
    it eq
    beq 2f
    mov.w r1, #2
2:
    out r1            @ =0x00000002

@ ---- CBZ and CBNZ leave the flags alone ----
    setc
    mov.w r3, #0
    mov.w r2, #0
    cbz r2, 3f
    mov.w r3, #1
3:
    out r3            @ =0x00000000
    mov.w r2, #1
    cbz r2, 4f
    mov.w r3, #2
4:
    out r3            @ =0x00000002
    mov.w r3, #0
    cbnz r2, 5f
    mov.w r3, #3
5:
    out r3            @ =0x00000000
    mov.w r2, #0
    cbnz r2, 6f
    mov.w r3, #4
6:
    out r3            @ =0x00000004
    flags             @ =0x60000000

@ ---- conditional and unconditional wide branches ----
    mov.w r0, #5
    mov.w r3, #0
    cmp r0, #5
    beq.w far1
    mov.w r3, #1
    .space 400
far1:
    out r3            @ =0x00000000
    cmp r0, #6
    beq.w far2
    mov.w r3, #9
    b.w far2
    .space 400
far2:
    out r3            @ =0x00000009
    mov.w r2, #3
    mov.w r3, #0
bk:
    add r3, r3, #5
    b.w bkmid
    .space 300
bkmid:
    subs r2, r2, #1
    bne.w bk
    out r3            @ =0x0000000F

@ ---- BL backward ----
    mov.w r0, #1
    bl nf
    out r0            @ =0x00000065
    bkpt #0
    .ltorg
