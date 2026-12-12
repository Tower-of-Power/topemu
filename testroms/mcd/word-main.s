| SPDX-License-Identifier: MPL-2.0
    .long 0xfffff0,start
    .org 0x200
start:
    move.w #0x9876,0x600000
    movea.l #payload,%a0
    movea.l #0x420000,%a1
    move.w #(payload_end-payload)/2-1,%d0
upload:
    move.w (%a0)+,(%a1)+
    dbra %d0,upload
    move.b #1,0xa12001
    move.w #100,%d0
delay:
    dbra %d0,delay
    move.b #2,0xa12003
wait_sub:
    cmpi.w #0x1111,0xa12020
    bne.s wait_sub
    move.w 0x600000,0xa12010
    move.b #0,0xa12003
wait_swap:
    cmpi.w #0x2222,0xa12024
    bne.s wait_swap
    move.w 0x600000,0xa12012
    move.w #0x3456,0x600002
    move.w #0x8114,0xc00004
    move.w #0x8f02,0xc00004
    move.w #0x9302,0xc00004
    move.w #0x9400,0xc00004
    move.w #0x9500,0xc00004
    move.w #0x9600,0xc00004
    move.w #0x9730,0xc00004
    move.l #0x40000080,0xc00004
    move.l #0x00000000,0xc00004  | VRAM read, address zero
    move.w 0xc00000,0xa12014
    move.w 0xc00000,0xa12016
done:
    bra.s done
    .align 2
payload:
    .incbin "word-sub.bin"
payload_end:
