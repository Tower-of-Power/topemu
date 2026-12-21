# SPDX-License-Identifier: MPL-2.0
### German (de) translation of locales/en-US/options.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

## Fast-forward (Playback page).

# Context: Settings page, label of the fast-forward speed picker. Room: ~24 characters.
option-fast-forward-speed = Tempo beim Vorspulen
# Context: Fast-forward speed picker, the choice with no speed cap. Room: ~12 characters.
option-fast-forward-speed-unlimited = Unbegrenzt

## Categories: the per-system tabs and the workarounds fold.

# Context: Per-system settings tab with the console, board and run-ahead options. Room: ~20 characters.
option-category-general = Allgemein
# Context: Per-system settings tab with the controllers and their buttons. Room: ~20 characters.
option-category-controls = Steuerung
# Context: Per-system settings tab with the picture options. Room: ~20 characters.
option-category-video = Video
# Context: Per-system settings tab with the sound options. Room: ~20 characters.
option-category-audio = Audio
# Context: Fold on the General tab over the registered emulation workarounds (developer options). Room: ~20 characters.
option-category-hacks = Näherungen

## Any off/on choice without a message of its own.

# Context: Switch caption of any off/on option while it is off. Room: ~10 characters.
option-toggle-off = Aus
# Context: Switch caption of any off/on option while it is on. Room: ~10 characters.
option-toggle-on = An

## Mega Drive family: console (shared by Mega Drive, Mega CD, 32X, 32X CD and Mega LD).

# Context: Mega Drive General tab, the TV standard the console runs at (60 or 50 fields a second). Room: ~24 characters.
option-md-region = Videonorm
# Context: Video standard choice; a TV standard name, usually left untranslated. Room: ~32 characters.
option-md-region-ntsc = NTSC
# Context: Video standard choice; a TV standard name, usually left untranslated. Room: ~32 characters.
option-md-region-pal = PAL

# Context: Mega Drive General tab (advanced), which console board revision is emulated. Room: ~24 characters.
option-md-board = Konsolenplatine
# Context: Console board choice; Export means a console sold outside Japan. Room: ~32 characters.
option-md-board-early = Frühes Mega Drive (Export)
# Context: Console board choice; Export means a console sold outside Japan. Room: ~32 characters.
option-md-board-early-japan = Frühes Mega Drive (Japan)

# Context: Console board choice: the board described by the loaded content, from a console sold outside Japan. Room: ~32 characters.
option-md-board-supplied-for-export = Mitgelieferte Platine (Export)
# Context: Console board choice: the board described by the loaded content, from a Japanese console. Room: ~32 characters.
option-md-board-supplied-for-japan = Mitgelieferte Platine (Japan)

# Context: Mega Drive General tab (advanced), whether the console boots through its TMSS firmware. Room: ~24 characters.
option-md-tmss = TMSS-Firmware
    .help = Nutzt die gewählte TMSS-Firmware oder das eingebaute offene Boot-ROM.

# Context: Mega Drive accuracy workaround switch: draws the picture with the exact, slower renderer. Room: ~24 characters.
option-md-strict-video = Strenges Video

# Context: 32X CD General tab (advanced), the execution profile: Play (fast) or Exact (debugger). Room: ~24 characters.
option-32xcd-profile = Ausführungsprofil
    .help = Exakt aktiviert den Debugger. Eine Profiländerung wirkt, sobald die Disc neu geöffnet wird.
# Context: Execution profile choice. Room: ~32 characters.
option-32xcd-profile-play = Spielen
# Context: Execution profile choice. Room: ~32 characters.
option-32xcd-profile-exact = Exakt

# Context: General tab, run-ahead (a predicted picture that hides input lag). Room: ~24 characters.
option-run-ahead = Run-Ahead
    .help = Zeigt ein vorhergesagtes Bild vor dem Ton. Pausiert, solange der Debugger scharf oder der Integritätsmodus an ist.
# Context: Run-ahead choice: no frames run ahead. Room: ~32 characters.
option-run-ahead-0 = Aus

# Context: Game settings, Virtua Racing's SVP chip clock (an enhancement). Room: ~24 characters.
option-hack-0021 = SVP-Taktmultiplikator
    .help = Lässt den SVP-Chip schneller laufen als echte Hardware. Kann die Bildrate von 3D-Szenen erhöhen, wenn der SVP der Engpass ist. Nicht genau; kann timingkritischen Code stören. 1× entspricht der Hardware.
# Context: SVP clock choice, a multiple of the real clock. Room: ~32 characters.
option-hack-0021-1 = 1× (Hardware)
# Context: SVP clock choice, a multiple of the real clock. Room: ~32 characters.
option-hack-0021-1-5 = 1,5×
# Context: SVP clock choice, a multiple of the real clock. Room: ~32 characters.
option-hack-0021-2 = 2×
# Context: SVP clock choice, a multiple of the real clock. Room: ~32 characters.
option-hack-0021-3 = 3×
# Context: SVP clock choice, a multiple of the real clock. Room: ~32 characters.
option-hack-0021-4 = 4×

# Context: 32X game settings, check box that removes cartridge wait states for homebrew. Room: ~40 characters.
option-hack-0027 = Schneller Modul-ROM-Zugriff (Homebrew)
    .help = Entfernt die Lese-Wartezyklen des 32X-Moduls. Manche auf Emulatoren entwickelte Homebrew braucht das für die volle Bildrate. Nicht wie echte Hardware; bei kommerziellen Spielen ausgeschaltet lassen. Änderungen wirken beim nächsten Start, weil das Modul-Timing Teil des Maschinenzustands und der Replay-Identität ist.

## Mega Drive family: controllers.

# Context: Mega Drive Controls tab, what is plugged into the first controller port. Room: ~24 characters.
option-md-pad-1 = Controller 1
    .help = Wähle, was an diesem Anschluss steckt.
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-none = Nicht angeschlossen
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-3 = Pad mit 3 Tasten
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-6 = Pad mit 6 Tasten
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-sega-mouse = Sega Mouse (2 Tasten)
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-mega-mouse = Mega Mouse (4 Tasten)
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-saturn-keyboard = Saturn-Tastatur (per Adapter)
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-team-player = Team Player (4 Pads)
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-ten-key = Mega Anser Ten Key Pad
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-ps2-low = PS/2-Tastatur (D0/D1-Adapter)
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-ps2-high = PS/2-Tastatur (D2/D3-Adapter)

# Context: Mega Drive Controls tab, what is plugged into the second controller port. Room: ~24 characters.
option-md-pad-2 = Controller 2
    .help = Wähle, was an diesem Anschluss steckt.
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-none = Nicht angeschlossen
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-3 = Gamepad (3 Tasten)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-6 = Gamepad (6 Tasten)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-sega-mouse = Sega Mouse (2 Tasten)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-mega-mouse = Mega Mouse (4 Tasten)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-saturn-keyboard = Saturn-Tastatur (per Adapter)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-team-player = Team Player (4 Pads)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-ten-key = Mega Anser Ten Key Pad
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-ps2-low = PS/2-Tastatur (D0/D1-Adapter)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-ps2-high = PS/2-Tastatur (D2/D3-Adapter)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-menacer = Menacer
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-justifier = Justifier (1 Pistole)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-justifiers = Justifier (2 Pistolen)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-ea-tap = EA 4 Way Play (beide Anschlüsse)
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-xband-keyboard = XBAND-Tastatur

# Context: Mega Drive Controls tab, switch that draws a crosshair for a light gun. Room: ~24 characters.
option-md-gun-crosshair = Fadenkreuz der Lightgun
    .help = Zeigt ein Fadenkreuz über dem Spielbild. Zielen mit der Maus bleibt auch ohne Anzeige aktiv.

# Context: Mega Drive Controls tab, switch that marks light-gun shots. Room: ~24 characters.
option-md-gun-shot-marker = Schussmarker zeigen
    .help = Markiert kurz Schüsse, Nachladen außerhalb des Bildes und Justifier-Start über dem Spielbild.

## Mega Drive family: video.

# Context: Mega Drive Video tab (advanced), the colour table of the video output. Room: ~24 characters.
option-dac-profile = DAC-Profil
    .help = Wählt die Farbtabelle der Videoausgabe.
# Context: DAC profile choice. Room: ~32 characters.
option-dac-profile-measured-1 = Gemessen (Farben eines Serien-Mega Drive)
# Context: DAC profile choice. Room: ~32 characters.
option-dac-profile-placeholder-1 = Platzhalter (schwarze Ausgabe)

# Context: Mega Drive Video tab (advanced), how interlaced pictures are shown. Room: ~24 characters.
option-md-interlace = Interlace-Darstellung
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-md-interlace-bob = Bob
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-md-interlace-weave = Weave
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-md-interlace-single = Einzelnes Halbbild

