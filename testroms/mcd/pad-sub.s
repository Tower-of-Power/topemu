| SPDX-License-Identifier: MPL-2.0
    .long 0x7fff0,start
start:
    move.w 0xff8010,%d0
    beq.s start
    ori.w #0x6000,%d0
    move.w %d0,0xff8020
    stop #0x2700
