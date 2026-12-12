| SPDX-License-Identifier: MPL-2.0
| Measure a fast 32-word DMA in H32 slots, then check its last colour.
    .long 0xfffff0,start
    .org 0x200
start:
    lea payload(%pc),%a0
    lea 0x420000,%a1
    move.w #(payload_end-payload)/2-1,%d0
upload:
    move.w (%a0)+,(%a1)+
    dbra %d0,upload
    move.b #1,0xa12001
    lea 0xc00004,%a0
    move.w #0x8114,(%a0)
    move.w #0x8f02,(%a0)
    move.l #0x93209400,(%a0)
| Start at FFFFE0. The low 16 source bits wrap halfway through.
    move.l #0x95f096ff,(%a0)
    move.w #0x977f,(%a0)
    move.w #0x0c4e,0xfe001e
| Keep both samples clear of the horizontal counter discontinuity.
wait:
    move.w 4(%a0),%d0
    cmpi.b #16,%d0
    bhs.s wait
    move.l #0xc0000080,(%a0)
    move.w 4(%a0),%d1
    sub.b %d0,%d1
    andi.w #255,%d1
    move.l #0x003e0020,(%a0)
    move.w -4(%a0),%d2
    andi.w #0x0eee,%d2
    move.w %d2,0xa12012
    move.w %d1,0xa12010
done:
    bra.s done
payload:
    .incbin "pad-sub.bin"
payload_end:
