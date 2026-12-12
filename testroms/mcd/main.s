| SPDX-License-Identifier: MPL-2.0
| Mode 1 diagnostic. Every byte of PRG-RAM used by Sub is uploaded by Main.
    .long 0xfffff0, start
    .org 0x200
start:
    moveq #0,%d1
bank:
    move.b %d1,0xa12003
    move.w %d1,0x420400
    addi.w #0x40,%d1
    cmpi.w #0x100,%d1
    bne.s bank
    move.w #0x0100,0xa12002
    move.w #0xa55a,0x4201fe
    move.w #0x55aa,0x420200
    movea.l #payload,%a0
    movea.l #0x420000,%a1
    move.w #(payload_end-payload)/2-1,%d0
upload:
    move.w (%a0)+,(%a1)+
    dbra %d0,upload
    move.w #0x1234,0xa12010
    move.w #0x7531,0xa12020
    move.b #0xa5,0xa1200f
    move.b #1,0xa12001
wait_sub:
    cmpi.w #0x1235,0xa12020
    bne.s wait_sub
    move.b #1,0xa12000
wait_ack:
    btst #0,0xa12000
    bne.s wait_ack
    move.b #3,0xa12001
wait_grant:
    btst #1,0xa12001
    beq.s wait_grant
    move.w #0x6789,0x420402
    move.b #1,0xa12001
    move.w #0x51ac,0xa12012
wait_stopped:
    cmpi.w #0x9999,0xa12028
    bne.s wait_stopped
    | Allow the STOP instruction to retire before testing SBRQ.
    moveq #20,%d2
delay:
    dbra %d2,delay
    move.b #3,0xa12001
done:
    bra.s done
    .align 2
payload:
    .incbin "sub.bin"
payload_end:
