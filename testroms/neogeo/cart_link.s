# SPDX-License-Identifier: MPL-2.0
# Synthetic Neo Geo link-window cartridge, P ROM (68000 program, I-NG-LINK1 #1063).
#
# Authored for TopEmu from S-NG-MVS quirks 25, 26 and 28 (crates/top-neogeo/src/mvs.rs).
# No vendor or emulator code was used. The program carries NGH 0x0006 in its
# header so the loader selects LinkProfile::Linkable, polls the two-byte link
# window at $200000/$200001 (plus plain banked P at $200002), records every
# observed byte in the mailbox scratch area ($100020..$100029), checks the
# no-partner stub contract (`single-source (FBNeo)`, U-2428), sets MB_STATUS=1
# on pass or 0x8001 on mismatch, and then kicks the watchdog forever.
#
# Scratch layout at $100020 (MB_SCRATCH):
#   +0  byte  1st read of $200000 (expected 0x08: bit 3 = 1)
#   +1  byte  1st read of $200001 (expected 0x00)
#   +2  byte  2nd read of $200000 after ignored writes (expected 0x00)
#   +3  byte  2nd read of $200001 (expected 0x00)
#   +4  word  word read of $200000 (expected 0x0800)
#   +6  word  word read of $200002 (plain banked P; on 128 KiB P mirrors $000002 = 0xf300)
#   +8  byte  4th read of $200000 (expected 0x00)
#   +9  byte  DIP byte read from $300001 (MVS) or open bus (AES)
        .include "mailbox.inc"
        .equ REG_WATCHDOG,  0x300001
        .equ REG_DIPS,      0x300001
        .equ LINK_STATUS,   0x200000
        .equ LINK_DATA,     0x200001
        .equ LINK_PLAIN_W,  0x200002

        .text
        .org 0
vectors:
        .long 0x10f300          | 0: initial stack, below the BIOS-reserved top
        .long start             | 1: reset
        .rept 23
        .long fault             | 2..24: exceptions
        .endr
        .long 0xc00438          | 25: level 1 interrupt, the BIOS vertical-blank entry
        .rept 38
        .long fault             | 26..63: other interrupts and traps; $100 and up is the header
        .endr
        .org 0x100, 0xff
header:
        .ascii "NEO-GEO"
        .byte 0
        .word 0x0006            | NGH 006 (Riding Hero, linkable profile)
        .org 0x116, 0xff
        .long settings, settings, settings      | Japan, USA, Europe settings blocks
        .org 0x122, 0xff
        jmp start               | USER
        .org 0x128, 0xff
        jmp start               | PLAYER_START
        .org 0x12e, 0xff
        jmp start               | DEMO_END
        .org 0x134, 0xff
        jmp start               | COIN_SOUND
        .org 0x140, 0xff
settings:
        .ascii "TOPEMU LINK STUB"       | 16 bytes of name, then 48 bytes of zero settings
        .space 0x30
        .org 0x182, 0xff
        .long secblock                  | pointer the BIOS compares against its own block
        .org 0x200, 0xff

        .globl start
start:
        move.w  #0x2700, %sr
        lea     MAILBOX, %a0
        moveq   #0, %d0
        move.w  #(0x40 / 2) - 1, %d1
1:      move.w  %d0, (%a0)+             | clear the mailbox
        dbra    %d1, 1b
        lea     MAILBOX, %a0
        move.l  #MAGIC, MB_MAGIC(%a0)
        move.w  #1, MB_VERSION(%a0)
        move.w  #1, MB_STAGE(%a0)
        move.b  %d0, REG_WATCHDOG

        lea     MB_SCRATCH(%a0), %a1
        move.b  LINK_STATUS, 0(%a1)     | 1st status read -> 0x08
        move.b  LINK_DATA, 1(%a1)       | 1st data read -> 0x00
        move.b  #0x20, LINK_DATA        | ignored byte write to data port
        move.b  #0xff, LINK_STATUS      | ignored byte write to status port
        move.w  #0x1234, LINK_STATUS    | ignored word write to window
        move.b  LINK_STATUS, 2(%a1)     | 2nd status read -> 0x00
        move.b  LINK_DATA, 3(%a1)       | 2nd data read -> 0x00
        move.w  LINK_STATUS, 4(%a1)     | word read -> 0x0800 (3rd status read + data)
        move.w  LINK_PLAIN_W, 6(%a1)    | plain banked P at $200002 -> 0xf300
        move.b  LINK_STATUS, 8(%a1)     | 4th status read -> 0x00
        move.b  REG_DIPS, 9(%a1)        | record DIP byte for the host test

        cmpi.b  #0x08, 0(%a1)
        bne     fail_1
        tst.b   1(%a1)
        bne     fail_2
        tst.b   2(%a1)
        bne     fail_3
        tst.b   3(%a1)
        bne     fail_4
        cmpi.w  #0x0800, 4(%a1)
        bne     fail_5
        cmpi.w  #0xf300, 6(%a1)
        bne     fail_6
        tst.b   8(%a1)
        bne     fail_7

        move.w  #1, MB_STATUS(%a0)
        bra     idle

fail_1: move.w  #1, MB_DETAIL(%a0)
        bra     fail_out
fail_2: move.w  #2, MB_DETAIL(%a0)
        bra     fail_out
fail_3: move.w  #3, MB_DETAIL(%a0)
        bra     fail_out
fail_4: move.w  #4, MB_DETAIL(%a0)
        bra     fail_out
fail_5: move.w  #5, MB_DETAIL(%a0)
        bra     fail_out
fail_6: move.w  #6, MB_DETAIL(%a0)
        bra     fail_out
fail_7: move.w  #7, MB_DETAIL(%a0)
fail_out:
        move.w  #0x8001, MB_STATUS(%a0)

idle:
        move.b  %d0, REG_WATCHDOG
        bra     idle

fault:
        move.w  #0x2700, %sr
        move.w  #0x80ff, MAILBOX + MB_STATUS
        bra     idle

# Zero-filled hole for the BIOS-supplied block (61 words), filled at run time.
        .org 0x10000, 0xff
secblock:
        .space 122, 0
