| SPDX-License-Identifier: MPL-2.0
| Store all multi-byte values big-endian on the odd SRAM lane. Invalidate the
| old magic before updating the record, and publish new magic last.
save_results:
    lea RESULTS,a0
    moveq #0,d0
    move.w #SAVE_SIZE-1,d1
1:
    moveq #0,d2
    move.b (a0)+,d2
    add.w d2,d0
    dbra d1,1b
    move.w d0,RESULTS+14

    move.b #1,SRAM_CTRL
    lea SRAM_RECORD,a1
    move.b #0,(a1)
    lea RESULTS+4,a0
    lea 8(a1),a1
    move.w #SAVE_SIZE-5,d1
2:
    move.b (a0)+,(a1)
    addq.l #2,a1
    dbra d1,2b
    lea RESULTS,a0
    lea SRAM_RECORD,a1
    moveq #3,d1
3:
    move.b (a0)+,(a1)
    addq.l #2,a1
    dbra d1,3b
    lea RESULTS,a0
    lea SRAM_RECORD,a1
    move.w #SAVE_SIZE-1,d1
4:
    move.b (a1),d0
    addq.l #2,a1
    cmp.b (a0)+,d0
    dbne d1,4b
    seq d0                       | keep readback result for the console
    move.b #0,SRAM_CTRL
    rts
