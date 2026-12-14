| SPDX-License-Identifier: 0BSD
| TopSound Neo Geo CD 68000 loader. Position-independent routines for
| uploading the Z80 player, PCM sample RAM and the per-field mailbox
| commands. The first five words are a fixed jump table so a host can
| call the routines in a pre-assembled loader.bin at fixed offsets:
| +0 load_pcm, +4 load_z80, +8 tick, +12 stop, +16 restart.
| Arguments follow the m68k C ABI register subset documented in
| topsound_ngcd.h: a0 points at the source bytes and d0.l holds the
| byte length. The routines clobber d0-d3, a0 and a1.
        .text
        .global topsound_ngcd_load_pcm,topsound_ngcd_load_z80
        .global topsound_ngcd_tick,topsound_ngcd_stop,topsound_ngcd_restart

        bra.w   topsound_ngcd_load_pcm
        bra.w   topsound_ngcd_load_z80
        bra.w   topsound_ngcd_tick
        bra.w   topsound_ngcd_stop
        bra.w   topsound_ngcd_restart

topsound_ngcd_load_pcm:
        tst.l   %d0
        beq.s   .done
        move.b  #0,0xff0123
        move.b  #1,0xff0105
        move.l  %d0,%d2
        move.b  #0,0xff01a3
        move.l  #0xe00001,%a1
        move.l  %d2,%d3
        cmpi.l  #0x80000,%d3
        bls.s   .bank0
        move.l  #0x80000,%d3
.bank0:
        move.b  (%a0)+,%d1
        move.b  %d1,(%a1)
        addq.l  #2,%a1
        subq.l  #1,%d3
        bne.s   .bank0
        cmpi.l  #0x80000,%d2
        bls.s   .release
        subi.l  #0x80000,%d2
        move.b  #1,0xff01a3
        move.l  #0xe00001,%a1
        move.l  %d2,%d3
.bank1:
        move.b  (%a0)+,%d1
        move.b  %d1,(%a1)
        addq.l  #2,%a1
        subq.l  #1,%d3
        bne.s   .bank1
.release:
        move.b  #0,0xff0143
.done:
        rts

topsound_ngcd_load_z80:
        move.b  #0,0xff0183
        move.b  #0,0xff0127
        move.b  #4,0xff0105
        move.l  #0xe00001,%a1
        move.l  %d0,%d3
.copy:
        move.b  (%a0)+,%d1
        move.b  %d1,(%a1)
        addq.l  #2,%a1
        subq.l  #1,%d3
        bne.s   .copy
        move.b  #0,0xff0147
        move.b  #1,0xff0183
.poll:
        cmpi.b  #1,0x320000
        bne.s   .poll
        rts

topsound_ngcd_tick:
        move.b  #1,0x320000
        rts

topsound_ngcd_stop:
        move.b  #2,0x320000
        rts

topsound_ngcd_restart:
        move.b  #3,0x320000
        rts
