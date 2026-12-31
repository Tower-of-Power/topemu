# SPDX-License-Identifier: MPL-2.0
### Text specific to the Sega Dreamcast.

# Context: BIOS page and launch-failure text: name of the Sega Dreamcast 2 MiB boot ROM. Room: ~40 characters.
settings-bios-slot-dc-boot = Dreamcast-Boot-ROM
# Context: Launch-failure reason: the Sega Dreamcast boot ROM was not found; $slot is its name, $size is a plain number and $sha1 lists the SHA-1 digests of all accepted versions, 40 characters each. Room: a paragraph.
error-dc-firmware-missing = Diese Disc benötigt das Boot-ROM der Konsole, das nicht gefunden wurde: { $slot }, { $size } Bytes, mit einem dieser SHA-1-Prüfsummen: { $sha1 }. Unter Einstellungen → BIOS hinzufügen.
# Context: Launch-failure reason: the file chosen for the Dreamcast boot ROM cannot be used; $slot, $size and $sha1 as in error-dc-firmware-missing, $detail is a technical sentence. Room: a paragraph.
error-dc-firmware-unusable = Die für { $slot } gewählte Datei kann nicht verwendet werden. Sie muss { $size } Bytes und eine dieser SHA-1-Prüfsummen haben: { $sha1 }. Die richtige Datei unter Einstellungen → BIOS wählen. { $detail }
# Context: Launch-failure reason: the console was asked to start without a disc. Room: a paragraph.
error-dc-no-disc = Die Dreamcast startet mit einer Disc. Öffne ein Disc-Abbild.
# Context: Launch-failure reason: a numbered set or a playlist of Dreamcast discs has a disc of another console. Room: a paragraph.
error-dc-disc-foreign = Eine Disc in diesem Satz gehört zu einem anderen System.
# Context: Dreamcast setting: the console region. Automatic follows the disc and defaults to North America. Room: ~28 characters.
option-dc-region = Konsolenregion
    .help = Automatisch verwendet die Region der Disc, falls bekannt, sonst Nordamerika. Änderungen gelten ab dem nächsten Spielstart.
# Context: Dreamcast console region choice: follows the disc's IP.BIN area symbols. Room: ~28 characters.
option-dc-region-auto = Automatisch
# Context: Dreamcast console region choice. Room: ~28 characters.
option-dc-region-japan = Japan
# Context: Dreamcast console region choice: the United States and Canada. Room: ~28 characters.
option-dc-region-usa = Nordamerika
# Context: Dreamcast console region choice: Europe, with a 50 Hz picture. Room: ~28 characters.
option-dc-region-europe = Europa
# Context: Dreamcast TV standard in the console profile. Room: ~28 characters.
option-dc-broadcast = Fernsehnorm
    .help = Automatisch übernimmt die Norm der Konsolenregion. Jede Norm hat eigene Konsoleneinstellungen. VGA verwendet 60 Hz. Die Änderung gilt ab dem nächsten Spielstart.
# Context: Use the retail TV standard of the selected region. Room: ~28 characters.
option-dc-broadcast-auto = Automatisch
# Context: PAL television standard. Room: ~28 characters.
option-dc-broadcast-pal = 50 Hz (PAL)
# Context: NTSC television standard. Room: ~28 characters.
option-dc-broadcast-ntsc = 60 Hz (NTSC)
# Context: Dreamcast setting: the video cable wired to the console. Room: ~28 characters.
option-dc-cable = Videokabel
    .help = Das an der Konsole angeschlossene Videokabel. VGA wählt 480p-Vollbild; einige Titel erfordern Composite oder RGB. Wirkt beim nächsten Spielstart.
# Context: Dreamcast video cable choice: standard composite video. Room: ~28 characters.
option-dc-cable-composite = Composite
# Context: Dreamcast video cable choice: RGB SCART video. Room: ~28 characters.
option-dc-cable-rgb = RGB
# Context: Dreamcast video cable choice: VGA 480p video. Room: ~28 characters.
option-dc-cable-vga = VGA
# Context: Dreamcast Video tab: selects the PowerVR2 3D renderer backend. Room: ~28 characters.
option-dc-renderer = 3D-Renderer
    .help = Wählt den PowerVR2-3D-Renderer. GPU gilt in Ausgewogen und zeichnet bei 1× dasselbe Bild wie Software. Präzise nutzt immer Software.
# Context: Dreamcast renderer choice: exact software reference renderer (top-pvr2). Room: ~28 characters.
option-dc-renderer-software = Software
# Context: Dreamcast renderer choice: host GPU renderer in Balanced profile. Room: ~28 characters.
option-dc-renderer-gpu = GPU
# Context: Dreamcast Video tab: Play-only internal rendering resolution multiplier (1× to 8×). Room: ~28 characters.
option-dc-internal-resolution = Interne Auflösung
    .help = Zeichnet 3D mit mehr Pixeln als die Konsole. Gilt nur für den GPU-Renderer in Ausgewogen. Höhere Werte brauchen eine schnellere GPU. Im Integritätsmodus pausiert.
# Context: Dreamcast internal resolution choice: native 1× resolution. Room: ~28 characters.
option-dc-internal-resolution-1x = 1× (Nativ)
# Context: Dreamcast internal resolution choice: 2× native resolution. Room: ~12 characters.
option-dc-internal-resolution-2x = 2×
# Context: Dreamcast internal resolution choice: 3× native resolution. Room: ~12 characters.
option-dc-internal-resolution-3x = 3×
# Context: Dreamcast internal resolution choice: 4× native resolution. Room: ~12 characters.
option-dc-internal-resolution-4x = 4×
# Context: Dreamcast internal resolution choice: 5× native resolution. Room: ~12 characters.
option-dc-internal-resolution-5x = 5×
# Context: Dreamcast internal resolution choice: 6× native resolution. Room: ~12 characters.
option-dc-internal-resolution-6x = 6×
# Context: Dreamcast internal resolution choice: 7× native resolution. Room: ~12 characters.
option-dc-internal-resolution-7x = 7×
# Context: Dreamcast internal resolution choice: 8× native resolution. Room: ~12 characters.
option-dc-internal-resolution-8x = 8×
# Context: Dreamcast board status fallback note when Accurate profile overrides GPU or >1× internal resolution. Room: ~72 characters.
dc-render-fallback-exact = Präzise erzwingt natives 1×-Software-Rendering.
# Context: Dreamcast board status fallback note when GPU rendering or internal resolution >1× is requested outside Balanced profile. Room: ~72 characters.
dc-render-fallback-play-only = GPU-Rendering und Skalierung über 1× erfordern Ausgewogen; nutze 1×-Software.
# Context: Dreamcast board status fallback note when >1× scale is configured with the software reference renderer. Room: ~72 characters.
dc-render-fallback-software-native = Der Software-Renderer läuft in nativer 1×-Auflösung.
# Context: Dreamcast board status fallback note when no host GPU 3D backend is available. Room: ~72 characters.
dc-render-fallback-gpu-unavailable = GPU-Renderer nicht verfügbar; wechsle auf Software.
# Context: Dreamcast board status fallback note when the host GPU lacks required PowerVR2 features. Room: ~72 characters.
dc-render-fallback-gpu-features = GPU fehlen nötige PowerVR2-Funktionen; wechsle auf Software.
# Context: Dreamcast board status fallback note when the requested internal resolution exceeds GPU limits. Room: ~72 characters.
dc-render-fallback-gpu-limits = Gewählte Skalierung überschreitet GPU-Grenzen; wechsle auf Software.
# Context: Dreamcast board status note when the GPU renderer draws at a lower internal resolution than requested. Room: ~72 characters.
dc-render-fallback-gpu-scale = Der GPU-Renderer unterstützt diese Auflösung nicht; nutze eine niedrigere.
# Context: Dreamcast board status line. $device is the name of the graphics device that draws, such as Apple M4. Room: ~72 characters.
dc-renderer-device = GPU: { $device }
# Context: Notice and Dreamcast board status line when the GPU renderer cannot start or stops during a game. $reason is a technical text in English. Room: ~120 characters.
dc-renderer-stopped = Der GPU-Renderer wurde beendet ({ $reason }). Software zeichnet weiter.
# Context: Saves tab. Console settings shared across games in the same region and video standard. Room: ~30 characters.
console-memory-dc-flash = Konsolen-Flash
# Context: Dreamcast settings category for four controller ports and eight VMU sockets. Room: ~32 characters.
option-category-dc-ports = Controller und Speicherkarten
# Context: Connect the standard Dreamcast controller to port A at launch. Room: ~28 characters.
option-dc-port-a = Controller A
    .help = Beim nächsten Start einen Controller anschließen. Seine Speicherkarten sind nur verfügbar, solange er angeschlossen ist.
# Context: Enable the shared VMU in controller socket A1 at launch. Room: ~30 characters.
option-dc-vmu-a1 = Speicherkarte in A1
    .help = Alle Spiele nutzen dieselbe Speicherkarte in diesem Steckplatz. Verwende zum Laden eines Spielstands dieselben Einstellungen für die Steckplätze wie beim Speichern. Die Änderung gilt ab dem nächsten Spielstart.
# Context: Enable the shared VMU in controller socket A2 at launch. Room: ~30 characters.
option-dc-vmu-a2 = Speicherkarte in A2
    .help = { option-dc-vmu-a1.help }
# Context: Connect the standard Dreamcast controller to port B at launch. Room: ~28 characters.
option-dc-port-b = Controller B
    .help = { option-dc-port-a.help }
# Context: Enable the shared VMU in controller socket B1 at launch. Room: ~30 characters.
option-dc-vmu-b1 = Speicherkarte in B1
    .help = { option-dc-vmu-a1.help }
# Context: Enable the shared VMU in controller socket B2 at launch. Room: ~30 characters.
option-dc-vmu-b2 = Speicherkarte in B2
    .help = { option-dc-vmu-a1.help }
# Context: Connect the standard Dreamcast controller to port C at launch. Room: ~28 characters.
option-dc-port-c = Controller C
    .help = { option-dc-port-a.help }
# Context: Enable the shared VMU in controller socket C1 at launch. Room: ~30 characters.
option-dc-vmu-c1 = Speicherkarte in C1
    .help = { option-dc-vmu-a1.help }
# Context: Enable the shared VMU in controller socket C2 at launch. Room: ~30 characters.
option-dc-vmu-c2 = Speicherkarte in C2
    .help = { option-dc-vmu-a1.help }
# Context: Connect the standard Dreamcast controller to port D at launch. Room: ~28 characters.
option-dc-port-d = Controller D
    .help = { option-dc-port-a.help }
# Context: Enable the shared VMU in controller socket D1 at launch. Room: ~30 characters.
option-dc-vmu-d1 = Speicherkarte in D1
    .help = { option-dc-vmu-a1.help }
# Context: Enable the shared VMU in controller socket D2 at launch. Room: ~30 characters.
option-dc-vmu-d2 = Speicherkarte in D2
    .help = { option-dc-vmu-a1.help }
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-1 = Speicherkarten-Steckplatz A1
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-2 = Speicherkarten-Steckplatz A2
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-3 = Speicherkarten-Steckplatz B1
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-4 = Speicherkarten-Steckplatz B2
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-5 = Speicherkarten-Steckplatz C1
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-6 = Speicherkarten-Steckplatz C2
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-7 = Speicherkarten-Steckplatz D1
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-8 = Speicherkarten-Steckplatz D2
