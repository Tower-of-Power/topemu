; SPDX-License-Identifier: MPL-2.0
; Minimal 32 KiB SNES LoROM fixture template (map mode $20).
; Assembles with ca65 + ld65 using lorom.cfg, embeds the wla-spc700 payload
; spc_echo.bin, uploads it through the S-SMP IPL protocol, and publishes
; results to the WRAM mailbox at $7E:0100 ($00:0100).

SNES_MAP_MODE = $20
SNES_ROM_SIZE = $05             ; 32 KiB (1 << 5 KiB)
.define SNES_GAME_CODE "TOPL"
.define SNES_TITLE     "TOPEMU SNES LOROM    "

        .include "snes_common.inc"
