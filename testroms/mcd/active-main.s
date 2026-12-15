| SPDX-License-Identifier: MPL-2.0
| Upload Sub, release its bus and repeatedly consume its mailbox.
    .long 0xfffff0,start
    .org 0x200
start:
    movea.l #payload,%a0
    movea.l #0x420000,%a1
    move.w #(payload_end-payload)/2-1,%d0
upload:
    move.w (%a0)+,(%a1)+
    dbra %d0,upload
    move.b #1,0xa12001
again:
    move.w 0xa12020,%d0
    add.w %d0,%d1
    move.w %d1,0xff0000
    bra.s again
    .align 2
payload:
    .incbin "active-sub.bin"
payload_end:
