| SPDX-License-Identifier: MPL-2.0
| All entries, including the failure address, belong to this fixture.
.section .overlay,"a"
.long 0xfffffc,writer
.rept 62
.long failure
.endr

.section .cart,"a"
.org 0x100
.ascii "SEGA 32X        "
.org 0x1a0
.long 0,0x100203,0xff0000,0xffffff
.ascii "RA"
.byte 0xf8,0x20
.long 0x200001,0x20ffff
.org 0x1f0
.ascii "U"
.org 0x200
.long 0x424b3030
.org 0x100200
.long 0x424b3031

.section .writer,"ax"
.equ COMM,0xa15120
.equ BK,0xa15105
.equ RV,0xa15107
.equ RESULTS,0xff0000
.equ SRAM_CTRL,0xa130f1
.equ SRAM_RECORD,0x200003
.equ SAVE_SIZE,32
writer:
    cmpi.w #0x4d31,COMM
    bne.s writer
    cmpi.w #0x5332,COMM+4
    bne.s writer
    cmpi.w #0x7e,COMM+2
    bne.w failure
    cmpi.w #0x85,COMM+6
    bne.w failure
    move.b #1,BK
    cmpi.l #0x424b3031,0x900200
    bne.w failure
    clr.b BK
    cmpi.l #0x424b3030,0x900200
    bne.w failure
    move.b #1,RV
    cmpi.l #0x424b3030,0x200
    bne.w failure
    lea record(pc),a0
    lea RESULTS,a1
    moveq #7,d0
1:  move.l (a0)+,(a1)+
    dbra d0,1b
    move.b 0xa10001,RESULTS+5
    bsr.w save_results
    tst.b d0
    beq.w failure
done:
    bra.s done
.include "save-results.inc"
record:
    .ascii "TOPR"
    .byte 1,0
    .word 5,1,SAVE_SIZE,1,0
    .word 0,0,0,0,0,0,0,2
.org 0x200
failure:
    bra.s failure

| Two independent entry points for the dual-port lane tests. Both issue
| the same instruction stream, apart from the addressed lane.
.org 0x300
    move.b #0xa5,COMM+6
    bra.s .
.org 0x320
    move.b #0xa5,COMM+7
    bra.s .

| First access after changing ADEN must select the native cartridge.
.org 0x340
    move.b #2,0xa15101
    move.w 0,d0
    bra.s .
