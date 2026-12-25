; SPDX-License-Identifier: MPL-2.0
;
; GPU interrupt 1 handler for CD_init (standard transfer, 224-byte block).
;
; Documented register contract (crates/top-core/src/jag/cd_bios.rs):
; - Block size <= 224 bytes, long-aligned in GPU RAM.
; - Clobbers only bank-0 R28-R31 (R31 restored on return).
; - Uses at most 16 longs of interrupt stack (this routine uses 5: return PC
;   plus R24-R27).
; - Entered from vector $F03010 with R30 = block + 12.

        .equ    G_FLAGS,  $F02100
        .equ    JINTCTRL, $F10020
        .equ    BUTCH,    $DFFF00
        .equ    FIFO_A,   $DFFF24

block:
        .long   0               ; +0  ptr: last long written (buf_start - 4 initially)
        .long   0               ; +4  end: end address from CD_read A1
        .long   0               ; +8  err: ptr at latest read error, or 0

entry:
        movei   #G_FLAGS, r28
        load    (r28), r29      ; preserve caller's G_FLAGS (including bank)
        subq    #4, r31
        store   r24, (r31)
        subq    #4, r31
        store   r25, (r31)
        subq    #4, r31
        store   r26, (r31)
        subq    #4, r31
        store   r27, (r31)
        subq    #12, r30        ; r30 = block base

        movei   #BUTCH, r24
        load    (r24), r25      ; r25 = BUTCH control | status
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
        store   r26, (r27)      ; record latest error position

no_err:
        move    r30, r27
        addq    #4, r27
        load    (r27), r28      ; r28 = end
        cmp     r28, r26        ; C=1 if ptr < end, C=0 if ptr >= end
        jr      cs, copy_start
        nop
        bclr    #0, r25         ; reached end: stop future Butch interrupts
        store   r25, (r24)

copy_start:
        movei   #FIFO_A, r24
        move    r24, r25
        addq    #4, r25         ; $DFFF28
        moveq   #4, r27         ; 4 pairs = 8 longs = 32 bytes

copy_loop:
        load    (r24), r28
        addqt   #4, r26
        store   r28, (r26)
        load    (r25), r28
        addqt   #4, r26
        store   r28, (r26)
        subq    #1, r27
        jr      ne, copy_loop
        nop
        store   r26, (r30)      ; publish updated ptr

epilogue:
        movei   #JINTCTRL, r24
        moveq   #1, r28
        bset    #8, r28         ; $0101: clear EINT0 latch, keep EINT0 enabled
        storew  r28, (r24)

        load    (r31), r27
        addq    #4, r31
        load    (r31), r26
        addq    #4, r31
        load    (r31), r25
        addq    #4, r31
        load    (r31), r24
        addq    #4, r31

        movei   #G_FLAGS, r30
        bclr    #3, r29         ; clear IMASK
        bset    #10, r29        ; clear GPU IRQ1 latch
        load    (r31), r28      ; interrupted PC - 2
        addq    #2, r28
        addq    #4, r31
        jump    t, (r28)
        store   r29, (r30)      ; delay slot: restore G_FLAGS and register bank

        ; --- Cold path: DSA reply (seek completed or error) ---
rx_irq:
        move    r24, r26
        addq    #4, r26         ; $DFFF04 DSCNTRL
        load    (r26), r27
        addq    #6, r26         ; $DFFF0A DS_DATA
        loadw   (r26), r27
        btst    #10, r27        ; $04xx error reply?
        jr      eq, seek_ok
        bclr    #5, r25         ; always turn off RX_FULL interrupt

        bclr    #0, r25         ; error: stop Butch interrupts, leave FIFO off
        jr      t, rx_done
        store   r25, (r24)

seek_ok:
        bset    #1, r25         ; enable FIFO_HALF interrupt (master stays on)
        store   r25, (r24)
        move    r24, r26
        addq    #16, r26        ; $DFFF10 I2CNTRL
        load    (r26), r27
        bset    #2, r27         ; enable FIFO_FEED
        store   r27, (r26)

rx_done:
        movei   #(epilogue - block), r28
        add     r30, r28
        jump    t, (r28)
        nop
        .align  4
