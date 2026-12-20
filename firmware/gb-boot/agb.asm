; SPDX-License-Identifier: MPL-2.0
; Project-authored open boot ROM for Game Boy Advance in GB mode (role: gb-agb, 2,304 bytes).
; Increments final B at handover: B = $01, F = $00 in native mode;
; B = (s + 1) mod 256, F = increment Z/H flags (N=C=0) in DMG compatibility mode.
; Renders the unscaled splash logo from the HRAM buffer ($FF80-$FFAF).

DEF IS_AGB EQU 1
INCLUDE "color.inc"
