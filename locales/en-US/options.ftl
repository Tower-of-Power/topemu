# SPDX-License-Identifier: MPL-2.0
### Option schemas. The core's option keys and English labels stay as they
### are (ADR-0023 §6); the settings window translates them where it draws
### them, by key (crates/top-ui/src/settings/option_text.rs):
###   option-<key>                    the option's label (.help: what it does)
###   option-<key>-<value>            one choice
###   option-<key>-for-<context>      a label whose wording depends on more
###                                   than its key (the schema names the context)
###   option-<key>-<value>-for-<context>
###   option-category-<key>           a tab or a fold
### Keys become ids with "_" and "." written as "-". An option missing here
### shows its English schema text in every language. A .help never says when
### the option applies: the settings window adds that line from the schema.

## Fast-forward (Playback page).

# Context: Settings page, label of the fast-forward speed picker. Room: ~24 characters.
option-fast-forward-speed = Fast-forward speed
# Context: Fast-forward speed picker, the choice with no speed cap. Room: ~12 characters.
option-fast-forward-speed-unlimited = Unlimited

## Categories: the per-system tabs and the workarounds fold.

# Context: Per-system settings tab with the console, board and run-ahead options. Room: ~20 characters.
option-category-general = General
# Context: Per-system settings tab with the controllers and their buttons. Room: ~20 characters.
option-category-controls = Controls
# Context: Per-system settings tab with the picture options. Room: ~20 characters.
option-category-video = Video
# Context: Per-system settings tab with the sound options. Room: ~20 characters.
option-category-audio = Audio
# Context: Fold on the General tab over the registered emulation workarounds (developer options). Room: ~20 characters.
option-category-hacks = Accuracy workarounds

## Any off/on choice without a message of its own.

# Context: Switch caption of any off/on option while it is off. Room: ~10 characters.
option-toggle-off = Off
# Context: Switch caption of any off/on option while it is on. Room: ~10 characters.
option-toggle-on = On

## Mega Drive family: console (shared by Mega Drive, Mega CD, 32X, 32X CD and Mega LD).

# Context: Mega Drive General tab, the TV standard the console runs at (60 or 50 fields a second). Room: ~24 characters.
option-md-region = Video standard
# Context: Video standard choice; a TV standard name, usually left untranslated. Room: ~32 characters.
option-md-region-ntsc = NTSC
# Context: Video standard choice; a TV standard name, usually left untranslated. Room: ~32 characters.
option-md-region-pal = PAL

# Context: Mega Drive General tab (advanced), which console board revision is emulated. Room: ~24 characters.
option-md-board = Console board
# Context: Console board choice; Export means a console sold outside Japan. Room: ~32 characters.
option-md-board-early = Early Mega Drive (Export)
# Context: Console board choice; Export means a console sold outside Japan. Room: ~32 characters.
option-md-board-early-japan = Early Mega Drive (Japan)

# Context: Console board choice: the board described by the loaded content, from a console sold outside Japan. Room: ~32 characters.
option-md-board-supplied-for-export = Supplied board (Export)
# Context: Console board choice: the board described by the loaded content, from a Japanese console. Room: ~32 characters.
option-md-board-supplied-for-japan = Supplied board (Japan)

# Context: Mega Drive General tab (advanced), whether the console boots through its TMSS firmware. Room: ~24 characters.
option-md-tmss = TMSS firmware
    .help = Use the selected TMSS firmware or the built-in open boot ROM.

# Context: Mega Drive accuracy workaround switch: draws the picture with the exact, slower renderer. Room: ~24 characters.
option-md-strict-video = Strict video

# Context: 32X CD General tab (advanced), the execution profile: Play (fast) or Exact (debugger). Room: ~24 characters.
option-32xcd-profile = Execution profile
    .help = Exact enables the debugger. Changing the profile takes effect when the disc is opened again.
# Context: Execution profile choice. Room: ~32 characters.
option-32xcd-profile-play = Play
# Context: Execution profile choice. Room: ~32 characters.
option-32xcd-profile-exact = Exact

# Context: General tab, run-ahead (a predicted picture that hides input lag). Room: ~24 characters.
option-run-ahead = Run-ahead
    .help = Shows a predicted picture ahead of the audio. Suspended while the debugger is armed or integrity mode is on.
# Context: Run-ahead choice: no frames run ahead. Room: ~32 characters.
option-run-ahead-0 = Off

# Context: Game settings, Virtua Racing's SVP chip clock (an enhancement). Room: ~24 characters.
option-hack-0021 = SVP clock multiplier
    .help = Runs the SVP chip faster than real hardware. It can raise the frame rate of 3-D scenes when the SVP is the bottleneck. Not accurate; may break timing-sensitive code. 1× matches hardware.
# Context: SVP clock choice, a multiple of the real clock. Room: ~32 characters.
option-hack-0021-1 = 1× (hardware)
# Context: SVP clock choice, a multiple of the real clock. Room: ~32 characters.
option-hack-0021-1-5 = 1.5×
# Context: SVP clock choice, a multiple of the real clock. Room: ~32 characters.
option-hack-0021-2 = 2×
# Context: SVP clock choice, a multiple of the real clock. Room: ~32 characters.
option-hack-0021-3 = 3×
# Context: SVP clock choice, a multiple of the real clock. Room: ~32 characters.
option-hack-0021-4 = 4×

# Context: 32X game settings, check box that removes cartridge wait states for homebrew. Room: ~40 characters.
option-hack-0027 = Fast cartridge ROM access (homebrew)
    .help = Removes the 32X cartridge read wait states. Some homebrew made on emulators needs it to run at full frame rate. Not accurate to real hardware; leave off for commercial games. Changes apply at the next start because cartridge timing is part of the machine's save state and replay identity.

## Mega Drive family: controllers.

# Context: Mega Drive Controls tab, what is plugged into the first controller port. Room: ~24 characters.
option-md-pad-1 = Controller 1
    .help = Choose what is plugged into this port.
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-none = Unplugged
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-3 = 3-button pad
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-6 = 6-button pad
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-sega-mouse = Sega Mouse (2 buttons)
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-mega-mouse = Mega Mouse (4 buttons)
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-saturn-keyboard = Saturn keyboard (via adapter)
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-team-player = Team Player (4 pads)
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-ten-key = Mega Anser Ten Key Pad
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-ps2-low = PS/2 keyboard (D0/D1 adapter)
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-ps2-high = PS/2 keyboard (D2/D3 adapter)

# Context: Mega Drive Controls tab, what is plugged into the second controller port. Room: ~24 characters.
option-md-pad-2 = Controller 2
    .help = Choose what is plugged into this port.
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-none = Unplugged
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-3 = Gamepad (3-button)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-6 = Gamepad (6-button)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-sega-mouse = Sega Mouse (2 buttons)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-mega-mouse = Mega Mouse (4 buttons)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-saturn-keyboard = Saturn keyboard (via adapter)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-team-player = Team Player (4 pads)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-ten-key = Mega Anser Ten Key Pad
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-ps2-low = PS/2 keyboard (D0/D1 adapter)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-ps2-high = PS/2 keyboard (D2/D3 adapter)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-menacer = Menacer
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-justifier = Justifier (1 gun)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-justifiers = Justifier (2 guns)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-ea-tap = EA 4 Way Play (uses both ports)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-xband-keyboard = XBAND keyboard

# Context: Mega Drive Controls tab, switch that draws a crosshair for a light gun. Room: ~24 characters.
option-md-gun-crosshair = Light-gun crosshair
    .help = Show a crosshair over the game image. Mouse aiming stays enabled when hidden.

# Context: Mega Drive Controls tab, switch that marks light-gun shots. Room: ~24 characters.
option-md-gun-shot-marker = Show shot marker
    .help = Briefly mark shots, off-screen reloads and Justifier Start over the game image.

## Mega Drive family: video.

# Context: Mega Drive Video tab (advanced), the colour table of the video output. Room: ~24 characters.
option-dac-profile = DAC profile
    .help = Selects the colour table used for video output.
# Context: DAC profile choice. Room: ~32 characters.
option-dac-profile-measured-1 = Measured (stock Mega Drive colours)
# Context: DAC profile choice. Room: ~32 characters.
option-dac-profile-placeholder-1 = Placeholder (black output)

# Context: Mega Drive Video tab (advanced), how interlaced pictures are shown. Room: ~24 characters.
option-md-interlace = Interlace presentation
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-md-interlace-bob = Bob
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-md-interlace-weave = Weave
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-md-interlace-single = Single field

# Context: Mega Drive Video tab, how much of the picture around the active area is shown. Room: ~24 characters.
option-md-aperture = Video area
# Context: Video area choice. Room: ~32 characters.
option-md-aperture-active = Active area
# Context: Video area choice. Room: ~32 characters.
option-md-aperture-aperture = Full aperture

# Context: Mega Drive Video tab, finer rendering of the pictures the Mega CD graphics chip rotates and scales. Room: ~24 characters.
option-mcd-internal-resolution = Mega CD scaling detail
    .help = Draws the pictures the Mega CD rotates or scales with more detail. Uses more CPU. Not accurate to real hardware. Suspended while integrity mode is on. No effect on cartridge or 32X CD games.
# Context: Mega CD resolution choice. Room: ~32 characters.
option-mcd-internal-resolution-native = Native
# Context: Mega CD resolution choice. Room: ~32 characters.
option-mcd-internal-resolution-2x = 2×
# Context: Mega CD resolution choice. Room: ~32 characters.
option-mcd-internal-resolution-4x = 4×

## Mega Drive family: audio.

# Context: Mega Drive Audio tab, the measured console model whose FM/PSG balance is used. Model names stay in English. Room: ~24 characters.
option-md-mix-profile = Mix profile
# Context: Mix profile choice that unlocks the two volume rows. Room: ~32 characters.
option-md-mix-profile-custom = Custom

# Context: Mega Drive Audio tab, FM volume row shown for the Custom mix. Room: ~32 characters.
option-md-fm-volume = FM volume (including DAC)

# Context: Mega Drive Audio tab, PSG volume row shown for the Custom mix. Room: ~24 characters.
option-md-psg-volume = PSG volume

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays FM channel 1. Room: ~24 characters.
option-md-fm-1 = FM channel 1

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays FM channel 2. Room: ~24 characters.
option-md-fm-2 = FM channel 2

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays FM channel 3. Room: ~24 characters.
option-md-fm-3 = FM channel 3

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays FM channel 4. Room: ~24 characters.
option-md-fm-4 = FM channel 4

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays FM channel 5. Room: ~24 characters.
option-md-fm-5 = FM channel 5

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays FM channel 6. Room: ~24 characters.
option-md-fm-6 = FM channel 6

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays the DAC channel. Room: ~24 characters.
option-md-dac = DAC

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays PSG tone channel 0. Room: ~24 characters.
option-md-psg-tone-0 = PSG tone 0

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays PSG tone channel 1. Room: ~24 characters.
option-md-psg-tone-1 = PSG tone 1

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays PSG tone channel 2. Room: ~24 characters.
option-md-psg-tone-2 = PSG tone 2

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays the PSG noise channel. Room: ~24 characters.
option-md-psg-noise = PSG noise

## Desktop rows: shader presets, dither blending, diagnostics.

# Context: Video tab of every system, the shader preset drawn over the game picture. Room: ~24 characters.
option-shader = Shader
    .help = A preset drawn over the game picture, never over the menus. It needs OpenGL; without it the picture is drawn plain.
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-off = Off
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-scanlines = Scanlines
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-scale2x = Scale2x
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-scale4x = Scale4x

# Context: Neo Geo Pocket Video tab, the same shader row named for the handheld's LCD. Room: ~24 characters.
option-shader-for-ngp = LCD presentation
    .help = A preset drawn over the screen, never over the menus. It needs OpenGL; without it the picture is drawn plain. LCD ghosting and the pixel grid are separate options on this page.

# Context: Mega Drive Video tab, blending of dithered transparency. Room: ~24 characters.
option-md-dither-blending = Dither blending
    .help = Blends the dot patterns games used for transparency and gradients. Blend softens the whole picture. Smart only blends detected patterns. Not applied to the three-pane view without a shader. Very large CPU frames also stay unfiltered.
# Context: Dither blending choice. Room: ~32 characters.
option-md-dither-blending-off = Off
# Context: Dither blending choice. Room: ~32 characters.
option-md-dither-blending-blend = Blend
# Context: Dither blending choice. Room: ~32 characters.
option-md-dither-blending-smart = Smart

# Context: Master System Video tab, blending of dithered transparency. Room: ~24 characters.
option-sms-dither-blending = Dither blending
    .help = Blends the dot patterns games used for transparency and gradients. Blend softens the whole picture. Smart only blends detected patterns. Not applied to the three-pane view without a shader. Very large CPU frames also stay unfiltered.
# Context: Dither blending choice. Room: ~32 characters.
option-sms-dither-blending-off = Off
# Context: Dither blending choice. Room: ~32 characters.
option-sms-dither-blending-blend = Blend
# Context: Dither blending choice. Room: ~32 characters.
option-sms-dither-blending-smart = Smart

# Context: 32X Video tab, blending of dithered transparency. Room: ~24 characters.
option-32x-dither-blending = Dither blending
    .help = Blends the dot patterns games used for transparency and gradients. Blend softens the whole picture. Smart only blends detected patterns. Not applied to the three-pane view without a shader. Very large CPU frames also stay unfiltered.
# Context: Dither blending choice. Room: ~32 characters.
option-32x-dither-blending-off = Off
# Context: Dither blending choice. Room: ~32 characters.
option-32x-dither-blending-blend = Blend
# Context: Dither blending choice. Room: ~32 characters.
option-32x-dither-blending-smart = Smart

# Context: Game Gear Video tab, blending of dithered transparency. Room: ~24 characters.
option-gg-dither-blending = Dither blending
    .help = Blends the dot patterns games used for transparency and gradients. Blend softens the whole picture. Smart only blends detected patterns. Not applied to the three-pane view without a shader. Very large CPU frames also stay unfiltered.
# Context: Dither blending choice. Room: ~32 characters.
option-gg-dither-blending-off = Off
# Context: Dither blending choice. Room: ~32 characters.
option-gg-dither-blending-blend = Blend
# Context: Dither blending choice. Room: ~32 characters.
option-gg-dither-blending-smart = Smart

# Context: Settings, switch that shows compatibility diagnostics for homebrew games. Room: ~24 characters.
option-guest-diagnostics = Homebrew diagnostics
    .help = Show potential hardware compatibility problems in a game, with a prompt you can copy for an AI assistant.

## Master System family: Enhanced PSG (also the Audio tab's Enhancements row).

# Context: Audio tab, the Enhanced PSG sound enhancement; "Enhanced PSG" is a feature name. Room: ~28 characters.
option-sms-enhanced-psg = Enhanced PSG (Enhancement)

## Game Boy / Game Boy Color settings.

# Context: Game Boy General tab, hardware model choice. Room: ~24 characters.
option-gb-model = Hardware model
    .help = Auto runs Game Boy Color and dual-mode games on CGB and monochrome games on DMG.
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-auto = Auto
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-dmg = Game Boy (DMG-B)
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-mgb = Game Boy Pocket (MGB)
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-sgb = Super Game Boy (SGB)
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-sgb2 = Super Game Boy 2 (SGB2)
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-cgb = Game Boy Color (CGB-E)
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-agb = Game Boy Advance (AGB)
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-dmg0 = Game Boy (DMG-0, early)
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-cgb0 = Game Boy Color (CGB-0, early)

# Context: Game Boy General tab, switch that runs the game on a Game Boy Advance. Room: ~28 characters.
option-gb-on-gba = Run as on a GBA
    .help = Play on a Game Boy Advance, whatever the hardware model. L or R switches between a centred and a stretched picture, and colours follow the GBA screen model.

# Context: Game Boy General tab, global preference to run monochrome games on Game Boy Color. Room: ~28 characters.
option-gb-prefer-cgb = Prefer Game Boy Color
    .help = When Hardware model is Auto, run monochrome Game Boy games on Game Boy Color with DMG colourisation.

# Context: Game Boy General tab, boot ROM policy. Room: ~24 characters.
option-gb-boot-mode = Boot ROM
    .help = Auto uses a verified official boot ROM if installed, otherwise plays with the open boot ROM or handover.
# Context: Game Boy boot ROM mode choice. Room: ~36 characters.
option-gb-boot-mode-auto = Auto (official if installed, else open)
# Context: Game Boy boot ROM mode choice. Room: ~36 characters.
option-gb-boot-mode-official = Official boot ROM required
# Context: Game Boy boot ROM mode choice. Room: ~36 characters.
option-gb-boot-mode-open = Open boot ROM
# Context: Game Boy boot ROM mode choice. Room: ~36 characters.
option-gb-boot-mode-fast = Fast boot (skip splash)

# Context: Game Boy General tab (advanced), developer cold-boot RAM randomisation. Room: ~28 characters.
option-gb-power-on-random = Power-on randomisation
    .help = Developer option: use a fresh random seed for uninitialised RAM on each cold boot instead of the deterministic default.

# Context: Game Boy General tab, speculative run-ahead depth. Room: ~24 characters.
option-gb-run-ahead = Run-ahead
    .help = Reduce input latency by speculatively advancing one or two frames. Disabled in Hardcore mode.
# Context: Game Boy run-ahead choice. Room: ~24 characters.
option-gb-run-ahead-0 = Off
# Context: Game Boy run-ahead choice. Room: ~24 characters.
option-gb-run-ahead-1 = One frame
# Context: Game Boy run-ahead choice. Room: ~24 characters.
option-gb-run-ahead-2 = Two frames

# Context: Game Boy Video tab, monochrome DMG shade palette. Room: ~24 characters.
option-gb-palette = DMG palette
    .help = Colour palette used for monochrome Game Boy shade output.
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-auto = Auto (by console)
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-green = Classic DMG green
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-pocket = Pocket grey
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-amber = Warm amber
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-classic = Classic olive
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-custom = User palette

# Context: Game Boy Video tab, integer LCD colour correction matrix. Room: ~28 characters.
option-gb-lcd-correction = LCD colour correction
    .help = Integer colour matrix matching reflective Game Boy Color or Game Boy Advance screens.
# Context: Game Boy LCD colour correction choice. Room: ~28 characters.
option-gb-lcd-correction-off = Off
# Context: Game Boy LCD colour correction choice. Room: ~28 characters.
option-gb-lcd-correction-cgb = Game Boy Color
# Context: Game Boy LCD colour correction choice. Room: ~28 characters.
option-gb-lcd-correction-agb = Game Boy Advance

# Context: Game Boy Video tab, integer LCD frame blending. Room: ~24 characters.
option-gb-lcd-blend = Frame blending
    .help = Integer fixed-point LCD frame blending to smooth flicker effects without host floats.
# Context: Game Boy frame blending choice. Room: ~24 characters.
option-gb-lcd-blend-off = Off
# Context: Game Boy frame blending choice. Room: ~24 characters.
option-gb-lcd-blend-quarter = 25%
# Context: Game Boy frame blending choice. Room: ~24 characters.
option-gb-lcd-blend-half = 50%
# Context: Game Boy frame blending choice. Room: ~24 characters.
option-gb-lcd-blend-three-quarters = 75%

# Context: Game Boy Video tab, the shader row named for the handheld's LCD. Room: ~24 characters.
option-shader-for-gb = LCD presentation
    .help = A preset drawn over the screen, never over the menus. It needs OpenGL; without it the picture is drawn plain. DMG palette, colour correction and frame blending are separate options on this page.

## Atari 5200 BIOS settings.

# Context: Atari 5200 game settings, General tab: which BIOS starts the console; .help explains it under the row. Room: ~24 characters.
option-a5200-bios = Boot BIOS
    .help = Automatic uses the stock BIOS when available. The open BIOS is for casual play.
# Context: Choice of the Atari 5200 Boot BIOS option: use the stock BIOS when there is one, else the open one. Room: ~28 characters.
option-a5200-bios-auto = Automatic
# Context: Choice of the Atari 5200 Boot BIOS option: the original Atari BIOS. Room: ~28 characters.
option-a5200-bios-stock = Stock BIOS
# Context: Choice of the Atari 5200 Boot BIOS option: the built-in open-source replacement. Room: ~28 characters.
option-a5200-bios-open = Open BIOS

## Atari Lynx settings.

# Context: Atari Lynx General tab, hardware model choice. Room: ~24 characters.
option-lynx-model = Hardware model
    .help = Auto uses Lynx II unless a cartridge declares Lynx I.
# Context: Atari Lynx hardware model choice. Room: ~28 characters.
option-lynx-model-auto = Auto (Lynx II)
# Context: Atari Lynx hardware model choice. Room: ~28 characters.
option-lynx-model-lynx1 = Atari Lynx I
# Context: Atari Lynx hardware model choice. Room: ~28 characters.
option-lynx-model-lynx2 = Atari Lynx II

# Context: Atari Lynx General tab, toggle for BLL .o direct DRAM load (HACK-0029). Room: ~32 characters.
option-lynx-bll-direct-load = BLL direct load (HACK-0029)
    .help = Load BS93 .o executables directly into DRAM without a stock boot ROM. Refused under integrity claims.

# Context: Atari Lynx Video tab, display rotation override. Room: ~24 characters.
option-lynx-rotation = Display rotation
    .help = Auto follows the cartridge header or catalogue orientation.
# Context: Atari Lynx display rotation choice. Room: ~28 characters.
option-lynx-rotation-auto = Auto
# Context: Atari Lynx display rotation choice. Room: ~28 characters.
option-lynx-rotation-none = Landscape
# Context: Atari Lynx display rotation choice. Room: ~28 characters.
option-lynx-rotation-cw90 = Clockwise (90°)
# Context: Atari Lynx display rotation choice. Room: ~28 characters.
option-lynx-rotation-ccw90 = Counterclockwise (90°)

# Context: Atari Lynx Video tab, integer fixed-point LCD ghosting switch. Room: ~24 characters.
option-lynx-lcd-ghosting = LCD ghosting
    .help = Integer fixed-point frame persistence matching passive-matrix LCD response.

# Context: Atari Lynx Video tab, colour DAC profile choice. Room: ~28 characters.
option-lynx-lcd-dac-profile = Palette / DAC profile
    .help = Colour conversion profile for the 12-bit Mikey palette.
# Context: Atari Lynx DAC profile choice. Room: ~32 characters.
option-lynx-lcd-dac-profile-linear = Linear 4-to-8-bit (rev 1)

# Context: Atari Lynx Video tab, opt-in Follow the flip switch. Room: ~24 characters.
option-lynx-lcd-follow-flip = Follow the flip
    .help = Rotate the picture and D-pad automatically when a game toggles left-handed flip mode.

# Context: Atari Lynx Video tab, Lynx II LCD backlight switch. Room: ~24 characters.
option-lynx-lcd-backlight = Lynx II backlight
    .help = Toggle the Lynx II LCD backlight switch. No effect on Lynx I.

# Context: Atari Lynx Video tab, the shader row named for the handheld's LCD. Room: ~24 characters.
option-shader-for-lynx = LCD presentation
    .help = A preset drawn over the screen, never over the menus. It needs OpenGL; without it the picture is drawn plain. Rotation, ghosting and Follow the flip are separate options on this page.

## NES / Famicom settings (#690).

# Context: NES / Famicom General tab, TV timing region selection. Room: ~24 characters.
option-nes-region = Region
    .help = Console clock and TV standard (NTSC, PAL, or Dendy).
# Context: NES / Famicom region choice. Room: ~28 characters.
option-nes-region-auto = Auto (from cartridge)
# Context: NES / Famicom region choice. Room: ~28 characters.
option-nes-region-ntsc = NTSC (60.1 Hz)
# Context: NES / Famicom region choice. Room: ~28 characters.
option-nes-region-pal = PAL (50.0 Hz)
# Context: NES / Famicom region choice. Room: ~28 characters.
option-nes-region-dendy = Dendy (50.0 Hz)

# Context: NES / Famicom General tab, physical console profile choice. Room: ~24 characters.
option-nes-console = Console model
    .help = Physical console wiring, controller ports, and reset behaviour.
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-auto = Auto (from cartridge)
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-nes-001 = NES-001 (Front-loader)
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-nes-101 = NES-101 (Top-loader)
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-famicom = Famicom (HVC-001)
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-av-famicom = AV Famicom (HVC-101)
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-pal-nes = PAL NES
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-dendy = Dendy

# Context: NES / Famicom General tab, cold-boot RAM fill policy. Room: ~24 characters.
option-nes-power-on-ram = Power-on RAM
    .help = Deterministic WRAM fill pattern applied at cold boot.
# Context: NES / Famicom power-on RAM choice. Room: ~28 characters.
option-nes-power-on-ram-zero = All zero ($00)
# Context: NES / Famicom power-on RAM choice. Room: ~28 characters.
option-nes-power-on-ram-all-ff = All ones ($FF)
# Context: NES / Famicom power-on RAM choice. Room: ~28 characters.
option-nes-power-on-ram-alternating = Alternating 4-byte ($00/$FF)
# Context: NES / Famicom power-on RAM choice. Room: ~28 characters.
option-nes-power-on-ram-seeded = Deterministic seeded

# Context: NES / Famicom General tab, run-ahead depth. Room: ~24 characters.
option-nes-run-ahead = Run-ahead
    .help = Predict fields ahead to reduce input latency (suspended under integrity claims).
# Context: NES / Famicom run-ahead choice. Room: ~16 characters.
option-nes-run-ahead-0 = Off
# Context: NES / Famicom run-ahead choice. Room: ~16 characters.
option-nes-run-ahead-1 = 1 field
# Context: NES / Famicom run-ahead choice. Room: ~16 characters.
option-nes-run-ahead-2 = 2 fields

# Context: NES / Famicom Video tab, colour palette selection. Room: ~24 characters.
option-nes-palette = Palette
    .help = Built-in signal-synthesized palette or imported .pal file.
# Context: NES / Famicom palette choice. Room: ~28 characters.
option-nes-palette-auto = Auto (from TV standard)
# Context: NES / Famicom palette choice. Room: ~28 characters.
option-nes-palette-ntsc-v1 = NTSC V1 (RP2C02G)
# Context: NES / Famicom palette choice. Room: ~28 characters.
option-nes-palette-pal-v1 = PAL V1 (RP2C07)
# Context: NES / Famicom palette choice. Room: ~28 characters.
option-nes-palette-custom = Custom (.pal file)

# Context: NES / Famicom Video tab, overscan crop setting. Room: ~24 characters.
option-nes-overscan-crop = Overscan crop
    .help = Trim hidden overscan borders (default 8 lines top and bottom).
# Context: NES / Famicom overscan crop choice. Room: ~32 characters.
option-nes-overscan-crop-ntsc-8 = 8 lines top & bottom (256x224)
# Context: NES / Famicom overscan crop choice. Room: ~32 characters.
option-nes-overscan-crop-off = Full active picture (256x240)
# Context: NES / Famicom overscan crop choice. Room: ~32 characters.
option-nes-overscan-crop-all-8 = 8 px all sides (240x224)

# Context: NES / Famicom Video tab, NTSC composite filter switch. Room: ~24 characters.
option-nes-ntsc-filter = NTSC composite filter
    .help = Integer composite signal demodulation with dot crawl and colour bleed.
# Context: NES / Famicom NTSC composite filter choice. Room: ~20 characters.
option-nes-ntsc-filter-off = Off
# Context: NES / Famicom NTSC composite filter choice. Room: ~20 characters.
option-nes-ntsc-filter-composite = Composite

# Context: NES / Famicom Video tab, pixel aspect ratio choice. Room: ~24 characters.
option-nes-aspect = Pixel aspect ratio
    .help = Display pixel aspect ratio (8:7 NTSC, Rec. 601 PAL, or square).
# Context: NES / Famicom aspect ratio choice. Room: ~32 characters.
option-nes-aspect-native = Native (8:7 NTSC / Rec. 601 PAL)
# Context: NES / Famicom aspect ratio choice. Room: ~32 characters.
option-nes-aspect-pal-11-8 = 11:8 (PAL preset)
# Context: NES / Famicom aspect ratio choice. Room: ~32 characters.
option-nes-aspect-square = 1:1 (Square pixels)

# Context: NES / Famicom Hardware mods tab, non-stock expansion audio mod. Room: ~28 characters.
option-nes-expansion-audio-mod = NES-001 expansion audio mod
    .help = Route cartridge expansion audio on a hardware-modified NES-001 (refused under integrity claims).
# Context: NES / Famicom expansion audio mod choice. Room: ~28 characters.
option-nes-expansion-audio-mod-off = Stock console wiring
# Context: NES / Famicom expansion audio mod choice. Room: ~28 characters.
option-nes-expansion-audio-mod-nes001-mod = NES-001 EXP6 audio mod
# Context: NES / Famicom expansion audio mod choice. Room: ~28 characters.
option-nes-expansion-audio-mod-adapter-passthrough = Adapter audio passthrough

# Context: NES / Famicom Controls tab, controller port 1 device. Room: ~24 characters.
option-nes-port1 = Controller Port 1
    .help = Peripheral attached to controller port 1 (Zapper, Vaus, Power Pad, Four Score, or SNES Mouse).
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-pad = NES / Famicom Controller
# Context: NES / Famicom port 1 choice. Room: ~16 characters.
option-nes-port1-zapper = Zapper
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-four-score = Four Score (4P)
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-vaus = Arkanoid Vaus
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-power-pad-b = Power Pad (Side B)
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-power-pad-a = Power Pad (Side A)
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-snes-mouse = SNES Mouse

# Context: NES / Famicom Controls tab, controller port 2 / DA-15 device. Room: ~24 characters.
option-nes-port2 = Controller Port 2
    .help = Peripheral attached to controller port 2 (or Famicom DA-15 expansion port).
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-pad = NES / Famicom Controller
# Context: NES / Famicom port 2 choice. Room: ~16 characters.
option-nes-port2-zapper = Zapper
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-four-score = Four Score (4P)
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-hori-4p = Hori 4 Players Adapter
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-vaus = Arkanoid Vaus
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-power-pad-b = Power Pad (Side B)
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-power-pad-a = Power Pad (Side A)
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-family-trainer-b = Family Trainer (Side B)
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-family-trainer-a = Family Trainer (Side A)
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-snes-mouse = SNES Mouse

## PC Engine / TurboGrafx-16 settings.

# Context: PC Engine General tab, console model and region choice. Room: ~24 characters.
option-pce-model = Console
    .help = The region is wired into the console, so a new choice starts the game again. Auto follows the card.
# Context: PC Engine console choice. Room: ~28 characters.
option-pce-model-auto = Auto
# Context: PC Engine console choice. Room: ~28 characters.
option-pce-model-japan = PC Engine (Japan)
# Context: PC Engine console choice. Room: ~28 characters.
option-pce-model-us = TurboGrafx-16 (US)
# Context: PC Engine console choice. Room: ~28 characters.
option-pce-model-sgx = SuperGrafx

# Context: PC Engine General tab, which CD drive hardware the console has. Room: ~24 characters.
option-pce-cd-unit = CD drive
    .help = The drive hardware of the console. A new choice starts the game again.
# Context: PC Engine CD drive choice. Room: ~28 characters.
option-pce-cd-unit-auto = Auto
# Context: PC Engine CD drive choice; hardware names. Room: ~28 characters.
option-pce-cd-unit-interface = CD-ROM² / TurboGrafx-CD
# Context: PC Engine CD drive choice; hardware name. Room: ~28 characters.
option-pce-cd-unit-super = Super CD-ROM²
# Context: PC Engine CD drive choice; console names. Room: ~28 characters.
option-pce-cd-unit-duo = Duo / TurboDuo
# Context: PC Engine CD drive choice; a handheld console and its adapter. Room: ~28 characters.
option-pce-cd-unit-lt = PC Engine LT with PI-AD18
# Context: PC Engine General tab, which card boots the CD. Room: ~24 characters.
option-pce-system-card = CD System Card
    .help = The card that starts the disc. Add its file under BIOS. A new choice starts the game again.
# Context: PC Engine CD boot card choice. Room: ~28 characters.
option-pce-system-card-auto = Auto
# Context: PC Engine CD boot card choice. Room: ~28 characters.
option-pce-system-card-v1 = System Card 1.0
# Context: PC Engine CD boot card choice. Room: ~28 characters.
option-pce-system-card-v2 = System Card 2.x
# Context: PC Engine CD boot card choice. Room: ~28 characters.
option-pce-system-card-v3 = System Card 3.0
# Context: PC Engine CD boot card choice; product name. Room: ~28 characters.
option-pce-system-card-arcade-pro = Arcade Card Pro
# Context: PC Engine CD boot card choice; product name. Room: ~28 characters.
option-pce-system-card-arcade-duo = Arcade Card Duo
# Context: PC Engine CD boot card choice; card of the publisher Games Express. Room: ~28 characters.
option-pce-system-card-gex-blue = Games Express blue
# Context: PC Engine CD boot card choice; card of the publisher Games Express. Room: ~28 characters.
option-pce-system-card-gex-green = Games Express green

# Context: PC Engine General tab, the way round the game file was copied from the card. Room: ~24 characters.
option-pce-encoding = Card file order
    .help = How the game file was copied from the card. Change it if the game shows only a black screen or garbage.
# Context: PC Engine card file order choice. Room: ~28 characters.
option-pce-encoding-auto = Auto
# Context: PC Engine card file order choice. Room: ~28 characters.
option-pce-encoding-cpu = Standard
# Context: PC Engine card file order choice. Room: ~28 characters.
option-pce-encoding-reversed = Flipped

# Context: PC Engine General tab, the backup memory add-on for HuCard games. Room: ~30 characters.
option-pce-tennokoe2 = Tennokoe 2 save unit
    .help = Plug in the add-on that keeps the saves of HuCard games. A new choice starts the game again.
# Context: PC Engine General tab, the external save memory on the controller port. Room: ~30 characters.
option-pce-memory-base = Memory Base 128
    .help = Plug the extra save memory that some games use between the console and the controller. A new choice starts the game again.

# Context: PC Engine Video tab, how much of the picture to show. Room: ~24 characters.
option-pce-viewport = Display Area
    .help = Show the standard crop or the entire PC Engine raster.
# Context: PC Engine display area choice. Room: ~28 characters.
option-pce-viewport-active = Standard Crop
# Context: PC Engine display area choice. Room: ~28 characters.
option-pce-viewport-full = Full Raster

# Context: PC Engine General tab, run-ahead depth. Room: ~24 characters.
option-pce-run-ahead = Run-Ahead
    .help = Predict future video while keeping the current input and audio timeline.
# Context: PC Engine run-ahead choice. Room: ~16 characters.
option-pce-run-ahead-off = Off
# Context: PC Engine run-ahead choice. Room: ~16 characters.
option-pce-run-ahead-1 = 1 Field
# Context: PC Engine run-ahead choice. Room: ~16 characters.
option-pce-run-ahead-2 = 2 Fields

# Context: PC Engine Video tab, switch for the blur of the handheld PC Engine GT screen. Room: ~24 characters.
option-pce-lcd = GT LCD Screen
    .help = Blur each picture into the one before it, like the screen of the PC Engine GT and TurboExpress.
# Context: PC Engine GT screen choice. Room: ~16 characters.
option-pce-lcd-off = Off
# Context: PC Engine GT screen choice. Room: ~16 characters.
option-pce-lcd-on = On

## PC Engine controller port (#568).

# Context: PC Engine settings, controller port device. Room: ~30 characters.
option-pce-port = Controller port
    .help = What is plugged into the console. A new choice starts the game again.
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-pad = Two-button pad
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-turbo-pad = Turbo pad
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-avenue3 = Avenue Pad 3
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-avenue6 = Avenue Pad 6
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-multitap = TurboTap
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-mouse = Mouse
# Context: PC Engine settings, TurboTap socket 1 device. Room: ~30 characters.
option-pce-tap1 = TurboTap socket 1
    .help = What is plugged into this TurboTap socket. A new choice starts the game again.
# Context: PC Engine TurboTap socket 1 device choice. Room: ~28 characters.
option-pce-tap1-pad = Pad
# Context: PC Engine TurboTap socket 1 device choice. Room: ~28 characters.
option-pce-tap1-avenue3 = Avenue Pad 3
# Context: PC Engine TurboTap socket 1 device choice. Room: ~28 characters.
option-pce-tap1-avenue6 = Avenue Pad 6
# Context: PC Engine TurboTap socket 1 device choice. Room: ~28 characters.
option-pce-tap1-mouse = Mouse
# Context: PC Engine TurboTap socket 1 device choice. Room: ~28 characters.
option-pce-tap1-empty = Empty
# Context: PC Engine settings, TurboTap socket 2 device. Room: ~30 characters.
option-pce-tap2 = TurboTap socket 2
    .help = What is plugged into this TurboTap socket. A new choice starts the game again.
# Context: PC Engine TurboTap socket 2 device choice. Room: ~28 characters.
option-pce-tap2-pad = Pad
# Context: PC Engine TurboTap socket 2 device choice. Room: ~28 characters.
option-pce-tap2-avenue3 = Avenue Pad 3
# Context: PC Engine TurboTap socket 2 device choice. Room: ~28 characters.
option-pce-tap2-avenue6 = Avenue Pad 6
# Context: PC Engine TurboTap socket 2 device choice. Room: ~28 characters.
option-pce-tap2-mouse = Mouse
# Context: PC Engine TurboTap socket 2 device choice. Room: ~28 characters.
option-pce-tap2-empty = Empty
# Context: PC Engine settings, TurboTap socket 3 device. Room: ~30 characters.
option-pce-tap3 = TurboTap socket 3
    .help = What is plugged into this TurboTap socket. A new choice starts the game again.
# Context: PC Engine TurboTap socket 3 device choice. Room: ~28 characters.
option-pce-tap3-pad = Pad
# Context: PC Engine TurboTap socket 3 device choice. Room: ~28 characters.
option-pce-tap3-avenue3 = Avenue Pad 3
# Context: PC Engine TurboTap socket 3 device choice. Room: ~28 characters.
option-pce-tap3-avenue6 = Avenue Pad 6
# Context: PC Engine TurboTap socket 3 device choice. Room: ~28 characters.
option-pce-tap3-mouse = Mouse
# Context: PC Engine TurboTap socket 3 device choice. Room: ~28 characters.
option-pce-tap3-empty = Empty
# Context: PC Engine settings, TurboTap socket 4 device. Room: ~30 characters.
option-pce-tap4 = TurboTap socket 4
    .help = What is plugged into this TurboTap socket. A new choice starts the game again.
# Context: PC Engine TurboTap socket 4 device choice. Room: ~28 characters.
option-pce-tap4-pad = Pad
# Context: PC Engine TurboTap socket 4 device choice. Room: ~28 characters.
option-pce-tap4-avenue3 = Avenue Pad 3
# Context: PC Engine TurboTap socket 4 device choice. Room: ~28 characters.
option-pce-tap4-avenue6 = Avenue Pad 6
# Context: PC Engine TurboTap socket 4 device choice. Room: ~28 characters.
option-pce-tap4-mouse = Mouse
# Context: PC Engine TurboTap socket 4 device choice. Room: ~28 characters.
option-pce-tap4-empty = Empty
# Context: PC Engine settings, TurboTap socket 5 device. Room: ~30 characters.
option-pce-tap5 = TurboTap socket 5
    .help = What is plugged into this TurboTap socket. A new choice starts the game again.
# Context: PC Engine TurboTap socket 5 device choice. Room: ~28 characters.
option-pce-tap5-pad = Pad
# Context: PC Engine TurboTap socket 5 device choice. Room: ~28 characters.
option-pce-tap5-avenue3 = Avenue Pad 3
# Context: PC Engine TurboTap socket 5 device choice. Room: ~28 characters.
option-pce-tap5-avenue6 = Avenue Pad 6
# Context: PC Engine TurboTap socket 5 device choice. Room: ~28 characters.
option-pce-tap5-mouse = Mouse
# Context: PC Engine TurboTap socket 5 device choice. Room: ~28 characters.
option-pce-tap5-empty = Empty
# Context: PC Engine settings, turbo switch of button I. Room: ~30 characters.
option-pce-turbo-i = Turbo I
    .help = The turbo switch of button I, on every pad that has one.
# Context: PC Engine turbo switch of button I choice. Room: ~16 characters.
option-pce-turbo-i-off = Off
# Context: PC Engine turbo switch of button I choice. Room: ~16 characters.
option-pce-turbo-i-fast = Fast
# Context: PC Engine turbo switch of button I choice. Room: ~16 characters.
option-pce-turbo-i-slow = Slow
# Context: PC Engine settings, turbo switch of button II. Room: ~30 characters.
option-pce-turbo-ii = Turbo II
    .help = The turbo switch of button II, on every pad that has one.
# Context: PC Engine turbo switch of button II choice. Room: ~16 characters.
option-pce-turbo-ii-off = Off
# Context: PC Engine turbo switch of button II choice. Room: ~16 characters.
option-pce-turbo-ii-fast = Fast
# Context: PC Engine turbo switch of button II choice. Room: ~16 characters.
option-pce-turbo-ii-slow = Slow
# Context: PC Engine settings, Avenue Pad 3 wiring. Room: ~30 characters.
option-pce-avenue3-switch = Avenue Pad 3 button III
    .help = Which button III presses.
# Context: PC Engine Avenue Pad 3 wiring choice. Room: ~16 characters.
option-pce-avenue3-switch-select = Select
# Context: PC Engine Avenue Pad 3 wiring choice. Room: ~16 characters.
option-pce-avenue3-switch-run = Run
# Context: PC Engine settings, Avenue Pad 6 mode switch. Room: ~30 characters.
option-pce-avenue6-mode = Avenue Pad 6 mode
    .help = Six buttons for games that read them, two for games that do not.
# Context: PC Engine Avenue Pad 6 mode switch choice. Room: ~16 characters.
option-pce-avenue6-mode-six = 6 buttons
# Context: PC Engine Avenue Pad 6 mode switch choice. Room: ~16 characters.
option-pce-avenue6-mode-two = 2 buttons

# Context: Heading of the Jaguar hardware options in the settings.
option-category-jag-machine = Jaguar machine
# Context: Jaguar machine option with its help text: how fast the CD unit reads data.
option-jag-cd-speed = CD data speed
    .help = A fixed speed needs a verified CD firmware and applies only to data. CD audio stays at 44.1 kHz.
# Context: Value of CD data speed: the game chooses the speed.
option-jag-cd-speed-native = Guest-controlled
# Context: Value of CD data speed: always single speed.
option-jag-cd-speed-1x = Fixed 1×
# Context: Value of CD data speed: always double speed.
option-jag-cd-speed-2x = Fixed 2×
# Context: Jaguar machine option with its help text: overclocks the whole console.
option-jag-clock-scale = Console clock
    .help = Scales the CPU, system bus, video and internal audio clocks together.
# Context: Value of Console clock: the original speed.
option-jag-clock-scale-1-1 = Stock (1/1)
# Context: Value of Console clock: 25 percent faster, as a fraction.
option-jag-clock-scale-5-4 = 5/4
# Context: Jaguar machine option with its help text: a speed-up while the console waits. 68000 is a processor.
option-jag-idle-loop-skip = Idle-loop skip
    .help = Skips bus fetches for a 68000 self-branch in console ROM. This can change contention.

# Context: Jaguar option with its help text: shows the picture earlier to reduce input delay.
option-jag-run-ahead = Run-ahead
    .help = Shows a predicted field while keeping audio and saves on the retained field.
# Context: Value of Run-ahead: disabled.
option-jag-run-ahead-0 = Off
# Context: Value of Run-ahead: one field, a 60th or 50th of a second.
option-jag-run-ahead-1 = 1 field
# Context: Value of Run-ahead: two fields.
option-jag-run-ahead-2 = 2 fields

## Atari 7800.

# Context: Atari 7800 General tab, the television standard of the console. Room: ~24 characters.
option-a7800-region = TV standard
    .help = Auto uses the standard the game records, and NTSC for a game that records none. Each standard needs its own BIOS.
# Context: Choice of the Atari 7800 TV standard option. Room: ~28 characters.
option-a7800-region-auto = Auto
# Context: Choice of the Atari 7800 TV standard option. Room: ~28 characters.
option-a7800-region-ntsc = NTSC
# Context: Choice of the Atari 7800 TV standard option. Room: ~28 characters.
option-a7800-region-pal = PAL

# Context: Atari 7800 Controls tab, the device plugged into a jack. Room: ~24 characters.
option-a7800-port-1 = Left jack
    .help = What is plugged into this jack.
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-auto = From the game
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-proline = ProLine pad
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-joystick = Atari joystick
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-paddles = Atari paddles
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-lightgun = XG-1 light gun
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-driving = Driving controller
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-keypad = Atari keypad
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-trackball = Trak-Ball
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-st-mouse = Atari ST mouse
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-amiga-mouse = Amiga mouse
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-snes2atari = SNES2Atari adapter
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-none = Nothing

# Context: Atari 7800 Controls tab, the device plugged into a jack. Room: ~24 characters.
option-a7800-port-2 = Right jack
    .help = What is plugged into this jack. A SaveKey or AtariVox chosen for a game that started without one applies at the next start.
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-auto = From the game
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-proline = ProLine pad
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-joystick = Atari joystick
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-paddles = Atari paddles
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-lightgun = XG-1 light gun
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-driving = Driving controller
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-keypad = Atari keypad
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-trackball = Trak-Ball
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-st-mouse = Atari ST mouse
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-amiga-mouse = Amiga mouse
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-snes2atari = SNES2Atari adapter
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-atarivox = SaveKey / AtariVox
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-none = Nothing

# Context: Atari 7800 General tab, a console difficulty switch. Room: ~24 characters.
option-a7800-difficulty-left = Left difficulty
    .help = The difficulty switch at power-on. B (Amateur) is how a console ships.
# Context: Choice of the Atari 7800 left difficulty option. Room: ~28 characters.
option-a7800-difficulty-left-b = B (Amateur)
# Context: Choice of the Atari 7800 left difficulty option. Room: ~28 characters.
option-a7800-difficulty-left-a = A (Pro)

# Context: Atari 7800 General tab, a console difficulty switch. Room: ~24 characters.
option-a7800-difficulty-right = Right difficulty
    .help = The difficulty switch at power-on. B (Amateur) is how a console ships.
# Context: Choice of the Atari 7800 right difficulty option. Room: ~28 characters.
option-a7800-difficulty-right-b = B (Amateur)
# Context: Choice of the Atari 7800 right difficulty option. Room: ~28 characters.
option-a7800-difficulty-right-a = A (Pro)

# Context: Atari 7800 General tab, speculative run-ahead depth. Room: ~24 characters.
option-a7800-run-ahead = Run-ahead
    .help = Show the picture a field or two ahead of the controls, to hide input delay. It costs the same processing time again for each field.
# Context: Choice of the Atari 7800 run-ahead option. Room: ~28 characters.
option-a7800-run-ahead-0 = Off
# Context: Choice of the Atari 7800 run-ahead option. Room: ~28 characters.
option-a7800-run-ahead-1 = 1 field
# Context: Choice of the Atari 7800 run-ahead option. Room: ~28 characters.
option-a7800-run-ahead-2 = 2 fields

# Context: Atari 7800 Video tab, how much of the picture to show. Room: ~24 characters.
option-a7800-crop = Visible picture
    .help = How much of the picture is shown.
# Context: Choice of the Atari 7800 visible picture option. Room: ~28 characters.
option-a7800-crop-stock = Television
# Context: Choice of the Atari 7800 visible picture option. Room: ~28 characters.
option-a7800-crop-safe = Safe TV area
# Context: Choice of the Atari 7800 visible picture option. Room: ~28 characters.
option-a7800-crop-full = Full raster

# Context: Atari 7800 Cartridge section, the sound chip on the cartridge. POKEY is a chip name. Room: ~24 characters.
option-a7800-sound = Sound chip
    .help = Which POKEY chip the cartridge carries. From the game follows its header or the cartridge database.
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-auto = From the game
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-none = None
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-pokey-0440 = POKEY at $0440
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-pokey-0450 = POKEY at $0450
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-pokey-dual = Two POKEYs
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-pokey-0800 = POKEY at $0800
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-pokey-4000 = POKEY at $4000

# Context: Atari 7800 General tab, the expansion under the game cartridge. Room: ~24 characters.
option-a7800-hsc = Cartridge expansion
    .help = Choose the expansion plugged in under the game. From the game follows its header or the cartridge database.
# Context: Choice of the Atari 7800 cartridge expansion option. Room: ~28 characters.
option-a7800-hsc-auto = From the game
# Context: Choice of the Atari 7800 cartridge expansion option. Room: ~28 characters.
option-a7800-hsc-on = High Score Cartridge
# Context: Choice of the Atari 7800 cartridge expansion option. Room: ~28 characters.
option-a7800-hsc-off = Off
# Context: Choice of the Atari 7800 cartridge expansion option. XM is a product name. Room: ~28 characters.
option-a7800-hsc-xm = XM

# Context: Atari 7800 Video tab, the color table. Room: ~24 characters.
option-a7800-palette = Palette
    .help = Color table used to show the console's color codes.
# Context: Choice of the Atari 7800 palette option. Room: ~28 characters.
option-a7800-palette-auto = Console standard
# Context: Choice of the Atari 7800 palette option. Room: ~28 characters.
option-a7800-palette-ntsc = NTSC
# Context: Choice of the Atari 7800 palette option. Room: ~28 characters.
option-a7800-palette-pal = PAL
# Context: Atari 7800 Video tab: extra colors a television shows on fine detail. Room: ~24 characters.
option-a7800-artifact = Artifact colors
    .help = Adds the extra colors some games relied on with an old TV. NTSC consoles only.
# Context: Artifact colors choice. Room: ~24 characters.
option-a7800-artifact-off = Off
# Context: Artifact colors choice. Room: ~24 characters.
option-a7800-artifact-normal = On
# Context: Artifact colors choice, with the two colors exchanged. Room: ~24 characters.
option-a7800-artifact-reversed = On, colors swapped

## PC-FX settings and Controls tab.

# Context: PC-FX setting: the optional external backup memory card; FX-BMP is its product name. Room: ~32 characters.
option-pcfx-fxbmp = FX-BMP memory card
    .help = Fit the 128 KiB backup memory card.

# Context: PC-FX Controls tab, what is plugged into the first controller port. Room: ~24 characters.
option-pcfx-port1 = Controller Port 1
    .help = Choose what is plugged into this port.
# Context: PC-FX port 1 choice. Room: ~28 characters.
option-pcfx-port1-none = Disconnected
# Context: PC-FX port 1 choice. Room: ~28 characters.
option-pcfx-port1-pad = PC-FX pad
# Context: PC-FX port 1 choice. Room: ~28 characters.
option-pcfx-port1-mouse = PC-FX mouse

# Context: PC-FX Controls tab, what is plugged into the second controller port. Room: ~24 characters.
option-pcfx-port2 = Controller Port 2
    .help = Choose what is plugged into this port.
# Context: PC-FX port 2 choice. Room: ~28 characters.
option-pcfx-port2-none = Disconnected
# Context: PC-FX port 2 choice. Room: ~28 characters.
option-pcfx-port2-pad = PC-FX pad
# Context: PC-FX port 2 choice. Room: ~28 characters.
option-pcfx-port2-mouse = PC-FX mouse

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Atari 5200 General tab: how many controller ports the console has. Room: ~24 characters.
option-a5200-model = Console
    .help = How many controller ports the console has.
# Context: Console choice. Room: ~32 characters.
option-a5200-model-four = Four controller ports
# Context: Console choice. Room: ~32 characters.
option-a5200-model-two = Two controller ports
# Context: Atari 5200 Controls tab: what is plugged into port 1. Room: ~28 characters.
option-a5200-port1 = Port 1 controller
    .help = What is plugged into this port of the console.
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port1-cx52 = Joystick (CX52)
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port1-trakball = Trak-Ball
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port1-wico = Wico analog stick
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port1-masterplay = Masterplay with a digital joystick
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port1-none = Nothing
# Context: Atari 5200 Controls tab: how the player steers the joystick in port 1. Room: ~32 characters.
option-a5200-port1-input = Move port 1 joystick with
    .help = How you steer the joystick. Directions on the keyboard or D-pad always work.
# Context: Joystick control choice. Room: ~32 characters.
option-a5200-port1-input-analog = Analog stick
# Context: Joystick control choice. Room: ~32 characters.
option-a5200-port1-input-digital = On/off directions
# Context: Joystick control choice. Room: ~32 characters.
option-a5200-port1-input-mouse = Mouse
# Context: Atari 5200 Controls tab: dead zone of the stick for port 1. Room: ~28 characters.
option-a5200-port1-deadzone = Port 1 stick dead zone
    .help = How far the stick must move before the game sees it.
# Context: Dead zone choice: no dead zone. Room: ~10 characters.
option-a5200-port1-deadzone-0 = Off
# Context: Atari 5200 Controls tab: what is plugged into port 2. Room: ~28 characters.
option-a5200-port2 = Port 2 controller
    .help = What is plugged into this port of the console.
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port2-cx52 = Joystick (CX52)
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port2-trakball = Trak-Ball
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port2-wico = Wico analog stick
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port2-masterplay = Masterplay with a digital joystick
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port2-none = Nothing
# Context: Atari 5200 Controls tab: how the player steers the joystick in port 2. Room: ~32 characters.
option-a5200-port2-input = Move port 2 joystick with
    .help = How you steer the joystick. Directions on the keyboard or D-pad always work.
# Context: Joystick control choice. Room: ~32 characters.
option-a5200-port2-input-analog = Analog stick
# Context: Joystick control choice. Room: ~32 characters.
option-a5200-port2-input-digital = On/off directions
# Context: Joystick control choice. Room: ~32 characters.
option-a5200-port2-input-mouse = Mouse
# Context: Joystick control choice. Room: ~32 characters.
option-a5200-port2-input-right-stick = Player 1's right stick
# Context: Atari 5200 Controls tab: dead zone of the stick for port 2. Room: ~28 characters.
option-a5200-port2-deadzone = Port 2 stick dead zone
    .help = How far the stick must move before the game sees it.
# Context: Dead zone choice: no dead zone. Room: ~10 characters.
option-a5200-port2-deadzone-0 = Off
# Context: Atari 5200 Controls tab: what is plugged into port 3. Room: ~28 characters.
option-a5200-port3 = Port 3 controller
    .help = What is plugged into this port of the console.
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port3-cx52 = Joystick (CX52)
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port3-trakball = Trak-Ball
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port3-wico = Wico analog stick
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port3-masterplay = Masterplay with a digital joystick
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port3-none = Nothing
# Context: Atari 5200 Controls tab: how the player steers the joystick in port 3. Room: ~32 characters.
option-a5200-port3-input = Move port 3 joystick with
    .help = How you steer the joystick. Directions on the keyboard or D-pad always work.
# Context: Joystick control choice. Room: ~32 characters.
option-a5200-port3-input-analog = Analog stick
# Context: Joystick control choice. Room: ~32 characters.
option-a5200-port3-input-digital = On/off directions
# Context: Joystick control choice. Room: ~32 characters.
option-a5200-port3-input-mouse = Mouse
# Context: Atari 5200 Controls tab: dead zone of the stick for port 3. Room: ~28 characters.
option-a5200-port3-deadzone = Port 3 stick dead zone
    .help = How far the stick must move before the game sees it.
# Context: Dead zone choice: no dead zone. Room: ~10 characters.
option-a5200-port3-deadzone-0 = Off
# Context: Atari 5200 Controls tab: what is plugged into port 4. Room: ~28 characters.
option-a5200-port4 = Port 4 controller
    .help = What is plugged into this port of the console.
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port4-cx52 = Joystick (CX52)
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port4-trakball = Trak-Ball
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port4-wico = Wico analog stick
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port4-masterplay = Masterplay with a digital joystick
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port4-none = Nothing
# Context: Atari 5200 Controls tab: how the player steers the joystick in port 4. Room: ~32 characters.
option-a5200-port4-input = Move port 4 joystick with
    .help = How you steer the joystick. Directions on the keyboard or D-pad always work.
# Context: Joystick control choice. Room: ~32 characters.
option-a5200-port4-input-analog = Analog stick
# Context: Joystick control choice. Room: ~32 characters.
option-a5200-port4-input-digital = On/off directions
# Context: Joystick control choice. Room: ~32 characters.
option-a5200-port4-input-mouse = Mouse
# Context: Atari 5200 Controls tab: dead zone of the stick for port 4. Room: ~28 characters.
option-a5200-port4-deadzone = Port 4 stick dead zone
    .help = How far the stick must move before the game sees it.
# Context: Dead zone choice: no dead zone. Room: ~10 characters.
option-a5200-port4-deadzone-0 = Off
# Context: Atari 5200 Video tab: which colors the picture uses. Room: ~24 characters.
option-a5200-palette = Palette
    .help = Which set of colors the picture uses.
# Context: Palette choice: colors measured from a real console. Room: ~24 characters.
option-a5200-palette-measured = Like a real console
# Context: Palette choice: the standard comparison colors. Room: ~24 characters.
option-a5200-palette-reference = Standard
# Context: Atari 5200 Video tab: extra colors a television shows on fine detail. Room: ~24 characters.
option-a5200-artifact = Artifact colors
    .help = Adds the extra colors some games relied on with an old TV.
# Context: Artifact colors choice. Room: ~24 characters.
option-a5200-artifact-off = Off
# Context: Artifact colors choice. Room: ~24 characters.
option-a5200-artifact-normal = On
# Context: Artifact colors choice, with the two colors exchanged. Room: ~24 characters.
option-a5200-artifact-reversed = On, colors swapped
# Context: Atari 5200 Video tab: whether the border around the picture is shown. Room: ~24 characters.
option-a5200-crop = Borders
    .help = Hide the borders around the picture or show all of it.
# Context: Border choice. Room: ~16 characters.
option-a5200-crop-active = Hidden
# Context: Border choice. Room: ~16 characters.
option-a5200-crop-full = Shown
# Context: Atari 5200 Video tab: the shape of the picture. Room: ~24 characters.
option-a5200-aspect = Aspect ratio
    .help = The shape of the picture.
# Context: Aspect choice: as on a television. Room: ~24 characters.
option-a5200-aspect-television = TV
# Context: Aspect choice. Room: ~24 characters.
option-a5200-aspect-square = Square pixels

## Game Boy Advance settings.

# Context: Game Boy Advance General tab, which BIOS to run. Room: ~24 characters.
option-gba-bios = BIOS
    .help = Auto uses your BIOS dump when Settings → BIOS has one, and the built-in open BIOS otherwise.
# Context: Game Boy Advance BIOS choice. Room: ~24 characters.
option-gba-bios-auto = Auto
# Context: Game Boy Advance BIOS choice: the dump of the original BIOS. Room: ~24 characters.
option-gba-bios-stock = Stock BIOS
# Context: Game Boy Advance BIOS choice: the built-in replacement. Room: ~24 characters.
option-gba-bios-open = Open BIOS
# Context: Game Boy Advance General tab, how a game starts. Room: ~24 characters.
option-gba-boot = Boot path
    .help = Intro plays the BIOS startup before the game. Direct starts at the cartridge.
# Context: Game Boy Advance boot path choice: play the startup animation. Room: ~24 characters.
option-gba-boot-intro = Intro
# Context: Game Boy Advance boot path choice: skip to the cartridge. Room: ~24 characters.
option-gba-boot-direct = Direct
# Context: Game Boy Advance General tab, the kind of save memory on the cartridge. Room: ~24 characters.
option-gba-save-type = Save type
    .help = Change only when a game does not keep its save. The game must restart to use it.
