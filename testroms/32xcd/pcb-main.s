| SPDX-License-Identifier: MPL-2.0
| C9a IP: run an authored routine copied from CD into physical PCB page 7.
.include "layout.inc"
.equ CART_0, 0x400000
.equ CART_1, 0x600000
.equ PAGE_0, 0xa130f0
.equ PAGE_1, 0xa130f2
.equ FIXED, 0x880000
.equ BANKED, 0x900000
.equ MARKER, 0x7a11

    move.w #0x2700,sr
    move.l #0x5354414b,MAILBOX       | "STAK"
    cmpi.l #0x4d415253,MARS_ID
    bne.w fail
    move.w #0x6310,CART_0           | ADEN=0, RV=0
    move.w #1,ADAPTER               | Hold the two SH processors in reset
    clr.w DREQ
    move.w #0x6311,BANKED
    move.w #0x0000,FIXED            | Fixed aperture accepts reads only
    move.b #7,PAGE_0                | ADEN=1, RV=0 blocks /TIME writes
    cmpi.w #0x6311,FIXED
    bne.w fail
    cmpi.w #0x6311,BANKED
    bne.w fail
    clr.l COMM
    move.b #1,DREQ+1                | Make the native disc-first window writable
    move.b #7,PAGE_0
    move.w #0x0601,PAGE_1
    move.b #0,PAGE_0+1              | Low lane cannot change the page
    move.w #0x6611,CART_1
    lea payload(pc),a0
    lea CART_0,a1
    moveq #(payload_end-payload)/2-1,d0
copy:
    move.w (a0)+,(a1)+
    dbra d0,copy
    jsr CART_0
    cmpi.l #0x43415254,MAILBOX+4     | "CART" can only come from the copied code
    bne.w fail
    cmpi.w #MARKER,CART_0+0x40
    bne.w fail
    move.w #3,ADAPTER               | SHs enter their external reads while RV=1
    move.w #2047,d0
delay:
    dbra d0,delay
    tst.l COMM
    bne.w fail
    move.l #0x484f4c44,MAILBOX+8    | "HOLD"
    clr.b DREQ+1
wait_sh:
    cmpi.l #0x7a117a11,COMM
    bne.s wait_sh
    cmpi.w #MARKER,FIXED+0x40       | Both SHs attempted to overwrite the word
    bne.s fail
    move.b #2,ADAPTER+1             | ADEN=0, RV=0
    clr.b 0xa13000                 | window 0 alias
    cmpi.w #0x6311,CART_0
    bne.s fail
    move.b #7,PAGE_0
    cmpi.w #0x6611,CART_1
    bne.s fail
    move.l #0x50415353,MAILBOX      | "PASS"
    move.w #0x8144,0xc00004         | Display enabled, Mode 5
    moveq #0,d6
field_active:
    btst #3,0xc00005
    bne.s field_active
field_blank:
    btst #3,0xc00005
    beq.s field_blank
    addq.w #1,d6
    move.w d6,CART_0+0x80           | One changed battery word per field
    bra.s field_active
fail:
    move.l #0x4641494c,MAILBOX      | "FAIL"
    bra.s fail

    .org 0x400
payload:
    move.l #0x43415254,MAILBOX+4
    rts
    .org 0x440
    .word MARKER
payload_end:

    .org 0x800
