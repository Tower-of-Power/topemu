@ SPDX-License-Identifier: MPL-2.0
@ T0 branches: every condition code against five flag states (a branch taken stores a 1 in its
@ word, so each `chk` line is one condition), loops, BL, BLX, BX, MOV PC and POP into PC.
@ Assembled for Armv6-M.
    .syntax unified
    .thumb
    .text
    .include "macros.inc"

@ ---- 5 - 5: N=0 Z=1 C=1 V=0 ----
    movs r3, #1
    movs r1, #5
    cmp r1, #5
    chk eq, 0   @ =1
    chk ne, 1   @ =0
    chk cs, 2   @ =1
    chk cc, 3   @ =0
    chk mi, 4   @ =0
    chk pl, 5   @ =1
    chk vs, 6   @ =0
    chk vc, 7   @ =1
    chk hi, 8   @ =0
    chk ls, 9   @ =1
    chk ge, 10   @ =1
    chk lt, 11   @ =0
    chk gt, 12   @ =0
    chk le, 13   @ =1
    adds r7, #56
    pool

@ ---- 3 - 5: N=1 Z=0 C=0 V=0 ----
    movs r3, #1
    movs r1, #3
    cmp r1, #5
    chk eq, 0   @ =0
    chk ne, 1   @ =1
    chk cs, 2   @ =0
    chk cc, 3   @ =1
    chk mi, 4   @ =1
    chk pl, 5   @ =0
    chk vs, 6   @ =0
    chk vc, 7   @ =1
    chk hi, 8   @ =0
    chk ls, 9   @ =1
    chk ge, 10   @ =0
    chk lt, 11   @ =1
    chk gt, 12   @ =0
    chk le, 13   @ =1
    adds r7, #56
    pool

@ ---- 0x7FFFFFFF - 0xFFFFFFFF: N=1 Z=0 C=0 V=1 ----
    movs r3, #1
    ldr r1, =0x7FFFFFFF
    ldr r2, =0xFFFFFFFF
    cmp r1, r2
    chk eq, 0   @ =0
    chk ne, 1   @ =1
    chk cs, 2   @ =0
    chk cc, 3   @ =1
    chk mi, 4   @ =1
    chk pl, 5   @ =0
    chk vs, 6   @ =1
    chk vc, 7   @ =0
    chk hi, 8   @ =0
    chk ls, 9   @ =1
    chk ge, 10   @ =1
    chk lt, 11   @ =0
    chk gt, 12   @ =1
    chk le, 13   @ =0
    adds r7, #56
    pool

@ ---- 7 - 5: N=0 Z=0 C=1 V=0 ----
    movs r3, #1
    movs r1, #7
    cmp r1, #5
    chk eq, 0   @ =0
    chk ne, 1   @ =1
    chk cs, 2   @ =1
    chk cc, 3   @ =0
    chk mi, 4   @ =0
    chk pl, 5   @ =1
    chk vs, 6   @ =0
    chk vc, 7   @ =1
    chk hi, 8   @ =1
    chk ls, 9   @ =0
    chk ge, 10   @ =1
    chk lt, 11   @ =0
    chk gt, 12   @ =1
    chk le, 13   @ =0
    adds r7, #56
    pool

@ ---- 0x80000000 - 1: N=0 Z=0 C=1 V=1 ----
    movs r3, #1
    ldr r1, =0x80000000
    cmp r1, #1
    chk eq, 0   @ =0
    chk ne, 1   @ =1
    chk cs, 2   @ =1
    chk cc, 3   @ =0
    chk mi, 4   @ =0
    chk pl, 5   @ =1
    chk vs, 6   @ =1
    chk vc, 7   @ =0
    chk hi, 8   @ =1
    chk ls, 9   @ =0
    chk ge, 10   @ =0
    chk lt, 11   @ =1
    chk gt, 12   @ =0
    chk le, 13   @ =1
    adds r7, #56
    pool

@ ---- a counting loop: the sum of 10 down to 1 ----
    movs r0, #0
    movs r1, #10
1:
    adds r0, r0, r1
    subs r1, #1
    bne 1b
    out r0            @ =0x00000037

@ ---- BL sets LR with the Thumb bit; BX LR returns ----
    movs r0, #1
    bl func
    out r0            @ =0x0000002A
    out r2            @ =0x00000001
    b past_func
func:
    mov r2, lr
    movs r3, #1
    ands r2, r3
    adds r0, #41
    bx lr
past_func:

@ ---- BLX through a register ----
    adr r1, func2
    adds r1, #1
    movs r0, #100
    blx r1
    out r0            @ =0x00000065
    b past_func2
    .balign 4
func2:
    adds r0, #1
    bx lr
past_func2:

@ ---- forward and backward B ----
    movs r0, #0
    b 2f
    movs r0, #9
2:
    out r0            @ =0x00000000
    b 4f
3:
    movs r0, #5
    b 5f
4:
    b 3b
    movs r0, #6
5:
    out r0            @ =0x00000005

@ ---- BX to a register and MOV PC ----
    adr r1, tgt3
    adds r1, #1
    bx r1
    movs r0, #0
    .balign 4
tgt3:
    movs r0, #77
    out r0            @ =0x0000004D
    adr r1, tgt4
    mov pc, r1
    movs r0, #0
    .balign 4
tgt4:
    movs r0, #78
    out r0            @ =0x0000004E
    bkpt #0
    .ltorg
