; SPDX-License-Identifier: MPL-2.0
; Project-authored open boot ROM for mainline Game Boy Color (role: gb-cgb, 2,304 bytes).
; Leaves B = $00, F = $80 in native mode; B = s, F = $80 in DMG compatibility mode.
; Rereads cartridge $0104-$0133 for the unscaled splash logo.

DEF IS_AGB EQU 0
INCLUDE "color.inc"
