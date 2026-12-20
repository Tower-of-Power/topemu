; SPDX-License-Identifier: MPL-2.0
; Project-authored open boot ROM for Game Boy Pocket (role: gb-mgb, 256 bytes).
; Leaves A = $FF at handover ($FF50 write value $FF).

DEF BOOT_A EQU $ff
INCLUDE "mono.inc"
