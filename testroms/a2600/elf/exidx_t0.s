@ SPDX-License-Identifier: MPL-2.0
@ Loader fixture (issue #425), Armv6-M: unwind tables. A compiler run without
@ -fno-unwind-tables leaves .ARM.exidx behind with R_ARM_PREL31 relocations; the loader
@ ignores the section and its relocations silently (header section 2.1, note 1).
    .syntax unified
    .thumb
    .section .text.main,"ax",%progbits
    .p2align 1
    .global elf_main
    .thumb_func
    .fnstart
elf_main:
    bx      lr
    .cantunwind
    .fnend
