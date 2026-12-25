| SPDX-License-Identifier: MPL-2.0
|
| Resident part of the TopEmu open Jaguar CD ROM: the call table at $3000.
|
| Written from the call list (crates/top-core/src/jag/cd_bios.rs), the CD boot
| specification (docs/specs/jag/cd-boot.md) and the Butch specification
| (crates/top-butch/src/lib.rs). README.md lists every choice that those
| documents leave open.
|
| No call uses more than 64 bytes of the caller's stack, and none changes a
| register that is not in its documented list.

        .equ    STATUS,    0xdfff02     | high byte of BUTCH's low word
        .equ    TX_EMPTY,  4            | bit numbers in that byte
        .equ    RX_FULL,   5
        .equ    BUTCH,     0xdfff00
        .equ    DSCNTRL,   0xdfff04
        .equ    DS_DATA,   0xdfff0a
        .equ    I2CNTRL,   0xdfff12
        .equ    FIFO_A,    0xdfff24
        .equ    SERIAL_ON, 1            | bit masks in I2CNTRL
        .equ    TO_JERRY,  2
        .equ    FIFO_FEED, 4
        .equ    FIFO_HAVE, 4            | bit number in I2CNTRL low byte

        .equ    G_FLAGS,   0xf02100
        .equ    GPU_VEC1,  0xf03010
        .equ    JINTCTRL,  0xf10020

        .equ    BOOT_TOC,  0x2c00
        .equ    RECORDS,   128
        .equ    err_flag,  0x3e00
        .equ    pending,   0x3e04       | tag of the reply CD_ack waits for, or 0
        | About two seconds of polling, in case a tray change drops a reply.
        .equ    PATIENCE,  0x80000

        .text
        .macro  slot target
        .word   0x4ef9                  | jmp, spelled out: the assembler shortens it
        .long   \target
        .endm

table:  bra.w   cd_init
        .word   0x0405                  | the version, inside the first slot
        slot    cd_mode
        slot    cd_ack
        slot    cd_jeri
        slot    cd_spin
        slot    cd_stop
        slot    cd_mute
        slot    cd_umute
        slot    cd_paus
        slot    cd_upaus
        slot    cd_read
        slot    cd_uread
        slot    cd_setup
        slot    cd_ptr
        slot    cd_osamp
        slot    cd_getoc
        slot    cd_initm
        slot    cd_initf
        slot    cd_switch

        .globl  variant
variant:                                | $3072: 0=init, 1=initf, $ff=initm
        .byte   0
        .byte   0
        .globl  transfer
transfer:                               | $3074: the GPU block of the init calls
        .long   0
before: .long   0                       | fallback pointer before CD_init

| ---- GPU transfer setup ----

cd_init:
        lea     gpu_init(%pc),%a1
        move.w  #(gpu_init_end-gpu_init)/4-1,%d0
        clr.b   variant
        pea     12.w                    | header bytes before GPU entry
        bra.s   install_gpu

cd_initf:
        lea     gpu_initf(%pc),%a1
        move.w  #(gpu_initf_end-gpu_initf)/4-1,%d0
        move.b  #1,variant
        pea     12.w
        bra.s   install_gpu

cd_initm:
        lea     gpu_initm(%pc),%a1
        move.w  #(gpu_initm_end-gpu_initm)/4-1,%d0
        move.b  #-1,variant
        pea     24.w

| Copy the GPU block at A1 to A0, point GPU IRQ1 ($F03010) at A0 + header,
| clear any stale DSA latch, and enable GPU IRQ1 in G_FLAGS.
| Uses only A1 and D0; preserves A0 and all other registers.
install_gpu:
        move.l  %a0,-(%sp)              | (sp)=A0, 4(sp)=header size
        move.l  %a0,transfer
1:      move.l  (%a1)+,(%a0)+
        dbra    %d0,1b
        move.l  (%sp),%d0
        add.l   4(%sp),%d0              | entry = A0 + header size
        move.l  %d0,-(%sp)              | (sp)=entry_hi, 2(sp)=entry_lo
        move.w  #0x981e,%d0             | MOVEI #entry, R30 (low word first)
        swap    %d0
        move.w  2(%sp),%d0
        move.l  %d0,GPU_VEC1
        move.w  (%sp),%d0
        swap    %d0
        move.w  #0xd3c0,%d0             | JUMP T, (R30)
        move.l  %d0,GPU_VEC1+4
        move.l  #0xe400e400,GPU_VEC1+8  | NOP; NOP
        addq.l  #4,%sp
        tst.w   DS_DATA
        tst.l   DSCNTRL
        move.l  G_FLAGS,%d0
        ori.l   #0x20,%d0               | enable GPU interrupt 1 (Jerry)
        move.l  %d0,G_FLAGS
        movea.l (%sp)+,%a0
        addq.l  #4,%sp
        rts

| ---- drive commands ----

cd_setup:
        movem.l %d0-%d1,-(%sp)
        move.l  #0x180000,BUTCH         | no interrupts, the unit's ROM off the bus
        move.l  #0x10000,DSCNTRL
        move.w  #SERIAL_ON,I2CNTRL
        clr.w   pending
        bsr.w   drain
        move.w  #0x7001,%d0             | audio without oversampling
        bsr.w   send
        moveq   #0x70,%d1
        bsr.w   await
        movem.l (%sp)+,%d0-%d1
        rts

cd_mode:
        movem.l %d0-%d1,-(%sp)
        move.w  %d0,%d1
        move.w  #0x1501,%d0             | single speed, audio
        btst    #0,%d1
        beq.s   1f
        addq.w  #1,%d0
1:      btst    #1,%d1
        beq.s   2f
        addq.w  #8,%d0
2:      moveq   #0x17,%d1
        bra.s   command_and_wait

cd_osamp:
        movem.l %d0-%d1,-(%sp)
        moveq   #2,%d1
        cmp.w   %d1,%d0
        bls.s   1f
        move.w  %d1,%d0                 | the drive has three formats
1:      addi.w  #0x7001,%d0
        moveq   #0x70,%d1

command_and_wait:
        bsr.w   start
        bsr.w   cd_ack
        movem.l (%sp)+,%d0-%d1
        rts

cd_spin:
        movem.l %d0-%d1,-(%sp)
        move.w  #0x1800,%d0
        move.b  %d1,%d0
        moveq   #0x01,%d1
        bra.s   command
cd_stop:
        movem.l %d0-%d1,-(%sp)
        move.w  #0x0200,%d0
        moveq   #0x02,%d1
        bra.s   command
cd_mute:
        movem.l %d0-%d1,-(%sp)
        move.w  #0x5100,%d0
        moveq   #0x51,%d1
        bra.s   command
cd_umute:
        movem.l %d0-%d1,-(%sp)
        move.w  #0x51ff,%d0
        moveq   #0x51,%d1
        bra.s   command
cd_paus:
        movem.l %d0-%d1,-(%sp)
        move.w  #0x0400,%d0
        moveq   #0x04,%d1
        bra.s   command
cd_upaus:
        movem.l %d0-%d1,-(%sp)
        move.w  #0x0500,%d0
        moveq   #0x04,%d1

| Send D0. Wait for the reply with tag D1 if the caller's D0.W, saved on the
| stack, is not 0.
command:
        bsr.w   start
        tst.w   2(%sp)
        beq.s   1f
        bsr.w   cd_ack
1:      movem.l (%sp)+,%d0-%d1
        rts

| Without a pending command this returns at once.
cd_ack:
        movem.l %d0-%d1,-(%sp)
        move.w  pending,%d1
        beq.s   1f
        clr.w   pending
        bsr.w   await
        clr.w   err_flag                | revision 4.05: 0 for a $04xx reply
        cmpi.w  #0x0500,%d0
        bcc.s   1f
        cmpi.w  #0x0400,%d0
        bcc.s   2f
1:      move.w  #1,err_flag
2:      movem.l (%sp)+,%d0-%d1
        rts

cd_jeri:
        move.w  %d1,-(%sp)
        move.w  I2CNTRL,%d1
        andi.w  #SERIAL_ON+8,%d1
        ori.w   #FIFO_FEED,%d1
        tst.w   %d0
        beq.s   1f
        ori.w   #TO_JERRY,%d1
1:      move.w  %d1,I2CNTRL
        move.w  (%sp)+,%d1
        rts

| ---- reads ----

| Input: A0 start, A1 end, D0 bit 31 Just Seek + MSF, D1 marker, D2 circular N.
| Uses: A2, D1. Preserves D0, D2, A0, A1 and all other registers.
cd_read:
        movem.l %d0/%d2,-(%sp)          | 0(sp)=D0 (1=M, 2=S, 3=F), 4(sp)=D2
        move.l  %a0,before
        subq.l  #4,before
        tst.l   %d0
        bpl.s   data_read

        | Just Seek: leave acknowledge pending for CD_ack.
        bsr.w   drain
        move.w  #0x1000,%d0
        move.b  1(%sp),%d0
        bsr.w   send
        move.w  #0x1100,%d0
        move.b  2(%sp),%d0
        bsr.w   send
        move.w  #0x1200,%d0             | the frame starts the seek
        move.b  3(%sp),%d0
        moveq   #0x01,%d1
        bsr.w   start
        movem.l (%sp)+,%d0/%d2
        rts

data_read:
        move.l  transfer,%d0
        bne.s   1f
        clr.w   err_flag                | no GPU handler installed
        movem.l (%sp)+,%d0/%d2
        rts

1:      movea.l %d0,%a2
        | Mask Butch interrupts (keep high-word controls) and stop FIFO feed.
        move.l  BUTCH,%d0
        clr.w   %d0
        move.l  %d0,BUTCH
        andi.w  #SERIAL_ON+TO_JERRY+8,I2CNTRL
        move.w  #0x0101,JINTCTRL        | enable + clear Jerry external IRQ

        | Populate GPU transfer block. Avoid clr.l on GPU RAM: the 68000 writes
        | the low word first, which mismatches Tom's 16-bit-to-32-bit write latch.
        move.l  before,(%a2)            | +0 ptr = A0 - 4
        move.l  %a1,4(%a2)              | +4 end = A1
        move.l  #0,8(%a2)               | +8 err = 0
        btst    #7,variant
        beq.s   2f
        move.l  #16,12(%a2)             | +12 marker_left = 16
        move.l  %d1,16(%a2)             | +16 marker = D1
        moveq   #-1,%d0                 | +20 wrap_mask = $FFFFFFFF (linear)
        tst.l   %d2
        beq.s   3f
        bclr    %d2,%d0                 | circular: !(1 << (D2 & 31))
3:      move.l  %d0,20(%a2)

2:      | Empty any leftover FIFO words and stale DSA replies.
4:      btst    #FIFO_HAVE,I2CNTRL+1
        beq.s   5f
        tst.l   FIFO_A
        bra.s   4b
5:      bsr.w   drain
        tst.l   DSCNTRL
        clr.w   pending

        | Arm Butch master + RX_FULL interrupts, then send the seek.
        move.l  BUTCH,%d0
        andi.l  #0xffff0000,%d0
        ori.w   #0x0021,%d0
        move.l  %d0,BUTCH
        move.w  #0x1000,%d0
        move.b  1(%sp),%d0
        bsr.w   send
        move.w  #0x1100,%d0
        move.b  2(%sp),%d0
        bsr.w   send
        move.w  #0x1200,%d0
        move.b  3(%sp),%d0
        bsr.w   send
        move.w  #1,err_flag
        movem.l (%sp)+,%d0/%d2
        rts

cd_uread:
        andi.w  #SERIAL_ON+TO_JERRY+8,I2CNTRL
        move.l  BUTCH,%d0
        clr.w   %d0
        move.l  %d0,BUTCH
        rts

cd_ptr:
        movea.l transfer,%a0
        move.l  %a0,%a1
        cmpa.w  #0,%a0
        beq.s   1f
        movea.l (%a0),%a0
        movea.l 8(%a1),%a1
        rts
1:      movea.l before,%a0
        suba.l  %a1,%a1
        rts

| ---- table of contents ----

| D3-D4 track range, D5 records left, D6 expected tag, D7 session,
| A0 record, A1 buffer.
cd_getoc:
        movem.l %d0-%d1/%d3-%d7/%a0-%a1,-(%sp)
        movea.l %a0,%a1
        move.w  #RECORDS*2-1,%d0
1:      clr.l   (%a0)+
        dbra    %d0,1b
        lea     8(%a1),%a0
        move.w  #RECORDS-1,%d5
        moveq   #0,%d7
        bsr.w   drain
session:
        move.w  #0x0300,%d0
        move.b  %d7,%d0
        bsr.w   send
        moveq   #0x20,%d6
        bsr.w   field
        bcs.w   end_of_sessions
        move.b  %d0,%d3
        tst.b   %d7
        bne.s   1f
        move.b  %d0,2(%a1)
1:      bsr.w   field
        bcs.w   end_of_sessions
        move.b  %d0,%d4
        move.b  %d0,3(%a1)
        bsr.w   field
        bcs.w   end_of_sessions
        move.b  %d0,5(%a1)
        bsr.w   field
        bcs.w   end_of_sessions
        move.b  %d0,6(%a1)
        bsr.w   field
        bcs.w   end_of_sessions
        move.b  %d0,7(%a1)

        move.w  #0x1400,%d0
        move.b  %d7,%d0
        bsr.w   send
