@ SPDX-License-Identifier: MPL-2.0
@ System fixture (issue #425), Armv6-M. A kernel written with the bus-stuffing functions: it
@ writes RIOT RAM and TIA, reads RAM back through the bus and keeps the 6507 busy in a NOP sled
@ that it renews with a JMP. The full-System tests check the RAM bytes, the byte the program
@ read, and that straight, split and restored runs agree.
@
@     $80  <- $5A        vcsWrite5            (LDA #$5A, STA $80)
@     COLUBK <- $2E      vcsLda2, vcsSta3
@     result <- RAM $80  vcsRead6             (LDA $80, NOP): the byte on the bus, in R0
@     $81  <- result     vcsWrite5
    .syntax unified
    .thumb

    .section .text.main,"ax",%progbits
    .p2align 2
    .global elf_main
    .thumb_func
elf_main:
    push    {r4, lr}
    movs    r0, #0x80
    movs    r1, #0x5a
    bl      vcsWrite5
    movs    r0, #0x2e
    bl      vcsLda2
    movs    r0, #0x09
    bl      vcsSta3
    movs    r0, #0x80
    bl      vcsRead6
    movs    r4, r0
    ldr     r1, =result
    strb    r0, [r1]
    movs    r0, #0x81
    movs    r1, r4
    bl      vcsWrite5
forever:
    movs    r0, #32
    bl      vcsNop2n
    bl      vcsJmp3
    b       forever
    .ltorg

    .data
    .p2align 2
    .global result
result:                         @ $0020_0000
    .word   0
