| SPDX-License-Identifier: MPL-2.0
| Execute from MD work RAM so both sides of the RV transition can finish.
.long 0xfffffc,start
.org 0x100
.ascii "SEGA 32X        "
.org 0x1a0
.long 0,0xffff,0xff0000,0xffffff
.org 0x1f0
.ascii "U"
.org 0x300
.word 0x365a,0x42c7
.org 0x400
start:
    move.w #0x2700,sr
    lea monitor(pc),a0
    lea 0xff0000,a1
    move.w #monitor_end-monitor-1,d0
1:  move.b (a0)+,(a1)+
    dbra d0,1b
    jmp 0xff0000
monitor:
    move.w #3,0xa15100
    lea 0xa15120,a0
.ifdef rv
    move.b #1,0xa15107
.endif
.ifdef palette
    | MD VDP mode 5, display enabled. Indexed 32X mode, then grant FM.
    move.w #0x1357,0xa15202
    move.w #0x8174,0xc00004
    move.w #1,0xa15180
    move.w #0x8003,0xa15100
.endif
.ifdef fifo
    move.w #12,0xa15110
    move.w #4,0xa15106
    move.w #0x1234,0xa15112
    move.w #0x5678,0xa15112
.endif
.ifdef access
    move.w #8,0xa15110
    move.w #4,0xa15106
.endif
.ifdef restart
    move.b #1,0xa15107
.endif
    move.w #1,(a0)
1:  cmpi.w #2,2(a0)
    bne.s 1b
.ifdef access
    move.w #1,0xa1518a
    move.w #0x3456,0xa15112
    move.b #0x52,4(a0)
.endif
.ifdef irq
    move.w #1,0xa15102
.endif
.ifdef cut
    move.l #0x12345678,4(a0)
.endif
    move.w #3,10(a0)
.ifdef restart
2:  cmpi.w #4,2(a0)
    bne.s 2b
    .rept pad
    nop
    .endr
    move.w #1,0xa15100
    move.w 4(a0),12(a0)         | no completed load before reset
    clr.b 0xa15107
    move.w #5,10(a0)
    move.w #3,0xa15100
.endif
.ifdef rv
    | The master acknowledges before its blocking ROM load.
2:  cmpi.w #4,2(a0)
    bne.s 2b
    move.w #64,d0
3:  dbra d0,3b
    move.w 4(a0),12(a0)         | Did the blocked load return while RV was owned?
    clr.b 0xa15107
4:  cmpi.w #0x2a,4(a0)
    bne.s 4b
    move.w 4(a0),14(a0)         | Same observation after release, positive control
    move.w #5,10(a0)
.endif
.ifdef fifo
2:  cmpi.w #4,2(a0)
    bne.s 2b
    clr.w 0xa15106
    move.w #8,0xa15110
    move.w #4,0xa15106
    move.w #0x2468,0xa15112
    move.w #5,10(a0)
.endif
.ifdef palette
2:  cmpi.w #4,2(a0)
    bne.s 2b
    | Exercise the ownership change after the SH begins its active-line work.
    move.w #3,0xa15100
    move.w #0x37a2,0xa15202
    move.w #0x8003,0xa15100
    move.w #5,10(a0)
.endif
4:  bra.s 4b
monitor_end:
.org 0xffff
.byte 0
