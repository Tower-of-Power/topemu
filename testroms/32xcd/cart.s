| SPDX-License-Identifier: MPL-2.0
.include "layout.inc"
    .long MAIN_STACK,start
    .org 0x100
    .ascii "SEGA 32X        "
    .org 0x150
    .ascii "TOWER OF POWER C2 MODE 1"
    .org 0x190
    .ascii "JC"
    .org 0x1a0
    .long 0,cart_end-1,0xff0000,0xffffff
    .org 0x1f0
    .ascii "U"
    .org 0x3c0
    .ascii "TOP C2 MODE 1   "
    .long 0                         | version
    .long CART_PAYLOAD,SH_VECTORS_M,SH_LENGTH
    .long SH_ENTRY_M,SH_ENTRY_S,SH_VECTORS_M,SH_VECTORS_S
    .org 0x400
start:
    move.w #0x2700,sr
    lea runtime(pc),a0
    lea IP_RAM,a1
    move.w #(runtime_end-runtime)/2-1,d0
relocate:
    move.w (a0)+,(a1)+
    dbra d0,relocate
    jmp IP_RAM
    .org 0x800
runtime:
    .incbin "mode1-main.bin"
runtime_end:
    .org CART_PAYLOAD
    .incbin "sh-payload.bin"
cart_end:
