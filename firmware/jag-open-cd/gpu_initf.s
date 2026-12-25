; SPDX-License-Identifier: MPL-2.0
;
; GPU interrupt 1 handler for CD_initf (fast transfer, 216-byte block).
;
; Documented register contract (crates/top-core/src/jag/cd_bios.rs):
; - Block size <= 216 bytes, long-aligned in GPU RAM.
; - May clobber bank-0 R18-R31 (R31 restored on return).
; - Saves no registers on the stack and bursts 8 longs per FIFO interrupt.
; - Entered from vector $F03010 with R30 = block + 12.

        .equ    G_FLAGS,  $F02100
        .equ    JINTCTRL, $F10020
        .equ    BUTCH,    $DFFF00
        .equ    FIFO_A,   $DFFF24

block:
        .long   0               ; +0  ptr
        .long   0               ; +4  end
        .long   0               ; +8  err

entry:
        movei   #G_FLAGS, r28
        load    (r28), r29      ; preserve caller's G_FLAGS
        subq    #12, r30        ; r30 = block base

        movei   #BUTCH, r24
        load    (r24), r25
        movei   #(rx_irq - block), r28
        add     r30, r28
        btst    #13, r25        ; DSA RX_FULL?
        jump    ne, (r28)
        nop

        ; --- Hot path: FIFO half-full interrupt ---
        btst    #14, r25        ; uncorrectable CIRC error?
        jr      eq, no_err
        load    (r30), r26      ; r26 = current ptr
        move    r30, r27
        addq    #8, r27
        store   r26, (r27)

no_err:
        move    r30, r27
        addq    #4, r27
        load    (r27), r28      ; r28 = end
        cmp     r28, r26
        jr      cs, burst
        nop
        bclr    #0, r25
        store   r25, (r24)

burst:
        movei   #FIFO_A, r27
        move    r27, r28
        addq    #4, r28         ; $DFFF28

        ; Read 8 longs alternating $DFFF24 / $DFFF28 into R18-R25.
        load    (r27), r18
        load    (r28), r19
        load    (r27), r20
        load    (r28), r21
        load    (r27), r22
        load    (r28), r23
        load    (r27), r24
        load    (r28), r25

        addqt   #4, r26
        store   r18, (r26)
        addqt   #4, r26
        store   r19, (r26)
        addqt   #4, r26
        store   r20, (r26)
        addqt   #4, r26
        store   r21, (r26)
        addqt   #4, r26
        store   r22, (r26)
        addqt   #4, r26
        store   r23, (r26)
        addqt   #4, r26
        store   r24, (r26)
        addqt   #4, r26
        store   r25, (r26)
        store   r26, (r30)

epilogue:
        movei   #JINTCTRL, r24
        moveq   #1, r28
        bset    #8, r28
        storew  r28, (r24)

        movei   #G_FLAGS, r30
        bclr    #3, r29
        bset    #10, r29
        load    (r31), r28
        addq    #2, r28
        addq    #4, r31
        jump    t, (r28)
        store   r29, (r30)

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
        jr      t, rx_done
        store   r25, (r24)

seek_ok:
        bset    #1, r25
        store   r25, (r24)
        move    r24, r26
        addq    #16, r26        ; $DFFF10 I2CNTRL
        load    (r26), r27
        bset    #2, r27
        store   r27, (r26)

rx_done:
        movei   #(epilogue - block), r28
        add     r30, r28
        jump    t, (r28)
        nop
        .align  4
