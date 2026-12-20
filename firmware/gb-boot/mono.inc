; SPDX-License-Identifier: MPL-2.0
; Project-authored open Game Boy monochrome boot ROM body (DMG / MGB, 256 bytes).
;
; Clean-room implementation from firmware/gb-boot/README.md (R-BOOT #766),
; crates/top-core/src/gb/boot.rs, and crates/top-core/src/gb/board.rs (R-SYS #761).
;
; Properties:
; - Contains ZERO Nintendo logo bytes: logo tiles are expanded live at runtime
;   from cartridge header bytes $0104-$0133 (48 bytes -> 24 8x8 tiles at $8010-$818F).
; - Installs a project-original emblem glyph at tile $19 ($8190-$819F).
; - Performs NO logo comparison lock-up and NO header-checksum lock-up:
;   malformed headers follow the exact same constant-time path to PC = $0100.
; - Preserves DMG/MGB F-flag derivation from cartridge byte [$014D]:
;   F = $80 when [$014D] == $00, else $B0.
; - Executes `ldh [$ff50], a` at $00FE-$00FF with A = BOOT_A ($01 DMG / $FF MGB),
;   unmapping the boot overlay right before the first cartridge fetch at $0100.

IF !DEF(BOOT_A)
FAIL "BOOT_A must be defined ($01 for gb-dmg, $ff for gb-mgb)"
ENDC

SECTION "OpenMonoBoot", ROM0[$0000]
Start:
    ; Initialize stack at top of HRAM ($FFFE) and clear all 8 KiB of VRAM ($8000-$9FFF)
    ; while the LCD is off so every VRAM write is unconditionally granted.
    ld sp, $fffe
    xor a
    ld hl, $9fff
.clear_vram:
    ld [hl-], a
    bit 7, h
    jr nz, .clear_vram

    ; Expand the 48 cartridge header logo bytes ($0104-$0133) into 24 doubled
    ; 2bpp tiles at VRAM $8010-$818F (tile indices $01-$18). Constant-time loop.
    ld de, $0104
    ld hl, $8010
.logo_loop:
    ld a, [de]
    inc de
    ld c, a
    call ExpandNibble
    call ExpandNibble
    ld a, e
    cp $34
    jr nz, .logo_loop

    ; Install project-original open-boot mark glyph into tile $19 ($8190-$819F).
    ; HL is already $8190 on exit from .logo_loop.
    ld de, MarkTile
    ld b, 8
.mark_loop:
    ld a, [de]
    inc de
    ld [hl+], a
    inc hl
    dec b
    jr nz, .mark_loop

    ; Build centered two-row monochrome tilemap:
    ; Row 8 ($9904-$990F): tiles $01-$0C, followed at $9910 by mark tile $19.
    ; Row 9 ($9924-$992F): tiles $0D-$18.
    ld hl, $9904
    ld a, $01
.map_row0:
    ld [hl+], a
    inc a
    cp $0d
    jr nz, .map_row0
    ld [hl], $19
    ld l, $24
.map_row1:
    ld [hl+], a
    inc a
    cp $19
    jr nz, .map_row1

    ; Initialize APU matching R-BOOT/R-SYS handover registers ($FF10-$FF26):
    ; Power on NR52 first so subsequent channel/master writes take effect.
    ld a, $80
    ldh [$ff26], a          ; NR52 = $80 (APU power on)
    ldh [$ff11], a          ; NR11 = $80 (CH1 50% duty, length 0 -> reads $BF)
    ld a, $77
    ldh [$ff24], a          ; NR50 = $77 (L/R max volume)
    ld a, $f3
    ldh [$ff25], a          ; NR51 = $F3 (L/R routing)
    ldh [$ff12], a          ; NR12 = $F3 (CH1 initial vol 15, decay, pace 3)

    ; Enable LCD with logo positioned 96 px above center (SCY = $60) and BGP = $FC.
    ld a, $60
    ldh [$ff42], a          ; SCY = $60
    ld a, $fc
    ldh [$ff47], a          ; BGP = $FC
    ld a, $91
    ldh [$ff40], a          ; LCDC = $91 (LCD on, $8000 tile data, BG on)

    ; Scroll 16 steps of 6 px (96 -> 0) and hold 4 frames (20 VBlanks total).
    ; Trigger two-note CH1 chime ($783 then $7C1) on steps 15 and 16.
    ld b, 20
.wait_vbl:
    ldh a, [$ff44]
    cp $90
    jr nz, .wait_vbl

    ldh a, [$ff42]
    or a
    jr z, .wait_ly0
    sub 6
    ldh [$ff42], a

    ld a, b
    cp 6
    jr nz, .check_note2
    ld a, $83               ; CH1 note 1 period low ($783, ~1.05 kHz)
    jr .trigger_ch1
.check_note2:
    cp 5
    jr nz, .wait_ly0
    ld a, $c1               ; CH1 note 2 period low ($7C1, ~2.08 kHz)
.trigger_ch1:
    ldh [$ff13], a          ; NR13
    ld a, $87               ; trigger + length disabled + period high 7
    ldh [$ff14], a          ; NR14

    ; Wait until LY wraps to 0 on line 153 (still VBlank mode 1, STAT = $85).
    ; On the final iteration (B -> 0), exiting here aligns handover into line 153.
.wait_ly0:
    ldh a, [$ff44]
    or a
    jr nz, .wait_ly0
    dec b
    jr nz, .wait_vbl

    ; Derive handover flags F from cartridge header checksum byte ($014D)
    ; without locking up on invalid checksums:
    ; F = $80 (Z=1, N=0, H=0, C=0) if [$014D] == 0,
    ; F = $B0 (Z=1, N=0, H=1, C=1) if [$014D] != 0.
    ; Both branches execute in identical M-cycles (constant timing).
    ld hl, $014d
    ld a, [hl]
    or a
    jr z, .checksum_zero
    ld a, $ff
    add a, $01
    jr .load_regs
.checksum_zero:
    jr .checksum_pad
.checksum_pad:
    jr .load_regs

.load_regs:
    ld bc, $0013
    ld de, $00d8
    ld a, BOOT_A
    jr Handover

; Expand the high nibble of C into 8 horizontally-doubled pixels in D, shifting
; C left by 4 bits so a second call expands the original low nibble.
; Writes two identical 2bpp tile rows (D, $00, D, $00) at [HL] and advances HL by 4.
; Constant-time (zero data-dependent branches). Preserves DE.
ExpandNibble:
    push de
    ld b, 4
.bit:
    sla d
    sla d
    sla c
    sbc a, a
    and $03
    or d
    ld d, a
    dec b
    jr nz, .bit
    ld a, d
    pop de
    ld [hl+], a
    inc hl
    ld [hl+], a
    inc hl
    ret

; Project-original 1bpp 8x8 glyph for tile $19 (hollow circle with center bar).
MarkTile:
    db $00, $3c, $42, $5a, $42, $3c, $00, $00

    ; Zero-pad up to $00FE so `ldh [$ff50], a` is the exact final two-byte instruction.
    ds $00fe - @, $00

STATIC_ASSERT @ == $00fe, "Handover must begin at $00FE"
Handover:
    ldh [$ff50], a
STATIC_ASSERT @ == $0100, "Monochrome open boot ROM must be exact 256 bytes"
