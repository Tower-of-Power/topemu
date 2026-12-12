| SPDX-License-Identifier: MPL-2.0
| Authored Mega CD BIOS double. Pure-disc reset starts here at base zero.
.include "layout.inc"

    .long MAIN_STACK,boot
    .org 0x70
    .long 0xffffffff
    .org 0x100
    .ascii "SEGA GENESIS    "
    .org 0x1f0
    .ascii "U"
    .org CD_BIOS_PROBE
    .long CD_BIOS_TAG

    .org CD_BACKUP
backup:
    btst #0,DREQ+1                 | TB #33 call-site precondition
    beq.s bad_call
    move.w #0x5256,MAILBOX+16      | "RV"
    rts
bad_call:
    move.l #0x4641494c,MAILBOX
    bra.s bad_call

    .org CD_PANEL
panel:
    btst #0,DREQ+1
    beq.s bad_call
    cmpi.w #0x5256,MAILBOX+16
    bne.s bad_call
    move.w #0x5256,MAILBOX+18
    move.l #0x50415353,MAILBOX      | "PASS"
panel_idle:
    bra.s panel_idle

    .org 0x400
boot:
    move.w #0x2700,sr
    move.b #2,GATE+1
grant:
    btst #1,GATE+1
    beq.s grant
    clr.w GATE+2
    lea sub_boot(pc),a0
    lea 0x020000,a1
    move.w #(sub_boot_end-sub_boot)/2-1,d0
upload:
    move.w (a0)+,(a1)+
    dbra d0,upload
    move.b #2,GATE+3
    move.b #1,GATE+1
loaded:
    cmpi.w #SUB_BOOTED,GATE+0x22
    bne.s loaded
returned:
    btst #0,GATE+3
    beq.s returned
    lea 0x200000,a0
    lea IP_RAM,a1
    move.w #1023,d0
copy_ip:
    move.w (a0)+,(a1)+
    dbra d0,copy_ip
    jmp IP_RAM
sub_boot:
    .incbin "cd-sub.bin"
sub_boot_end:
    .org 0x20000
