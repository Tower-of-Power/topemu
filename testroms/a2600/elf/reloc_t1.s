@ SPDX-License-Identifier: MPL-2.0
@ Loader fixture (issue #425), Armv7-M: the Tier 1 relocations (MOVW, MOVT, B.W) and the `main`
@ entry fallback. The expected encodings are derived by hand from the Armv7-M ARM encodings T3
@ (MOVW, MOVT) and T4 (B.W); see the Rust loader tests.
    .syntax unified
    .thumb

    .section .text.main,"ax",%progbits
    .p2align 2
    .global main
    .thumb_func
main:                           @ text +0
    movw    r0, :lower16:target @ text +0: R_ARM_THM_MOVW_ABS_NC, data symbol
    movt    r0, :upper16:target @ text +4: R_ARM_THM_MOVT_ABS
    movw    r1, :lower16:vcsLda2 @ text +8: MOVW of a host function (bit 0 set)
    movt    r1, :upper16:vcsLda2 @ text +12: MOVT of the same
    b.w     vcsJmp3             @ text +16: R_ARM_THM_JUMP24, host symbol
    b.w     far                 @ text +20: R_ARM_THM_JUMP24, symbol in another section
    bx      lr                  @ text +24

    .section .text.far,"ax",%progbits
    .p2align 1
    .thumb_func
far:                            @ text +26
    bx      lr

    .data
    .p2align 2
    .word   0
target:                         @ data +4
    .word   0
