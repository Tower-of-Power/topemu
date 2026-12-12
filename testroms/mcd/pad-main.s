| SPDX-License-Identifier: MPL-2.0
| Two consecutive six-button acquisitions without an idle interval.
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
    lea 0xa10003,%a0
    move.b #64,(%a0)
    move.b #64,6(%a0)
    moveq #0,%d2
    moveq #1,%d5
acquire:
    move.w #500,%d4
retry:
    bsr.s sample
    tst.b %d0
    dbeq %d4,retry
    bne.s done
    bsr.s sample
    cmpi.b #15,%d0
    bne.s done
    lsl.w #4,%d2
    or.w %d1,%d2
    dbra %d5,acquire
    move.w %d2,0xa12010
done:
    bra.s done
| Return high and low nibbles, allowing four NOPs for each level.
sample:
    move.b #64,(%a0)
    .rept 4
    nop
    .endr
    moveq #15,%d1
    and.b (%a0),%d1
    move.b #0,(%a0)
    .rept 4
    nop
    .endr
    moveq #15,%d0
    and.b (%a0),%d0
    rts
payload:
    .incbin "pad-sub.bin"
payload_end:
