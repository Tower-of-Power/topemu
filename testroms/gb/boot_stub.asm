; SPDX-License-Identifier: MPL-2.0
; Minimal project-authored test-only Game Boy boot stub (256 bytes).
; Contains NO Nintendo logo bytes and performs NO logo or checksum lock-up.
; Assemble with RGBDS 1.0.4:
;   DMG: rgbasm -DBOOT_A=1   -o boot_dmg.o boot_stub.asm
;   MGB: rgbasm -DBOOT_A=255 -o boot_mgb.o boot_stub.asm

IF !DEF(BOOT_A)
DEF BOOT_A EQU $01
ENDC

SECTION "BootStub", ROM0[$0000]
Start:
    ld sp, $fffe

    ; Initialize minimal display and interrupt baseline.
    ld a, $fc
    ldh [$ff47], a          ; BGP = $FC
    ld a, $91
    ldh [$ff40], a          ; LCDC = $91 (LCD on, BG on)
    ld a, $01
    ldh [$ff0f], a          ; IF = $01 (VBlank flag)

    ; Derive DMG/MGB handover flags from cartridge header checksum byte ($014D):
    ; F = $80 when [$014D] == 0, else $B0.
    ld hl, $014d
    ld a, [hl]
    or a
    jr z, .checksum_zero
    ld e, $b0
    jr .load_regs
.checksum_zero:
    ld e, $80

.load_regs:
    ld d, BOOT_A
    push de
    pop af
    ld bc, $0013
    ld de, $00d8
    ld hl, $014d

    ; Pad up to $00FE so `ldh [$50], a` executes as the final two-byte
    ; instruction of the 256-byte boot overlay, handing off to PC = $0100.
    ds $00fe - @, $00

Handover:
    ldh [$ff50], a
