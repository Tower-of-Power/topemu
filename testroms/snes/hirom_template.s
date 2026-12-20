; SPDX-License-Identifier: MPL-2.0
; Minimal 64 KiB SNES HiROM fixture template (map mode $21).
; Assembles with ca65 + ld65 using hirom.cfg, embeds the wla-spc700 payload
; spc_echo.bin, uploads it through the S-SMP IPL protocol, verifies a Bank $C0
; long read, and publishes results to the WRAM mailbox at $7E:0100 ($00:0100).

SNES_MAP_MODE = $21
SNES_ROM_SIZE = $06             ; 64 KiB (1 << 6 KiB)
.define SNES_GAME_CODE "TOPH"
.define SNES_TITLE     "TOPEMU SNES HIROM    "

        .segment "BANKC0"
bankc0_probe:
        .byte   $C0             ; Sentinel at $C0:0000 to verify HiROM Bank $C0 mapping.

        .include "snes_common.inc"
