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

# Context: Mega Drive General tab (advanced), whether the console boots through its TMSS firmware. Room: ~24 characters.
option-md-tmss = TMSS-Firmware
    .help = Nutzt die gewählte TMSS-Firmware oder das eingebaute offene Boot-ROM.

# Context: Mega Drive Video tab, switch: draws the picture with the exact, slower renderer. Room: ~24 characters.
option-md-strict-video = Strenges Video
    .help = Verwendet den langsameren, genaueren Renderer. Auf 32X und 32X CD erfordert „Strenges Video“ das Profil „Präzise“.

# Context: 32X CD General tab (advanced), the execution profile: Fastest or Accurate (debugger). Room: ~24 characters.
option-32xcd-profile = Ausführungsprofil
    .help = Präzise aktiviert den Debugger. Eine Profiländerung wirkt, sobald die Disc neu geöffnet wird.
# Context: The native play schedule uses approximate timing. Use the Fastest label. Room: ~32 characters.
option-32xcd-profile-play = Am schnellsten
# Context: Execution profile choice. Room: ~32 characters.
option-32xcd-profile-exact = Präzise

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
    .help = Entfernt die Lese-Wartezyklen des 32X-Moduls. Manche auf Emulatoren entwickelte Homebrew braucht das für die volle Bildrate. Die 32X-Prozessoren führen dann in jedem Bild mehr Code aus, daher braucht die Emulation mehr CPU-Leistung dieses Computers und kann unter die volle Geschwindigkeit fallen. Nicht wie echte Hardware; bei kommerziellen Spielen ausgeschaltet lassen. Änderungen wirken beim nächsten Start, weil das Modul-Timing Teil des Maschinenzustands und der Replay-Identität ist.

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
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-activator = Activator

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
option-md-pad-2-activator = Activator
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

# Context: Mega Drive Video tab, finer rendering of the pictures the Mega CD graphics chip rotates and scales. Room: ~24 characters.
option-mcd-internal-resolution = Mega CD: Skalierung
    .help = Zeichnet Bilder, die das Mega CD dreht oder skaliert, mit mehr Details. Braucht mehr CPU-Leistung. Entspricht nicht der echten Hardware. Im Integritätsmodus ausgesetzt. Keine Wirkung bei Spielen für Modul oder 32X CD.
# Context: Mega CD resolution choice. Room: ~32 characters.
option-mcd-internal-resolution-native = Nativ
# Context: Mega CD resolution choice. Room: ~32 characters.
option-mcd-internal-resolution-2x = 2×
# Context: Mega CD resolution choice. Room: ~32 characters.
option-mcd-internal-resolution-4x = 4×

## Mega Drive family: audio.

# Context: Mega Drive Audio tab, the measured console model whose FM/PSG balance is used. Model names stay in English. Room: ~24 characters.
option-md-mix-profile = Mix-Profil
    .help = Verwendet das am gewählten Konsolenmodell gemessene Verhältnis von FM und PSG. Benutzerdefiniert erlaubt, beide Pegel selbst einzustellen.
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

## Auto HDR

# Context: Global Video page and living room. Feature name for extending game highlights on HDR displays.
option-auto-hdr = Auto HDR
# Context: Auto HDR mode that keeps the SDR output.
option-auto-hdr-off = Aus
# Context: Gentlest Auto HDR mode.
option-auto-hdr-subtle = Dezent
# Context: Medium Auto HDR mode.
option-auto-hdr-balanced = Ausgewogen
# Context: Strongest Auto HDR mode.
option-auto-hdr-vivid = Kräftig
# Context: Auto HDR control on the global Video page. The picture stays SDR when the display has no usable headroom.
option-auto-hdr-help = Helle Details im Spiel auf einem HDR-Display verstärken. Schatten und Mitteltöne bleiben unverändert.
# Context: Reference brightness of white in ordinary SDR content.
option-auto-hdr-white = Papierweiß
# Context: Brightness reference for SDR. On macOS the system controls the absolute brightness.
option-auto-hdr-white-help = Automatisch entspricht 203 Nits. Unter macOS steht 203 für das SDR-Weiß des Systems.
# Context: Upper limit on highlight brightness in nits.
option-auto-hdr-peak = Spitzenhelligkeit
# Context: The brightness cap can only reduce the live display peak.
option-auto-hdr-peak-help = Automatisch folgt dem Display. Ein niedrigerer Grenzwert dämpft helle Blitze.
# Context: Default reference white or live display peak, depending on the row.
option-auto-hdr-auto = Automatisch
# Context: Brightness choice. $nits is the numeric luminance in cd/m².
option-auto-hdr-nits = { $nits } Nits
# Context: Auto HDR was requested but the chosen white, display or renderer has no usable HDR output.
option-auto-hdr-sdr = SDR · HDR ist mit diesem Display, Renderer oder Papierweißwert nicht verfügbar.
# Context: An OpenGL preset takes precedence over Auto HDR.
option-auto-hdr-shader = SDR · Schalte das OpenGL-Shader-Preset aus, um Auto HDR zu nutzen.
# Context: The user set the peak at or below reference white.
option-auto-hdr-limit = SDR · Für HDR muss die Spitzenhelligkeit über dem Papierweiß liegen.
# Context: Negotiated floating-point output. $headroom is the peak divided by reference white.
option-auto-hdr-linear = Lineares HDR · Bis zum { $headroom }-Fachen des Papierweißes
# Context: Negotiated HDR10 output. $headroom is the peak divided by reference white.
option-auto-hdr-pq = HDR10 PQ · Bis zum { $headroom }-Fachen des Papierweißes

## Desktop rows: shader presets, dither blending, diagnostics.

# Context: Video tab of every system, the shader preset drawn over the game picture. Room: ~24 characters.
option-shader = Shader
    .help = Ein Preset über dem Spielbild, nie über den Menüs. Es braucht OpenGL; ohne wird das Bild schlicht gezeichnet.
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-off = Aus
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-scanlines = Scanlines
# Context: Shader preset simulating a CRT electron beam and phosphor stripes. Room: ~32 characters.
option-shader-crt-beam = CRT-Strahl
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-scale2x = Scale2x
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-scale4x = Scale4x
# Context: Shader preset choice that draws the player's own preset file. Also the living room's Display panel value. Room: ~32 characters.
option-shader-custom = Eigenes Preset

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

# Context: Game Boy General tab, hardware model choice. Room: ~24 characters.
option-gb-model = Hardwaremodell
    .help = Automatisch startet Game-Boy-Color- und Dual-Spiele auf CGB sowie Schwarzweiß-Spiele auf DMG.
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-auto = Automatisch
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
option-gb-model-dmg0 = Game Boy (DMG-0, früh)
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-cgb0 = Game Boy Color (CGB-0, früh)

# Context: Game Boy General tab, switch that runs the game on a Game Boy Advance. Room: ~28 characters.
option-gb-on-gba = Wie auf einem GBA spielen
    .help = Spielt auf einem Game Boy Advance, unabhängig vom Hardwaremodell. L oder R wechselt zwischen zentriertem und gestrecktem Bild, und die Farben folgen dem GBA-Bildschirmmodell.

# Context: Game Boy General tab, global preference to run monochrome games on Game Boy Color. Room: ~28 characters.
option-gb-prefer-cgb = Game Boy Color bevorzugen
    .help = Startet bei automatischem Hardwaremodell auch Schwarzweiß-Spiele auf dem Game Boy Color mit DMG-Einfärbung.

# Context: Game Boy General tab, boot ROM policy. Room: ~24 characters.
option-gb-boot-mode = Boot-ROM
    .help = Automatisch nutzt ein geprüftes offizielles Boot-ROM, falls vorhanden, und sonst das offene Boot-ROM oder die Übergabe.
# Context: Game Boy boot ROM mode choice. Room: ~36 characters.
option-gb-boot-mode-auto = Automatisch (offiziell falls vorhanden, sonst offen)
# Context: Game Boy boot ROM mode choice. Room: ~36 characters.
option-gb-boot-mode-official = Offizielles Boot-ROM erforderlich
# Context: Game Boy boot ROM mode choice. Room: ~36 characters.
option-gb-boot-mode-open = Offenes Boot-ROM
# Context: Game Boy boot ROM mode choice. Room: ~36 characters.
option-gb-boot-mode-fast = Schnellstart (Intro überspringen)

# Context: Game Boy General tab (advanced), developer cold-boot RAM randomisation. Room: ~28 characters.
option-gb-power-on-random = Einschalt-Zufallsdaten
    .help = Entwickleroption: nutzt bei jedem Kaltstart einen frischen Zufalls-Seed für uninitialisiertes RAM statt des deterministischen Standards.

# Context: Game Boy General tab, speculative run-ahead depth. Room: ~24 characters.
option-gb-run-ahead = Run-ahead
    .help = Verringert Eingabeverzögerung durch spekulatives Vorrechnen von ein oder zwei Bildern. Im Hardcore-Modus deaktiviert.
# Context: Game Boy run-ahead choice. Room: ~24 characters.
option-gb-run-ahead-0 = Aus
# Context: Game Boy run-ahead choice. Room: ~24 characters.
option-gb-run-ahead-1 = Ein Bild
# Context: Game Boy run-ahead choice. Room: ~24 characters.
option-gb-run-ahead-2 = Zwei Bilder

# Context: Game Boy Video tab, monochrome DMG shade palette. Room: ~24 characters.
option-gb-palette = DMG-Palette
    .help = Farbpalette für die monochrome Game-Boy-Ausgabe.
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-auto = Automatisch (nach Konsole)
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-green = Klassisches DMG-Grün
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-pocket = Pocket-Grau
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-amber = Warmes Bernstein
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-classic = Klassisches Oliv
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-custom = Benutzerpalette

# Context: Game Boy Video tab, integer LCD colour correction matrix. Room: ~28 characters.
option-gb-lcd-correction = LCD-Farbkorrektur
    .help = Ganzzahlige Farbmatrix passend zu reflektiven Game-Boy-Color- oder Game-Boy-Advance-Displays.
# Context: Game Boy LCD colour correction choice. Room: ~28 characters.
option-gb-lcd-correction-off = Aus
# Context: Game Boy LCD colour correction choice. Room: ~28 characters.
option-gb-lcd-correction-cgb = Game Boy Color
# Context: Game Boy LCD colour correction choice. Room: ~28 characters.
option-gb-lcd-correction-agb = Game Boy Advance

# Context: Game Boy Video tab, integer LCD frame blending. Room: ~24 characters.
option-gb-lcd-blend = Bildüberblendung
    .help = Ganzzahlige Festkomma-Überblendung für LCD-Flackereffekte ohne Host-Fließkommazahlen.
# Context: Game Boy frame blending choice. Room: ~24 characters.
option-gb-lcd-blend-off = Aus
# Context: Game Boy frame blending choice. Room: ~24 characters.
option-gb-lcd-blend-quarter = 25%
# Context: Game Boy frame blending choice. Room: ~24 characters.
option-gb-lcd-blend-half = 50%
# Context: Game Boy frame blending choice. Room: ~24 characters.
option-gb-lcd-blend-three-quarters = 75%

# Context: Game Boy Video tab, the shader row named for the handheld's LCD. Room: ~24 characters.
option-shader-for-gb = LCD-Darstellung
    .help = Eine Vorgabe über dem Spielbild, nie über Menüs. Benötigt OpenGL; sonst wird das Bild direkt gezeichnet. DMG-Palette, Farbkorrektur und Überblendung sind eigene Optionen auf dieser Seite.

## Atari 5200 BIOS settings.

# Context: Atari 5200 game settings, General tab: which BIOS starts the console; .help explains it under the row. Room: ~24 characters.
option-a5200-bios = Start-BIOS
    .help = Automatisch verwendet das Original-BIOS, wenn es verfügbar ist. Das offene BIOS ist für freies Spielen gedacht.
# Context: Choice of the Atari 5200 Boot BIOS option: use the stock BIOS when there is one, else the open one. Room: ~28 characters.
option-a5200-bios-auto = Automatisch
# Context: Choice of the Atari 5200 Boot BIOS option: the original Atari BIOS. Room: ~28 characters.
option-a5200-bios-stock = Original-BIOS
# Context: Choice of the Atari 5200 Boot BIOS option: the built-in open-source replacement. Room: ~28 characters.
option-a5200-bios-open = Offenes BIOS

## Atari Lynx settings.

# Context: Atari Lynx General tab, hardware model choice. Room: ~24 characters.
option-lynx-model = Hardwaremodell
    .help = Automatisch nutzt Lynx II, sofern ein Modul nicht Lynx I angibt.
# Context: Atari Lynx hardware model choice. Room: ~28 characters.
option-lynx-model-auto = Automatisch (Lynx II)
# Context: Atari Lynx hardware model choice. Room: ~28 characters.
option-lynx-model-lynx1 = Atari Lynx I
# Context: Atari Lynx hardware model choice. Room: ~28 characters.
option-lynx-model-lynx2 = Atari Lynx II

# Context: Atari Lynx General tab, toggle for BLL .o direct DRAM load (HACK-0029). Room: ~32 characters.
option-lynx-bll-direct-load = BLL-Direktladung (HACK-0029)
    .help = Lädt BS93-.o-Programme direkt ins DRAM ohne originales Boot-ROM. Im Integritätsmodus abgelehnt.

# Context: Atari Lynx Video tab, display rotation override. Room: ~24 characters.
option-lynx-rotation = Bildschirmdrehung
    .help = Automatisch folgt dem Modul-Header oder Katalog.
# Context: Atari Lynx display rotation choice. Room: ~28 characters.
option-lynx-rotation-auto = Automatisch
# Context: Atari Lynx display rotation choice. Room: ~28 characters.
option-lynx-rotation-none = Querformat
# Context: Atari Lynx display rotation choice. Room: ~28 characters.
option-lynx-rotation-cw90 = Im Uhrzeigersinn (90°)
# Context: Atari Lynx display rotation choice. Room: ~28 characters.
option-lynx-rotation-ccw90 = Gegen den Uhrzeigersinn (90°)

# Context: Atari Lynx Video tab, integer fixed-point LCD ghosting switch. Room: ~24 characters.
option-lynx-lcd-ghosting = LCD-Nachleuchten
    .help = Ganzzahlige Festkomma-Bildnachleuchtung passend zur passiven LCD-Matrix.

# Context: Atari Lynx Video tab, colour DAC profile choice. Room: ~28 characters.
option-lynx-lcd-dac-profile = Palette / DAC-Profil
    .help = Farbumwandlungsprofil für die 12-Bit-Mikey-Palette.
# Context: Atari Lynx DAC profile choice. Room: ~32 characters.
option-lynx-lcd-dac-profile-linear = Linear 4-zu-8-Bit (Rev. 1)

# Context: Atari Lynx Video tab, opt-in Follow the flip switch. Room: ~24 characters.
option-lynx-lcd-follow-flip = Spiegelung folgen
    .help = Dreht Bild und Steuerkreuz automatisch, wenn ein Spiel den Linkshänder-Modus umschaltet.

# Context: Atari Lynx Video tab, Lynx II LCD backlight switch. Room: ~24 characters.
option-lynx-lcd-backlight = Lynx-II-Hintergrundbeleuchtung
    .help = Schaltet die Hintergrundbeleuchtung des Lynx II um. Ohne Wirkung auf Lynx I.

# Context: Atari Lynx Video tab, the shader row named for the handheld's LCD. Room: ~24 characters.
option-shader-for-lynx = LCD-Darstellung
    .help = Ein Preset über dem Spielbild, nie über den Menüs. Erfordert OpenGL; ohne wird das Bild schlicht gezeichnet. Drehung, Nachleuchten und Spiegelung folgen sind eigene Optionen auf dieser Seite.

## NES / Famicom settings (#690).

# Context: NES / Famicom General tab, TV timing region selection. Room: ~24 characters.
option-nes-region = Region
    .help = Konsolentakt und TV-Norm (NTSC, PAL oder Dendy).
# Context: NES / Famicom region choice. Room: ~28 characters.
option-nes-region-auto = Automatisch (vom Modul)
# Context: NES / Famicom region choice. Room: ~28 characters.
option-nes-region-ntsc = NTSC (60,1 Hz)
# Context: NES / Famicom region choice. Room: ~28 characters.
option-nes-region-pal = PAL (50,0 Hz)
# Context: NES / Famicom region choice. Room: ~28 characters.
option-nes-region-dendy = Dendy (50,0 Hz)

# Context: NES / Famicom General tab, physical console profile choice. Room: ~24 characters.
option-nes-console = Konsolenmodell
    .help = Physische Konsolenverdrahtung, Controller-Anschlüsse und Reset-Verhalten.
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-auto = Automatisch (vom Modul)
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-nes-001 = NES-001 (Front-Loader)
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-nes-101 = NES-101 (Top-Loader)
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-famicom = Famicom (HVC-001)
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-av-famicom = AV Famicom (HVC-101)
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-pal-nes = PAL NES
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-dendy = Dendy

# Context: NES / Famicom General tab, cold-boot RAM fill policy. Room: ~24 characters.
option-nes-power-on-ram = Einschalt-RAM
    .help = Deterministisches WRAM-Füllmuster beim Kaltstart.
# Context: NES / Famicom power-on RAM choice. Room: ~28 characters.
option-nes-power-on-ram-zero = Alles Null ($00)
# Context: NES / Famicom power-on RAM choice. Room: ~28 characters.
option-nes-power-on-ram-all-ff = Alles Eins ($FF)
# Context: NES / Famicom power-on RAM choice. Room: ~28 characters.
option-nes-power-on-ram-alternating = Alternierend 4 Byte ($00/$FF)
# Context: NES / Famicom power-on RAM choice. Room: ~28 characters.
option-nes-power-on-ram-seeded = Deterministischer Seed

# Context: NES / Famicom General tab, run-ahead depth. Room: ~24 characters.
option-nes-run-ahead = Run-ahead
    .help = Berechnet Felder voraus, um Eingabelatenz zu senken (im Integritätsmodus ausgesetzt).
# Context: NES / Famicom run-ahead choice. Room: ~16 characters.
option-nes-run-ahead-0 = Aus
# Context: NES / Famicom run-ahead choice. Room: ~16 characters.
option-nes-run-ahead-1 = 1 Feld
# Context: NES / Famicom run-ahead choice. Room: ~16 characters.
option-nes-run-ahead-2 = 2 Felder

# Context: NES / Famicom Video tab, colour palette selection. Room: ~24 characters.
option-nes-palette = Palette
    .help = Eingebaute Signalsynthese-Palette oder importierte .pal-Datei.
# Context: NES / Famicom palette choice. Room: ~28 characters.
option-nes-palette-auto = Automatisch (nach TV-Norm)
# Context: NES / Famicom palette choice. Room: ~28 characters.
option-nes-palette-ntsc-v1 = NTSC V1 (RP2C02G)
# Context: NES / Famicom palette choice. Room: ~28 characters.
option-nes-palette-pal-v1 = PAL V1 (RP2C07)
# Context: NES / Famicom palette choice. Room: ~28 characters.
option-nes-palette-custom = Benutzerdefiniert (.pal-Datei)

# Context: NES / Famicom Video tab, overscan crop setting. Room: ~24 characters.
option-nes-overscan-crop = Overscan-Beschnitt
    .help = Verdeckte Overscan-Ränder abschneiden (Standard: 8 Zeilen oben und unten).
# Context: NES / Famicom overscan crop choice. Room: ~32 characters.
option-nes-overscan-crop-ntsc-8 = 8 Zeilen oben & unten (256x224)
# Context: NES / Famicom overscan crop choice. Room: ~32 characters.
option-nes-overscan-crop-off = Volles Aktivbild (256x240)
# Context: NES / Famicom overscan crop choice. Room: ~32 characters.
option-nes-overscan-crop-all-8 = 8 px alle Seiten (240x224)

# Context: NES / Famicom Video tab, NTSC composite filter switch. Room: ~24 characters.
option-nes-ntsc-filter = NTSC-Composite-Filter
    .help = Ganzzahlige Composite-Demodulation mit Dot Crawl und Farbüberlagerung.
# Context: NES / Famicom NTSC composite filter choice. Room: ~20 characters.
option-nes-ntsc-filter-off = Aus
# Context: NES / Famicom NTSC composite filter choice. Room: ~20 characters.
option-nes-ntsc-filter-composite = Composite

# Context: NES / Famicom Video tab, pixel aspect ratio choice. Room: ~24 characters.
option-nes-aspect = Pixel-Seitenverhältnis
    .help = Anzeige-Pixelseitenverhältnis (8:7 NTSC, Rec. 601 PAL oder quadratisch).
# Context: NES / Famicom aspect ratio choice. Room: ~32 characters.
option-nes-aspect-native = Nativ (8:7 NTSC / Rec. 601 PAL)
# Context: NES / Famicom aspect ratio choice. Room: ~32 characters.
option-nes-aspect-pal-11-8 = 11:8 (PAL-Vorgabe)
# Context: NES / Famicom aspect ratio choice. Room: ~32 characters.
option-nes-aspect-square = 1:1 (Quadratische Pixel)

# Context: NES / Famicom Hardware mods tab, non-stock expansion audio mod. Room: ~28 characters.
option-nes-expansion-audio-mod = NES-001 Erweiterungs-Audio-Mod
    .help = Leitet Modul-Erweiterungs-Audio auf einem modifizierten NES-001 durch (im Integritätsmodus abgelehnt).
# Context: NES / Famicom expansion audio mod choice. Room: ~28 characters.
option-nes-expansion-audio-mod-off = Originale Konsolenverdrahtung
# Context: NES / Famicom expansion audio mod choice. Room: ~28 characters.
option-nes-expansion-audio-mod-nes001-mod = NES-001 EXP6 Audio-Mod
# Context: NES / Famicom expansion audio mod choice. Room: ~28 characters.
option-nes-expansion-audio-mod-adapter-passthrough = Adapter-Audio-Durchleitung

# Context: NES / Famicom Controls tab, controller port 1 device. Room: ~24 characters.
option-nes-port1 = Controller-Port 1
    .help = Peripheriegerät an Controller-Port 1 (Zapper, Vaus, Power Pad, Four Score oder SNES-Maus).
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-pad = NES- / Famicom-Controller
# Context: NES / Famicom port 1 choice. Room: ~16 characters.
option-nes-port1-zapper = Zapper
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-four-score = Four Score (4P)
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-vaus = Arkanoid Vaus
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-power-pad-b = Power Pad (Seite B)
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-power-pad-a = Power Pad (Seite A)
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-snes-mouse = SNES-Maus

# Context: NES / Famicom Controls tab, controller port 2 / DA-15 device. Room: ~24 characters.
option-nes-port2 = Controller-Port 2
    .help = Peripheriegerät an Controller-Port 2 (oder Famicom DA-15-Erweiterungsport).
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-pad = NES- / Famicom-Controller
# Context: NES / Famicom port 2 choice. Room: ~16 characters.
option-nes-port2-zapper = Zapper
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-four-score = Four Score (4P)
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-hori-4p = Hori 4-Spieler-Adapter
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-vaus = Arkanoid Vaus
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-power-pad-b = Power Pad (Seite B)
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-power-pad-a = Power Pad (Seite A)
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-family-trainer-b = Family Trainer (Seite B)
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-family-trainer-a = Family Trainer (Seite A)
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-snes-mouse = SNES-Maus

## PC Engine / TurboGrafx-16 settings.

# Context: PC Engine General tab, console model and region choice. Room: ~24 characters.
option-pce-model = Konsole
    .help = Die Region ist fest in der Konsole verdrahtet, daher startet eine neue Wahl das Spiel neu. Automatisch richtet sich nach der Karte.
# Context: PC Engine console choice. Room: ~28 characters.
option-pce-model-auto = Automatisch
# Context: PC Engine console choice. Room: ~28 characters.
option-pce-model-japan = PC Engine (Japan)
# Context: PC Engine console choice. Room: ~28 characters.
option-pce-model-us = TurboGrafx-16 (USA)
# Context: PC Engine console choice. Room: ~28 characters.
option-pce-model-sgx = SuperGrafx

# Context: PC Engine General tab, which CD drive hardware the console has. Room: ~24 characters.
option-pce-cd-unit = CD-Laufwerk
    .help = Die Laufwerkshardware der Konsole. Eine neue Auswahl startet das Spiel neu.
# Context: PC Engine CD drive choice. Room: ~28 characters.
option-pce-cd-unit-auto = Auto
# Context: PC Engine CD drive choice; hardware names. Room: ~28 characters.
option-pce-cd-unit-interface = CD-ROM² / TurboGrafx-CD
# Context: PC Engine CD drive choice; hardware name. Room: ~28 characters.
option-pce-cd-unit-super = Super CD-ROM²
# Context: PC Engine CD drive choice; console names. Room: ~28 characters.
option-pce-cd-unit-duo = Duo / TurboDuo
# Context: PC Engine CD drive choice; a handheld console and its adapter. Room: ~28 characters.
option-pce-cd-unit-lt = PC Engine LT mit PI-AD18
# Context: PC Engine General tab, which card boots the CD. Room: ~24 characters.
option-pce-system-card = CD-System Card
    .help = Die Karte, die die Disc startet. Füge ihre Datei unter BIOS hinzu. Eine neue Auswahl startet das Spiel neu.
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
option-pce-system-card-gex-blue = Games Express, blau
# Context: PC Engine CD boot card choice; card of the publisher Games Express. Room: ~28 characters.
option-pce-system-card-gex-green = Games Express, grün

# Context: PC Engine General tab, the way round the game file was copied from the card. Room: ~24 characters.
option-pce-encoding = Dateireihenfolge
    .help = Wie die Spieldatei von der Karte kopiert wurde. Ändere sie, wenn das Spiel nur einen schwarzen Bildschirm oder Bildsalat zeigt.
# Context: PC Engine card file order choice. Room: ~28 characters.
option-pce-encoding-auto = Automatisch
# Context: PC Engine card file order choice. Room: ~28 characters.
option-pce-encoding-cpu = Standard
# Context: PC Engine card file order choice. Room: ~28 characters.
option-pce-encoding-reversed = Gespiegelt

# Context: PC Engine General tab, the backup memory add-on for HuCard games. Room: ~30 characters.
option-pce-tennokoe2 = Tennokoe-2-Speichereinheit
    .help = Schließt das Zubehör an, das die Spielstände von HuCard-Spielen aufbewahrt. Eine neue Wahl startet das Spiel neu.
# Context: PC Engine General tab, the external save memory on the controller port. Room: ~30 characters.
option-pce-memory-base = Memory Base 128
    .help = Steckt den Zusatzspeicher, den manche Spiele nutzen, zwischen Konsole und Controller. Eine neue Wahl startet das Spiel neu.

# Context: PC Engine Video tab, how much of the picture to show. Room: ~24 characters.
option-pce-viewport = Bildbereich
    .help = Zeigt den üblichen Ausschnitt oder das gesamte Raster der PC Engine.
# Context: PC Engine display area choice. Room: ~28 characters.
option-pce-viewport-active = Standardausschnitt
# Context: PC Engine display area choice. Room: ~28 characters.
option-pce-viewport-full = Gesamtes Raster

# Context: PC Engine General tab, run-ahead depth. Room: ~24 characters.
option-pce-run-ahead = Run-ahead
    .help = Berechnet das Bild voraus und behält dabei den aktuellen Ablauf von Eingaben und Ton.
# Context: PC Engine run-ahead choice. Room: ~16 characters.
option-pce-run-ahead-off = Aus
# Context: PC Engine run-ahead choice. Room: ~16 characters.
option-pce-run-ahead-1 = 1 Feld
# Context: PC Engine run-ahead choice. Room: ~16 characters.
option-pce-run-ahead-2 = 2 Felder

# Context: PC Engine Video tab, switch for the blur of the handheld PC Engine GT screen. Room: ~24 characters.
option-pce-lcd = GT-LCD-Bildschirm
    .help = Verwischt jedes Bild mit dem vorigen, wie auf dem Bildschirm von PC Engine GT und TurboExpress.
# Context: PC Engine GT screen choice. Room: ~16 characters.
option-pce-lcd-off = Aus
# Context: PC Engine GT screen choice. Room: ~16 characters.
option-pce-lcd-on = Ein

## Atari 7800.

# Context: Atari 7800 General tab, the television standard of the console. Room: ~24 characters.
option-a7800-region = TV-Norm
    .help = Automatisch nutzt die im Spiel vermerkte Norm, sonst NTSC. Jede Norm braucht ihr eigenes BIOS.
# Context: Choice of the Atari 7800 TV standard option. Room: ~28 characters.
option-a7800-region-auto = Automatisch
# Context: Choice of the Atari 7800 TV standard option. Room: ~28 characters.
option-a7800-region-ntsc = NTSC
# Context: Choice of the Atari 7800 TV standard option. Room: ~28 characters.
option-a7800-region-pal = PAL

# Context: Atari 7800 Controls tab, the device plugged into a jack. Room: ~24 characters.
option-a7800-port-1 = Linker Anschluss
    .help = Was an diesem Anschluss steckt.
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-auto = Nach dem Spiel
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-proline = ProLine-Pad
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-joystick = Atari-Joystick
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-paddles = Atari-Paddles
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-lightgun = XG-1-Lichtpistole
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-driving = Lenkrad-Controller
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-keypad = Atari-Keypad
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-trackball = Trak-Ball
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-st-mouse = Atari-ST-Maus
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-amiga-mouse = Amiga-Maus
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-snes2atari = SNES2Atari-Adapter
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-none = Nichts

# Context: Atari 7800 Controls tab, the device plugged into a jack. Room: ~24 characters.
option-a7800-port-2 = Rechter Anschluss
    .help = Was an diesem Anschluss steckt. Wird SaveKey oder AtariVox für ein Spiel gewählt, das ohne gestartet ist, gilt das ab dem nächsten Start.
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-auto = Nach dem Spiel
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-proline = ProLine-Pad
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-joystick = Atari-Joystick
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-paddles = Atari-Paddles
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-lightgun = XG-1-Lichtpistole
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-driving = Lenkrad-Controller
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-keypad = Atari-Keypad
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-trackball = Trak-Ball
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-st-mouse = Atari-ST-Maus
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-amiga-mouse = Amiga-Maus
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-snes2atari = SNES2Atari-Adapter
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-atarivox = SaveKey / AtariVox
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-none = Nichts

# Context: Atari 7800 General tab, a console difficulty switch. Room: ~24 characters.
option-a7800-difficulty-left = Linke Schwierigkeit
    .help = Der Schwierigkeitsschalter beim Einschalten. Ab Werk steht er auf B (Amateur).
# Context: Choice of the Atari 7800 left difficulty option. Room: ~28 characters.
option-a7800-difficulty-left-b = B (Amateur)
# Context: Choice of the Atari 7800 left difficulty option. Room: ~28 characters.
option-a7800-difficulty-left-a = A (Profi)

# Context: Atari 7800 General tab, a console difficulty switch. Room: ~24 characters.
option-a7800-difficulty-right = Rechte Schwierigkeit
    .help = Der Schwierigkeitsschalter beim Einschalten. Ab Werk steht er auf B (Amateur).
# Context: Choice of the Atari 7800 right difficulty option. Room: ~28 characters.
option-a7800-difficulty-right-b = B (Amateur)
# Context: Choice of the Atari 7800 right difficulty option. Room: ~28 characters.
option-a7800-difficulty-right-a = A (Profi)

# Context: Atari 7800 General tab, speculative run-ahead depth. Room: ~24 characters.
option-a7800-run-ahead = Run-ahead
    .help = Zeigt das Bild ein oder zwei Halbbilder voraus, um die Eingabeverzögerung zu verbergen. Jedes Halbbild kostet nochmals dieselbe Rechenzeit.
# Context: Choice of the Atari 7800 run-ahead option. Room: ~28 characters.
option-a7800-run-ahead-0 = Aus
# Context: Choice of the Atari 7800 run-ahead option. Room: ~28 characters.
option-a7800-run-ahead-1 = 1 Halbbild
# Context: Choice of the Atari 7800 run-ahead option. Room: ~28 characters.
option-a7800-run-ahead-2 = 2 Halbbilder

# Context: Atari 7800 Video tab, how much of the picture to show. Room: ~24 characters.
option-a7800-crop = Sichtbares Bild
    .help = Wie viel vom Bild gezeigt wird.
# Context: Choice of the Atari 7800 visible picture option. Room: ~28 characters.
option-a7800-crop-stock = Fernseher
# Context: Choice of the Atari 7800 visible picture option. Room: ~28 characters.
option-a7800-crop-safe = TV-Safe-Bereich
# Context: Choice of the Atari 7800 visible picture option. Room: ~28 characters.
option-a7800-crop-full = Gesamtes Raster

# Context: Atari 7800 Cartridge section, the sound chip on the cartridge. POKEY is a chip name. Room: ~24 characters.
option-a7800-sound = Soundchip
    .help = Welchen POKEY das Modul trägt. Nach dem Spiel folgt seinem Header oder der Modul-Datenbank.
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-auto = Nach dem Spiel
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-none = Keiner
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-pokey-0440 = POKEY bei $0440
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-pokey-0450 = POKEY bei $0450
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-pokey-dual = Zwei POKEYs
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-pokey-0800 = POKEY bei $0800
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-pokey-4000 = POKEY bei $4000

# Context: Atari 7800 General tab, the expansion under the game cartridge. Room: ~24 characters.
option-a7800-hsc = Modulerweiterung
    .help = Wähle die Erweiterung unter dem Spielmodul. Nach dem Spiel folgt dem Header oder der Modul-Datenbank.
# Context: Choice of the Atari 7800 cartridge expansion option. Room: ~28 characters.
option-a7800-hsc-auto = Nach dem Spiel
# Context: Choice of the Atari 7800 cartridge expansion option. Room: ~28 characters.
option-a7800-hsc-on = High Score Cartridge
# Context: Choice of the Atari 7800 cartridge expansion option. Room: ~28 characters.
option-a7800-hsc-off = Aus
# Context: Choice of the Atari 7800 cartridge expansion option. XM is a product name. Room: ~28 characters.
option-a7800-hsc-xm = XM

# Context: Atari 7800 Video tab, the color table. Room: ~24 characters.
option-a7800-palette = Palette
    .help = Farbtabelle, mit der die Farbcodes der Konsole angezeigt werden.
# Context: Choice of the Atari 7800 palette option. Room: ~28 characters.
option-a7800-palette-auto = Norm der Konsole
# Context: Choice of the Atari 7800 palette option. Room: ~28 characters.
option-a7800-palette-ntsc = NTSC
# Context: Choice of the Atari 7800 palette option. Room: ~28 characters.
option-a7800-palette-pal = PAL
# Context: Atari 7800 Video tab: extra colors a television shows on fine detail. Room: ~24 characters.
option-a7800-artifact = Artefaktfarben
    .help = Zeigt die Zusatzfarben, mit denen manche Spiele an alten Fernsehern arbeiteten. Nur bei NTSC-Konsolen.
# Context: Artifact colors choice. Room: ~24 characters.
option-a7800-artifact-off = Aus
# Context: Artifact colors choice. Room: ~24 characters.
option-a7800-artifact-normal = An
# Context: Artifact colors choice, with the two colors exchanged. Room: ~24 characters.
option-a7800-artifact-reversed = An, Farben getauscht

## PC Engine controller port (#568).

# Context: PC Engine settings, controller port device. Room: ~30 characters.
option-pce-port = Controller-Anschluss
    .help = Was an der Konsole angeschlossen ist. Eine neue Wahl startet das Spiel neu.
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-pad = 2-Tasten-Pad
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-turbo-pad = Turbo-Pad
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-avenue3 = Avenue Pad 3
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-avenue6 = Avenue Pad 6
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-multitap = TurboTap
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-mouse = Maus
# Context: PC Engine settings, TurboTap socket 1 device. Room: ~30 characters.
option-pce-tap1 = TurboTap-Buchse 1
    .help = Was an dieser TurboTap-Buchse angeschlossen ist. Eine neue Wahl startet das Spiel neu.
# Context: PC Engine TurboTap socket 1 device choice. Room: ~28 characters.
option-pce-tap1-pad = Pad
# Context: PC Engine TurboTap socket 1 device choice. Room: ~28 characters.
option-pce-tap1-avenue3 = Avenue Pad 3
# Context: PC Engine TurboTap socket 1 device choice. Room: ~28 characters.
option-pce-tap1-avenue6 = Avenue Pad 6
# Context: PC Engine TurboTap socket 1 device choice. Room: ~28 characters.
option-pce-tap1-mouse = Maus
# Context: PC Engine TurboTap socket 1 device choice. Room: ~28 characters.
option-pce-tap1-empty = Leer
# Context: PC Engine settings, TurboTap socket 2 device. Room: ~30 characters.
option-pce-tap2 = TurboTap-Buchse 2
    .help = Was an dieser TurboTap-Buchse angeschlossen ist. Eine neue Wahl startet das Spiel neu.
# Context: PC Engine TurboTap socket 2 device choice. Room: ~28 characters.
option-pce-tap2-pad = Pad
# Context: PC Engine TurboTap socket 2 device choice. Room: ~28 characters.
option-pce-tap2-avenue3 = Avenue Pad 3
# Context: PC Engine TurboTap socket 2 device choice. Room: ~28 characters.
option-pce-tap2-avenue6 = Avenue Pad 6
# Context: PC Engine TurboTap socket 2 device choice. Room: ~28 characters.
option-pce-tap2-mouse = Maus
# Context: PC Engine TurboTap socket 2 device choice. Room: ~28 characters.
option-pce-tap2-empty = Leer
# Context: PC Engine settings, TurboTap socket 3 device. Room: ~30 characters.
option-pce-tap3 = TurboTap-Buchse 3
    .help = Was an dieser TurboTap-Buchse angeschlossen ist. Eine neue Wahl startet das Spiel neu.
# Context: PC Engine TurboTap socket 3 device choice. Room: ~28 characters.
option-pce-tap3-pad = Pad
# Context: PC Engine TurboTap socket 3 device choice. Room: ~28 characters.
option-pce-tap3-avenue3 = Avenue Pad 3
# Context: PC Engine TurboTap socket 3 device choice. Room: ~28 characters.
option-pce-tap3-avenue6 = Avenue Pad 6
# Context: PC Engine TurboTap socket 3 device choice. Room: ~28 characters.
option-pce-tap3-mouse = Maus
# Context: PC Engine TurboTap socket 3 device choice. Room: ~28 characters.
option-pce-tap3-empty = Leer
# Context: PC Engine settings, TurboTap socket 4 device. Room: ~30 characters.
option-pce-tap4 = TurboTap-Buchse 4
    .help = Was an dieser TurboTap-Buchse angeschlossen ist. Eine neue Wahl startet das Spiel neu.
# Context: PC Engine TurboTap socket 4 device choice. Room: ~28 characters.
option-pce-tap4-pad = Pad
# Context: PC Engine TurboTap socket 4 device choice. Room: ~28 characters.
option-pce-tap4-avenue3 = Avenue Pad 3
# Context: PC Engine TurboTap socket 4 device choice. Room: ~28 characters.
option-pce-tap4-avenue6 = Avenue Pad 6
# Context: PC Engine TurboTap socket 4 device choice. Room: ~28 characters.
option-pce-tap4-mouse = Maus
# Context: PC Engine TurboTap socket 4 device choice. Room: ~28 characters.
option-pce-tap4-empty = Leer
# Context: PC Engine settings, TurboTap socket 5 device. Room: ~30 characters.
option-pce-tap5 = TurboTap-Buchse 5
    .help = Was an dieser TurboTap-Buchse angeschlossen ist. Eine neue Wahl startet das Spiel neu.
# Context: PC Engine TurboTap socket 5 device choice. Room: ~28 characters.
option-pce-tap5-pad = Pad
# Context: PC Engine TurboTap socket 5 device choice. Room: ~28 characters.
option-pce-tap5-avenue3 = Avenue Pad 3
# Context: PC Engine TurboTap socket 5 device choice. Room: ~28 characters.
option-pce-tap5-avenue6 = Avenue Pad 6
# Context: PC Engine TurboTap socket 5 device choice. Room: ~28 characters.
option-pce-tap5-mouse = Maus
# Context: PC Engine TurboTap socket 5 device choice. Room: ~28 characters.
option-pce-tap5-empty = Leer
# Context: PC Engine settings, turbo switch of button I. Room: ~30 characters.
option-pce-turbo-i = Turbo I
    .help = Der Turboschalter der Taste I, an jedem Pad, das einen hat.
# Context: PC Engine turbo switch of button I choice. Room: ~16 characters.
option-pce-turbo-i-off = Aus
# Context: PC Engine turbo switch of button I choice. Room: ~16 characters.
option-pce-turbo-i-fast = Schnell
# Context: PC Engine turbo switch of button I choice. Room: ~16 characters.
option-pce-turbo-i-slow = Langsam
# Context: PC Engine settings, turbo switch of button II. Room: ~30 characters.
option-pce-turbo-ii = Turbo II
    .help = Der Turboschalter der Taste II, an jedem Pad, das einen hat.
# Context: PC Engine turbo switch of button II choice. Room: ~16 characters.
option-pce-turbo-ii-off = Aus
# Context: PC Engine turbo switch of button II choice. Room: ~16 characters.
option-pce-turbo-ii-fast = Schnell
# Context: PC Engine turbo switch of button II choice. Room: ~16 characters.
option-pce-turbo-ii-slow = Langsam
# Context: PC Engine settings, Avenue Pad 3 wiring. Room: ~30 characters.
option-pce-avenue3-switch = Taste III am Avenue Pad 3
    .help = Welche Taste III auslöst.
# Context: PC Engine Avenue Pad 3 wiring choice. Room: ~16 characters.
option-pce-avenue3-switch-select = Select
# Context: PC Engine Avenue Pad 3 wiring choice. Room: ~16 characters.
option-pce-avenue3-switch-run = Run
# Context: PC Engine settings, Avenue Pad 6 mode switch. Room: ~30 characters.
option-pce-avenue6-mode = Modus des Avenue Pad 6
    .help = Sechs Tasten für Spiele, die sie lesen, zwei für die übrigen.
# Context: PC Engine Avenue Pad 6 mode switch choice. Room: ~16 characters.
option-pce-avenue6-mode-six = 6 Tasten
# Context: PC Engine Avenue Pad 6 mode switch choice. Room: ~16 characters.
option-pce-avenue6-mode-two = 2 Tasten

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Atari 5200 General tab: how many controller ports the console has. Room: ~24 characters.
option-a5200-model = Konsole
    .help = Wie viele Controller-Anschlüsse die Konsole hat.
# Context: Console choice. Room: ~32 characters.
option-a5200-model-four = Vier Controller-Anschlüsse
# Context: Console choice. Room: ~32 characters.
option-a5200-model-two = Zwei Controller-Anschlüsse
# Context: Atari 5200 Controls tab: what is plugged into port 1. Room: ~28 characters.
option-a5200-port1 = Controller an Port 1
    .help = Was an diesem Anschluss der Konsole steckt.
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port1-cx52 = Joystick (CX52)
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port1-trakball = Trak-Ball
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port1-wico = Wico-Analogstick
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port1-masterplay = Masterplay mit Digital-Joystick
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port1-none = Nichts
# Context: Atari 5200 Controls tab: what is plugged into port 2. Room: ~28 characters.
option-a5200-port2 = Controller an Port 2
    .help = Was an diesem Anschluss der Konsole steckt.
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port2-cx52 = Joystick (CX52)
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port2-trakball = Trak-Ball
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port2-wico = Wico-Analogstick
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port2-masterplay = Masterplay mit Digital-Joystick
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port2-none = Nichts
# Context: Atari 5200 Controls tab: what is plugged into port 3. Room: ~28 characters.
option-a5200-port3 = Controller an Port 3
    .help = Was an diesem Anschluss der Konsole steckt.
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port3-cx52 = Joystick (CX52)
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port3-trakball = Trak-Ball
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port3-wico = Wico-Analogstick
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port3-masterplay = Masterplay mit Digital-Joystick
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port3-none = Nichts
# Context: Atari 5200 Controls tab: what is plugged into port 4. Room: ~28 characters.
option-a5200-port4 = Controller an Port 4
    .help = Was an diesem Anschluss der Konsole steckt.
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port4-cx52 = Joystick (CX52)
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port4-trakball = Trak-Ball
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port4-wico = Wico-Analogstick
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port4-masterplay = Masterplay mit Digital-Joystick
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port4-none = Nichts
# Context: Atari 5200 Video tab: which colors the picture uses. Room: ~24 characters.
option-a5200-palette = Palette
    .help = Welche Farben das Bild verwendet.
# Context: Palette choice: colors measured from a real console. Room: ~24 characters.
option-a5200-palette-measured = Wie eine echte Konsole
# Context: Palette choice: the standard comparison colors. Room: ~24 characters.
option-a5200-palette-reference = Standard
# Context: Atari 5200 Video tab: extra colors a television shows on fine detail. Room: ~24 characters.
option-a5200-artifact = Artefaktfarben
    .help = Zeigt die Zusatzfarben, mit denen manche Spiele an alten Fernsehern arbeiteten.
# Context: Artifact colors choice. Room: ~24 characters.
option-a5200-artifact-off = Aus
# Context: Artifact colors choice. Room: ~24 characters.
option-a5200-artifact-normal = An
# Context: Artifact colors choice, with the two colors exchanged. Room: ~24 characters.
option-a5200-artifact-reversed = An, Farben getauscht
# Context: Atari 5200 Video tab: the shape of the picture. Room: ~24 characters.
option-a5200-aspect = Seitenverhältnis
    .help = Die Form des Bildes.
# Context: Aspect choice: as on a television. Room: ~24 characters.
option-a5200-aspect-television = Fernseher
# Context: Aspect choice. Room: ~24 characters.
option-a5200-aspect-square = Quadratische Pixel

## Game Boy Advance settings.

# Context: Game Boy Advance General tab, which BIOS to run. Room: ~24 characters.
option-gba-bios = BIOS
    .help = Automatisch nutzt Ihren BIOS-Dump, wenn unter Einstellungen → BIOS einer vorhanden ist, sonst das eingebaute offene BIOS.
# Context: Game Boy Advance BIOS choice. Room: ~24 characters.
option-gba-bios-auto = Automatisch
# Context: Game Boy Advance BIOS choice: the dump of the original BIOS. Room: ~24 characters.
option-gba-bios-stock = Original-BIOS
# Context: Game Boy Advance BIOS choice: the built-in replacement. Room: ~24 characters.
option-gba-bios-open = Offenes BIOS
# Context: Game Boy Advance General tab, how a game starts. Room: ~24 characters.
option-gba-boot = Startablauf
    .help = Intro spielt vor dem Spiel den BIOS-Start ab. Direkt startet beim Modul.
# Context: Game Boy Advance boot path choice: play the startup animation. Room: ~24 characters.
option-gba-boot-intro = Intro
# Context: Game Boy Advance boot path choice: skip to the cartridge. Room: ~24 characters.
option-gba-boot-direct = Direkt
# Context: Game Boy Advance General tab, the kind of save memory on the cartridge. Room: ~24 characters.
option-gba-save-type = Speichertyp
    .help = Nur ändern, wenn ein Spiel seinen Spielstand nicht behält. Das Spiel muss dafür neu starten.
# Context: Game Boy Advance save type choice: use the detected type. Room: ~28 characters.
option-gba-save-type-auto = Automatisch (erkannt)
# Context: Game Boy Advance save type choice: no save memory. Room: ~28 characters.
option-gba-save-type-none = Kein Speicher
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
option-gba-clock = Modul-Uhr
    .help = Für ein Spiel mit Echtzeituhr einschalten, das Automatisch nicht erkennt.
# Context: Game Boy Advance cartridge clock choice. Room: ~24 characters.
option-gba-clock-auto = Automatisch
# Context: Game Boy Advance cartridge clock choice: the cartridge has a clock. Room: ~24 characters.
option-gba-clock-on = Vorhanden
# Context: Game Boy Advance cartridge clock choice: the cartridge has no clock. Room: ~24 characters.
option-gba-clock-off = Nicht vorhanden
# Context: General tab of a system with a clock, the time its clock starts from. Room: ~24 characters.
option-clock-start = Startzeit der Uhr
    .help = Systemzeit führt die gespeicherte Uhr um die vergangene Zeit weiter. Fest startet jedes Mal am selben Datum und speichert nichts.
# Context: Clock start choice: the computer's time. Room: ~28 characters.
option-clock-start-host = Systemzeit
# Context: Clock start choice: a fixed date; $date is that date, such as 2000-01-01. Room: ~28 characters.
option-clock-start-fixed = Fest ({ $date })
# Context: Game Boy Advance General tab, emulator log ports for homebrew developers. Room: ~24 characters.
option-gba-log-ports = Homebrew-Debugprotokoll
    .help = Fügt die Protokollports von mGBA und no$gba hinzu, die die Konsole nicht hat; Meldungen erscheinen in der Debugger-Konsole. Erfordert einen Neustart des Spiels.
# Context: Game Boy Advance homebrew debug log choice: not present. Room: ~24 characters.
option-gba-log-ports-off = Aus
# Context: Game Boy Advance homebrew debug log choice: present. Room: ~24 characters.
option-gba-log-ports-on = Ein
# Context: Game Boy Advance Video tab, which handheld screen the picture imitates. Room: ~24 characters.
option-gba-screen = Bildschirmmodell
    .help = Das Display, das das Bild nachbildet. Vorerst zeigt jedes Modell ungefilterte Farben: gemessene Displayprofile gibt es noch nicht.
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
option-gba-blend = Bildüberblendung
    .help = Mischt jedes Bild mit dem vorigen, wie das träge LCD. Spiele, die absichtlich flackern, brauchen das.
# Context: Game Boy Advance frame blending choice. Room: ~24 characters.
option-gba-blend-off = Aus
# Context: Game Boy Advance frame blending choice. Room: ~24 characters.
option-gba-blend-quarter = 25%
# Context: Game Boy Advance frame blending choice. Room: ~24 characters.
option-gba-blend-half = 50%
# Context: Game Boy Advance frame blending choice. Room: ~24 characters.
option-gba-blend-three-quarters = 75%
# Context: Game Boy Advance Video tab, the shader row named for the handheld's LCD. Room: ~24 characters.
option-shader-for-gba = LCD-Darstellung
    .help = Eine Vorgabe über dem Spielbild, nie über Menüs. Benötigt OpenGL; sonst wird das Bild direkt gezeichnet. Bildschirmmodell und Bildüberblendung sind eigene Optionen auf dieser Seite.

## Atari Jaguar and Jaguar CD rows (issue #718).

# Context: Jaguar settings, the TV standard the console is built for. Room: ~24 characters.
option-jag-region = Videonorm
    .help = Die Fernsehnorm der Konsole.
# Context: Jaguar settings, a choice of Video standard. Room: ~32 characters.
option-jag-region-ntsc = NTSC (60 Hz)
# Context: Jaguar settings, a choice of Video standard. Room: ~32 characters.
option-jag-region-pal = PAL (50 Hz)
# Context: Jaguar settings, which console boot ROM starts the game. Room: ~24 characters.
option-jag-boot-rom = Boot-ROM
    .help = Automatisch nutzt die unter Einstellungen → BIOS gewählte Datei, sonst Series K, dann Model M. Das offene Boot-ROM von TopEmu braucht keine Datei, überspringt die originale Startprüfung und startet nur Module. Bei Modulen nutzt Automatisch es, wenn kein Boot-ROM gefunden wird und der Hardcore-Modus aus ist, und für eine Datei ohne Boot-Header, wenn kein Stubulator gefunden wird. Manche Spiele laufen damit eventuell nicht. Gespeicherte Zustände und Filme laden nur mit dem Boot-ROM, mit dem sie erstellt wurden.
# Context: Jaguar settings, a choice of Boot ROM. Room: ~32 characters.
option-jag-boot-rom-auto = Automatisch
# Context: Jaguar settings, a choice of Boot ROM; a hardware name, left untranslated. Room: ~32 characters.
option-jag-boot-rom-k = Series K
# Context: Jaguar settings, a choice of Boot ROM; a hardware name, left untranslated. Room: ~32 characters.
option-jag-boot-rom-m = Model M
# Context: Jaguar settings, a choice of Boot ROM; a hardware name, left untranslated. Room: ~32 characters.
option-jag-boot-rom-stub93 = Stubulator '93
# Context: Jaguar settings, a choice of Boot ROM; a hardware name, left untranslated. Room: ~32 characters.
option-jag-boot-rom-stub94 = Stubulator '94
# Context: Jaguar settings, a choice of Boot ROM: the boot ROM made by the TopEmu project. Room: ~32 characters.
option-jag-boot-rom-topemu = Offenes Boot-ROM von TopEmu
# Context: Jaguar settings, which Jaguar CD unit BIOS is used. Room: ~24 characters.
option-jag-cd-unit = CD-BIOS
    .help = Die Stubulator-Boot-ROMs brauchen das Entwickler-BIOS.
# Context: Jaguar settings, a choice of CD BIOS. Room: ~32 characters.
option-jag-cd-unit-retail = Serie
# Context: Jaguar settings, a choice of CD BIOS. Room: ~32 characters.
option-jag-cd-unit-developer = Entwickler
# Context: Jaguar settings, the flash chip of the Memory Track save cartridge. Room: ~24 characters.
option-jag-memory-track-chip = Memory Track
    .help = Wird eingesetzt, wenn unter Einstellungen → BIOS sein Modulabbild gewählt ist.
# Context: Jaguar settings, a choice of Memory Track. Room: ~32 characters.
option-jag-memory-track-chip-atmel = Atmel-Flash
# Context: Jaguar settings, a choice of Memory Track. Room: ~32 characters.
option-jag-memory-track-chip-amd = AMD-Flash
# Context: Jaguar settings, a choice of Memory Track. Room: ~32 characters.
option-jag-memory-track-chip-off = Nicht bestückt
# Context: Jaguar settings, what is plugged into controller port 1. Room: ~24 characters.
option-jag-port-1 = Controller-Port 1
    .help = Der Controller an diesem Anschluss.
# Context: Jaguar settings, a choice of Controller port 1. Room: ~32 characters.
option-jag-port-1-none = Nichts angeschlossen
# Context: Jaguar settings, a choice of Controller port 1. Room: ~32 characters.
option-jag-port-1-pad = Jaguar-Controller
# Context: Jaguar settings, a choice of Controller port 1. Room: ~32 characters.
option-jag-port-1-tap = Team Tap
# Context: Jaguar settings, a choice of Controller port 1. Room: ~32 characters.
option-jag-port-1-rotary = Drehregler-Controller
# Context: Jaguar settings, a choice of Controller port 1. Room: ~32 characters.
option-jag-port-1-rotary-id = Drehregler-Controller (erkennbar)
# Context: Jaguar settings, what is plugged into controller port 2. Room: ~24 characters.
option-jag-port-2 = Controller-Port 2
    .help = Der Controller an diesem Anschluss.
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-none = Nichts angeschlossen
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-pad = Jaguar-Controller
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-tap = Team Tap
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-rotary = Drehregler-Controller
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-rotary-id = Drehregler-Controller (erkennbar)
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-mouse-st = Atari-ST-Maus
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-mouse-amiga = Amiga-Maus
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-mouse-amiga-st = Amiga-Maus am ST-Adapter
# Context: Heading of the Jaguar hardware options in the settings.
option-category-jag-machine = Jaguar-Konsole
# Context: Jaguar machine option with its help text: how fast the CD unit reads data.
option-jag-cd-speed = CD-Datenrate
    .help = Eine feste Rate setzt eine geprüfte CD-Firmware voraus und gilt nur für Daten. CD-Audio bleibt bei 44,1 kHz.
# Context: Value of CD data speed: the game chooses the speed.
option-jag-cd-speed-native = Vom Spiel gesteuert
# Context: Value of CD data speed: always single speed.
option-jag-cd-speed-1x = Fest 1×
# Context: Value of CD data speed: always double speed.
option-jag-cd-speed-2x = Fest 2×
# Context: Jaguar machine option with its help text: overclocks the whole console.
option-jag-clock-scale = Konsolentakt
    .help = Skaliert die Takte von CPU, Systembus, Video und internem Audio gemeinsam.
# Context: Value of Console clock: the original speed.
option-jag-clock-scale-1-1 = Original (1/1)
# Context: Value of Console clock: 25 percent faster, as a fraction.
option-jag-clock-scale-5-4 = 5/4
# Context: Jaguar machine option with its help text: a speed-up while the console waits. 68000 is a processor.
option-jag-idle-loop-skip = Leerlauf überspringen
    .help = Überspringt Buszugriffe bei einem 68000-Sprung auf sich selbst im Konsolen-ROM. Das kann die Buskonkurrenz verändern.
# Context: Jaguar option with its help text: shows the picture earlier to reduce input delay.
option-jag-run-ahead = Run-ahead
    .help = Zeigt ein vorausberechnetes Halbbild; Ton und Spielstände bleiben beim behaltenen Halbbild.
# Context: Value of Run-ahead: disabled.
option-jag-run-ahead-0 = Aus
# Context: Value of Run-ahead: one field, a 60th or 50th of a second.
option-jag-run-ahead-1 = 1 Halbbild
# Context: Value of Run-ahead: two fields.
option-jag-run-ahead-2 = 2 Halbbilder

# Context: System settings, profile selector. Room: ~28 characters.
execution-profile = Ausführungsprofil
# Context: Reference model. Room: ~12 characters.
execution-exact = Präzise
# Context: Qualified lighter profile. Room: ~12 characters.
execution-play = Ausgewogen
# Context: Lightest profile. Room: ~12 characters.
execution-fast = Am schnellsten
# Context: System settings, below the profile selector.
execution-help = Präzise verwendet das Referenzmodell. Leichtere Profile können die CPU entlasten. Änderungen gelten ab dem nächsten Start.
# Context: Slowdown banner, potential saving before listing the timing differences.
execution-fast-saving = Kann die CPU entlasten.
# Context: Slowdown banner, potential saving of Balanced. That profile has no timing differences to list.
execution-play-saving = Kann die CPU entlasten.
# Context: Settings and slowdown banner, approximate timing on a 32X cartridge. Keep TAS/FRC.
execution-fast-note-s32x = Auf dem 32X nähert „Am schnellsten“ bei kooperativer Ausführung die TAS/FRC-Arbitrierung und das Autofill-Timing an.
# Context: Settings and slowdown banner, approximate timing on 32X CD. Keep TAS/FRC.
execution-fast-note-x32cd = Auf dem 32X CD nähert „Am schnellsten“ bei kooperativer Ausführung die TAS/FRC-Arbitrierung und das Autofill-Timing an.
# Context: Settings and slowdown banner, approximate 3DO device and CEL rendering timing.
execution-fast-note-tdo = Auf dem 3DO führt „Am schnellsten“ die Geräte abwechselnd für je 64 Ticks aus und mittelt die CEL-Wartezeiten. Ein Bild kann ein Halbbild früher oder später erscheinen.
# Context: Settings and slowdown banner, approximate Jaguar and Jaguar CD bus and blitter timing.
execution-fast-note-jag = Auf Jaguar und Jaguar CD nähert „Am schnellsten“ konkurrierende Buszugriffe in Schritten von 64 Takten an und führt den Blitter direkt aus. Dadurch kann sich sein Abschlusszeitpunkt verschieben.
# Context: 32X cartridge or 32X CD launch refused because Strict video needs the reference model.
execution-strict-video-requires-exact = Auf 32X und 32X CD erfordert „Strenges Video“ das Profil „Präzise“. Deaktiviere „Strenges Video“ für „Am schnellsten“.
# Context: Debugger refusal when the current profile cannot expose precise timing.
execution-debugger-requires-exact = Der Debugger erfordert „Präzise“. Wähle „Präzise“ in den Spieleinstellungen und öffne das Spiel erneut.
# Context: Integrity claim refused because the current session does not run the reference model.
execution-claim-requires-exact = Für Integritätsnachweise muss das Spiel mit dem Profil „Präzise“ laufen.
# Context: Disabled selector or stale request during a locked session.
execution-locked = Beende zuerst den Hardcore-Modus, die Filmaufnahme oder -wiedergabe und das vernetzte Spiel.
# Context: Warning before a cold restart. Only durable in-game saves survive.
execution-restart-help = Nur Spielstände im Spiel bleiben erhalten. Fortschritt ohne Speichern und Daten zum Zurückspulen gehen verloren.
# Context: Button that flushes save media before a cold restart.
execution-restart = Batteriedaten sichern & neu starten
# Context: Button that stores a game preference without restarting.
execution-next = Beim nächsten Start anwenden
# Context: System-wide checkbox. $system is the console name.
execution-mute = Keine leichteren Profile für { $system } vorschlagen
# Context: Explicit launch refusal. $profile is the requested profile.
execution-unavailable = Das Profil „{ $profile }“ ist in dieser Version für diese Hardware nicht verfügbar. Wähle Präzise oder eine kompatible Version.
# Context: Config warning. $profile is the localized profile name or an unknown stored value and $key is the setting key.
execution-fallback = Das gespeicherte Profil „{ $profile }“ für { $key } ist nicht verfügbar. Die Einstellung bleibt erhalten. Präzise wird verwendet.
# Context: Banner during play after sustained slowdown or audio underruns.
execution-slowdown = Das Spiel läuft zu langsam.
# Context: Button proposing the next lighter profile. $profile is its localized name.
execution-switch = Zu { $profile } wechseln
# Context: Dismiss suggestions until the game closes.
execution-not-now = Jetzt nicht
# Context: Disable suggestions for this system across games.
execution-do-not-ask = Nicht mehr fragen
# Context: Return from the restart choices to the suggestion.
execution-back = Zurück
# Context: The running session refused a live switch.
execution-switch-failed = Profilwechsel fehlgeschlagen. Prüfe die aktuelle Sitzung in den Einstellungen.
