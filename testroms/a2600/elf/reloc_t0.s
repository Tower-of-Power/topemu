@ SPDX-License-Identifier: MPL-2.0
@ Loader fixture (issue #425), Armv6-M. One section of each class with one relocation of each
@ Tier 0 type. The Rust loader tests (crates/top-a2600/src/cart/elf/tests) derive the expected
@ words from the layout rules of the header of cart/elf.rs: sections keep file order inside
@ their segment, each starts at the next multiple of its alignment, bss follows the data.
    .syntax unified
    .thumb

    .section .text.main,"ax",%progbits
    .p2align 2
    .global elf_main
    .thumb_func
elf_main:                       @ text +0
    push    {lr}                @ text +0
    bl      vcsNop2             @ text +2: R_ARM_THM_CALL, host symbol, addend -4
    bl      helper              @ text +6: R_ARM_THM_CALL, symbol in another section
    pop     {pc}                @ text +10 (the section is 12 bytes)

    .section .text.helper,"ax",%progbits
    .p2align 2
    .global helper
    .thumb_func
helper:                         @ text +12 (the previous section is 12 bytes)
    movs    r0, #1
    bx      lr

    .data
    .p2align 2
    .global table
table:                          @ data +0
    .word   helper              @ data +0: R_ARM_ABS32 to a Thumb function (bit 0 set)
    .word   vcsLda2             @ data +4: R_ARM_ABS32 to a host function
    .word   sentinel + 8        @ data +8: R_ARM_ABS32 with an addend, into rodata
    .word   maybe               @ data +12: R_ARM_ABS32 to a weak undefined symbol
    .word   ReverseByte         @ data +16: R_ARM_ABS32 to a host table
    .word   sentinel - .        @ data +20: R_ARM_REL32 (place = data + 20)
    .word   buffer              @ data +24: R_ARM_ABS32 to bss
    .weak   maybe

    .section .rodata.sentinel,"a",%progbits
    .p2align 3
    .global sentinel
sentinel:                       @ rodata +0
    .word   0x11111111
    .word   0x22222222
    .word   0x33333333

    .bss
    .p2align 4
    .global buffer
buffer:                         @ bss: after .data (28), the pre-init (4) and init (8) arrays, aligned to 16
    .space  40

    .section .preinit_array,"aw",%preinit_array
    .word   first(target1)

    .section .init_array,"aw",%init_array
    .word   second(target1)
    .word   0

    .section .text.init,"ax",%progbits
    .p2align 1
    .thumb_func
first:
    bx      lr
    .thumb_func
second:
    bx      lr
