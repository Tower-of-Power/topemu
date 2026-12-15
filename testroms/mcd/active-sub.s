| SPDX-License-Identifier: MPL-2.0
| Sustain private PRG fetches and publish a changing value in the status mailbox.
    .long 0x7fff0,start
start:
    moveq #0,%d0
again:
    moveq #31,%d1
work:
    addq.w #1,%d0
    eor.w %d1,%d0
    dbra %d1,work
    move.w %d0,0xff8020
    bra.s again
