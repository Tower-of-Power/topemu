| SPDX-License-Identifier: MPL-2.0
    .long 0x7fff0,start
start:
    move.w #16,0xff8032
    move.w #4,0xff8036
    move.w #0x0200,0xff8042
    move.w #4,0xff8044
    clr.w 0xff8046
    clr.w 0xff8048
    move.w #9,0xff804a
wait_toc:
    cmpi.b #14,0xff8041          | checksum of the complete reading-TOC reply
    bne.s wait_toc
    move.w #0x0300,0xff8042      | play 00:02:19, audio INDEX 01
    clr.w 0xff8044
    move.w #2,0xff8046
    move.w #0x0109,0xff8048
    clr.w 0xff804a               | 3+2+1+9 = 15
    stop #0x2700
