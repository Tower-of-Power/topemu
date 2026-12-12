| SPDX-License-Identifier: MPL-2.0
| M-F1 fixture. Sample port 1 once per field and reflect it in the backdrop.
    .section .text
    .globl reset
    .long 0xffff00, reset
    .rept 62
    .long idle
    .endr

    .org 0x100,0x20
    .ascii "SEGA MEGA DRIVE "
    .org 0x120,0x20
    .ascii "TOP FRONTEND GATE"
    .org 0x150,0x20
    .ascii "TOP FRONTEND GATE"
    .org 0x180,0x20
    .ascii "GM 00093004-00"
    .org 0x190,0x20
    .ascii "J"
    .org 0x1a0,0x20
    .long 0,0x7fff,0xff0000,0xffffff
    .org 0x1f0,0x20
    .ascii "JUE"
    .org 0x200,0x20

reset:
    move.w #0x2700,sr
    move.b #0x40,0xa10009
    move.b #0x40,0xa10003
    lea 0xc00004,a0
    move.w #0x8004,(a0)
    move.w #0x8104,(a0)
    move.w #0x8700,(a0)
    .ifndef COMPAT_SWEEP
    move.w #0x8c81,(a0)
    .endif
    move.w #0x8f02,(a0)
    move.l #0x40000000,(a0)
    move.w #32767,d1
clear_vram:
    move.w #0,-4(a0)
    dbra d1,clear_vram
    .ifdef COMPAT_SWEEP
    | Reserve tile 0 as transparent, put one opaque tile into plane A.
    move.w #0x8230,(a0)
    move.l #0x40200000,(a0)
    .rept 16
    move.w #0x1111,-4(a0)
    .endr
    move.l #0x40000003,(a0)
    move.w #1,-4(a0)
    move.l #0xc0020000,(a0)
    move.w #0x00ee,-4(a0)

    | Reuse the full-machine fixture's PSG tone and start display in blanking.
    move.b #0x86,0xc00011
    move.b #0x0a,0xc00011
    move.b #0x92,0xc00011
wait_deep_blank:
    cmpi.b #0xea,4(a0)
    bne.s wait_deep_blank
    move.w #0x2000,sr
    .endif
    move.w #0x8144,(a0)

wait_active:
    move.w (a0),d0
    btst #3,d0
    bne.s wait_active
wait_blank:
    move.w (a0),d0
    btst #3,d0
    beq.s wait_blank
sample_pad:
    moveq #0,d0
    move.b 0xa10003,d0
    not.b d0
    andi.w #0x003f,d0
    move.b d0,0xff0000
    lsl.w #1,d0
    ori.w #0x0600,d0
    move.l #0xc0000000,(a0)
    move.w d0,-4(a0)
    bra.s wait_active

idle:
    stop #0x2700
    bra.s idle
    .org 0x8000
