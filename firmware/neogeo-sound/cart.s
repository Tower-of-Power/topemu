# SPDX-License-Identifier: 0BSD
# TopSound Neo Geo cartridge 68000 program (P ROM).
#
# Clean-room authored for TopEmu from public Neo Geo hardware documentation
# and the board specification in crates/top-neogeo/src/board.rs.
#
# Boots on stock MVS and AES BIOS (and direct cartridge reset). Until the BIOS
# calls USER ($122), VBlank vector 25 delegates to BIOS SYSTEM_INT1 ($C00438)
# so the BIOS finishes startup cleanly. Once USER runs, the program switches
# Q1/Q5 to cartridge vectors/S/M1, clears the fix layer, sends CMD_START ($20)
# to the Z80 player until REPLY_READY ($A0), enables VBlank interrupts, and
# sends CMD_TICK ($21) once per field while kicking the watchdog.
#
# BIOS security block (U-2449): $182 points to a 122-byte zero-filled hole at
# P offset $10000 (created by top-music when building the 128 KiB P image).
# No vendor bytes exist in this file or repository; harnesses that boot on a
# real BIOS fill the hole at run time (tools/neogeo_oracle.py).
#
# Patchable header offsets filled by crates/top-music/src/rom/neogeo.rs:
#   $0108..$010A  16-bit NGH id (default $0966)
#   $0140..$0150  16-byte ASCII title in the settings block

        .equ REG_WATCHDOG,   0x300001
        .equ REG_SOUND,      0x320000
        .equ LATCH_VEC_CART, 0x3a0013
        .equ LATCH_FIX_CART, 0x3a001b
        .equ LSPC_ADDR,      0x3c0000
        .equ LSPC_DATA,      0x3c0002
        .equ LSPC_MOD,       0x3c0004
        .equ LSPC_IRQ_ACK,   0x3c000c
        .equ PALETTE,        0x400000
        .equ BACKDROP,       0x401ffe
        .equ FIX_MAP,        0x7000
        .equ BIOS_SYSTEM_INT1, 0x00c00438

        .equ RAM_MAGIC,      0x100000   | long: MAGIC_RUNNING when active
        .equ RAM_FRAMES,     0x100004   | long: VBlank ticks sent to Z80
        .equ RAM_REPLY,      0x100008   | word: last Z80 reply byte
        .equ RAM_STATUS,     0x10000a   | word: 0 init, 1 playing, $80FF fault

        .equ MAGIC_RUNNING,  0x54534e47 | "TSNG"
        .equ CMD_START,      0x20
        .equ CMD_TICK,       0x21
        .equ REPLY_READY,    0xa0
        .equ SOUND_POLL,     0x40000

        .text
        .org 0
vectors:
        .long 0x0010f300                | 0: initial stack below BIOS work RAM
        .long start                     | 1: reset
        .rept 23
        .long fault                     | 2..24: exceptions
        .endr
        .long vblank                    | 25: level 1 VBlank autovector ($64)
        .rept 38
        .long fault                     | 26..63: other interrupts and traps
        .endr

        .org 0x100, 0xff
header:
        .ascii "NEO-GEO"
        .byte 0
        .word 0x0966                    | $108: default NGH (patched on export)
        .long 0x00020000                | $10A: 128 KiB P ROM size

        .org 0x116, 0xff
        .long settings, settings, settings  | Japan, USA, Europe settings blocks

        .org 0x122, 0xff
        jmp start                       | USER
        .org 0x128, 0xff
        jmp start                       | PLAYER_START
        .org 0x12e, 0xff
        jmp start                       | DEMO_END
        .org 0x134, 0xff
        jmp start                       | COIN_SOUND

        .org 0x140, 0xff
settings:
        .ascii "TOPSOUND NEOGEO "       | 16-byte ASCII title (patched on export)
        .space 0x30                     | 48 bytes of zero soft-DIP settings

        .org 0x182, 0xff
        .long 0x00010000                | pointer to the 122-byte hole at $10000

        .org 0x200, 0xff
        .globl start
start:
        move.w  #0x2700, %sr
        lea     0x10f300, %sp
        move.b  %d0, REG_WATCHDOG
        move.b  %d0, LATCH_VEC_CART     | Q1 = cartridge vector table
        move.b  %d0, LATCH_FIX_CART     | Q5 = cartridge S + M1 (MVS)

        | Clear runtime status area in user work RAM.
        lea     RAM_MAGIC, %a0
        clr.l   (%a0)+                  | RAM_MAGIC = 0 (not yet active)
        clr.l   (%a0)+                  | RAM_FRAMES = 0
        clr.l   (%a0)+                  | RAM_REPLY = 0, RAM_STATUS = 0

        | Minimal clean display: black backdrop, palette 0 colour 1 white,
        | clear the fix map to tile 0 and place a 3-tile indicator bar.
        move.w  #0x0000, PALETTE
        move.w  #0x7fff, PALETTE + 2
        move.w  #0x0000, BACKDROP
        move.w  #1, LSPC_MOD
        move.w  #FIX_MAP, LSPC_ADDR
        move.w  #0x0500 - 1, %d1
        moveq   #0, %d0
.clear_fix:
        move.w  %d0, LSPC_DATA
        dbra    %d1, .clear_fix
        move.w  #FIX_MAP + 32 + 2, LSPC_ADDR
        move.w  #0x0001, LSPC_DATA
        move.w  #0x0001, LSPC_DATA
        move.w  #0x0001, LSPC_DATA

        | Start the Z80 music player and wait for REPLY_READY ($A0).
        move.b  %d0, REG_WATCHDOG
        move.b  #CMD_START, REG_SOUND
        move.l  #SOUND_POLL, %d1
.wait_ready:
        move.b  %d0, REG_WATCHDOG
        move.b  REG_SOUND, %d2
        cmpi.b  #REPLY_READY, %d2
        beq.s   .ready
        subq.l  #1, %d1
        bne.s   .wait_ready

.ready:
        andi.w  #0x00ff, %d2
        move.w  %d2, RAM_REPLY
        move.w  #1, RAM_STATUS
        move.l  #MAGIC_RUNNING, RAM_MAGIC
        move.w  #0x0007, LSPC_IRQ_ACK   | clear pending L1/L2/L3 flops
        move.w  #0x2000, %sr            | enable VBlank interrupts

idle:
        move.b  %d0, REG_WATCHDOG
        moveq   #0, %d2
        move.b  REG_SOUND, %d2
        move.w  %d2, RAM_REPLY
        bra.s   idle

vblank:
        cmpi.l  #MAGIC_RUNNING, RAM_MAGIC
        bne.s   .bios_vblank
        move.b  %d0, REG_WATCHDOG
        move.w  #0x0004, LSPC_IRQ_ACK   | bit 2 clears LSPC level 1 VBlank
        move.b  #CMD_TICK, REG_SOUND
        addq.l  #1, RAM_FRAMES
        rte
.bios_vblank:
        jmp     BIOS_SYSTEM_INT1

fault:
        move.w  #0x2700, %sr
        move.w  #0x80ff, RAM_STATUS
.fault_idle:
        move.b  %d0, REG_WATCHDOG
        bra.s   .fault_idle
