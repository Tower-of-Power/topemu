| SPDX-License-Identifier: MPL-2.0
| Position-independent Main IP. On Mode 1 the cart copies its variant to RAM.
.include "layout.inc"
.ifdef MODE1
.equ CD_BASE, 0x400000
.else
.equ CD_BASE, 0
.endif
.equ PRG, CD_BASE+0x20000
.equ WORD_RAM, CD_BASE+0x200000

    move.w #0x2700,sr
    move.l #0x49502020,MAILBOX       | "IP  "
    cmpi.l #0x4d415253,MARS_ID
    bne.w fail
    btst #5,0xa10001
    bne.w fail
.ifdef MODE1
    move.b #2,GATE+1
wait_grant:
    btst #1,GATE+1
    beq.s wait_grant
    clr.w GATE+2
    move.l #SUB_STACK,PRG
    move.l #SP_RAM,PRG+4
    lea sub_program(pc),a0
    lea PRG+SP_RAM,a1
    move.w #(sub_end-sub_program)/2-1,d0
upload_sub:
    move.w (a0)+,(a1)+
    dbra d0,upload_sub
    bsr.w probe_cd
.endif

    move.w #1,ADAPTER               | ADEN=1, RES=0 and FM=0
    move.w #8191,d0                 | about 10 ms at the NTSC Main clock
reset_delay:
    dbra d0,reset_delay
    clr.l COMM
    clr.l COMM+4
    clr.l COMM+8
    clr.l COMM+12
    clr.w DREQ
.ifdef MODE1
    bsr.w probe_cd
    move.b #1,DREQ+1                | run from RAM across the RV transition
    bsr.w probe_cd
    clr.b DREQ+1                    | let the SH pair read cartridge ROM
    move.b #1,GATE+1                | Sub starts from the uploaded vectors
.else
    lea DRAW+0x18,a0
    lea parameters(pc),a1
    moveq #5,d0
stage_parameters:
    move.l (a1)+,(a0)+
    dbra d0,stage_parameters
    lea WORD_RAM+0x800,a1           | guest-loaded by the CD firmware double
    lea DRAW+0x38,a0
    move.w #SH_LENGTH/4-1,d0
stage_payload:
    move.l (a1)+,(a0)+
    dbra d0,stage_payload
.endif
    move.w #3,ADAPTER
.ifndef MODE1
    move.l #CD_TOKEN,COMM
.endif
wait_master:
    cmpi.l #M_OK,COMM
    bne.s wait_master
wait_slave:
    cmpi.l #S_OK,COMM+4
    bne.s wait_slave
    move.l #M_OK,MAILBOX+4
    move.l #S_OK,MAILBOX+8
    clr.l COMM
    clr.l COMM+4

.ifdef LINE_PAD
    move.w #LINE_PAD,d1
line_delay:
    dbra d1,line_delay
    .rept PREFIX_NOPS
    nop
    .endr
.endif
    move.w #STREAM_CMD,GATE+0x10
.ifdef BLOCKED
    move.w #160,d1
hold_bank:
    dbra d1,hold_bank
.endif
    move.b #2,GATE+3
.ifdef VDP_HOLD
    | 512-word memory-to-VRAM DMA from work RAM, display blanked.
    lea 0xc00004,a2
    move.w #0x8114,(a2)
    move.w #0x8f02,(a2)
    move.l #0x93009402,(a2)
    move.l #0x95009600,(a2)
    move.w #0x977f,(a2)
    move.l #0x40000080,(a2)
.endif
.ifdef TIMER_PAD
    move.w #TIMER_PAD,d1
timer_delay:
    dbra d1,timer_delay
    .rept POLL_NOPS
    nop
    .endr
.endif
wait_sub:
    cmpi.w #STREAM_CMD,GATE+0x20
    bne.s wait_sub
wait_ret:
    btst #0,GATE+3
    beq.s wait_ret
wait_receiver:
    cmpi.w #DMA_ARMED,COMM+8
    bne.s wait_receiver
    cmpi.w #SLAVE_ENTERED,COMM+14
    bne.s wait_receiver

    move.w #STREAM_WORDS,FIFO_COUNT
    move.b #4,DREQ+1                | 68S=1, RV=0
    lea WORD_RAM,a0
    lea FIFO,a1
.ifdef DIFFERENTIAL
    | Queue a full group before allowing the master to enable DMA.
    .rept 4
    move.w (a0)+,(a1)
    .endr
    move.w #1,COMM+12
drained:
    cmpi.w #2,COMM+12
    bne.s drained
    moveq #STREAM_WORDS/4-2,d0
.else
    moveq #STREAM_WORDS/4-1,d0
.endif
pump:
    btst #7,DREQ+1
    bne.s pump
    .rept 4
    move.w (a0)+,(a1)
    .endr
    dbra d0,pump
wait_producer:
    btst #2,DREQ+1                  | natural producer completion
    bne.s wait_producer
    tst.w FIFO_COUNT
    bne.w fail
wait_dma:
    cmpi.w #DMA_DONE,COMM+10
    bne.s wait_dma
.ifdef DIFFERENTIAL
    move.w COMM+12,d1
    cmp.w WORD_RAM,d1
    bne.w fail
.endif
    move.l COMM,d0
    move.l d0,MAILBOX+12
    cmp.l expected_sum(pc),d0
    bne.w fail
.ifdef MODE1
    move.l #0x50415353,MAILBOX      | "PASS"
idle:
    bra.s idle

probe_cd:
    cmpi.l #CD_BIOS_TAG,CD_BASE+CD_BIOS_PROBE
    bne.s fail
    move.w #0x58cd,PRG+0x7ff0
    cmpi.w #0x58cd,PRG+0x7ff0
    bne.s fail
    rts
.else
    move.b #1,DREQ+1
    jsr CD_BACKUP
    clr.b DREQ+1
    move.b #1,DREQ+1
    jmp CD_PANEL

    .org 0x300
parameters:
    .long SH_VECTORS_M,SH_LENGTH,SH_ENTRY_M,SH_ENTRY_S,SH_VECTORS_M,SH_VECTORS_S
.endif

fail:
    move.l #0x4641494c,MAILBOX      | "FAIL"
    bra.s fail
.ifdef MODE1
    .org 0x500
sub_program:
    .incbin "sp.bin"
sub_end:
.endif
    .org 0x7fc
expected_sum:
    .long STREAM_SUM
