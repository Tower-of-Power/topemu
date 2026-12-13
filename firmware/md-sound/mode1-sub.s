| SPDX-License-Identifier: 0BSD
| TopSound Mode 1 Sub CPU program. Copied by the 68000 cartridge startup.

        .text
        .long   0x7ffec,start
        .org    0x100
wave:   .long   0               | byte address, length, first field
length: .long   0
stream: .long   0
        .org    0x200

start:
        move.w  #0x2700,%sr
        lea     0xff8000,%a6
        lea     0xff0001,%a3
        movea.l wave(%pc),%a0
        move.l  length(%pc),%d5
        moveq   #0,%d4
        move.b  #0xff,16(%a3)   | leave channels stopped during the upload
        moveq   #5,%d0
stopped:
        dbra    %d0,stopped    | wait at least 49 Sub clocks before CTRL
bank:
        move.b  %d4,%d0
        ori.b   #0x80,%d0
        move.b  %d0,14(%a3)
        move.w  #50,%d0
quiet:  dbra    %d0,quiet
        lea     0x2000(%a3),%a1
        move.w  #4095,%d3
byte:
        tst.l   %d5
        beq.s   ready
        move.b  (%a0)+,(%a1)
        addq.l  #2,%a1
        subq.l  #1,%d5
        dbra    %d3,byte
        addq.b  #1,%d4
        cmpi.b  #16,%d4
        bcs.s   bank
ready:
        movea.l stream(%pc),%a5
        move.b  0xe(%a6),%d7
        move.b  #1,0xf(%a6)
wait:
        cmp.b   0xe(%a6),%d7
        beq.s   wait
        move.b  0xe(%a6),%d7
        move.b  %d7,0x7fff0     | field marker for authored L2 checks
        move.w  (%a5)+,%d0
        bmi.s   finish
        beq.s   next
        subq.w  #1,%d0
slot:
        move.w  #34,%d2
spacing:
        dbra    %d2,spacing
        moveq   #0,%d1
        move.b  (%a5)+,%d1
        move.b  (%a5)+,(%a3,%d1.w)
        dbra    %d0,slot
next:
        movea.l (%a5),%a5
        bra.s   wait

finish:
        move.b  #0xff,16(%a3)
park:
        stop    #0x2700
        bra.s   park
