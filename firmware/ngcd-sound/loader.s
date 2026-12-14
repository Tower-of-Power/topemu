| SPDX-License-Identifier: 0BSD
| TopSound Neo Geo CD 68000 loader. Position-independent routines for
| uploading the Z80 player, PCM sample RAM and the per-field mailbox
| commands. The first five words are a fixed jump table so a host can
| call the routines in a pre-assembled loader.bin at fixed offsets:
| +0 load_pcm, +4 load_z80, +8 tick, +12 stop, +16 restart.
| Arguments follow the standard m68k C stack ABI documented in
| topsound_ngcd.h: 4(%sp) holds src and 8(%sp) holds 32-bit len.
| Routines preserve d2-d7 and a2-a6, clobbering only d0, d1, a0 and a1
| (tick, stop and restart clobber no data or address registers).
        .text
        .global topsound_ngcd_load_pcm,topsound_ngcd_load_z80
        .global topsound_ngcd_tick,topsound_ngcd_stop,topsound_ngcd_restart

        bra.w   topsound_ngcd_load_pcm
        bra.w   topsound_ngcd_load_z80
        bra.w   topsound_ngcd_tick
        bra.w   topsound_ngcd_stop
        bra.w   topsound_ngcd_restart

topsound_ngcd_load_pcm:
        movea.l 4(%sp),%a0
        move.l  %a0,%d0
        beq.s   .pcm_done
        move.l  8(%sp),%d0
        beq.s   .pcm_done
        cmpi.l  #0x100000,%d0
        bls.s   .pcm_clamped
        move.l  #0x100000,%d0
.pcm_clamped:
        move.b  #0,0xff0123
        move.b  #1,0xff0105
        move.b  #0,0xff01a3
        movea.l #0xe00001,%a1
        move.l  %d0,%d1
        cmpi.l  #0x80000,%d1
        bls.s   .pcm_bank0
        move.l  #0x80000,%d1
.pcm_bank0:
        move.b  (%a0)+,(%a1)
        addq.l  #2,%a1
        subq.l  #1,%d1
        bne.s   .pcm_bank0
        subi.l  #0x80000,%d0
        bls.s   .pcm_release
        move.b  #1,0xff01a3
        movea.l #0xe00001,%a1
.pcm_bank1:
        move.b  (%a0)+,(%a1)
        addq.l  #2,%a1
        subq.l  #1,%d0
        bne.s   .pcm_bank1
.pcm_release:
        move.b  #0,0xff0143
.pcm_done:
        rts

topsound_ngcd_load_z80:
        movea.l 4(%sp),%a0
        move.l  %a0,%d0
        beq.s   .z80_done
        move.l  8(%sp),%d0
        beq.s   .z80_done
        cmpi.l  #0x10000,%d0
        bls.s   .z80_clamped
        move.l  #0x10000,%d0
.z80_clamped:
        move.b  #0,0xff0183
        move.b  #0,0xff0127
        move.b  #4,0xff0105
        movea.l #0xe00001,%a1
.z80_copy:
        move.b  (%a0)+,(%a1)
        addq.l  #2,%a1
        subq.l  #1,%d0
        bne.s   .z80_copy
        move.b  #0,0xff0147
        move.b  #1,0xff0183
.z80_poll:
        cmpi.b  #1,0x320000
        bne.s   .z80_poll
.z80_done:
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
