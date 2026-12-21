@ SPDX-License-Identifier: MPL-2.0
@ Toolchain smoke fixture: ARM entry, interworking branch, Thumb loop.
@ Stores 1+2+...+10 = 55 at the start of EWRAM. It has no cartridge header,
@ so it is not a bootable cartridge.

        .syntax unified
        .cpu    arm7tdmi
        .section .text
        .global _start

        .arm
_start:
        adr     r0, thumb_sum + 1
        bx      r0

        .thumb
        .thumb_func
thumb_sum:
        movs    r0, #0
        movs    r1, #10
1:      adds    r0, r0, r1
        subs    r1, r1, #1
        bne     1b
        ldr     r2, =0x02000000
        str     r0, [r2]
2:      b       2b
        .pool