track:  cmp.b   %d3,%d4
        bcs.s   end_of_tracks
        tst.w   %d5
        beq.s   end_of_tracks
        moveq   #0x60,%d6
        bsr.w   field
        bcs.w   end_of_sessions
        move.b  %d0,(%a0)
        bsr.w   field                   | control and address: not in the record
        bcs.w   end_of_sessions
        bsr.w   field
        bcs.w   end_of_sessions
        move.b  %d0,1(%a0)
        bsr.w   field
        bcs.w   end_of_sessions
        move.b  %d0,2(%a0)
        bsr.w   field
        bcs.w   end_of_sessions
        move.b  %d0,3(%a0)
        move.b  %d7,4(%a0)
        addq.l  #8,%a0
        subq.w  #1,%d5
        addq.b  #1,%d3
        bra.s   track
end_of_tracks:
        addq.b  #1,%d7
        move.b  %d7,4(%a1)
        bne.w   session

end_of_sessions:
        tst.b   4(%a1)
        bne.s   durations
        move.w  #-1,(%a1)               | no directory
        bra.s   toc_done

| A track lasts until the next one starts, across a session gap too. The last
| one ends at the last lead-out.
durations:
        tst.w   %d5
        beq.s   1f
        clr.l   (%a0)                   | a record the drive did not finish
1:      lea     5(%a1),%a0
        bsr.w   frames
        move.l  %d0,%d4                 | end of the track in hand
        move.w  #RECORDS-1,%d3
        sub.w   %d5,%d3
        beq.s   toc_done
        lsl.w   #3,%d3
        lea     1(%a1,%d3.w),%a0        | start field of the last record
1:      bsr.w   frames
        move.l  %d0,%d1
        exg     %d0,%d4
        sub.l   %d1,%d0
        divu.w  #75,%d0
        move.l  %d0,%d1
        swap    %d1
        move.b  %d1,6(%a0)
        andi.l  #0xffff,%d0
        divu.w  #60,%d0
        move.b  %d0,4(%a0)
        swap    %d0
        move.b  %d0,5(%a0)
        subq.l  #8,%a0
        subq.w  #8,%d3
        bne.s   1b
toc_done:
        movem.l (%sp)+,%d0-%d1/%d3-%d7/%a0-%a1
        rts

| D0 = the time at A0 in frames. Changes D1.
frames: moveq   #0,%d0
        move.b  (%a0),%d0
        mulu.w  #60,%d0
        moveq   #0,%d1
        move.b  1(%a0),%d1
        add.l   %d1,%d0
        mulu.w  #75,%d0
        move.b  2(%a0),%d1
        add.l   %d1,%d0
        rts

| The value of the reply with tag D6 in D0.B, or carry set. Counts D6 up.
field:  move.w  %d6,%d1
        addq.w  #1,%d6
        bra.w   await

| Wait until the disc is gone and another one is in, then read its directory.
cd_switch:
        clr.w   pending
1:      bsr.w   present
        bcc.s   1b
2:      bsr.w   present
        bcs.s   2b
        lea     BOOT_TOC,%a0
        bra.w   cd_getoc

| Carry clear if the drive can spin a disc up. Changes D0 and D1.
present:
        bsr.w   drain
        move.w  #0x1800,%d0
        bsr.w   send
        move.l  #PATIENCE,%d1
1:      btst    #RX_FULL,STATUS
        bne.s   2f
        subq.l  #1,%d1
        bne.s   1b
        bra.s   failed
2:      move.w  DS_DATA,%d0
        cmpi.w  #0x0143,%d0
        beq.s   passed
        bra.s   failed

| ---- DSA words ----

| Send D0 as a command whose reply has tag D1, for CD_ack.
start:  bsr.w   drain
        move.w  %d1,pending

send:   btst    #TX_EMPTY,STATUS
        beq.s   send
        move.w  %d0,DS_DATA
        rts

| Drop replies nobody waited for.
drain:  btst    #RX_FULL,STATUS
        beq.s   1f
        tst.w   DS_DATA
        bra.s   drain
1:      rts

| D0.W = the reply with tag D1.B and carry clear, or an error reply and carry
| set. Other words are late replies, or the end mark $0400.
await:  btst    #RX_FULL,STATUS
        beq.s   await
        move.w  DS_DATA,%d0
        cmpi.w  #0x0500,%d0
        bcc.s   1f
        cmpi.w  #0x0400,%d0
        bhi.s   failed
1:      move.w  %d0,-(%sp)
        cmp.b   (%sp)+,%d1
        bne.s   await
passed: andi.b  #0xfe,%ccr
        rts
failed: ori.b   #1,%ccr
        rts

| ---- embedded GPU interrupt blocks ----

        .include "gpu_init.inc"
        .include "gpu_initf.inc"
        .include "gpu_initm.inc"
