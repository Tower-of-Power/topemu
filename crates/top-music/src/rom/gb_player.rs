// SPDX-License-Identifier: 0BSD
//! Clean-room SM83 player for standalone Game Boy / Game Boy Color cartridges.
//!
//! Assembled and verified with RGBDS 1.0.4 (`rgbasm` + `rgblink`):
//!
//! ```asm
//! SECTION "VBlank", ROM0[$0040]
//! VBlankIrq:
//!     reti
//!
//! SECTION "Entry", ROM0[$0100]
//!     nop
//!     jp Start
//!
//! SECTION "Player", ROM0[$0150]
//! Start:
//!     di
//!     ld sp, $fffe
//!     ldh a, [$ff40]      ; LCDC
//!     bit 7, a
//!     jr nz, .lcd_on
//!     ld a, $91           ; enable LCD so VBlank IRQs fire at ~59.73 Hz
//!     ldh [$ff40], a
//! .lcd_on:
//!     xor a
//!     ldh [$ff0f], a      ; clear IF
//!     inc a
//!     ldh [$ffff], a      ; IE = VBlank only
//!     ei
//!     ld [$2000], a       ; select MBC1 bank 1 (ignored on ROM-only)
//!     ld hl, $4000        ; stream origin in ROMX
//!
//! Frame:
//!     ld a, [hl+]
//!     cp $ff
//!     jr z, Done
//!     cp $fe
//!     jr z, Jump
//!     bit 7, a
//!     jr z, Writes
//!     and $7f
//!     ld b, a
//! .idle:
//!     halt
//!     nop
//!     dec b
//!     jr nz, .idle
//!     jr Frame
//!
//! Writes:
//!     ld b, a
//!     halt
//!     nop
//! .write_loop:
//!     ld a, [hl+]         ; low byte of $FF10..$FF3F
//!     ld c, a
//!     ld a, [hl+]         ; register value
//!     ldh [c], a
//!     dec b
//!     jr nz, .write_loop
//!     jr Frame
//!
//! Jump:
//!     ld a, [hl+]         ; target ROMX bank (1..=31)
//!     ld e, [hl]
//!     inc hl
//!     ld d, [hl]
//!     ld [$2000], a
//!     ld h, d
//!     ld l, e
//!     jr Frame
//!
//! Done:
//!     halt
//!     nop
//!     jr Done
//! ```

/// VBlank interrupt vector byte at `$0040` (`reti`).
pub const VBLANK_IRQ: u8 = 0xD9;

/// Entry point stub at `$0100..$0104` (`nop; jp $0150`).
pub const ENTRY_POINT: [u8; 4] = [0x00, 0xC3, 0x50, 0x01];

/// Assembled SM83 player placed at `$0150..$019D`.
pub const PLAYER: [u8; 77] = [
    0xF3, 0x31, 0xFE, 0xFF, 0xF0, 0x40, 0xCB, 0x7F, 0x20, 0x04, 0x3E, 0x91, 0xE0, 0x40, 0xAF, 0xE0,
    0x0F, 0x3C, 0xE0, 0xFF, 0xFB, 0xEA, 0x00, 0x20, 0x21, 0x00, 0x40, 0x2A, 0xFE, 0xFF, 0x28, 0x29,
    0xFE, 0xFE, 0x28, 0x1A, 0xCB, 0x7F, 0x28, 0x0A, 0xE6, 0x7F, 0x47, 0x76, 0x00, 0x05, 0x20, 0xFB,
    0x18, 0xE9, 0x47, 0x76, 0x00, 0x2A, 0x4F, 0x2A, 0xE2, 0x05, 0x20, 0xF9, 0x18, 0xDD, 0x2A, 0x5E,
    0x23, 0x56, 0xEA, 0x00, 0x20, 0x62, 0x6B, 0x18, 0xD2, 0x76, 0x00, 0x18, 0xFC,
];

/// 0BSD notice embedded at `$0200` in Bank 0 of exported cartridges.
pub const NOTICE: &[u8] = b"\
SPDX-License-Identifier: 0BSD\n\
\n\
The Game Boy TopSound player is available under the BSD Zero Clause License.\n\
Copyright (C) 2026 Tower of Power contributors\n\
\n\
Permission to use, copy, modify, and/or distribute this software for any\n\
purpose with or without fee is hereby granted.\n";
