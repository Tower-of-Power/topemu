| SPDX-License-Identifier: MPL-2.0
    .long 0x7fff0,start
start:
    move.w #0xface,0x080002      | holds /AS while Main owns both banks
    move.b #5,0xff8003           | split, Main bank 1, Sub bank 0
    move.w #0xabcd,0x0c0000
    move.w #0x1111,0xff8020
poll:
    btst #1,0xff8003
    beq.s poll
    move.b #4,0xff8003           | exchange banks
    move.w 0x0c0000,0xff8022
    move.w #0x2222,0xff8024
    stop #0x2700