# Context: Mega Drive Video tab, how much of the picture around the active area is shown. Room: ~24 characters.
option-md-aperture = Videobereich
# Context: Video area choice. Room: ~32 characters.
option-md-aperture-active = Aktiver Bereich
# Context: Video area choice. Room: ~32 characters.
option-md-aperture-aperture = Volle Apertur

## Mega Drive family: audio.

# Context: Mega Drive Audio tab, the measured console model whose FM/PSG balance is used. Model names stay in English. Room: ~24 characters.
option-md-mix-profile = Mix-Profil
# Context: Mix profile choice that unlocks the two volume rows. Room: ~32 characters.
option-md-mix-profile-custom = Benutzerdefiniert

# Context: Mega Drive Audio tab, FM volume row shown for the Custom mix. Room: ~32 characters.
option-md-fm-volume = FM-Lautstärke (inkl. DAC)

# Context: Mega Drive Audio tab, PSG volume row shown for the Custom mix. Room: ~24 characters.
option-md-psg-volume = PSG-Lautstärke

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays FM channel 1. Room: ~24 characters.
option-md-fm-1 = FM-Kanal 1

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays FM channel 2. Room: ~24 characters.
option-md-fm-2 = FM-Kanal 2

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays FM channel 3. Room: ~24 characters.
option-md-fm-3 = FM-Kanal 3

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays FM channel 4. Room: ~24 characters.
option-md-fm-4 = FM-Kanal 4

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays FM channel 5. Room: ~24 characters.
option-md-fm-5 = FM-Kanal 5

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays FM channel 6. Room: ~24 characters.
option-md-fm-6 = FM-Kanal 6

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays the DAC channel. Room: ~24 characters.
option-md-dac = DAC

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays PSG tone channel 0. Room: ~24 characters.
option-md-psg-tone-0 = PSG-Ton 0

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays PSG tone channel 1. Room: ~24 characters.
option-md-psg-tone-1 = PSG-Ton 1

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays PSG tone channel 2. Room: ~24 characters.
option-md-psg-tone-2 = PSG-Ton 2

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays the PSG noise channel. Room: ~24 characters.
option-md-psg-noise = PSG-Rauschen

## Desktop rows: shader presets, dither blending, diagnostics.

# Context: Video tab of every system, the shader preset drawn over the game picture. Room: ~24 characters.
option-shader = Shader
    .help = Ein Preset über dem Spielbild, nie über den Menüs. Es braucht OpenGL; ohne wird das Bild schlicht gezeichnet.
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-off = Aus
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-scanlines = Scanlines
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-scale2x = Scale2x
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-scale4x = Scale4x

# Context: Neo Geo Pocket Video tab, the same shader row named for the handheld's LCD. Room: ~24 characters.
option-shader-for-ngp = LCD-Darstellung
    .help = Ein Preset über dem Bildschirm, nie über den Menüs. Es braucht OpenGL; ohne wird das Bild schlicht gezeichnet. LCD-Nachzieheffekt und Pixelraster sind eigene Optionen auf dieser Seite.

# Context: Mega Drive Video tab, blending of dithered transparency. Room: ~24 characters.
option-md-dither-blending = Dither-Mischung
    .help = Mischt die Punktmuster, die Spiele für Transparenz und Verläufe nutzten. Mischen macht das ganze Bild weicher. Intelligent mischt nur erkannte Muster. Gilt nicht für die Dreifachansicht ohne Shader. Sehr große CPU-Bilder bleiben ebenfalls ungefiltert.
# Context: Dither blending choice. Room: ~32 characters.
option-md-dither-blending-off = Aus
# Context: Dither blending choice. Room: ~32 characters.
option-md-dither-blending-blend = Mischen
# Context: Dither blending choice. Room: ~32 characters.
option-md-dither-blending-smart = Intelligent

# Context: Master System Video tab, blending of dithered transparency. Room: ~24 characters.
option-sms-dither-blending = Dither-Mischung
    .help = Mischt die Punktmuster, die Spiele für Transparenz und Verläufe nutzten. Mischen macht das ganze Bild weicher. Intelligent mischt nur erkannte Muster. Gilt nicht für die Dreifachansicht ohne Shader. Sehr große CPU-Bilder bleiben ebenfalls ungefiltert.
# Context: Dither blending choice. Room: ~32 characters.
option-sms-dither-blending-off = Aus
# Context: Dither blending choice. Room: ~32 characters.
option-sms-dither-blending-blend = Mischen
# Context: Dither blending choice. Room: ~32 characters.
option-sms-dither-blending-smart = Intelligent

# Context: 32X Video tab, blending of dithered transparency. Room: ~24 characters.
option-32x-dither-blending = Dither-Mischung
    .help = Mischt die Punktmuster, die Spiele für Transparenz und Verläufe nutzten. Mischen macht das ganze Bild weicher. Intelligent mischt nur erkannte Muster. Gilt nicht für die Dreifachansicht ohne Shader. Sehr große CPU-Bilder bleiben ebenfalls ungefiltert.
# Context: Dither blending choice. Room: ~32 characters.
option-32x-dither-blending-off = Aus
# Context: Dither blending choice. Room: ~32 characters.
option-32x-dither-blending-blend = Mischen
# Context: Dither blending choice. Room: ~32 characters.
option-32x-dither-blending-smart = Intelligent

# Context: Game Gear Video tab, blending of dithered transparency. Room: ~24 characters.
option-gg-dither-blending = Dither-Mischung
    .help = Mischt die Punktmuster, die Spiele für Transparenz und Verläufe nutzten. Mischen macht das ganze Bild weicher. Intelligent mischt nur erkannte Muster. Gilt nicht für die Dreifachansicht ohne Shader. Sehr große CPU-Bilder bleiben ebenfalls ungefiltert.
# Context: Dither blending choice. Room: ~32 characters.
option-gg-dither-blending-off = Aus
# Context: Dither blending choice. Room: ~32 characters.
option-gg-dither-blending-blend = Mischen
# Context: Dither blending choice. Room: ~32 characters.
option-gg-dither-blending-smart = Intelligent

# Context: Settings, switch that shows compatibility diagnostics for homebrew games. Room: ~24 characters.
option-guest-diagnostics = Homebrew-Diagnose
    .help = Zeigt mögliche Hardware-Kompatibilitätsprobleme eines Spiels, mit einem Prompt, den du für einen KI-Assistenten kopieren kannst.

## Master System family: Enhanced PSG (also the Audio tab's Enhancements row).

# Context: Audio tab, the Enhanced PSG sound enhancement; "Enhanced PSG" is a feature name. Room: ~28 characters.
option-sms-enhanced-psg = Enhanced PSG (Verbesserung)

## Game Boy / Game Boy Color settings.

option-gb-model = Hardwaremodell
    .help = Automatisch startet Game-Boy-Color- und Dual-Spiele auf CGB sowie Schwarzweiß-Spiele auf DMG.
option-gb-model-auto = Automatisch
option-gb-model-dmg = Game Boy (DMG-B)
option-gb-model-mgb = Game Boy Pocket (MGB)
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-sgb = Super Game Boy (SGB)
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-sgb2 = Super Game Boy 2 (SGB2)
option-gb-model-cgb = Game Boy Color (CGB-E)
option-gb-model-agb = Game Boy Advance (AGB)
option-gb-model-dmg0 = Game Boy (DMG-0, früh)
option-gb-model-cgb0 = Game Boy Color (CGB-0, früh)

option-gb-prefer-cgb = Game Boy Color bevorzugen
    .help = Startet bei automatischem Hardwaremodell auch Schwarzweiß-Spiele auf dem Game Boy Color mit DMG-Einfärbung.

option-gb-boot-mode = Boot-ROM
    .help = Automatisch nutzt ein geprüftes offizielles Boot-ROM, falls vorhanden, und sonst das offene Boot-ROM oder die Übergabe.
option-gb-boot-mode-auto = Automatisch (offiziell falls vorhanden, sonst offen)
option-gb-boot-mode-official = Offizielles Boot-ROM erforderlich
option-gb-boot-mode-open = Offenes Boot-ROM
option-gb-boot-mode-fast = Schnellstart (Intro überspringen)

option-gb-power-on-random = Einschalt-Zufallsdaten
    .help = Entwickleroption: nutzt bei jedem Kaltstart einen frischen Zufalls-Seed für uninitialisiertes RAM statt des deterministischen Standards.

option-gb-run-ahead = Run-ahead
    .help = Verringert Eingabeverzögerung durch spekulatives Vorrechnen von ein oder zwei Bildern. Im Hardcore-Modus deaktiviert.
option-gb-run-ahead-0 = Aus
option-gb-run-ahead-1 = Ein Bild
option-gb-run-ahead-2 = Zwei Bilder

option-gb-palette = DMG-Palette
    .help = Farbpalette für die monochrome Game-Boy-Ausgabe.
option-gb-palette-auto = Automatisch (nach Konsole)
option-gb-palette-green = Klassisches DMG-Grün
option-gb-palette-pocket = Pocket-Grau
option-gb-palette-amber = Warmes Bernstein
option-gb-palette-classic = Klassisches Oliv
option-gb-palette-custom = Benutzerpalette

option-gb-lcd-correction = LCD-Farbkorrektur
    .help = Ganzzahlige Farbmatrix passend zu reflektiven Game-Boy-Color- oder Game-Boy-Advance-Displays.
option-gb-lcd-correction-off = Aus
option-gb-lcd-correction-cgb = Game Boy Color
option-gb-lcd-correction-agb = Game Boy Advance

option-gb-lcd-blend = Bildüberblendung
    .help = Ganzzahlige Festkomma-Überblendung für LCD-Flackereffekte ohne Host-Fließkommazahlen.
option-gb-lcd-blend-off = Aus
option-gb-lcd-blend-quarter = 25%
option-gb-lcd-blend-half = 50%
option-gb-lcd-blend-three-quarters = 75%

option-shader-for-gb = LCD-Darstellung
    .help = Eine Vorgabe über dem Spielbild, nie über Menüs. Benötigt OpenGL; sonst wird das Bild direkt gezeichnet. DMG-Palette, Farbkorrektur und Überblendung sind eigene Optionen auf dieser Seite.

## Atari Lynx settings.

option-lynx-model = Hardwaremodell
    .help = Automatisch nutzt Lynx II, sofern ein Modul nicht Lynx I angibt.
option-lynx-model-auto = Automatisch (Lynx II)
option-lynx-model-lynx1 = Atari Lynx I
option-lynx-model-lynx2 = Atari Lynx II

option-lynx-bll-direct-load = BLL-Direktladung (HACK-0029)
    .help = Lädt BS93-.o-Programme direkt ins DRAM ohne originales Boot-ROM. Im Integritätsmodus abgelehnt.

option-lynx-rotation = Bildschirmdrehung
    .help = Automatisch folgt dem Modul-Header oder Katalog.
option-lynx-rotation-auto = Automatisch
option-lynx-rotation-none = Querformat
option-lynx-rotation-cw90 = Im Uhrzeigersinn (90°)
option-lynx-rotation-ccw90 = Gegen den Uhrzeigersinn (90°)

option-lynx-lcd-ghosting = LCD-Nachleuchten
    .help = Ganzzahlige Festkomma-Bildnachleuchtung passend zur passiven LCD-Matrix.

option-lynx-lcd-dac-profile = Palette / DAC-Profil
    .help = Farbumwandlungsprofil für die 12-Bit-Mikey-Palette.
option-lynx-lcd-dac-profile-linear = Linear 4-zu-8-Bit (Rev. 1)

option-lynx-lcd-follow-flip = Spiegelung folgen
    .help = Dreht Bild und Steuerkreuz automatisch, wenn ein Spiel den Linkshänder-Modus umschaltet.

option-lynx-lcd-backlight = Lynx-II-Hintergrundbeleuchtung
    .help = Schaltet die Hintergrundbeleuchtung des Lynx II um. Ohne Wirkung auf Lynx I.

option-shader-for-lynx = LCD-Darstellung
    .help = Ein Preset über dem Spielbild, nie über den Menüs. Erfordert OpenGL; ohne wird das Bild schlicht gezeichnet. Drehung, Nachleuchten und Spiegelung folgen sind eigene Optionen auf dieser Seite.

## NES / Famicom settings (#690).

option-nes-region = Region
    .help = Konsolentakt und TV-Norm (NTSC, PAL oder Dendy).
option-nes-region-auto = Automatisch (vom Modul)
option-nes-region-ntsc = NTSC (60,1 Hz)
option-nes-region-pal = PAL (50,0 Hz)
option-nes-region-dendy = Dendy (50,0 Hz)

option-nes-console = Konsolenmodell
    .help = Physische Konsolenverdrahtung, Controller-Anschlüsse und Reset-Verhalten.
option-nes-console-auto = Automatisch (vom Modul)
option-nes-console-nes-001 = NES-001 (Front-Loader)
option-nes-console-nes-101 = NES-101 (Top-Loader)
option-nes-console-famicom = Famicom (HVC-001)
option-nes-console-av-famicom = AV Famicom (HVC-101)
option-nes-console-pal-nes = PAL NES
option-nes-console-dendy = Dendy

option-nes-power-on-ram = Einschalt-RAM
    .help = Deterministisches WRAM-Füllmuster beim Kaltstart.
option-nes-power-on-ram-zero = Alles Null ($00)
option-nes-power-on-ram-all-ff = Alles Eins ($FF)
option-nes-power-on-ram-alternating = Alternierend 4 Byte ($00/$FF)
option-nes-power-on-ram-seeded = Deterministischer Seed

option-nes-run-ahead = Run-ahead
    .help = Berechnet Felder voraus, um Eingabelatenz zu senken (im Integritätsmodus ausgesetzt).
option-nes-run-ahead-0 = Aus
option-nes-run-ahead-1 = 1 Feld
option-nes-run-ahead-2 = 2 Felder

option-nes-palette = Palette
    .help = Eingebaute Signalsynthese-Palette oder importierte .pal-Datei.
option-nes-palette-auto = Automatisch (nach TV-Norm)
option-nes-palette-ntsc-v1 = NTSC V1 (RP2C02G)
option-nes-palette-pal-v1 = PAL V1 (RP2C07)
option-nes-palette-custom = Benutzerdefiniert (.pal-Datei)

option-nes-overscan-crop = Overscan-Beschnitt
    .help = Verdeckte Overscan-Ränder abschneiden (Standard: 8 Zeilen oben und unten).
option-nes-overscan-crop-ntsc-8 = 8 Zeilen oben & unten (256x224)
option-nes-overscan-crop-off = Volles Aktivbild (256x240)
option-nes-overscan-crop-all-8 = 8 px alle Seiten (240x224)

option-nes-ntsc-filter = NTSC-Composite-Filter
    .help = Ganzzahlige Composite-Demodulation mit Dot Crawl und Farbüberlagerung.
option-nes-ntsc-filter-off = Aus
option-nes-ntsc-filter-composite = Composite

option-nes-aspect = Pixel-Seitenverhältnis
    .help = Anzeige-Pixelseitenverhältnis (8:7 NTSC, Rec. 601 PAL oder quadratisch).
option-nes-aspect-native = Nativ (8:7 NTSC / Rec. 601 PAL)
option-nes-aspect-pal-11-8 = 11:8 (PAL-Vorgabe)
option-nes-aspect-square = 1:1 (Quadratische Pixel)

option-nes-expansion-audio-mod = NES-001 Erweiterungs-Audio-Mod
    .help = Leitet Modul-Erweiterungs-Audio auf einem modifizierten NES-001 durch (im Integritätsmodus abgelehnt).
option-nes-expansion-audio-mod-off = Originale Konsolenverdrahtung
option-nes-expansion-audio-mod-nes001-mod = NES-001 EXP6 Audio-Mod
option-nes-expansion-audio-mod-adapter-passthrough = Adapter-Audio-Durchleitung

option-nes-port1 = Controller-Port 1
    .help = Peripheriegerät an Controller-Port 1 (Zapper, Vaus, Power Pad, Four Score oder SNES-Maus).
option-nes-port1-pad = NES- / Famicom-Controller
option-nes-port1-zapper = Zapper
option-nes-port1-four-score = Four Score (4P)
option-nes-port1-vaus = Arkanoid Vaus
option-nes-port1-power-pad-b = Power Pad (Seite B)
option-nes-port1-power-pad-a = Power Pad (Seite A)
option-nes-port1-snes-mouse = SNES-Maus

option-nes-port2 = Controller-Port 2
    .help = Peripheriegerät an Controller-Port 2 (oder Famicom DA-15-Erweiterungsport).
option-nes-port2-pad = NES- / Famicom-Controller
option-nes-port2-zapper = Zapper
option-nes-port2-four-score = Four Score (4P)
option-nes-port2-hori-4p = Hori 4-Spieler-Adapter
option-nes-port2-vaus = Arkanoid Vaus
option-nes-port2-power-pad-b = Power Pad (Seite B)
option-nes-port2-power-pad-a = Power Pad (Seite A)
option-nes-port2-family-trainer-b = Family Trainer (Seite B)
option-nes-port2-family-trainer-a = Family Trainer (Seite A)
option-nes-port2-snes-mouse = SNES-Maus
