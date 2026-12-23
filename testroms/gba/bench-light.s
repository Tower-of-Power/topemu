@ SPDX-License-Identifier: MPL-2.0
@ A static mode 0 text screen with one background and a CPU that only
@ branches in ROM.
.arm
.syntax unified
.global _start
_start:
    b start
    .space 188
start:
    mov r12, #0x04000000
    mov r0, #0x06000000        @ 64 tiles, 4 bits per pixel: a counting pattern
    ldr r1, =0x01234567
    ldr r3, =0x11111111
    mov r2, #0x800
1:  str r1, [r0], #4
    add r1, r1, r3
    subs r2, r2, #4
    bne 1b
    ldr r0, =0x06004000        @ Map: each tile in turn
    mov r2, #0
2:  and r1, r2, #63
    strh r1, [r0], #2
    add r2, r2, #1
    cmp r2, #1024
    bne 2b
    mov r0, #0x05000000
    ldr r1, =0x7FFF0000
    mov r2, #8
3:  str r1, [r0], #4
    sub r1, r1, #0x00840000
    add r1, r1, #0x1F
    subs r2, r2, #1
    bne 3b
    mov r0, #0x0800            @ BG0: tiles 0, map 8
    strh r0, [r12, #8]
    mov r0, #0x0100            @ Mode 0, BG0
    strh r0, [r12]
4:  b 4b
    .ltorg
    .space 32                  @ Prefetch reads stay inside the image.
