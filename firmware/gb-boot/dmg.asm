; SPDX-License-Identifier: MPL-2.0
; Project-authored open boot ROM for mainline DMG (role: gb-dmg, 256 bytes).
; Leaves A = $01 at handover ($FF50 write value $01).

DEF BOOT_A EQU $01
INCLUDE "mono.inc"
