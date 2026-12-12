| SPDX-License-Identifier: MPL-2.0
    .long 0x7fff0,start
    .org 26*4
    .long irq2,irq3
    .org 0x80
start:
    move.w #0x2000,%sr
    move.w #0x000c,0xff8032
    move.w #0xdead,0x1fe
    move.w #0xcafe,0x200
    move.w #0xffff,0xff8010
    move.b #0x5a,0xff800e
    move.w #0xa5a5,0xff804e
    move.b #0xf5,0xff804c
    move.w 0xff8050,0xff8026
    move.b #3,0xff8000
    move.w #1,0xff8030
    move.w 0xff8010,%d0
    addq.w #1,%d0
    move.w %d0,0xff8020
spin:
    cmpi.w #0x51ac,0xff8012
    bne.s spin
wait_timer:
    tst.w 0xff8024
    beq.s wait_timer
    move.w #0,0xff8030
    move.w #0x9999,0xff8028
    stop #0x2700
    bra.s spin
irq2:
    move.w #0x1ac2,0xff8022
    rte
irq3:
    addq.w #1,0xff8024
    rte
