; SPDX-License-Identifier: 0BSD
; TopSound register-stream replay for POKEY and the TIA.
;
; Link this file into an Atari 7800 program (or, with other settings, an
; Atari 5200 or XEGS program). Call ts_init once with the stream address in
; A (low) and X (high), then ts_frame once per video frame, always at the
; same place of the frame. Both return with RTS and use no stack of their
; own. The code has no JMP or JSR, so the assembled bytes run at any address.
;
; Settings, defined before this file is assembled (the defaults are the
; Atari 7800 with a POKEY at $0450):
;   TS_POKEY   0 for TIA-only streams, otherwise the POKEY's AUDF1. $0450, $0440, $0800 or $4000 on
;              7800 cartridges, $E800 on the 5200, $D200 on the XEGS.
;   TS_TIA     1 to keep the TIA section, 0 for a machine without a TIA.
;   TS_ZP      first of five zero-page bytes the routine owns.
;
; Stream records, one per frame:
;   $00..$69   high nibble t (0..6) and low nibble p (0..9): p POKEY writes,
;              then t TIA writes, each an (index, value) pair. A POKEY index
;              is the offset from AUDF1: AUDF1, AUDC1, AUDF2, AUDC2, AUDF3,
;              AUDC3, AUDF4, AUDC4, AUDCTL. A TIA index is the offset from
;              AUDC0 ($15): AUDC0, AUDC1, AUDF0, AUDF1, AUDV0, AUDV1.
;   $80|k      k idle frames (k = 1..$7D), one byte for the whole run.
;   $FE l h    jump: continue at $hl in this same frame. Never two in a row.
;   $FF        stop: idle frames forever.
;
; Cost of one ts_frame call in CPU cycles, with the caller's JSR and the RTS,
; while no branch crosses a page and the stream pointer does not cross a page
; inside the record (add one cycle for each (zp),Y read that does, and four
; when the pointer's low byte carries at the end of the record):
;   idle frame inside a run             22
;   first frame of an idle run          57
;   stop record                         33
;   frame with p POKEY and t TIA writes 67 + 29p + 28t, less 1 when p = 0,
;                                       less 1 when t = 0 (all 15: 496)
;   jump record before any of these     add 41
; POKEY write k (from 0) of a frame ends 55 + 29k cycles after the first
; cycle of the JSR. TIA write j ends 69 + 29p + 28j cycles after it (68 + 28j
; when p = 0).
; On the 7800 a cycle that addresses the TIA lasts 12 master clocks instead
; of 8, so each TIA write has two such slow cycles (the dummy read and the
; write of STA zp,X), and MARIA DMA can stretch the call further. POKEY counts
; one input clock per CPU cycle of either length.

.p02

.ifndef TS_POKEY
TS_POKEY = $0450
.endif
.ifndef TS_TIA
TS_TIA = 1
.endif
.ifndef TS_ZP
TS_ZP = $E0
.endif

AUDC0   = $15
AUDCTL  = 8
SKCTL   = 15

ts_ptr  = TS_ZP         ; stream pointer, two bytes
ts_run  = TS_ZP + 2     ; idle frames still to run
ts_head = TS_ZP + 3     ; header of the record being played
ts_n    = TS_ZP + 4     ; writes left in the section

.export ts_init, ts_frame

.segment "CODE"

; A = stream address low, X = high. Silences both chips.
ts_init:
    sta ts_ptr
    stx ts_ptr+1
    lda #0
    sta ts_run
.if TS_POKEY
    ldx #AUDCTL
@pokey:
    sta TS_POKEY,x      ; AUDF1 to AUDC4 and AUDCTL are zero
    dex
    bpl @pokey
.endif
.if TS_TIA
    ldx #5
@tia:
    sta AUDC0,x         ; AUDC, AUDF and AUDV of both channels are zero
    dex
    bpl @tia
.endif
.if TS_POKEY
    lda #3
    sta TS_POKEY+SKCTL  ; leave INIT: the prescalers and polynomials run
.endif
    rts

ts_frame:
    lda ts_run
    beq @read
    dec ts_run
    rts
@read:
    ldy #0
@fetch:
    lda (ts_ptr),y
    bpl @writes
    cmp #$FE
    bcc @idle
    beq @jump
    rts                 ; $FF: the pointer stays on the stop record
@jump:
    iny
    lda (ts_ptr),y
    tax
    iny
    lda (ts_ptr),y
    sta ts_ptr+1
    stx ts_ptr
    ldy #0
    beq @fetch          ; always
@idle:
    and #$7F
    tax
    dex                 ; this frame is the first of the run
    stx ts_run
    lda #1
    bne @advance        ; always
@writes:
    sta ts_head
    iny
    and #$0F
    beq @tia_section
.if TS_POKEY
    sta ts_n
@pokey_write:
    lda (ts_ptr),y
    tax
    iny
    lda (ts_ptr),y
    iny
    sta TS_POKEY,x
    dec ts_n
    bne @pokey_write
.endif
@tia_section:
.if TS_TIA
    lda ts_head
    lsr a
    lsr a
    lsr a
    lsr a
    beq @done
    sta ts_n
@tia_write:
    lda (ts_ptr),y
    tax
    iny
    lda (ts_ptr),y
    iny
    sta AUDC0,x
    dec ts_n
    bne @tia_write
@done:
.endif
    tya
@advance:
    clc
    adc ts_ptr
    sta ts_ptr
    bcc @out
    inc ts_ptr+1
@out:
    rts
