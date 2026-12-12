| SPDX-License-Identifier: MPL-2.0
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
done:
    bra.s done
    .align 2
payload:
    .incbin "drive-sub.bin"
payload_end:
