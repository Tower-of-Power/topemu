# SPDX-License-Identifier: MPL-2.0
# Synthetic Neo Geo cartridge, P ROM (68000 program).
#
# Authored for TopEmu from the public Neo Geo developer documentation. No
# vendor or emulator code was used. The program is a self-test that reports
# through the mailbox in mailbox.inc and then idles while kicking the
# watchdog. It leaves all interrupts masked, so any interrupt, trap or bus
# fault lands in `fault` and shows up as a failed stage.
#
# Stages: 1 work RAM readback, 2 P ROM word sum, 3 palette and fix layer
# writes, 4 Z80 command handshake (two commands).
#
# Header and BIOS acceptance (U-2449, I-NG-ORACLE1). Both BIOS images check the
# `NEO-GEO` tag at $100 and then compare 122 bytes at the address stored at
# $182 with a block held in their own ROM. That block is vendor material and is
# NOT in this repository: `secblock` below is a zero-filled hole of that size.
# A harness that boots this cartridge on a real BIOS copies the block from the
# user's BIOS image into the hole at run time (tools/neogeo_oracle.py does so
# and never writes it to disk outside its private work directory). The P image
# in the repository, its hash and expected.manifest therefore do not depend on a
# BIOS revision. The hole lies above the first 64 KiB so the stage 2 word sum is
# the same with or without the fill.
#
# The BIOS calls $122 from its vertical-blank interrupt, so vector 25 is the
# BIOS interrupt entry. The AES BIOS also copies a settings block through a table
# of three pointers at $116 (Japan, USA, Europe); all three point at ours.
#
# Register addresses (confidence: community documentation; the oracle qualified
# the watchdog, sound command and reply, work RAM and entry paths on MAME 0.289,
# see U-2415 and README.md):
#   $300001 watchdog kick          $320000 sound command / reply
#   $3c0000 LSPC VRAM address      $3c0002 LSPC VRAM data
#   $3c0004 LSPC VRAM modulo       $400000 palette RAM
        .include "mailbox.inc"
        .equ REG_WATCHDOG,  0x300001
        .equ REG_SOUND,     0x320000
        .equ LSPC_ADDR,     0x3c0000
        .equ LSPC_DATA,     0x3c0002
        .equ LSPC_MOD,      0x3c0004
        .equ PALETTE,       0x400000
        .equ FIX_MAP,       0x7000
        .equ SOUND_POLL,    0x40000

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
        .ascii "TOPEMU SYNTHETIC"       | 16 bytes of name, then 48 bytes of zero settings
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
1:      move.w  %d0, (%a0)+            | clear the mailbox
        dbra    %d1, 1b
        lea     MAILBOX, %a0
        move.l  #MAGIC, MB_MAGIC(%a0)
        move.w  #1, MB_VERSION(%a0)

# Stage 1: write and read back three patterns over the scratch area.
        move.w  #1, MB_STAGE(%a0)
        lea     MB_SCRATCH(%a0), %a1
        moveq   #0, %d2                 | pattern index
stage1_pattern:
        moveq   #15, %d1
        move.l  %a1, %a2
2:      move.w  %d2, %d3
        jsr     pattern
        move.w  %d3, (%a2)+
        dbra    %d1, 2b
        moveq   #15, %d1
        move.l  %a1, %a2
3:      move.w  %d2, %d3
        jsr     pattern
        cmp.w   (%a2)+, %d3
        bne     fail_stage1
        dbra    %d1, 3b
        addq.w  #1, %d2
        cmp.w   #3, %d2
        bne     stage1_pattern
        bra     stage2

# d3.w = pattern index, d1.w = word counter; returns d3.w = test word.
pattern:
        cmp.w   #0, %d3
        bne     1f
        move.w  #0x5555, %d3
        rts
1:      cmp.w   #1, %d3
        bne     2f
        move.w  #0xaaaa, %d3
        rts
2:      move.w  %d1, %d3                | address-dependent pattern
        eor.w   #0xa5c3, %d3
        rts

fail_stage1:
        move.w  %d2, MB_DETAIL(%a0)
        move.w  #0x8001, MB_STATUS(%a0)
        bra     idle

# Stage 2: sum the first 64 KiB of P as big-endian words (long accumulator).
stage2:
        lea     MAILBOX, %a0
        move.w  #2, MB_STAGE(%a0)
        lea     0, %a1
        moveq   #0, %d4
        moveq   #0, %d0
        move.w  #0x8000 - 1, %d1
1:      move.w  (%a1)+, %d0
        add.l   %d0, %d4
        dbra    %d1, 1b
        move.l  %d4, MB_PSUM(%a0)

# Stage 3: palette 0 colour 1 white, then three solid fix tiles in column 1.
        move.w  #3, MB_STAGE(%a0)
        move.w  #0x7fff, PALETTE + 2
        move.w  #1, LSPC_MOD
        move.w  #FIX_MAP + 32 + 2, LSPC_ADDR
        move.w  #0x0001, LSPC_DATA      | palette 0, tile 1
        move.w  #0x0001, LSPC_DATA
        move.w  #0x0001, LSPC_DATA

# Stage 4: command the Z80 twice and wait for each reply.
        move.w  #4, MB_STAGE(%a0)
        move.b  %d0, REG_WATCHDOG
        move.b  #CMD_PING, REG_SOUND
        move.l  #SOUND_POLL, %d1
1:      move.b  REG_SOUND, %d2
        cmp.b   #CMD_PING ^ REPLY_XOR, %d2
        beq     2f
        subq.l  #1, %d1
        bne     1b
        move.w  #0x8004, MB_STATUS(%a0)
        move.w  #1, MB_DETAIL(%a0)
        bra     idle
2:      move.w  %d2, %d3
        and.w   #0xff, %d3
        move.w  %d3, MB_REPLY(%a0)

        move.b  %d0, REG_WATCHDOG
        move.b  #CMD_PLAY, REG_SOUND
        move.l  #SOUND_POLL, %d1
1:      move.b  REG_SOUND, %d2
        cmp.b   #CMD_PLAY ^ REPLY_XOR, %d2
        beq     2f
        subq.l  #1, %d1
        bne     1b
        move.w  #0x8004, MB_STATUS(%a0)
        move.w  #2, MB_DETAIL(%a0)
        bra     idle
2:      move.w  %d2, %d3
        and.w   #0xff, %d3
        move.w  %d3, MB_REPLY2(%a0)
        move.w  #1, MB_STATUS(%a0)

idle:
        move.b  %d0, REG_WATCHDOG
        bra     idle

fault:
        move.w  #0x2700, %sr
        move.w  #0x80ff, MAILBOX + MB_STATUS
        bra     idle

# Zero-filled hole for the BIOS-supplied block. The length is what the BIOS
# compares (61 words). Filled at run time by the harness, never committed.
        .org 0x10000, 0xff
secblock:
        .space 122, 0
