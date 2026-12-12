| SPDX-License-Identifier: MPL-2.0
| Sub bootstrap for the authored Mode 2 system disc. Read four consecutive
| Mode 1 payloads over the CDC Sub host port, then enter the loaded SP.
.include "layout.inc"
.equ SUB_GATE, 0xff8000

    .long SUB_STACK,boot
boot:
    move.w #0x2700,sr
    lea SUB_GATE,a5
    lea 7(a5),a2                   | CDC indexed low data byte
    lea 5(a5),a3                   | CDC address selector
    move.w #0x0301,4(a5)          | Sub host destination, IFCTRL
    move.b #2,(a2)                 | DOUTEN
    move.b #10,(a3)
    move.b #0x84,(a2)              | DECEN + WRRQ, capture-only
    move.b #0,(a2)                 | Mode 1

    move.w #0x10,0x32(a5)          | enable CDD updates, SR masks the IRQ
    move.w #4,0x36(a5)             | HOCK
    move.w #0x0200,0x42(a5)        | query track range (report 4)
    move.w #4,0x44(a5)
    move.w #0,0x46(a5)
    move.w #0,0x48(a5)
    move.w #9,0x4a(a5)
wait_toc:
    cmpi.b #4,0x39(a5)
    bne.s wait_toc
    move.w #0x0300,0x42(a5)        | play 00:02:00, before the IP at 00:02:04
    move.w #0,0x44(a5)
    move.w #2,0x46(a5)
    move.w #0,0x48(a5)
    move.w #10,0x4a(a5)

    moveq #4,d3
    lea SUB_WORD,a0
    bsr.s read_sector             | IP, to Word RAM
    lea SP_RAM,a0
    bsr.s read_sector             | SP, to PRG RAM
    lea SUB_WORD+0x800,a0
    bsr.s read_sector             | SH payload, two sectors in Word RAM
    bsr.s read_sector

    move.b #10,(a3)
    move.b #0,(a2)                 | stop decoding
    move.w #0x0600,0x42(a5)        | pause after the fixture's boot area
    move.w #0,0x44(a5)
    move.w #0,0x46(a5)
    move.w #0,0x48(a5)
    move.w #9,0x4a(a5)
    move.b #1,3(a5)                | RET before the ready status
    move.w #SUB_BOOTED,0x22(a5)
    jmp SP_RAM

read_sector:
    move.b #1,(a3)
    btst #5,(a2)                   | IFSTAT./DECI is active low
    bne.s read_sector
    move.b #6,(a3)
    move.b (a2),d0                 | HEAD2 (BCD frame)
    move.b (a2),d1                 | HEAD3 (sector mode)
    moveq #0,d2
    move.b (a2),d2                 | PTL
    move.b (a2),d4                 | PTH
    lsl.w #8,d4
    or.w d4,d2
    move.b #15,(a3)
    tst.b (a2)                     | acknowledge DECI
    cmp.b d3,d0
    bne.s read_sector
    cmpi.b #1,d1
    bne.s read_sector
    addq.w #4,d2                   | Mode 1 user bytes begin at PT+4

    move.b #7,(a3)
    move.b #0,(a2)                 | DTACK
    move.b #2,(a3)
    move.b #0xff,(a2)              | DBC = 2048 - 1
    move.b #7,(a2)
    move.b d2,(a2)                 | DAC low, high, then DTTRG
    lsr.w #8,d2
    move.b d2,(a2)
    move.b #0,(a2)
    move.w #1023,d2
wait_host_word:
    btst #6,4(a5)
    beq.s wait_host_word
    move.w 8(a5),(a0)+
    dbra d2,wait_host_word
    addq.b #1,d3
    rts
