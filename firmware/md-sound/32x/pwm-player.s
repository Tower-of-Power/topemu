! SPDX-License-Identifier: 0BSD
! TopSound PWM player for an already-initialized SH-2 master.
! r4 = SDRAM address of pwm-data.bin, r15 = host stack, r0..r7 volatile.

        .text
        .global topsound_pwm
topsound_pwm:
        mov.l   ports,r5
        mov.l   comm,r6
        mov     #1,r0
        mov.b   r0,@(1,r6)
wait_start:
        mov.b   @r6,r0
        tst     #1,r0
        bt      wait_start
        mov.w   @r4,r0
        mov.w   r0,@(2,r5)
        mov.l   @(4,r4),r2      ! end offset, relative to payload address
        mov.l   @(8,r4),r3      ! loop offset, or all ones for a one-shot
        mov     r5,r6
        add     #4,r6
        mov     #12,r7
        mov     #5,r0
        mov.w   r0,@r5
next_pair:
        cmp/hs  r2,r7
        bf      wait_space
        cmp/pz  r3
        bf      drain
        mov     r3,r7
wait_space:
        mov.b   @r6,r0
        cmp/pz  r0             ! FULL sets the status byte sign bit
        bf      wait_space
        mov     r7,r0
        mov.w   @(r0,r4),r1
        add     #2,r0
        mov.w   @(r0,r4),r0
        mov.w   r1,@r6
        mov.w   r0,@(6,r5)
        bra     next_pair
        add     #4,r7
drain:
        mov.b   @r6,r0
        tst     #0x40,r0       ! EMPTY in the status byte
        bt      drain
        mov.w   @(2,r4),r0
        mov.w   r0,@(8,r5)     ! hold the idle duty width on underrun
        rts
        nop
        .align  2
ports:  .long   0x20004030
comm:   .long   0x20004020