# Context: Game Boy Advance save type choice: use the detected type. Room: ~28 characters.
option-gba-save-type-auto = Auto (detected)
# Context: Game Boy Advance save type choice: no save memory. Room: ~28 characters.
option-gba-save-type-none = No save
# Context: Game Boy Advance save type choice. Room: ~28 characters.
option-gba-save-type-sram = SRAM 32 KiB
# Context: Game Boy Advance save type choice. Room: ~28 characters.
option-gba-save-type-flash64 = Flash 64 KiB
# Context: Game Boy Advance save type choice. Room: ~28 characters.
option-gba-save-type-flash128 = Flash 128 KiB
# Context: Game Boy Advance save type choice. Room: ~28 characters.
option-gba-save-type-eeprom512 = EEPROM 512 B
# Context: Game Boy Advance save type choice. Room: ~28 characters.
option-gba-save-type-eeprom8k = EEPROM 8 KiB
# Context: Game Boy Advance General tab, whether the cartridge has a real-time clock chip. Room: ~24 characters.
option-gba-clock = Cartridge clock
    .help = Turn on for a game with a real-time clock that Auto does not recognise.
# Context: Game Boy Advance cartridge clock choice. Room: ~24 characters.
option-gba-clock-auto = Auto
# Context: Game Boy Advance cartridge clock choice: the cartridge has a clock. Room: ~24 characters.
option-gba-clock-on = Present
# Context: Game Boy Advance cartridge clock choice: the cartridge has no clock. Room: ~24 characters.
option-gba-clock-off = Absent
# Context: Game Boy Advance General tab, the time the cartridge clock starts from. Room: ~24 characters.
option-gba-rtc = Clock start time
    .help = Host time continues the saved clock by the time that passed. Fixed starts on the same date every time and stores nothing.
# Context: Game Boy Advance clock start choice: the computer's time. Room: ~28 characters.
option-gba-rtc-host = Host time
# Context: Game Boy Advance clock start choice: a fixed date. Room: ~28 characters.
option-gba-rtc-fixed = Fixed (2000-01-01)
# Context: Game Boy Advance General tab, emulator log ports for homebrew developers. Room: ~24 characters.
option-gba-log-ports = Homebrew debug log
    .help = Adds the mGBA and no$gba log ports, which the console does not have; messages show in the debugger console. The game must restart to use it.
# Context: Game Boy Advance homebrew debug log choice: not present. Room: ~24 characters.
option-gba-log-ports-off = Off
# Context: Game Boy Advance homebrew debug log choice: present. Room: ~24 characters.
option-gba-log-ports-on = On
# Context: Game Boy Advance Video tab, which handheld screen the picture imitates. Room: ~24 characters.
option-gba-screen = Screen model
    .help = The panel the picture imitates. Every model shows unfiltered colours for now: measured panel profiles are not available yet.
# Context: Game Boy Advance screen model choice: the original handheld. Room: ~32 characters.
option-gba-screen-agb = Game Boy Advance (AGB)
# Context: Game Boy Advance screen model choice: GBA SP with front light. Room: ~32 characters.
option-gba-screen-ags001 = GBA SP (AGS-001)
# Context: Game Boy Advance screen model choice: GBA SP with backlight. Room: ~32 characters.
option-gba-screen-ags101 = GBA SP (AGS-101)
# Context: Game Boy Advance screen model choice: Game Boy Micro. Room: ~32 characters.
option-gba-screen-oxy = Game Boy Micro (OXY)
# Context: Game Boy Advance screen model choice: the GameCube adapter. Room: ~32 characters.
option-gba-screen-gbp = Game Boy Player
# Context: Game Boy Advance Video tab, LCD frame blending. Room: ~24 characters.
option-gba-blend = Frame blending
    .help = Mix each frame with the one before, as the slow LCD did. Games that flicker on purpose need it.
# Context: Game Boy Advance frame blending choice. Room: ~24 characters.
option-gba-blend-off = Off
# Context: Game Boy Advance frame blending choice. Room: ~24 characters.
option-gba-blend-quarter = 25%
# Context: Game Boy Advance frame blending choice. Room: ~24 characters.
option-gba-blend-half = 50%
# Context: Game Boy Advance frame blending choice. Room: ~24 characters.
option-gba-blend-three-quarters = 75%
# Context: Game Boy Advance Video tab, the shader row named for the handheld's LCD. Room: ~24 characters.
option-shader-for-gba = LCD presentation
    .help = A preset drawn over the screen, never over the menus. It needs OpenGL; without it the picture is drawn plain. Screen model and frame blending are separate options on this page.

## Atari Jaguar and Jaguar CD rows (issue #718).

# Context: Jaguar settings, the TV standard the console is built for. Room: ~24 characters.
option-jag-region = Video standard
    .help = The television standard of the console.
# Context: Jaguar settings, a choice of Video standard. Room: ~32 characters.
option-jag-region-ntsc = NTSC (60 Hz)
# Context: Jaguar settings, a choice of Video standard. Room: ~32 characters.
option-jag-region-pal = PAL (50 Hz)
# Context: Jaguar settings, which console boot ROM starts the game. Room: ~24 characters.
option-jag-boot-rom = Boot ROM
    .help = Automatic uses the file chosen in Settings → BIOS, else Series K, then Model M.
# Context: Jaguar settings, a choice of Boot ROM. Room: ~32 characters.
option-jag-boot-rom-auto = Automatic
# Context: Jaguar settings, a choice of Boot ROM; a hardware name, left untranslated. Room: ~32 characters.
option-jag-boot-rom-k = Series K
# Context: Jaguar settings, a choice of Boot ROM; a hardware name, left untranslated. Room: ~32 characters.
option-jag-boot-rom-m = Model M
# Context: Jaguar settings, a choice of Boot ROM; a hardware name, left untranslated. Room: ~32 characters.
option-jag-boot-rom-stub93 = Stubulator '93
# Context: Jaguar settings, a choice of Boot ROM; a hardware name, left untranslated. Room: ~32 characters.
option-jag-boot-rom-stub94 = Stubulator '94
# Context: Jaguar settings, which Jaguar CD unit BIOS is used. Room: ~24 characters.
option-jag-cd-unit = CD BIOS
    .help = The developer BIOS is needed by the Stubulator boot ROMs.
# Context: Jaguar settings, a choice of CD BIOS. Room: ~32 characters.
option-jag-cd-unit-retail = Retail
# Context: Jaguar settings, a choice of CD BIOS. Room: ~32 characters.
option-jag-cd-unit-developer = Developer
# Context: Jaguar settings, the flash chip of the Memory Track save cartridge. Room: ~24 characters.
option-jag-memory-track-chip = Memory Track
    .help = Fitted when its cartridge image is chosen in Settings → BIOS.
# Context: Jaguar settings, a choice of Memory Track. Room: ~32 characters.
option-jag-memory-track-chip-atmel = Atmel flash
# Context: Jaguar settings, a choice of Memory Track. Room: ~32 characters.
option-jag-memory-track-chip-amd = AMD flash
# Context: Jaguar settings, a choice of Memory Track. Room: ~32 characters.
option-jag-memory-track-chip-off = Not fitted
# Context: Jaguar settings, what is plugged into controller port 1. Room: ~24 characters.
option-jag-port-1 = Controller port 1
    .help = The controller plugged into this port.
# Context: Jaguar settings, a choice of Controller port 1. Room: ~32 characters.
option-jag-port-1-none = Nothing connected
# Context: Jaguar settings, a choice of Controller port 1. Room: ~32 characters.
option-jag-port-1-pad = Jaguar Control Pad
# Context: Jaguar settings, a choice of Controller port 1. Room: ~32 characters.
option-jag-port-1-tap = Team Tap
# Context: Jaguar settings, a choice of Controller port 1. Room: ~32 characters.
option-jag-port-1-rotary = Rotary controller
# Context: Jaguar settings, a choice of Controller port 1. Room: ~32 characters.
option-jag-port-1-rotary-id = Rotary controller (detectable)
# Context: Jaguar settings, what is plugged into controller port 2. Room: ~24 characters.
option-jag-port-2 = Controller port 2
    .help = The controller plugged into this port.
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-none = Nothing connected
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-pad = Jaguar Control Pad
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-tap = Team Tap
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-rotary = Rotary controller
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-rotary-id = Rotary controller (detectable)
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-mouse-st = Atari ST mouse
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-mouse-amiga = Amiga mouse
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-mouse-amiga-st = Amiga mouse on ST adapter
