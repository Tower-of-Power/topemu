| SPDX-License-Identifier: MPL-2.0
| Run in work RAM across ADEN and RV. Copy the completed SH results to the
| cartridge's odd SRAM lane for a debugger-independent reference signature.
.long 0xfffffc,start
.org 0x100
.ascii "SEGA 32X        "
.org 0x1a0
.long 0,0xffff,0xff0000,0xffffff
.ascii "RA"
.byte 0xf8,0x20
.long 0x200001,0x2000ff
.org 0x1f0
.ascii "U"
.org 0x400
start:
    lea monitor(pc),a0
    lea 0xff0000,a1
    move.w #monitor_end-monitor-1,d0
1:  move.b (a0)+,(a1)+
    dbra d0,1b
    jmp 0xff0000
monitor:
    move.w #3,0xa15100
1:  cmpi.w #1,0xa15126
    bne.s 1b
    move.b #1,0xa15107
    move.b #1,0xa130f1
    lea 0x200001,a1
    moveq #1,d0
next:
    cmp.w 0xa1512a,d0
    bne.s next
    move.w 0xa15128,d1
    move.b d1,2(a1)
    lsr.w #8,d1
    move.b d1,(a1)
    addq.l #4,a1
    move.w d0,0xa1512c
    addq.w #1,d0
    cmpi.w #33,d0
    bne.s next
    move.b #0xa5,(a1)
2:  bra.s 2b
monitor_end:
.org 0xffff
.byte 0
