; SPDX-License-Identifier: MPL-2.0
;
; GPU interrupt 1 handler for CD_initm (marker search + circular buffer,
; 336-byte block).
;
; Documented register contract (crates/top-core/src/jag/cd_bios.rs):
; - Block size <= 336 bytes, long-aligned in GPU RAM.
; - Clobbers only bank-0 R28-R31 (R31 restored on return).
; - Uses at most 16 longs of interrupt stack (this routine uses 6: return PC
;   plus R23-R27).
; - Entered from vector $F03010 with R30 = block + 24.

        .equ    G_FLAGS,  $F02100
        .equ    JINTCTRL, $F10020
        .equ    BUTCH,    $DFFF00

block:
        .long   0               ; +0  ptr: last long written (buf_start - 4 initially)
        .long   0               ; +4  end: end address from CD_read A1
        .long   0               ; +8  err: ptr at latest read error, or 0
        .long   0               ; +12 marker_left: 16 down to 0
        .long   0               ; +16 marker: longword from CD_read D1
        .long   0               ; +20 wrap_mask: !(1 << D2) or $FFFFFFFF

entry:
        movei   #G_FLAGS, r28
        load    (r28), r29
        subq    #4, r31
        store   r23, (r31)
        subq    #4, r31
        store   r24, (r31)
        subq    #4, r31
        store   r25, (r31)
        subq    #4, r31
        store   r26, (r31)
        subq    #4, r31
        store   r27, (r31)
        subq    #24, r30        ; r30 = block base

        movei   #BUTCH, r24
        load    (r24), r25
        movei   #(rx_irq - block), r28
        add     r30, r28
        btst    #13, r25        ; DSA RX_FULL?
        jump    ne, (r28)
        move    r30, r27        ; delay slot: r27 = block base

        ; --- FIFO half-full interrupt ---
        btst    #14, r25        ; uncorrectable CIRC error?
        jr      eq, no_err
        addq    #8, r27         ; delay slot: r27 = block + 8 (err)
        load    (r30), r26
        store   r26, (r27)

no_err:
        addq    #4, r27         ; r27 = block + 12 (marker_left)
        load    (r27), r26
        addq    #32, r24
        addq    #4, r24         ; r24 = $DFFF24 (FIFO A)
        moveq   #12, r25        ; $DFFF24 ^ 12 == $DFFF28 (FIFO B)
        moveq   #8, r27         ; 8 longs per FIFO interrupt
        movei   #(search_start - block), r28
        add     r30, r28
        cmpq    #0, r26
        jump    ne, (r28)
        nop

        ; Copy R27 longs from alternating FIFO ports (R24, toggle R25) to DRAM.
do_copy:
        load    (r30), r26      ; r26 = ptr
        move    r30, r23
        addq    #20, r23
        load    (r23), r23      ; r23 = wrap_mask

copy_loop:
        load    (r24), r28
        xor     r25, r24
        addqt   #4, r26
        and     r23, r26
        subq    #1, r27
        jr      ne, copy_loop
        store   r28, (r26)      ; delay slot: store each long

        move    r30, r27
        addq    #4, r27
        load    (r27), r28      ; r28 = end
        cmp     r28, r26
        jr      cs, epilogue
        store   r26, (r30)      ; delay slot: publish updated ptr
        movei   #BUTCH, r24
        load    (r24), r25
        bclr    #0, r25         ; ptr >= end: stop future Butch interrupts
        store   r25, (r24)

epilogue:
        movei   #JINTCTRL, r24
        moveq   #1, r28
        bset    #8, r28
        storew  r28, (r24)

        load    (r31), r27
        addq    #4, r31
        load    (r31), r26
        addq    #4, r31
        load    (r31), r25
        addq    #4, r31
        load    (r31), r24
        addq    #4, r31
        load    (r31), r23
        addq    #4, r31

        movei   #G_FLAGS, r30
        bclr    #3, r29
        bset    #10, r29
        load    (r31), r28
        addq    #2, r28
        addq    #4, r31
        jump    t, (r28)
        store   r29, (r30)

        ; --- Cold path: marker search (R26 = marker_left > 0) ---
search_start:
        move    r30, r23
        addq    #16, r23
        jr      t, search_loop
        load    (r23), r23      ; delay slot: r23 = marker

reset_cnt:
        jr      t, check_more
        moveq   #16, r26

search_loop:
        load    (r24), r28
        xor     r25, r24
        cmp     r23, r28
        jr      ne, reset_cnt
        subq    #1, r27
        subq    #1, r26
        jr      eq, matched
        move    r30, r28        ; delay slot: r28 = block base

check_more:
        cmpq    #0, r27
        jr      ne, search_loop
        move    r30, r28        ; delay slot: r28 = block base

        addq    #12, r28
        jr      t, to_epilogue_s
        store   r26, (r28)

matched:
        addq    #12, r28
        cmpq    #0, r27
        jr      eq, to_epilogue_s
        store   r26, (r28)      ; delay slot: marker_left = 0
        movei   #(do_copy - block), r28
        add     r30, r28
        jump    t, (r28)
        nop

to_epilogue_s:
        movei   #(epilogue - block), r28
        add     r30, r28
        jump    t, (r28)
        nop

        ; --- Cold path: DSA reply ---
rx_irq:
        move    r24, r26
        addq    #4, r26         ; $DFFF04 DSCNTRL
        load    (r26), r27
        addq    #6, r26         ; $DFFF0A DS_DATA
        loadw   (r26), r27
        btst    #10, r27        ; $04xx error reply?
        jr      eq, seek_ok
        bclr    #5, r25

        bclr    #0, r25
        jr      t, to_epilogue
        store   r25, (r24)

seek_ok:
        bset    #1, r25
        store   r25, (r24)
        addq    #6, r26         ; $DFFF0A + 6 = $DFFF10 I2CNTRL
        load    (r26), r27
        bset    #2, r27
        store   r27, (r26)

to_epilogue:
        movei   #(epilogue - block), r28
        add     r30, r28
        jump    t, (r28)
        nop
        .align  4
