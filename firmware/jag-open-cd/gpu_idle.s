; SPDX-License-Identifier: MPL-2.0
;
; Minimal GPU main loop run by the open CD loader while CD_initm services
; Butch interrupts on GPU IRQ1. Sets R31 to the top of a 16-long interrupt
; stack at $F030C0..$F030FF and idles until the loader stops the GPU.

        .equ    STACK_TOP, $F03100

        movei   #STACK_TOP, r31
idle:
        jr      t, idle
        nop
        .align  4
