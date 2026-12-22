@ SPDX-License-Identifier: MPL-2.0
@ Synthetic MultiBoot sender: the Game Pak program of the host GBA that
@ uploads a .mb image over the cable (crates/top-core/src/gba/multiboot.rs).
@ It runs the discovery and header exchanges of README notes 14 and 15, then
@ hands the payload to the BIOS with SWI 25. Built by build.sh --sender.
@
@ The host appends, after padding this code to 300h bytes:
@   2F8h  word   SWI 25 mode: 0 Normal32 256 KHz, 1 Multiplayer, 2 Normal32 2 MHz
@   2FCh  word   payload length in bytes (without the header)
@   300h  C0h    image header
@   3C0h  ...    payload
@ Status word at 02000000h: 1 after a confirmed upload, 2 after a failed one.

    .syntax unified
    .cpu    arm7tdmi
    .arm

    .equ ROM,        0x08000000
    .equ MODE_SLOT,  ROM + 0x2F8
    .equ LEN_SLOT,   ROM + 0x2FC
    .equ HEADER,     ROM + 0x300
    .equ PAYLOAD,    ROM + 0x3C0
    .equ STATUS,     0x02000000
    .equ PARAMS,     0x02000020
    .equ GAP_TURNS,  151
    .equ WAIT_TURNS, 0x1000
    .equ PALETTE,    0x81

@ r4 = 04000100, r5 = mode, r6 = halfwords left, r7 = header pointer.
    .text
    .global _start
_start:
    ldr     r4, =0x04000100
    ldr     r0, =MODE_SLOT
    ldr     r5, [r0]

restart:
    mov     r0, #0
    strh    r0, [r4, #0x34]             @ RCNT
    cmp     r5, #1
    ldreq   r0, =0x2003                 @ Multiplayer, 115200
    ldrne   r0, =0x1001                 @ Normal32, internal, 256 KHz
    cmp     r5, #2
    ldreq   r0, =0x1003                 @ Normal32, internal, 2 MHz
    strh    r0, [r4, #0x28]

@ Probe until the receiver answers, then require 15 more good answers.
probe:
    ldr     r0, =0x6200
    bl      xfer
    ldr     r1, =0x7202
    cmp     r0, r1
    bne     probe
    mov     r6, #15
1:
    ldr     r0, =0x6200
    bl      xfer
    ldr     r1, =0x7202
    cmp     r0, r1
    bne     restart
    subs    r6, r6, #1
    bne     1b

    ldr     r0, =0x6102
    bl      xfer
    ldr     r1, =0x7202
    cmp     r0, r1
    bne     restart

    ldr     r7, =HEADER
    mov     r6, #0x60
header:
    ldrh    r0, [r7], #2
    bl      xfer
    mov     r1, #2
    orr     r1, r1, r6, lsl #8          @ NN00 + x
    cmp     r0, r1
    bne     restart
    subs    r6, r6, #1
    bne     header

    ldr     r0, =0x6200
    bl      xfer
    cmp     r0, #2
    bne     restart
    ldr     r0, =0x6202
    bl      xfer
    ldr     r1, =0x7202
    cmp     r0, r1
    bne     restart
    ldr     r0, =(0x6300 | PALETTE)
    bl      xfer
    ldr     r1, =0x7202
    cmp     r0, r1
    bne     restart
    ldr     r0, =(0x6300 | PALETTE)
    bl      xfer
    lsr     r1, r0, #8
    cmp     r1, #0x73
    bne     restart
    and     r6, r0, #0xFF               @ cc
    add     r7, r6, #0x0F               @ 11h + cc + FFh + FFh, mod 100h
    and     r7, r7, #0xFF               @ hh
    orr     r0, r7, #0x6400
    bl      xfer
    lsr     r1, r0, #8
    cmp     r1, #0x73
    bne     restart

    ldr     r2, =PARAMS
    mov     r0, #0
    mov     r1, #0
1:
    str     r0, [r2, r1]
    add     r1, r1, #4
    cmp     r1, #0x4C
    blo     1b
    strb    r7, [r2, #0x14]             @ hh
    strb    r6, [r2, #0x19]             @ cc1
    mov     r0, #0xFF
    strb    r0, [r2, #0x1A]
    strb    r0, [r2, #0x1B]
    mov     r0, #PALETTE
    strb    r0, [r2, #0x1C]
    mov     r0, #2                      @ receiver 1
    strb    r0, [r2, #0x1E]
    ldr     r0, =PAYLOAD
    str     r0, [r2, #0x20]
    ldr     r1, =LEN_SLOT
    ldr     r1, [r1]
    add     r0, r0, r1
    str     r0, [r2, #0x24]

    mov     r0, r2
    mov     r1, r5
    swi     0x250000                    @ MultiBoot
    ldr     r1, =STATUS
    cmp     r0, #0
    moveq   r0, #1
    movne   r0, #2
    str     r0, [r1]
    bne     restart
done:
    b       done

@ One exchange as parent: send r0, return the receiver's halfword in r0, or
@ all ones when the round does not complete. Clobbers r1 and r12.
xfer:
    mov     r12, #GAP_TURNS
1:
    subs    r12, r12, #1
    bne     1b
    cmp     r5, #1
    strheq  r0, [r4, #0x2A]
    strne   r0, [r4, #0x20]
    ldrh    r1, [r4, #0x28]
    orr     r1, r1, #0x80
    strh    r1, [r4, #0x28]
    mov     r12, #WAIT_TURNS
2:
    ldrh    r1, [r4, #0x28]
    tst     r1, #0x80
    beq     3f
    subs    r12, r12, #1
    bne     2b
    bic     r1, r1, #0x80
    strh    r1, [r4, #0x28]
    mvn     r0, #0
    bx      lr
3:
    ldrh    r0, [r4, #0x22]
    bx      lr

    .ltorg
