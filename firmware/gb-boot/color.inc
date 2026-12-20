; SPDX-License-Identifier: MPL-2.0
; Project-authored open Game Boy Color / AGB boot ROM body (2,304 bytes).
;
; Clean-room implementation from firmware/gb-boot/README.md (R-BOOT #766),
; crates/top-core/src/gb/boot.rs, crates/top-core/src/gb/board.rs (R-SYS #761),
; and docs/adr/0025-game-boy-family.md.
;
; Properties:
; - Conventional 2,304-byte colour boot ROM layout:
;   $0000-$00FF lower overlay, $0100-$01FF zero-filled cartridge header hole,
;   $0200-$08FF upper overlay.
; - Contains ZERO Nintendo logo bytes or vendor artwork: cartridge header bytes
;   $0104-$0133 are buffered into HRAM ($FF80-$FFAF), expanded live into 24
;   doubled 2bpp tiles at VRAM bank 0 $8010-$818F, and packed into 6 unscaled
;   splash tiles in VRAM bank 1 (reread from $0104-$0133 on CGB; read from HRAM
;   $FF80-$FFAF on AGB). Splash wordmark ("TOPEMU") and mark tile ($19) are
;   project-original.
; - Accepts malformed logos and header checksums without locking up, following
;   the same CGB flag ($0143.7) and gated title sum rules as valid headers.
; - Implements all 94 automatic DMG colourisation selectors (65 unambiguous +
;   29 fourth-byte $0137 collisions), all 12 exact manual button combinations
;   with holdoff extension and release retention, all 51 RGB555 configurations,
;   and the gated-sum $43/$58 DMG logo tilemap restoration.
; - Fades BG palettes to white ($7FFF), clears splash tiles/maps via CGB GDMA
;   from zeroed WRAM bank 2, restores VBK=0 and SVBK=0, configures KEY0/OPRI
;   and handover registers, and executes `ldh [$ff50], a` ($11) at $00FE-$00FF.

IF !DEF(IS_AGB)
FAIL "IS_AGB must be defined (0 for gb-cgb, 1 for gb-agb)"
ENDC

; HRAM layout ($FF80-$FFAF holds the retained 48-byte cartridge logo copy).
DEF hLogoBuf    EQU $ff80
DEF hTitleSum   EQU $ffb0
DEF hPaletteCfg EQU $ffb1
DEF hLastManual EQU $ffb2
DEF hHoldoff    EQU $ffb3
DEF hIsDmg      EQU $ffb4
DEF hAnimStep   EQU $ffb5
DEF hColorPhase EQU $ffb6

; WRAM bank 2 scratch addresses (SVBK = 2 during splash, fade, and GDMA).
; $D000-$D3FF remains pure $00 as the GDMA zero source.
; $DF00-$DF3F holds the 64-byte BG palette shadow and is cleared after fade.
DEF wGdmaZero   EQU $d000
DEF wPalShadow  EQU $df00

; Open splash cadence (measured shorter splash; see firmware/gb-boot/README.md).
DEF ANIM_ITERATIONS      EQU 6
DEF MANUAL_HOLDOFF_STEPS EQU 4
DEF FADE_STEPS           EQU 4

SECTION "OpenColorBootLow", ROM0[$0000]
Start:
    ld sp, $fffe
    jp MainInit

    ds $00fe - @, $00

STATIC_ASSERT @ == $00fe, "Handover must begin at $00FE"
Handover:
    ldh [$ff50], a
STATIC_ASSERT @ == $0100, "Lower colour boot overlay must be exact 256 bytes"

SECTION "OpenColorBootHole", ROM0[$0100]
    ds $0100, $00
STATIC_ASSERT @ == $0200, "Cartridge header hole must span $0100-$01FF"

SECTION "OpenColorBootHigh", ROM0[$0200]
MainInit:
    ; Clear VRAM bank 0 ($8000-$9FFF) while LCD is off.
    xor a
    ldh [$ff4f], a              ; VBK = 0
    call ClearVramBank

    ; Clear VRAM bank 1 ($8000-$9FFF).
    ld a, 1
    ldh [$ff4f], a              ; VBK = 1
    call ClearVramBank
    xor a
    ldh [$ff4f], a              ; VBK = 0

    ; Clear WRAM bank 2 ($D000-$DFFF) and keep SVBK = 2 during splash/fade/GDMA.
    ld a, 2
    ldh [$ff70], a              ; SVBK = 2
    xor a
    ld hl, $dfff
.clear_wram2:
    ld [hl-], a
    bit 4, h                    ; $DFFF..$D000 have bit 4 set; $CFFF clears it
    jr nz, .clear_wram2

    ; Clear OAM ($FE00-$FE9F, 160 bytes).
    ld hl, $fe00
    ld b, 160
.clear_oam:
    ld [hl+], a
    dec b
    jr nz, .clear_oam

    ; Initialize APU matching R-BOOT/R-SYS handover registers ($FF10-$FF26).
    ld a, $80
    ldh [$ff26], a              ; NR52 = $80 (APU power on)
    ldh [$ff11], a              ; NR11 = $80 (CH1 50% duty, length 0 -> reads $BF)
    ld a, $77
    ldh [$ff24], a              ; NR50 = $77
    ld a, $f3
    ldh [$ff25], a              ; NR51 = $F3
    ldh [$ff12], a              ; NR12 = $F3 (CH1 vol 15, decay, pace 3)

    ; Initialize Wave RAM ($FF30-$FF3F) with alternating $00, $FF (CGB & AGB).
    ld hl, $ff30
    ld b, 8
.wave_loop:
    xor a
    ld [hl+], a
    dec a                       ; A = $FF
    ld [hl+], a
    dec b
    jr nz, .wave_loop

    ; Buffer the 48 cartridge header logo bytes ($0104-$0133) into HRAM $FF80-$FFAF.
    ld hl, $0104
    ld de, hLogoBuf
    ld b, 48
.buf_logo:
    ld a, [hl+]
    ld [de], a
    inc de
    dec b
    jr nz, .buf_logo

    ; Expand the 48 cartridge logo bytes into 24 doubled 2bpp tiles at VRAM0
    ; $8010-$818F (tiles $01-$18). Constant-time loop, zero logo comparison.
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

    ; Install project-original hollow-circle mark glyph at VRAM0 tile $19 ($8190-$819F).
    ld de, MarkTile
    ld b, 8
.mark_loop:
    ld a, [de]
    inc de
    ld [hl+], a
    inc hl
    dec b
    jr nz, .mark_loop

    ; Build splash graphics in VRAM bank 1:
    ; - Tiles $01-$06 ($8010-$806F): unscaled 1x cartridge logo (48x8 px)
    ; - Tiles $08-$0D ($8080-$80DF): project-original "TOPEMU" wordmark
    ld a, 1
    ldh [$ff4f], a              ; VBK = 1
IF IS_AGB == 0
    ld de, $0104                ; CGB rereads cartridge header for small logo
ELSE
    ld de, hLogoBuf             ; AGB reads HRAM logo buffer for small logo
ENDC
    ld hl, $8010
    ld b, 6
.small_logo_loop:
    push bc
    push de
    call PackLogoHalf           ; rows 0-3
    pop de
    push de
    ld a, e
    add a, 24
    ld e, a
    jr nc, .no_half_carry
    inc d
.no_half_carry:
    call PackLogoHalf           ; rows 4-7
    pop de
    inc de
    inc de
    inc de
    inc de
    pop bc
    dec b
    jr nz, .small_logo_loop

    ; Expand 6 project-original 1bpp 8x8 wordmark glyphs into VRAM1 $8080-$80DF.
    ld de, WordmarkTiles
    ld hl, $8080
    ld b, 48
.wordmark_loop:
    ld a, [de]
    inc de
    ld [hl+], a
    inc hl
    dec b
    jr nz, .wordmark_loop

    ; Populate VRAM bank 1 CGB attribute map:
    ; Row 7 ($98E7-$98EC): VRAM bank 1 + palettes 1..6 ($09..$0E).
    ; Row 10 ($9947-$994C): VRAM bank 1 + palette 0 ($08).
    ld hl, $98e7
    ld a, $09
    ld b, 6
.attr_wordmark:
    ld [hl+], a
    inc a
    dec b
    jr nz, .attr_wordmark

    ld hl, $9947
    ld a, $08
    ld b, 6
.attr_logo:
    ld [hl+], a
    dec b
    jr nz, .attr_logo

    ; Populate VRAM bank 0 splash tilemap.
    xor a
    ldh [$ff4f], a              ; VBK = 0
    ld hl, $98e7
    ld a, $08                   ; tiles $08-$0D ("TOPEMU")
    ld b, 6
.map_wordmark:
    ld [hl+], a
    inc a
    dec b
    jr nz, .map_wordmark

    ld hl, $9947
    ld a, $01                   ; tiles $01-$06 (unscaled cartridge logo)
    ld b, 6
.map_logo:
    ld [hl+], a
    inc a
    dec b
    jr nz, .map_logo

    ; Evaluate CGB flag ($0143.7), gated title checksum, and automatic colourisation.
    xor a
    ldh [hTitleSum], a
    ldh [hLastManual], a
    ldh [hHoldoff], a
    ldh [hIsDmg], a
    ldh [hColorPhase], a
    ld a, DEFAULT_PALETTE_CFG
    ldh [hPaletteCfg], a

    ld a, [$0143]
    bit 7, a
    jr nz, .init_palettes       ; bit 7 set -> colour-capable (native mode)

    ; DMG cartridge: mark hIsDmg = 1 and check licensee gate ($01 or $33 + "01").
    ld a, 1
    ldh [hIsDmg], a
    ld a, [$014b]
    cp $01
    jr z, .licensee_ok
    cp $33
    jr nz, .init_palettes       ; ineligible -> s = 0, default config 1C/3
    ld a, [$0144]
    cp $30                      ; ASCII '0'
    jr nz, .init_palettes
    ld a, [$0145]
    cp $31                      ; ASCII '1'
    jr nz, .init_palettes

.licensee_ok:
    ; Sum all 16 bytes from $0134 through $0143 modulo 256 -> gated title sum s.
    ld hl, $0134
    ld b, 16
    xor a
.sum_title:
    add a, [hl]
    inc hl
    dec b
    jr nz, .sum_title
    ldh [hTitleSum], a

    ; Search 65 unambiguous automatic selectors.
    ld hl, AutoTable
    ld b, AUTO_TABLE_COUNT
.auto_loop:
    cp [hl]
    inc hl
    jr z, .auto_found
    inc hl
    dec b
    jr nz, .auto_loop

    ; Search 29 fourth-byte ($0137) collision selectors.
    ld hl, $0137
    ld c, [hl]
    ld hl, CollisionTable
    ld b, COLLISION_TABLE_COUNT
.coll_loop:
    cp [hl]
    inc hl
    jr nz, .coll_skip
    ld e, a
    ld a, [hl]
    cp c
    ld a, e
    jr z, .coll_found
.coll_skip:
    inc hl
    inc hl
    dec b
    jr nz, .coll_loop
    jr .init_palettes           ; unlisted / unmatched -> keep default 1C/3 and sum s

.coll_found:
    inc hl
.auto_found:
    ld a, [hl]
    ldh [hPaletteCfg], a

.init_palettes:
    ; Initialize WRAM2 BG palette shadow ($DF00-$DF3F) to white ($7FFF).
    ld hl, wPalShadow
    ld b, 32
.fill_white_shadow:
    ld a, $ff
    ld [hl+], a
    ld a, $7f
    ld [hl+], a
    dec b
    jr nz, .fill_white_shadow

    ; Seed BG0 colours 1 & 2 (small logo) with default neutral splash tones.
    ld hl, wPalShadow + 2
    ld a, $10
    ld [hl+], a
    ld a, $42
    ld [hl+], a
    ld a, $e7
    ld [hl+], a
    ld a, $1c
    ld [hl+], a

    call UpdateWordmarkPalettes
    call UploadBgPaletteShadow

    ; Set BGP = $FC and enable LCD (LCDC = $91).
    ld a, $fc
    ldh [$ff47], a
    ld a, $91
    ldh [$ff40], a

    ; Main splash animation: ANIM_ITERATIONS two-VBlank iterations, extended
    ; while manual override holdoff (hHoldoff) remains nonzero.
    ld a, ANIM_ITERATIONS
    ldh [hAnimStep], a

.anim_loop:
    call WaitVBlank
    call UploadBgPaletteShadow
    call PollManualPalette

    ldh a, [hAnimStep]
    or a
    jr z, .anim_hold_only
    dec a
    ldh [hAnimStep], a

    ; Two-note CH1 chime ($783 on step 4, $7C1 on step 6).
    cp 2
    jr nz, .check_note2
    ld a, $83                   ; CH1 note 1 period low ($783, ~1.05 kHz)
    jr .play_chime
.check_note2:
    or a
    jr nz, .step_rainbow
    ld a, $c1                   ; CH1 note 2 period low ($7C1, ~2.08 kHz)
.play_chime:
    ldh [$ff13], a              ; NR13
    ld a, $87                   ; trigger + length disabled + period high 7
    ldh [$ff14], a              ; NR14

.step_rainbow:
    ldh a, [hColorPhase]
    inc a
    cp 6
    jr c, .phase_ok
    xor a
.phase_ok:
    ldh [hColorPhase], a
    call UpdateWordmarkPalettes

.anim_hold_only:
    ldh a, [hHoldoff]
    or a
    jr z, .finish_anim_iter
    dec a
    ldh [hHoldoff], a

.finish_anim_iter:
    call WaitVBlankEnd
    call WaitVBlank
    call WaitVBlankEnd

    ldh a, [hAnimStep]
    ld b, a
    ldh a, [hHoldoff]
    or b
    jr nz, .anim_loop

    ; Fade all 8 BG palettes to white ($7FFF) over FADE_STEPS VBlanks.
    ld b, FADE_STEPS
.fade_loop:
    push bc
    call FadeShadowStep
    call WaitVBlank
    call UploadBgPaletteShadow
    call WaitVBlankEnd
    pop bc
    dec b
    jr nz, .fade_loop

    ; Clear WRAM2 palette shadow ($DF00-$DF3F) so all of WRAM bank 2 is $00.
    ld hl, wPalShadow
    ld b, 64
    xor a
.clear_shadow:
    ld [hl+], a
    dec b
    jr nz, .clear_shadow

    ; Clear animation tilemap/attributes and VRAM bank 1 tiles via CGB GDMA
    ; sourcing zeroed WRAM bank 2 ($D000).
    call WaitVBlank
    xor a
    ldh [$ff4f], a              ; VBK = 0
    ld d, $98
    ld e, 63                    ; 64 blocks: VRAM0 $9800-$9BFF (2,048 dots)
    call RunGdmaZero

    ld a, 1
    ldh [$ff4f], a              ; VBK = 1
    ld d, $80
    ld e, 31                    ; 32 blocks: VRAM1 $8000-$81FF (1,024 dots)
    call RunGdmaZero
    call WaitVBlankEnd

    call WaitVBlank
    ld d, $98
    ld e, 63                    ; 64 blocks: VRAM1 $9800-$9BFF (2,048 dots)
    call RunGdmaZero
    call WaitVBlankEnd

    ; Return VRAM and WRAM banking to ordinary cartridge mapping, restore P1=$00,
    ; and clear IF so the final VBlank asserts exact IF = $E1.
    xor a
    ldh [$ff4f], a              ; VBK = 0 (reads $FE)
    ldh [$ff70], a              ; SVBK = 0 (bank 1 effective, reads $F8 in native)
    ldh [$ff00], a              ; P1 = $00 (reads $CF with no keys held)
    ldh [$ff0f], a              ; clear IF before final VBlank

    call WaitVBlank

    ldh a, [hIsDmg]
    or a
    jr nz, .compat_handover

    ; --- Native CGB / AGB handover ---
    ; Clear OBJ0 colour 0 low byte (other OBJ CRAM entries stay untouched).
    xor a
    ldh [$ff6a], a              ; OCPS = $00
    ldh [$ff6b], a              ; OCPD = $00
    ; Set SC = $03 so native CGB/AGB reads $7F per R-SYS §5 / Pan Docs.
    ld a, $03
    ldh [$ff02], a
    ; Write raw cartridge $0143 value to KEY0 ($FF4C).
    ld a, [$0143]
    ldh [$ff4c], a

    ld bc, $0000
    ld de, $ff56
    ld hl, $000d
    xor a                       ; F = $80 (Z=1, N=0, H=0, C=0)
IF IS_AGB != 0
    inc b                       ; AGB native: B = $01, F = $00
ENDC
    ld a, $11
    jp Handover

.compat_handover:
    ; --- DMG compatibility handover ---
    ; Write KEY0 = $04, then OPRI = $01, then BG0/OBJ0/OBJ1 palettes, then
    ; optional DMG logo tilemap for gated sum $43 or $58.
    ld a, $04
    ldh [$ff4c], a              ; KEY0 = $04 (DMG compatibility)
    ld a, $01
    ldh [$ff6c], a              ; OPRI = $01 (DMG X-coordinate priority)

    ; Resolve ConfigTable[hPaletteCfg] -> (bg0_pal, obj0_pal, obj1_pal).
    ldh a, [hPaletteCfg]
    ld e, a
    add a, a
    add a, e                    ; A = cfg * 3 (max 150)
    ld e, a
    ld d, 0
    ld hl, ConfigTable
    add hl, de

    ; Write BG0 (8 bytes from BCPS = $80 -> leaves BCPS = $88, readback $C8).
    ld a, $80
    ldh [$ff68], a
    ld a, [hl+]
    push hl
    ld c, $69
    call WritePalette8
    pop hl

    ; Write OBJ0 + OBJ1 (16 bytes from OCPS = $80 -> leaves OCPS = $90, readback $D0).
    ld a, $80
    ldh [$ff6a], a
    ld a, [hl+]
    push hl
    ld c, $6b
    call WritePalette8
    pop hl
    ld a, [hl]
    ld c, $6b
    call WritePalette8

    ; Restore DMG logo tilemap and HL = $991A when gated sum is $43 or $58.
    ldh a, [hTitleSum]
    cp $43
    jr z, .restore_dmg_map
    cp $58
    jr z, .restore_dmg_map
    ld hl, $007c
    jr .compat_regs

.restore_dmg_map:
    ld hl, $9904
    ld a, $01
.dmg_row0:
    ld [hl+], a
    inc a
    cp $0d
    jr nz, .dmg_row0
    ld [hl], $19
    ld l, $24
.dmg_row1:
    ld [hl+], a
    inc a
    cp $19
    jr nz, .dmg_row1
    ld hl, $991a

.compat_regs:
    ldh a, [hTitleSum]
    ld b, a                     ; B = s
    ld c, $00                   ; C = $00
    ld de, $0008                ; DE = $0008
    xor a                       ; F = $80 (Z=1, N=0, H=0, C=0)
IF IS_AGB != 0
    inc b                       ; AGB compat: B = (s+1)&$FF, F = Z|H of increment
ENDC
    ld a, $11
    jp Handover

; ---------------------------------------------------------------------------
; Subroutines
; ---------------------------------------------------------------------------

ClearVramBank:
    xor a
    ld hl, $9fff
.loop:
    ld [hl-], a
    bit 7, h
    jr nz, .loop
    ret

WaitVBlank:
    ldh a, [$ff44]
    cp $90
    jr nz, WaitVBlank
    ret

WaitVBlankEnd:
    ldh a, [$ff44]
    cp $90
    jr z, WaitVBlankEnd
    ret

; Expand high nibble of C into 8 horizontally doubled pixels in D, shifting C
; left by 4 bits so a second call expands the low nibble. Constant-time.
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

; Pack two adjacent 4x4 header logo blocks at [DE+0..1] (left) and [DE+2..3]
; (right) into 4 unscaled 2bpp tile rows (8 bytes) at [HL], advancing HL by 8.
PackLogoHalf:
    ld a, [de]
    ld b, a
    inc de
    ld a, [de]
    ld c, a
    inc de
    ld a, [de]
    push de
    ld d, a
    call PackBytePair
    pop de
    inc de
    ld a, [de]
    ld b, c
    ld d, a
    ; fall through to PackBytePair

PackBytePair:
    ld a, d
    swap a
    and $0f
    ld e, a
    ld a, b
    and $f0
    or e
    ld [hl+], a
    inc hl
    ld a, b
    swap a
    and $f0
    ld e, a
    ld a, d
    and $0f
    or e
    ld [hl+], a
    inc hl
    ret

; Rotate 6 rainbow accent colours into BG palettes 1..6 (colour index 1) in
; WRAM bank 2 shadow ($DF0A, $DF12, $DF1A, $DF22, $DF2A, $DF32).
UpdateWordmarkPalettes:
    ldh a, [hColorPhase]
    ld c, a
    ld de, wPalShadow + 10      ; BG1 colour 1
    ld b, 6
.loop:
    ld a, c
    add a, a                    ; phase * 2
    ld l, a
    ld h, 0
    push de
    ld de, RainbowColors
    add hl, de
    pop de
    ld a, [hl+]
    ld [de], a
    inc de
    ld a, [hl]
    ld [de], a
    ld a, e
    add a, 7                    ; +1 already done + 7 = +8 bytes (next BG palette)
    ld e, a
    jr nc, .no_carry
    inc d
.no_carry:
    inc c
    ld a, c
    cp 6
    jr c, .next
    ld c, 0
.next:
    dec b
    jr nz, .loop
    ret

; Upload 64-byte BG palette shadow from WRAM2 ($DF00-$DF3F) into BCPD ($FF69).
; Must be called while LCD is off or in VBlank (takes 512 M-cycles = 2,048 dots).
UploadBgPaletteShadow:
    ld a, $80
    ldh [$ff68], a              ; BCPS = $80 (index 0, auto-increment)
    ld hl, wPalShadow
    ld c, $69
    ld b, 64
.loop:
    ld a, [hl+]
    ldh [c], a
    dec b
    jr nz, .loop
    ret

; Poll P1 ($FF00) during DMG-mode splash animation for one of the 12 exact
; manual palette combinations. Updates preview colours and reloads hHoldoff on
; a new valid selection. Invalid combos are ignored; release retains selection.
PollManualPalette:
    ldh a, [hIsDmg]
    or a
    ret z

    ld a, $20                   ; P14 low -> directions (Right/Left/Up/Down)
    ldh [$ff00], a
    ldh a, [$ff00]
    ldh a, [$ff00]
    cpl
    and $0f
    ld b, a

    ld a, $10                   ; P15 low -> actions (A/B/Select/Start)
    ldh [$ff00], a
    ldh a, [$ff00]
    ldh a, [$ff00]
    cpl
    and $0f
    swap a
    or b
    ld c, a

    xor a                       ; restore P1 = $00 ($CF when no buttons held)
    ldh [$ff00], a

    ld a, c
    or a
    ret z                       ; no buttons pressed -> keep current selection

    ld hl, ManualTable
    ld b, MANUAL_TABLE_COUNT
.loop:
    cp [hl]
    jr z, .matched
    ld de, 6
    add hl, de
    dec b
    jr nz, .loop
    ret                         ; invalid combination -> ignore

.matched:
    ld d, a
    ldh a, [hLastManual]
    cp d
    ret z                       ; same combination still held -> do not reload holdoff

    ld a, d
    ldh [hLastManual], a
    inc hl                      ; HL -> cfg_index
    ld a, [hl+]
    ldh [hPaletteCfg], a

    ; Update BG0 preview colours (indices 1 & 2) in WRAM2 shadow and live CRAM.
    ld a, $82
    ldh [$ff68], a
    ld de, wPalShadow + 2
    ld b, 4
.prev:
    ld a, [hl+]
    ld [de], a
    inc de
    ldh [$ff69], a
    dec b
    jr nz, .prev

    ld a, MANUAL_HOLDOFF_STEPS
    ldh [hHoldoff], a
    ret

; Advance all 32 RGB555 colours in WRAM2 shadow ($DF00-$DF3F) by +8 per channel,
; clamping each 5-bit channel to 31 ($1F). After 4 steps every colour is $7FFF.
FadeShadowStep:
    ld hl, wPalShadow
    ld b, 32
.color_loop:
    push bc
    ld c, [hl]                  ; lo = g2 g1 g0 r4 r3 r2 r1 r0
    inc hl
    ld b, [hl]                  ; hi = 0  b4 b3 b2 b1 b0 g4 g3
    dec hl

    ld a, c
    and $1f
    call FadeChannel
    ld d, a                     ; new R (0..31)

    ld a, c
    rlca
    rlca
    rlca
    and $07
    ld e, a
    ld a, b
    and $03
    add a, a
    add a, a
    add a, a
    or e
    call FadeChannel
    ld e, a                     ; new G (0..31)

    ld a, b
    rrca
    rrca
    and $1f
    call FadeChannel
    add a, a
    add a, a
    ld b, a                     ; new B << 2

    ld a, e
    and $07
    rrca
    rrca
    rrca
    or d
    ld [hl+], a                 ; write lo

    ld a, e
    rrca
    rrca
    rrca
    and $03
    or b
    ld [hl+], a                 ; write hi

    pop bc
    dec b
    jr nz, .color_loop
    ret

FadeChannel:
    add a, 8
    cp 32
    ret c
    ld a, 31
    ret

; Start GDMA from zeroed WRAM bank 2 ($D000) to VRAM (D*$100) for (E+1) blocks.
RunGdmaZero:
    ld a, HIGH(wGdmaZero)
    ldh [$ff51], a              ; HDMA1 = $D0
    xor a
    ldh [$ff52], a              ; HDMA2 = $00
    ld a, d
    ldh [$ff53], a              ; HDMA3 = dst_hi
    xor a
    ldh [$ff54], a              ; HDMA4 = $00
    ld a, e
    ldh [$ff55], a              ; HDMA5 = blocks - 1 (GDMA)
    ret

; Write 8 bytes (4 RGB555 colours) of PaletteTable[A] to [$FF00 + C].
WritePalette8:
    ld l, a
    ld h, 0
    add hl, hl
    add hl, hl
    add hl, hl
    ld de, PaletteTable
    add hl, de
    ld b, 8
.loop:
    ld a, [hl+]
    ldh [c], a
    dec b
    jr nz, .loop
    ret

; ---------------------------------------------------------------------------
; Project-original artwork and colourisation fact tables
; ---------------------------------------------------------------------------

; Project-original 1bpp 8x8 glyph for tile $19 (hollow circle with center bar).
MarkTile:
    db $00, $3c, $42, $5a, $42, $3c, $00, $00

; Project-original 1bpp 8x8 wordmark glyphs: "T", "O", "P", "E", "M", "U".
WordmarkTiles:
    db $00, $7e, $18, $18, $18, $18, $18, $00 ; T
    db $00, $3c, $66, $66, $66, $66, $3c, $00 ; O
    db $00, $7c, $66, $66, $7c, $60, $60, $00 ; P
    db $00, $7e, $60, $78, $60, $60, $7e, $00 ; E
    db $00, $66, $7e, $7e, $66, $66, $66, $00 ; M
    db $00, $66, $66, $66, $66, $66, $3c, $00 ; U

; Six RGB555 rainbow accent colours for the project-original splash wordmark.
RainbowColors:
    dw $001f, $01ff, $03e0, $7f00, $7c00, $7c1f

INCLUDE "color_tables.inc"

    ; Zero-pad remaining bytes through $08FF for exact 2,304-byte colour image.
    ds $0900 - @, $00

STATIC_ASSERT @ == $0900, "Colour open boot ROM must be exact 2,304 bytes"
