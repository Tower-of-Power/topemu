# SPDX-License-Identifier: MPL-2.0
### German (de) translation of locales/en-US/settings.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

## Footer row, under every page.

# Context: Settings footer and first-run screen, label beside the language picker. Room: ~12 characters.
settings-language-label = Sprache
    .tooltip = Die Sprache der Menüs und Meldungen. Automatisch folgt der Systemsprache.
# Context: Language picker entry that follows the system; $language is the name of the language it resolved to, in that language (for example "English"). Room: ~24 characters.
settings-language-auto = Automatisch ({ $language })
# Context: Language picker, badge after a language whose translation is a preview (machine-assisted or incomplete). Room: ~10 characters.
settings-language-preview = Vorschau
# Context: Language picker tooltip line, added while a preview translation is chosen: what a preview translation is. Room: ~90 characters.
settings-language-preview-note = Vorschau-Übersetzungen sind maschinengestützte Entwürfe, die noch niemand mit fließenden Sprachkenntnissen geprüft hat.
# Context: Settings footer, primary button that closes the window. Changes are already applied. Room: ~10 characters.
settings-done = Fertig

## Window title and scope chip. Migrated in UX-B1.

# Context: Settings window heading and accessible dialog name. Room: ~16 characters.
settings-title = Einstellungen
# Context: Chip beside the Settings heading when the window edits emulator-wide settings. Room: ~10 characters.
settings-scope-global = Global

## Controls tab: player cards (UX-A10). One card per console port.

# Context: Controls tab, heading of a player's card; $number is the console port, from 1. Room: ~12 characters.
controls-player-title = Spieler { $number }
# Context: Controls tab, player card: a physical controller by the host's number, from 1. Room: ~16 characters.
controls-pad-controller = Controller { $number }
# Context: Controls tab, player card: $controller is "Controller 2", $name the name the device reports. Room: ~48 characters.
controls-pad-named = { $controller } · { $name }
# Context: Controls tab, player card's controller line; $controller names the controller, $status is Connected or Disconnected. Room: ~64 characters.
controls-pad-line = { $controller } · { $status }
# Context: Controls tab, player card: the assigned controller is plugged in. Room: ~14 characters.
controls-pad-connected = Verbunden
# Context: Controls tab, player card: the assigned controller is unplugged; also a warning chip. Room: ~14 characters.
controls-pad-disconnected = Getrennt
# Context: Controls tab, player card when no binding row names a controller. Room: ~28 characters.
controls-pad-none = Kein Controller zugewiesen
# Context: Controls tab, player card chip: the pad wears A B X Y letters with A at the bottom. Brand-neutral wording. Room: ~20 characters.
controls-pad-family-xbox = Xbox-Beschriftung
# Context: Controls tab, player card chip: the pad wears cross, circle, square and triangle. Room: ~20 characters.
controls-pad-family-playstation = Symbol-Beschriftung
# Context: Controls tab, player card chip: the pad wears letters with A on the right and B at the bottom. Room: ~20 characters.
controls-pad-family-switch = Switch-Beschriftung
# Context: Controls tab, player card chip: unknown labels, so buttons are named by position. Room: ~20 characters.
controls-pad-family-generic = Positionsnamen
# Context: Controls tab, player card button: the next controller button pressed plays for this player. Room: ~18 characters.
controls-assign = Per Tastendruck zuweisen
# Context: Controls tab, accessible name of the Assign by press button; $player is "Player 1". Not shown.
controls-assign-for = { $player } einen Controller zuweisen, indem du eine seiner Tasten drückst
# Context: Controls tab, live note while waiting for a controller press; $player is "Player 1". Room: one line.
controls-assign-listening = Drücke eine beliebige Taste am Controller für { $player }. Escape bricht ab.
# Context: Controls tab, note after Assign by press; $controller is "Controller 2", $player is "Player 1". Room: one line.
controls-assign-done = { $controller } spielt jetzt als { $player }.
# Context: Controls tab, note after Escape during Assign by press; $player is "Player 1". Room: one line.
controls-assign-cancelled = Abgebrochen. { $player } behält den Controller.
# Context: Controls tab, note when the port has no controller rows to move; $player is "Player 1". Room: one line.
controls-assign-no-rows = { $player } hat noch keine Controller-Tasten. Nutze zuerst Alle Tasten einrichten.
# Context: Controls tab, player card button; $other is "Player 2". Room: ~22 characters.
controls-swap = Mit { $other } tauschen
# Context: Controls tab, accessible name of the Swap button; $player and $other are "Player 1" and "Player 2". Not shown.
controls-swap-for = Die Controller von { $player } und { $other } tauschen
# Context: Controls tab, note after a swap; $first and $second are "Player 1" and "Player 2". Room: one line.
controls-swap-done = { $first } und { $second } haben die Controller getauscht.
# Context: Controls tab, note when one of the two players has no controller rows, so a swap changes nothing. Room: one line.
controls-swap-nothing = Nichts zu tauschen: Beide Spieler brauchen einen Controller.
# Context: Controls tab, player card button that starts a step-by-step capture of every button. Room: ~22 characters.
controls-guided-start = Alle Tasten einrichten
# Context: Controls tab, accessible name of Set up all buttons; $player is "Player 1". Not shown.
controls-guided-start-for = Alle Tasten für { $player } einrichten
# Context: Controls tab, guided setup prompt; $step and $total count the steps, $action is the pad button ("Start"). Room: one line.
controls-guided-step = Schritt { $step } von { $total }: Drücke die Taste oder Controller-Taste für { $action }.
# Context: Controls tab, guided setup button: return to the previous button. Room: ~10 characters.
controls-guided-back = Zurück
# Context: Controls tab, guided setup button: leave this button as it is. Room: ~10 characters.
controls-guided-skip = Überspringen
# Context: Controls tab, guided setup button: stop the setup, keeping what was set. Room: ~10 characters.
controls-guided-cancel = Abbrechen
# Context: Controls tab, note when the guided setup ends; $set and $skipped count buttons. Room: one line.
controls-guided-done = Einrichtung fertig: { $set } belegt, { $skipped } übersprungen.
# Context: Controls tab, note when the guided setup is cancelled. Room: one line.
controls-guided-cancelled = Einrichtung abgebrochen. Bisher belegte Tasten bleiben erhalten.
# Context: Controls tab, toggle button that lights the row of each key or button pressed. Room: ~16 characters.
controls-test-mode = Testmodus
# Context: Controls tab, the same toggle while test mode is on. Room: ~16 characters.
controls-test-mode-stop = Test beenden
# Context: Controls tab, live note while test mode is on. Room: one line.
controls-test-mode-hint = Drücke eine Taste oder Controller-Taste: Ihre Zeile leuchtet auf. Escape beendet.
# Context: Controls tab, live note when test mode ends. Room: one line.
controls-test-mode-off = Der Testmodus ist aus.
# Context: Controls tab, player card chip while test mode sees a control of this player pressed. Room: ~10 characters.
controls-test-pressed = Gedrückt
# Context: Controls tab, appended to a binding row's accessible description in test mode. Not shown.
controls-row-pressed = Jetzt gedrückt.
# Context: Controls tab, label before the player card's peripheral picker. Room: ~12 characters.
controls-peripheral = Peripherie
# Context: Controls tab, peripheral picker entry for the device chosen for the console port above. Room: ~24 characters.
controls-peripheral-port-device = Das eigene Gerät des Anschlusses
# Context: Controls tab, accessible name of the peripheral picker; $player is "Player 1". Not shown.
controls-peripheral-for = Peripherie für { $player }
# Context: Controls tab, heading of the How to use card; $device is the peripheral's name. Room: ~40 characters.
controls-howto-title = So nutzt du { $device }
# Context: Controls tab, How to use card: two ways to press an action; $first is a key, $second a controller button. Room: ~40 characters.
controls-howto-or = { $first } oder { $second }
# Context: Controls tab, How to use card: nothing presses this action. Room: ~12 characters.
controls-howto-unbound = Nicht belegt
# Context: Controls tab, conflict card button: the other row takes the captured row's previous control. Room: ~10 characters.
controls-conflict-swap = Tauschen
# Context: Controls tab, conflict card button: the control presses both rows. Room: ~12 characters.
controls-conflict-keep-both = Beide behalten
# Context: Controls tab, conflict card: $control was moved from $other to $row (row names such as "B on port 1"). Room: two lines.
controls-conflict-moved = { $control } drückt jetzt { $row } und nicht mehr { $other }. Die Belegungen beider Zeilen tauschen oder { $control } auf beiden behalten?
# Context: Controls tab, note after choosing Swap; $row and $other are row names such as "B on port 1". Room: one line.
controls-conflict-swapped = { $row } und { $other } haben die Belegungen getauscht.
# Context: Controls tab, note after choosing Keep both; $control is a key or button, $row and $other row names. Room: one line.
controls-conflict-kept = { $control } drückt jetzt sowohl { $row } als auch { $other }.

## Global Audio page: output rows (UX-A9). A row with one possible choice is shown as plain text.

# Context: Audio settings page, small heading above the driver, device and latency rows. Room: ~16 characters.
settings-audio-output-heading = Ausgabe
# Context: Audio settings page, caption of the audio driver choice (for example PulseAudio or WASAPI). Room: ~16 characters.
settings-audio-driver = Treiber
# Context: Audio settings page, driver choice that lets SDL pick; $driver is the driver SDL runs now, such as "pipewire". Room: ~28 characters.
settings-audio-driver-automatic = Automatisch ({ $driver })
# Context: Audio settings page, caption of the output device choice (speakers, headphones). Room: ~16 characters.
settings-audio-device = Ausgabegerät
# Context: Audio settings page, device choice that follows the operating system's default output. Room: ~24 characters.
settings-audio-device-default = Systemstandard
# Context: Audio settings page, the chosen device when it is not connected; $device is the device's name as the system reports it. Room: ~40 characters.
settings-audio-device-missing = { $device } (nicht verbunden)
# Context: Audio settings page, caption of the output buffer length choice. Room: ~16 characters.
settings-audio-latency = Latenz
# Context: Audio settings page, latency choice that keeps the driver's own buffer size. Room: ~16 characters.
settings-audio-latency-automatic = Automatisch
# Context: Audio settings page, one latency choice; $ms is a number of milliseconds. Room: ~10 characters.
settings-audio-latency-ms = { $ms } ms
# Context: Audio settings page, help line under the rows; $frames is the open device's buffer in sample frames. Room: one short line.
settings-audio-buffer = Der Gerätepuffer fasst { $frames } Sample-Frames.
# Context: Audio settings page, help line under the output rows. Room: one line.
settings-audio-output-help = Änderungen gelten sofort. Ein laufendes Spiel spielt weiter. Geringere Latenz reagiert schneller, kann aber knistern.

## Global Video page (UX-A9).

# Context: Video settings page, caption above the read-only renderer description. Room: ~16 characters.
settings-video-renderer-label = Renderer
# Context: Video settings page, renderer description while a shader preset draws the picture. Room: ~40 characters.
settings-video-renderer-gl = OpenGL (ein Shader-Preset ist aktiv)
# Context: Video settings page, renderer description without a shader preset; $renderer is SDL's renderer name, such as "metal" or "opengl". Room: ~56 characters.
settings-video-renderer-sdl = SDL ({ $renderer }); OpenGL, solange ein Shader-Preset aktiv ist
# Context: Video settings page, renderer description after a shader preset was turned off because OpenGL failed; $renderer is SDL's renderer name; $preset is the preset's name. Room: ~64 characters.
settings-video-renderer-fallback = SDL ({ $renderer }); OpenGL ist nicht verfügbar, daher ist { $preset } aus
# Context: Video settings page, help line under the renderer. Room: one line.
settings-video-renderer-help = TopEmu wählt den Renderer: OpenGL, solange ein Shader-Preset aktiv ist, sonst SDL.
# Context: Video settings page, toggle that locks the picture to the display's refresh. Room: ~16 characters.
settings-video-vsync = VSync
# Context: Video settings page, help line under the VSync toggle. Room: one line.
settings-video-vsync-help = Koppelt das Bild an die Bildwiederholrate des Displays, um Tearing zu vermeiden. Gilt sofort.
# Context: Video settings page, note under VSync while compare mode paces the picture with a timer instead. Room: one line.
settings-video-vsync-timer = Ein Timer taktet das Bild, solange ein Vergleich aktiv ist.
# Context: Video settings page, note under VSync when the display driver refused it. Room: one line.
settings-video-vsync-unsupported = Dieser Anzeigetreiber hat VSync nicht angenommen, daher taktet ein Timer das Bild.
# Context: Video settings page, heading of the custom shader preset section. Room: ~32 characters.
settings-video-shader-file = Eigenes Shader-Preset
# Context: Video settings page, shown in place of the path when the custom shader preset has no file. Room: ~32 characters.
settings-video-shader-file-none = Keine Datei gewählt
# Context: Video settings page, button that opens the file dialog for the custom shader preset. Room: ~20 characters.
settings-video-shader-file-choose = Datei wählen…
# Context: Video settings page, button that forgets the custom shader preset's file. Room: ~12 characters.
settings-video-shader-file-clear = Entfernen
# Context: Video settings page, help line under the custom shader preset. Room: two lines.
settings-video-shader-file-help = Eine .slangp-Datei. Wähle auf der Videoseite eines Systems als Shader „Eigenes Preset“, um sie zu nutzen. Wähle die Datei erneut, um sie neu zu laden.
# Context: Notice and status bar text when a game's shader is Custom preset and no file was chosen. Room: two sentences.
settings-video-shader-file-missing = Das eigene Shader-Preset hat keine Datei. Wähle eine auf der Videoseite der Einstellungen. Das Bild wird schlicht gezeichnet.

## Library page: the living room's preferences (UX-D5, ADR-0024 §10).

# Context: Heading of the Library page section about the living room, the full-screen interface for a TV and a controller. Room: ~24 characters.
settings-living-room-title = Wohnzimmer
# Context: Library page toggle: open the living room instead of the desktop when TopEmu starts. Room: ~32 characters.
settings-living-room-start = Im Wohnzimmer starten
# Context: Help under "Start in living room". Room: ~160 characters.
settings-living-room-start-help = TopEmu öffnet sich im Vollbild im Wohnzimmer. Sein Home-Menü (Start-Taste) wechselt zum Desktop.
# Context: Library page toggle: play short generated sounds when moving, selecting and going back in the living room. Room: ~32 characters.
settings-living-room-sounds = Navigationstöne
# Context: Help under "Navigation sounds". Room: ~160 characters.
settings-living-room-sounds-help = Kurze Töne beim Bewegen, Auswählen, Zurückgehen und Erreichen eines Endes, in der Hauptlautstärke.

## Per-system tabs (General, Video, Audio). Added in UX-A5.

# Context: Settings, per-system tab: fold header over purist and developer options (console board, firmware, DAC profile, per-channel mutes). Closed by default in both Player and Developer views. Room: ~28 characters.
settings-show-advanced = Erweiterte Optionen zeigen

## Option rows (UX-B3). Labels and choices live in options.ftl.

# Context: Settings, quiet line under an option without help of its own: when a change takes effect. $timing is next-start, video-output or immediately. Room: one line.
settings-option-timing = { $timing ->
        [next-start] Gilt beim nächsten Start.
        [video-output] Aktualisiert die Videoausgabe.
       *[immediately] Gilt sofort.
    }
# Context: Settings, quiet line under an option: $description says what it does (already translated, ends with a full stop), then when a change takes effect. $timing is next-start, video-output or immediately. Room: two lines.
settings-option-help = { $timing ->
        [next-start] { $description } Gilt beim nächsten Start.
        [video-output] { $description } Aktualisiert die Videoausgabe.
       *[immediately] { $description } Gilt sofort.
    }
# Context: Settings, a game's option line when the game overrides it: $help is the line above, $value the global choice it replaces. Room: two lines.
settings-option-help-global = { $help } Global: { $value }.
# Context: Settings, note under an option whose saved value this build does not offer; $saved is the saved key as stored, $used the choice used instead. Room: one line.
settings-saved-value-unavailable-used = Der gespeicherte Wert „{ $saved }“ ist nicht verfügbar, daher wird { $used } verwendet.
# Context: Settings, note under an option whose saved value this build does not offer and nothing replaces; $saved is the saved key as stored. Room: one line.
settings-saved-value-unavailable = Der gespeicherte Wert „{ $saved }“ ist nicht verfügbar.
# Context: Settings, an option's menu or switch when none of its choices is current. Room: ~16 characters.
settings-value-unavailable = Nicht verfügbar
# Context: Settings, controller menu: heading over devices that need an adapter or are for homebrew. Room: ~24 characters.
settings-value-adapters = Homebrew / Adapter

## A game's Cartridge section and the Audio tab's Enhancements (UX-B3).

# Context: Game settings, Cartridge section: label of the board menu. $kind is neogeo (an arcade board variant), a2600 (a bank-switching scheme) or cartridge. Room: ~20 characters.
settings-cartridge-board-heading = { $kind ->
        [neogeo] Platine
        [a2600] Modulschema
        [a5200] Modultyp
       *[cartridge] Modulplatine
    }
# Context: Game settings, Cartridge section: label of the menu that chooses which console a cartridge is for. Room: ~20 characters.
settings-cartridge-system = Modulsystem
# Context: Audio tab, heading over enhancement options such as Enhanced PSG. Room: ~20 characters.
settings-enhancements-heading = Verbesserungen
# Context: Audio tab, a game's Enhanced PSG check box: the global choice overrides it; $state is on or off. Room: ~28 characters.
settings-enhanced-psg-global-override = { $state ->
        [on] Globale Vorgabe: An
       *[off] Globale Vorgabe: Aus
    }
# Context: Audio tab, what the running game uses for Enhanced PSG; $state is on or off. Room: ~28 characters.
settings-enhanced-psg-running = { $state ->
        [on] Laufendes Spiel: An
       *[off] Laufendes Spiel: Aus
    }
# Context: Audio tab, global Enhanced PSG menu: each game keeps its own choice. Room: ~24 characters.
settings-enhanced-psg-choice-game = Spieleinstellung verwenden
# Context: Audio tab, global Enhanced PSG menu: on for every game, whatever each one saved. Room: ~24 characters.
settings-enhanced-psg-choice-on = An für alle Spiele
# Context: Audio tab, global Enhanced PSG menu: off for every game, whatever each one saved. Room: ~24 characters.
settings-enhanced-psg-choice-off = Aus für alle Spiele
# Context: Audio tab, help under Enhanced PSG. "Enhanced PSG" is a feature name. Room: two lines.
settings-enhanced-psg-help = Gibt zwei Tonkanälen Synthesizer-Stimmen und ein kurzes Echo. Dieser Klang ist nicht hardwaregetreu. Gilt beim nächsten Spielstart.

## BIOS rows (UX-B3). Rows not listed here keep their English names.

# Context: BIOS settings, quiet line under the heading. Room: one line.
settings-bios-applies = Änderungen gelten beim nächsten Start.
# Context: BIOS settings row and launch-failure text: the Mega Drive TMSS boot ROM file. Room: ~32 characters.
settings-bios-slot-tmss = TMSS-Boot-ROM des Mega Drive
# Context: BIOS settings row and launch-failure text: the 32X 68000 BIOS file. Room: ~32 characters.
settings-bios-slot-32x-68000 = 32X 68000-BIOS
# Context: BIOS settings row and launch-failure text: the 32X master SH-2 BIOS file. Room: ~32 characters.
settings-bios-slot-32x-master = 32X Master-SH-2
# Context: BIOS settings row and launch-failure text: the 32X slave SH-2 BIOS file. Room: ~32 characters.
settings-bios-slot-32x-slave = 32X Slave-SH-2
# Context: BIOS settings row and launch-failure text: the Mega CD BIOS for USA consoles. Room: ~32 characters.
settings-bios-slot-mega-cd-usa = BIOS des Mega CD · USA
# Context: BIOS settings row and launch-failure text: the Mega CD BIOS for European consoles. Room: ~32 characters.
settings-bios-slot-mega-cd-europe = BIOS des Mega CD · Europa
# Context: BIOS settings row and launch-failure text: the Mega CD BIOS for Japanese consoles. Room: ~32 characters.
settings-bios-slot-mega-cd-japan = BIOS des Mega CD · Japan
# Context: BIOS settings row and launch-failure text: Virtua Racing's SVP internal ROM file. Room: ~32 characters.
settings-bios-slot-svp = Internes SVP-ROM

## Window, page list and footer. Migrated in UX-B2.

# Context: Settings window, game scope: button at the heading's right that opens the system's emulator-wide settings. $system is a system name (not translated). Room: ~32 characters.
settings-edit-system-defaults = Standardwerte für { $system } bearbeiten…
# Context: Settings window, shown when there is nothing to configure. Room: one line.
settings-none = Keine Einstellungen verfügbar.
# Context: Settings window, help under "No settings available." The core is the emulation engine. Room: one line.
settings-none-help = Einstellungen erscheinen, wenn der Kern Optionen anbietet.
# Context: Settings page list (left rail, ~196 pt wide, may truncate) and page heading: the library page. Room: ~18 characters.
settings-page-library = Bibliothek
# Context: Settings page list and page heading: where TopEmu keeps its files. Room: ~18 characters.
settings-page-folders = Ordner
# Context: Settings page list and page heading: keyboard shortcuts. Room: ~18 characters.
settings-page-hotkeys = Tastenkürzel
# Context: Settings page list and page heading: sound for every system. Room: ~18 characters.
settings-page-audio = Audio
# Context: Settings page list and page heading: picture for every system. Room: ~18 characters.
settings-page-video = Video
# Context: Settings page list: the RetroAchievements service's page. A service name: keep it unless the service uses another name in this language. Room: ~18 characters.
settings-page-achievements = RetroAchievements
# Context: Settings, per-system page: accessible name of the General, Controls, Video and Audio tab row. $system is a system name (not translated). Read by screen readers only.
settings-system-tabs = Einstellungen für { $system }
# Context: Settings, a page or tab with no option to show. Room: one line.
settings-page-empty = Auf dieser Seite gibt es keine Einstellungen.
# Context: Settings, game scope: the game has no setting of its own yet. Room: one line.
settings-game-uses-global = Dieses Spiel nutzt die globalen Einstellungen.
# Context: Settings, General tab: heading over the console options (board, region, firmware). Room: ~20 characters.
settings-console-heading = Konsole
# Context: Settings, note above options that integrity mode locks (a mode for verified play, such as speedruns). Room: two lines.
settings-integrity-note = Der Integritätsmodus ist an, daher sind Einstellungen gesperrt, die ändern, wie die Maschine emuliert wird.
# Context: Settings, under a locked option. Room: one line.
settings-locked = Durch den Integritätsmodus gesperrt.
# Context: Settings, accessible description of a locked option. Read by screen readers only.
settings-locked-why = Durch den Integritätsmodus gesperrt, der keine Änderung an der Emulation der Maschine zulässt.
# Context: Settings, under an option whose menu has no choice. Room: one line.
settings-no-choices = Keine Auswahl verfügbar.
# Context: Settings, under an option whose menu has a single choice. Room: one line.
settings-one-choice = Nur eine Auswahl verfügbar.
# Context: Settings, game scope: check box beside an option that follows the global setting. Room: ~12 characters.
settings-use-global = Global verwenden
# Context: Settings, accessible name of "Use global"; $option is the option's (translated) name. Read by screen readers only.
settings-use-global-for = Globalen Wert für { $option } verwenden
# Context: Settings footer, label before the View picker (Player or Developer). Room: ~10 characters.
settings-view-label = Ansicht
# Context: Settings footer, View picker: the Player view, for playing games. Room: ~14 characters.
settings-view-player = Spieler
# Context: Settings footer, View picker: the Developer view, with debugging tools. Room: ~14 characters.
settings-view-developer = Entwickler
# Context: Settings footer, accessible description of the View picker. Read by screen readers only.
settings-view-help = Entwickler ergänzt den Debugger, Einzelbildschritte und die Entwicklerwerkzeuge.

## Folders page.

# Context: Folders page, the top folder that holds TopEmu's files. Room: ~24 characters.
settings-folder-root = Benutzerordner
# Context: Folders page, the folder of configuration files. Room: ~24 characters.
settings-folder-config = Konfiguration
# Context: Folders page, the folder of battery saves. Room: ~24 characters.
settings-folder-saves = Spielstände
# Context: Folders page, the folder of save states. Room: ~24 characters.
settings-folder-states = Speicherstände
# Context: Folders page, the folder of screenshots. Room: ~24 characters.
settings-folder-screenshots = Bildschirmfotos
# Context: Folders page, the folder of diagnostic logs. Room: ~24 characters.
settings-folder-logs = Protokolle
# Context: Folders page, the folder of performance captures. Room: ~24 characters.
settings-folder-performance = Leistung
# Context: Folders page, the folder of BIOS files. BIOS is a hardware term. Room: ~24 characters.
settings-folder-bios = BIOS
# Context: Folders page, the folder of packs: replacement graphics and changes to a game. Room: ~24 characters.
settings-folder-packs = Pakete
# Context: Folders page, the folder the file picker opens for games. Room: ~24 characters.
settings-folder-roms = Standard-ROM-Ordner
# Context: Folders page, button under a folder's path: pick another folder. Room: ~18 characters.
settings-folder-choose = Ordner wählen…
# Context: Folders page, accessible name of "Choose folder…". $folder is the folder's name above. Read by screen readers only.
settings-folder-choose-for = { $folder } wählen
# Context: Folders page, button under a folder's path: go back to the default folder. Room: ~18 characters.
settings-folder-reset = Auf Standard zurücksetzen
# Context: Folders page, accessible name of "Reset to default". $folder is the folder's name above. Read by screen readers only.
settings-folder-reset-for = { $folder } auf Standard zurücksetzen
# Context: Folders page, heading of the diagnostics section. Room: ~20 characters.
settings-diagnostics = Diagnose
# Context: Folders page, Diagnostics: check box that keeps a log file of each game run. Room: ~28 characters.
settings-diagnostic-logs = Diagnoseprotokolle speichern
# Context: Folders page, help under "Save diagnostic logs". ~ stands for the home folder. Room: two lines.
settings-diagnostic-logs-help = Speichert pro Spielsitzung ein Protokoll im Ordner Protokolle. Pfade in deinem Benutzerordner erscheinen als ~. Hänge ein Protokoll an, wenn du ein Problem meldest.
# Context: Folders page, Diagnostics: check box that opens a second window, like a terminal, which lists what the program does. Room: ~28 characters.
settings-console-window = Konsolenfenster öffnen
# Context: Folders page, help under "Open the console window". Room: two lines.
settings-console-window-help = Ein eigenes Fenster listet alles auf, was { -product-name } tut und wie lange es dauert, vom Öffnen an. Damit findest du heraus, was langsam ist oder was fehlgeschlagen ist.

## Hotkeys page.

# Context: Hotkeys page, heading of the rewind and fast-forward controls. Room: ~28 characters.
settings-playback-heading = Zurückspulen und Vorspulen
# Context: Hotkeys page, switch that keeps a rewind history. Room: ~20 characters.
settings-rewind-enable = Zurückspulen aktivieren
# Context: Hotkeys page, slider of the rewind history length in seconds. Room: ~16 characters.
settings-rewind-length = Zurückspuldauer
# Context: Hotkeys page, choice of the most memory that the rewind history may take. Also named inside the messages below. Room: ~16 characters.
settings-rewind-memory = Zurückspulspeicher
# Context: Hotkeys page, a value of "Rewind memory". $size is a number of MiB. Room: ~8 characters.
settings-rewind-memory-mib = { $size } MiB
# Context: Hotkeys page, a value of "Rewind memory". $size is a number of GiB. Room: ~8 characters.
settings-rewind-memory-gib = { $size } GiB
# Context: Hotkeys page, help under "Rewind memory". Room: two lines.
settings-rewind-memory-help = So viel Speicher darf das Zurückspulen höchstens belegen. Spiele mit viel Speicher brauchen mehr, um die volle Dauer zu behalten.
# Context: Hotkeys page, about the running game. $seconds is the history length, $used and $limit are memory sizes in MiB. Room: one line.
settings-rewind-full = Zurückspulen behält { $seconds ->
        [one] die letzte Sekunde
       *[other] die letzten { $seconds } Sekunden
    } dieses Spiels ({ $used } von { $limit } MiB).
# Context: Hotkeys page, warning about the running game: the memory holds $kept of the $seconds that were asked for. Room: two lines.
settings-rewind-short = Zurückspulen behält nur die letzten { $kept } von { $seconds } Sekunden dieses Spiels. Für mehr „{ settings-rewind-memory }“ erhöhen.
# Context: Hotkeys page, the same warning when "Rewind memory" already has its largest value. Room: two lines.
settings-rewind-short-largest = Zurückspulen behält nur die letzten { $kept } von { $seconds } Sekunden dieses Spiels: Die Speichergrenze ist erreicht.
# Context: Hotkeys page, about the running game, when its console starts without rewind. Room: two lines.
settings-rewind-off-by-default = Zurückspulen ist für diese Konsole aus, bis du es einschaltest: Es kann das Spiel verlangsamen.
# Context: Hotkeys page, warning about the running game: the memory does not hold one second. Room: two lines.
settings-rewind-stopped-memory = Zurückspulen wurde beendet: Dieses Spiel braucht mehr Speicher, als „{ settings-rewind-memory }“ erlaubt. Zum erneuten Versuch den Wert erhöhen.
# Context: Hotkeys page, the same warning when "Rewind memory" already has its largest value. Room: two lines.
settings-rewind-stopped-memory-largest = Zurückspulen wurde beendet: Dieses Spiel braucht mehr Speicher, als Zurückspulen nutzen kann.
# Context: Hotkeys page, warning about the running game: keeping the history took too much time. Room: two lines.
settings-rewind-stopped-time = Zurückspulen wurde beendet: Es hat dieses Spiel verlangsamt. Zum erneuten Versuch eine Einstellung zum Zurückspulen ändern.
# Context: Hotkeys page, under the rewind slider while integrity mode is on. Room: one line.
settings-rewind-locked = Zurückspulen ist durch den Integritätsmodus gesperrt.
# Context: Hotkeys page, menu of the fast-forward speed cap. Room: ~20 characters.
settings-fast-forward-speed = Tempo beim Vorspulen
# Context: Hotkeys page, fast-forward speed choice with no cap. Room: ~12 characters.
settings-fast-forward-unlimited = Unbegrenzt
# Context: Hotkeys page, help above the shortcut rows. Room: two lines.
settings-hotkeys-help = Tastenkürzel wirken auf das laufende Spiel und sind für alle Spiele gleich. Wähle eine Zeile und drücke dann das neue Kürzel.
# Context: Hotkeys page, the action name used in the notes below when a row has none. Room: ~16 characters.
settings-hotkey-fallback = Das Tastenkürzel
# Context: Hotkeys page, note after Escape during a shortcut capture. $action is the hotkey's name. Room: one line.
settings-hotkey-cancelled = Abgebrochen. { $action } bleibt unverändert.
# Context: Hotkeys page, note when Tab is pressed during a shortcut capture. $action is the hotkey's name. Room: one line.
settings-hotkey-tab-refused = Tab wechselt zwischen Bedienelementen und kann daher kein Tastenkürzel sein. { $action } bleibt unverändert.

## Audio page: master volume.

# Context: Audio page, heading of the volume for every system. Room: ~20 characters.
settings-master-volume = Gesamtlautstärke
# Context: Audio page, accessible name of the master volume slider. Room: ~12 characters.
settings-master-volume-slider = Lautstärke
# Context: Audio page, switch that silences every game. Room: ~10 characters.
settings-master-mute = Stumm
# Context: Audio page, help under the master volume. Room: two lines.
settings-master-volume-help = 100 % nutzt den Standardpegel jedes Systems. Laute Spitzen werden abgemildert, um Verzerrungen zu verringern.
# Context: Controls page, label of the solar sensor slider of a game. Room: ~20 characters.
settings-solar-light-slider = Sonnenlicht
# Context: Controls page, help under the solar sensor slider. Room: two lines.
settings-solar-light-help = Licht am Solarsensor des laufenden Spiels, von dunkel bis volle Sonne.

## Controls tab: help, reset and the How to use card's notes.

# Context: Controls tab, game scope: help above the rows. Room: two lines.
settings-controls-help-game = Dieses Spiel nutzt die globale Steuerung, außer wo eine Zeile etwas anderes angibt. Wähle eine Zeile und drücke dann ihre Taste oder Controller-Taste.
# Context: Controls tab: help above the rows. Room: two lines.
settings-controls-help = Wähle eine Zeile und drücke dann ihre Taste oder Controller-Taste. Änderungen gelten sofort.
# Context: Controls tab, game scope: button that drops the game's own controls. Room: ~28 characters.
settings-controls-reset-game = Dieses Spiel auf global zurücksetzen
# Context: How to use card for the Sega Mouse. Ctrl+Shift+M is a shortcut. Room: two lines.
settings-howto-sega-mouse = Strg+Umschalt+M fängt die Maus ein oder gibt sie frei. Spiele mit der linken und rechten Taste.
# Context: How to use card for the Mega Mouse. Ctrl+Shift+M is a shortcut; Start is a pad button. Room: two lines.
settings-howto-mega-mouse = Strg+Umschalt+M fängt die Maus ein oder gibt sie frei. Nutze die linke, rechte und mittlere Taste; Eingabe drückt Start, wenn kein Pad diese Taste nutzt.
# Context: How to use card for keyboards. "Keyboard → Type in the game" is a menu path; Ctrl+Alt+Esc a shortcut. Room: two lines.
settings-howto-keyboard = Tastatur → Im Spiel tippen sendet gebundene Tasten ans Spiel. Strg+Alt+Esc gibt sie frei. Freie App-Kürzel bleiben aktiv.
# Context: How to use card for light guns. Room: one line.
settings-howto-gun-aim = Ziele mit der Maus.
# Context: How to use card for the Menacer light gun. A, B, C and Start are gun buttons. Room: two lines.
settings-howto-menacer = Linksklick = Abzug/A; Rechtsklick = A; Mittelklick = B; Eingabe = Start; C = C.
# Context: How to use card for the Justifier light gun. Start is a gun button. Room: one line.
settings-howto-justifier = Linksklick = Abzug; Eingabe oder Rechtsklick = Start.
# Context: How to use card, the reload shortcut when no key is bound to it. Room: ~10 characters.
settings-howto-unbound = Nicht belegt
# Context: How to use card for the Justifier. $key is the reload shortcut or "Unbound"; "Justifier reload" is a Hotkeys row. Room: two lines.
settings-howto-justifier-reload = Nachladen: { $key } (Abzug + außerhalb des Bildes). Belege „Justifier nachladen“ unter Tastenkürzel neu.
# Context: How to use card for light guns. Start and C are gun buttons; Menacer is a product name. Room: one line.
settings-howto-gun-fixed = Die Maustasten sind fest. Start auf der Tastatur und C am Menacer weichen den Tastenkürzeln.
# Context: How to use card for two Justifiers. Room: two lines.
settings-howto-justifiers = Die Maus steuert Pistole 1. Pistole 2 bleibt außerhalb des Bildes, bis eine zweite Eingabe unterstützt wird.
# Context: How to use card for the Light Phaser. Room: one line.
settings-howto-phaser = Ziele mit Maus oder Touch. Klicke oder tippe, um abzudrücken.
# Context: How to use card for the Sports Pad. Room: one line.
settings-howto-sports-pad = Bewege die Maus über das Spiel. Spiele mit der linken und rechten Taste.
# Context: How to use card for the paddle controller. Room: one line.
settings-howto-paddle = Fahre über das Bild, um das Paddle zu drehen. Klicke oder tippe zum Feuern.

## A game's Cartridge section.

# Context: Game settings, heading of the Cartridge section. Room: ~20 characters.
settings-cartridge-heading = Modul
# Context: Cartridge section, Neo Geo games: help above the board menu. MVS MV-1 and AES are hardware names. Room: two lines.
settings-cartridge-help-neogeo = Automatisch nutzt das MVS MV-1 World-BIOS (oder AES für reine AES-Sets). Nicht verfügbare Platinenvarianten erklären, warum sie noch nicht starten können.
# Context: Cartridge section, Atari 2600 games: help above the bank-switching scheme menu. Room: two lines.
settings-cartridge-help-a2600 = Automatisch liest das Schema aus dem Modulkatalog, dann aus dem Dateinamen und dem Abbild selbst. Wähle ein Schema, wenn das Spiel nicht startet oder sein Bild fehlerhaft ist.
# Context: Cartridge section: the board menu choice that detects the board. Room: ~36 characters.
settings-cartridge-auto = Automatisch
# Context: Cartridge section, Atari 7800 games: help above the board and sound chip menus. POKEY is a chip name. Room: two lines.
settings-cartridge-help-a7800 = Automatisch liest die Platine aus dem Header der Datei oder der Modul-Datenbank. Wähle eine Platine, wenn beides sie nicht beschreibt. Soundchip legt fest, welchen POKEY das Modul trägt.
# Context: Cartridge section, Master System family games: help above the board menu. Room: one line.
settings-cartridge-help-sms = Wähle eine Modulplatine, wenn du weißt, welche das Spiel nutzt.
# Context: Cartridge section: help above the board menu. Room: two lines.
settings-cartridge-help = Automatisch liest die Platine aus dem Header des Moduls. Wähle eine Platine, wenn der Header sie nicht beschreibt: Das Spiel wird abgelehnt oder seine Spielstände bleiben nicht erhalten.
# Context: Cartridge section, MD+ music packs. $device is a flash cartridge's product name (not translated). Room: ~40 characters.
settings-mdplus-title = MD+-Musik ({ $device })
# Context: Cartridge section, MD+ music: button that picks a music pack. Room: ~18 characters.
settings-mdplus-choose = Paket wählen…
# Context: Cartridge section, MD+ music: button that turns MD+ music off. Room: ~22 characters.
settings-mdplus-off = MD+-Musik ausschalten
# Context: Cartridge section, MD+ music: ask again at the next start. Room: ~18 characters.
settings-mdplus-ask = Nächstes Mal fragen
# Context: Cartridge section, MD+ music: label before the MegaSD firmware versions. MegaSD is a product name. Room: ~20 characters.
settings-mdplus-firmware = MegaSD-Firmware
# Context: Cartridge section, accessible name of one firmware version button. $version is such as 1.04. Read by screen readers only.
settings-mdplus-firmware-version = MegaSD-Firmware { $version }
# Context: Cartridge section, XBAND: the modem cartridge's name. $modem is data. Room: one line.
settings-xband-modem = Modem: { $modem }
# Context: Cartridge section, XBAND: the game in the modem's pass-through slot. $game is a game title. Room: one line.
settings-xband-inserted = Eingestecktes Spiel: { $game }
# Context: Cartridge section, XBAND: button that picks another game for the modem. Room: ~18 characters.
settings-xband-change-game = Spiel wechseln…
# Context: Cartridge section, 32X CD games: button that goes back to the plain cartridge slot. Room: ~32 characters.
settings-cartridge-standard-slot = Normalen Modulschacht nutzen
# Context: Cartridge section, 32X CD games: button that uses a Mega EverDrive PRO. A product name. Room: ~32 characters.
settings-cartridge-everdrive-pro = Mega EverDrive PRO nutzen
# Context: Cartridge section, the paged RAM cartridge's name. 16MB-PCB-CD32X is a board name. Room: ~32 characters.
settings-pcb-title = 16MB-PCB-CD32X (nur im Emulator)
# Context: Cartridge section, help under the paged RAM cartridge. Room: one line.
settings-pcb-help = Nicht bootfähiges 16-MiB-RAM-Modul für Homebrew-Boot-Stacks.
# Context: Cartridge section, paged RAM cartridge menu: none inserted. Room: ~16 characters.
settings-pcb-none = Kein Modul
# Context: Cartridge section, paged RAM cartridge menu: one of nine battery files. $number is 1 to 9. Room: ~12 characters.
settings-pcb-battery = Batterie { $number }
# Context: Cartridge section, check box that keeps the battery file read-only. Room: ~16 characters.
settings-pcb-write-protect = Schreibschutz
# Context: Cartridge section, the chosen battery file exists. Room: ~20 characters.
settings-pcb-ready = Batterie bereit
# Context: Cartridge section, the chosen battery file does not exist yet. Room: ~24 characters.
settings-pcb-empty = Leer – startet gelöscht
# Context: Cartridge section, menu that erases the battery file. Room: ~20 characters.
settings-pcb-clear = Batteriedatei löschen…
# Context: Cartridge section, warning inside "Clear battery file…". $number is 1 to 9. Room: one line.
settings-pcb-clear-shared = Batterie { $number } wird von allen Spielen geteilt, die sie nutzen.
# Context: Cartridge section, confirm button inside "Clear battery file…". $number is 1 to 9. Room: ~28 characters.
settings-pcb-clear-confirm = Alle Daten in Batterie { $number } löschen
# Context: Cartridge section, button that creates the battery file. Room: ~20 characters.
settings-pcb-create = Batteriedatei anlegen
# Context: Cartridge section, note at its bottom. Room: one line.
settings-pcb-applies = Modul und Schreibschutz gelten beim nächsten Start.
# Context: Cartridge section, accessible name of the board menu itself (its visible label is the heading beside it). Read by screen readers only.
settings-cartridge-board = Modulplatine

## RetroAchievements page. RetroAchievements, Hardcore, Softcore and Rich Presence are the service's names.

# Context: RetroAchievements page, intro under the heading. Room: one line.
settings-ra-intro = Verfolge Erfolge, Bestenlisten und Rich Presence in unterstützten Spielen.
# Context: RetroAchievements page, main switch. Room: ~28 characters.
settings-ra-enable = RetroAchievements aktivieren
# Context: RetroAchievements page, heading of the sign-in card. Room: ~16 characters.
settings-ra-sign-in-heading = Anmelden
# Context: RetroAchievements sign-in card, label of the user name field. Room: ~16 characters.
settings-ra-username = Benutzername
# Context: RetroAchievements sign-in card, placeholder in the empty user name field. Room: ~28 characters.
settings-ra-username-hint = RetroAchievements-Benutzername
# Context: RetroAchievements sign-in card, label of the password field. Room: ~16 characters.
settings-ra-password = Passwort
# Context: RetroAchievements sign-in card, placeholder in the empty password field. Room: ~28 characters.
settings-ra-password-hint = Passwort (nie gespeichert)
# Context: RetroAchievements sign-in card, primary button. Room: ~14 characters.
settings-ra-sign-in = Anmelden
# Context: RetroAchievements sign-in card, the button while signing in. Room: ~14 characters.
settings-ra-connecting = Verbinde…
# Context: RetroAchievements sign-in card, help under the button. Room: one line.
settings-ra-password-help = Dein Passwort wird sofort nach der Anmeldung gelöscht und nie gespeichert.
# Context: RetroAchievements page, chip beside the user name once signed in. Room: ~12 characters.
settings-ra-signed-in = Angemeldet
# Context: RetroAchievements page, the Hardcore score. $points is a number with thousands separators. Room: ~24 characters.
settings-ra-hardcore-points = Hardcore: { $points } Pkt.
# Context: RetroAchievements page, the Softcore score. $points is a number with thousands separators. Room: ~24 characters.
settings-ra-softcore-points = Softcore: { $points } Pkt.
# Context: RetroAchievements page, button that signs out. Room: ~14 characters.
settings-ra-sign-out = Abmelden
# Context: RetroAchievements page, heading of the mode switches. Room: ~16 characters.
settings-ra-mode = Modus
# Context: RetroAchievements page, switch. Room: ~24 characters.
settings-ra-hardcore = Hardcore-Modus
# Context: RetroAchievements page, help under "Hardcore mode". Room: one line.
settings-ra-hardcore-help = Deaktiviert das Laden von Speicherständen, Zurückspulen, Cheats und Debugger-Funktionen.
# Context: RetroAchievements page, warning while a game runs and Hardcore is off. Room: two lines.
settings-ra-hardcore-running = Den Hardcore-Modus bei laufendem Spiel einzuschalten erfordert einen Kaltstart/Reset.
# Context: RetroAchievements page, note while a game runs and Hardcore is on. Room: two lines.
settings-ra-hardcore-reenable = Den Hardcore-Modus nach dem Ausschalten mitten im Spiel wieder einzuschalten erfordert einen Kaltstart/Reset.
# Context: RetroAchievements page, switch. Room: ~28 characters.
settings-ra-unofficial = Inoffizielle Erfolge
# Context: RetroAchievements page, help under "Unofficial achievements". Room: one line.
settings-ra-unofficial-help = Bezieht inoffizielle Sets für Tests und Entwicklung ein.
# Context: RetroAchievements page, switch. Room: ~24 characters.
settings-ra-encore = Encore-Modus
# Context: RetroAchievements page, help under "Encore mode". Room: one line.
settings-ra-encore-help = Erlaubt bereits freigeschalteten Erfolgen, lokal erneut auszulösen.
# Context: RetroAchievements page, switch. Room: ~24 characters.
settings-ra-spectator = Zuschauermodus
# Context: RetroAchievements page, help under "Spectator mode". Room: one line.
settings-ra-spectator-help = Bewertet Erfolge, ohne Freischaltungen oder Punkte zu senden.
# Context: RetroAchievements page, heading of the on-screen overlay switches. HUD is the heads-up display. Room: ~20 characters.
settings-ra-hud = HUD-Einblendungen
# Context: RetroAchievements page, help under "HUD overlays". Room: one line.
settings-ra-hud-help = Einblendungen werden automatisch verborgen, während die Oberfläche für eine Aufnahme verborgen ist.
# Context: RetroAchievements page, overlay switch. Room: ~28 characters.
settings-ra-notifications = Freischalt-Hinweise
# Context: RetroAchievements page, overlay switch. Room: ~28 characters.
settings-ra-challenge-indicators = Herausforderungsanzeigen
# Context: RetroAchievements page, overlay switch. Room: ~28 characters.
settings-ra-progress-indicators = Fortschrittsanzeigen
# Context: RetroAchievements page, overlay switch. Room: ~28 characters.
settings-ra-leaderboard-trackers = Bestenlisten-Tracker
# Context: RetroAchievements page, overlay switch: shows what the player is doing on their profile. The service's name. Room: ~28 characters.
settings-ra-rich-presence = Rich Presence

## BIOS folder and rows (UX-B2).

# Context: Folders page and per-system General tab: heading of the BIOS section. BIOS is a hardware term. Room: ~16 characters.
settings-bios-heading = BIOS
# Context: BIOS section, button that picks the BIOS folder. Room: ~14 characters.
settings-bios-browse = Durchsuchen…
# Context: BIOS section, accessible name of "Browse…". Read by screen readers only.
settings-bios-browse-name = BIOS-Ordner wählen
# Context: BIOS section, accessible name of "Reset to default". Read by screen readers only.
settings-bios-reset-name = BIOS-Ordner auf Standard zurücksetzen
# Context: BIOS section, button that looks for BIOS files again. Room: ~12 characters.
settings-bios-rescan = Neu suchen
# Context: BIOS section, accessible name of "Rescan". Read by screen readers only.
settings-bios-rescan-name = BIOS-Dateien neu suchen
# Context: BIOS section, shown while the files of the BIOS folder are looked up, before their number is known. Room: one line.
settings-bios-checking = BIOS-Dateien werden geprüft…
# Context: BIOS section, shown while the files of the BIOS folder are read. $done of $total files are read. Room: one line.
settings-bios-checking-count = BIOS-Dateien werden geprüft: { $done } von { $total }
# Context: BIOS section, while the files are read. $count files are in a cloud folder (such as iCloud Drive) and not on this computer, so they must be downloaded. $names lists up to three of them. Room: two lines.
settings-bios-cloud =
    { $count ->
        [one] { $count } Datei ist nur in der Cloud und wird zuletzt gelesen: { $names }
       *[other] { $count } Dateien sind nur in der Cloud und werden zuletzt gelesen: { $names }
    }
# Context: BIOS row, in place of the status of a chosen file that is in a cloud folder and not on this computer yet. $file is its name. Room: ~60 characters.
settings-bios-row-cloud = { $file } · Nur in der Cloud. Wird zuletzt gelesen.
# Context: BIOS row, in place of the status until the files of the folder are read. Room: ~30 characters.
settings-bios-row-checking = Wird geprüft…
# Context: BIOS row, in place of the status when the check stopped before the file was read. Room: ~30 characters.
settings-bios-row-unchecked = Nicht geprüft
# Context: BIOS section, in place of the progress when the check of the BIOS files stopped. "Rescan" is settings-bios-rescan. Room: two lines.
settings-bios-check-failed = Die Prüfung der BIOS-Dateien wurde nicht abgeschlossen. Wähle „{ settings-bios-rescan }“, um es erneut zu versuchen.
# Context: BIOS row button: take the file from the BIOS folder again. Room: ~14 characters; two buttons share 180 pt.
settings-bios-use-folder = Ordner nutzen
# Context: BIOS row, accessible name of "Use folder". $slot is the row's name, such as Mega Drive TMSS boot ROM. Read by screen readers only.
settings-bios-use-folder-for = BIOS-Ordner für { $slot } nutzen
# Context: BIOS row button: pick the file by hand. Room: ~14 characters; two buttons share 180 pt.
settings-bios-choose-file = Datei wählen…
# Context: BIOS row, accessible name of "Choose file…". $slot is the row's name. Read by screen readers only.
settings-bios-choose-file-for = Datei für { $slot } wählen
# Context: BIOS row, menu of files that match the slot's size. Room: ~24 characters.
settings-bios-candidate = Kandidat wählen…
# Context: BIOS row, accessible name of the candidate menu. $slot is the row's name. Read by screen readers only.
settings-bios-candidate-for = BIOS-Kandidat für { $slot } wählen
# Context: TMSS BIOS row button: boot with the emulator's own open boot ROM. Room: ~16 characters.
settings-bios-builtin = Eingebautes nutzen
# Context: Accessible name of "Use built-in". Read by screen readers only.
settings-bios-builtin-name = Eingebautes offenes Boot-ROM nutzen
# Context: BIOS row button: start the game without a BIOS. Room: ~18 characters.
settings-bios-direct = Direktstart nutzen
# Context: Accessible name of "Use direct boot". $slot is the row's name. Read by screen readers only.
settings-bios-direct-for = Direktstart für { $slot } nutzen

## Library page: folders, game database and pictures (UX-B2).

# Context: Library page, help under the heading. Room: one line.
settings-library-help = Die Bibliothek listet die Module in diesen Ordnern und ihren Unterordnern.
# Context: Library page, when no library folder is set. Room: one line.
settings-library-no-folders = Noch keine Ordner.
# Context: Library page, button beside a folder that removes it from the library (files stay). Room: ~10 characters; the button is 80 pt wide.
settings-library-remove = Entfernen
# Context: Library page, accessible name of "Remove". $path is the folder's path. Read by screen readers only.
settings-library-remove-for = { $path } entfernen
# Context: Library page, button that opens the folder picker. Room: ~16 characters.
settings-library-add-folder = Ordner hinzufügen…
# Context: Library page, button that scans the folders again. Room: ~12 characters.
settings-library-rescan = Neu suchen
# Context: Library page, the Rescan button while a scan runs. Room: ~12 characters.
settings-library-scanning = Suche läuft…
# Context: Library page, accessible name of the Rescan button while a scan runs. Read by screen readers only.
settings-library-rescan-scanning = Neu suchen, Suche läuft
# Context: Library page, check box: look games up in the online games repository. Room: ~28 characters.
settings-library-online-database = Online-Spieldatenbank
# Context: Library page, check box: show the name from the game database for the console's region instead of the file name. Room: ~28 characters.
settings-library-database-names = Namen aus der Datenbank
# Context: Library page, tooltip of Use database names.
settings-library-database-names-help = Zeigt den Namen, den das Spiel in der Region der gewählten Konsole hatte. Aus: der Name der Datei.
# Context: Library page, label of the field where a folder path can be typed. Room: ~28 characters.
settings-library-typed = Oder Pfad eines Ordners eingeben
# Context: Library page, placeholder of the path field: an example path. Room: ~20 characters.
settings-library-typed-hint = /pfad/zu/spielen
# Context: Library page, button that adds the typed path. Room: ~8 characters.
settings-library-typed-add = Hinzufügen
# Context: Library page, accessible name of "Add". Read by screen readers only.
settings-library-typed-add-name = Eingegebenen Ordner hinzufügen
# Context: Library page, check box: download box art and screenshots for the library. Room: ~36 characters.
settings-library-download-pictures = Cover und Screenshots laden
# Context: Library page, label of the picture cache size menu. Room: ~24 characters.
settings-library-cache-limit = Grenze des Bild-Caches
# Context: Library page, button that empties the picture cache. Room: ~10 characters.
settings-library-cache-clear = Leeren
# Context: Library page, accessible name of "Clear". Read by screen readers only.
settings-library-cache-clear-name = Bild-Cache leeren
# Context: Library page, picture cache use. $size is such as 12.50 MiB. Room: one line.
settings-library-cache-used = { $size } belegt
# Context: Library page, picture cache use when the cache is full. $size is such as 512.00 MiB. Room: one line.
settings-library-cache-full = Cache voll · { $size } belegt

## Controls tab: binding rows, captures and the Hotkeys rows (UX-B2).

# Context: Controls tab, column title painted over the binding rows: the pad button. Room: ~10 characters; the column is 60 to 100 pt wide.
controls-column-button = Taste
# Context: Controls tab, column title over the keys. Room: ~14 characters.
controls-column-keyboard = Tastatur
# Context: Controls tab, column title over the controller buttons. Room: ~14 characters.
controls-column-controller = Controller
# Context: Controls tab, game scope: column title over where a row comes from (Global or the game). Room: ~10 characters; the column is 110 pt wide.
controls-column-from = Quelle
# Context: Controls tab, a binding row's accessible name. $action is the pad button (host data), $port the port's name in lower case, such as "port 1". Read by screen readers only.
controls-row-name = { $action } an { $port }
# Context: Controls tab, accessible name of a cap on a device's clickable key panel. $key is the key legend, $port the port's name in lower case. Read by screen readers only.
controls-key-cap = Taste { $key } an { $port }
# Context: Checkbox on the Controls page for a declared keyboard (ADR-0067 H11). Room: ~32 characters.
controls-type-on-start = Beim Spielstart tippen
# Context: Label for the keyboard layout selector on the Controls page (ADR-0067 H12–H13). Room: ~20 characters.
controls-key-layout = Tastaturlayout
# Context: Choice in the keyboard layout selector: physical key position (ADR-0067 H12). Room: ~18 characters.
controls-key-layout-position = Nach Position
# Context: Choice in the keyboard layout selector: character produced by host layout (ADR-0067 H13). Room: ~18 characters.
controls-key-layout-character = Nach Zeichen
# Context: Controls tab, binding row name for holding a button to open the in-play key picker (ADR-0067 §5.3). Room: ~16 characters.
controls-key-picker = Tastenauswahl
# Context: Controls tab and Hotkeys page: no key or button is bound. Room: ~10 characters.
controls-binding-none = Keine
# Context: Controls tab, a binding row's accessible description. $keyboard and $controller are bindings or "None". Read by screen readers only.
controls-row-description = Tastatur: { $keyboard }. Controller: { $controller }.
# Context: Controls tab, added to the description of a button only the 6-button pad has. Read by screen readers only.
controls-row-six-button = Nur am 6-Tasten-Pad.
# Context: Controls tab, game scope: added to the description of a row the game overrides. $global is the global binding. Read by screen readers only.
controls-row-game-own = Eigene Belegung dieses Spiels. Global: { $global }.
# Context: Controls tab, game scope: added to the description of a row that follows the global settings. Read by screen readers only.
controls-row-from-global = Aus den globalen Einstellungen.
# Context: Controls tab, painted across a row while it waits for its control. Room: ~40 characters, truncated.
controls-row-waiting = Drücke eine Taste oder Controller-Taste…
# Context: Controls tab, game scope: source column of a row that follows the global settings. Room: ~10 characters.
controls-source-global = Global
# Context: Controls tab, game scope: accessible description of "Use global". $value is the global binding. Read by screen readers only.
controls-global-value = Global: { $value }.
# Context: Controls tab, note while a row waits for its control. Room: one line.
controls-capture-prompt = Drücke eine Taste oder Controller-Taste. Escape bricht ab, Entf löscht.
# Context: Controls tab, note while the SC-3000 keyboard's Reset row waits. SC Reset is a key's name. Room: one line.
controls-capture-prompt-sc3000 = Drücke eine Taste oder Controller-Taste. Entf belegt SC Reset, Rücktaste löscht, Escape bricht ab.
# Context: Controls tab, after the capture prompt: which row waits. $action is the pad button, $port the port's name in lower case. Room: one line.
controls-capture-binding = Belege { $action } an { $port }.
# Context: Controls tab, note while a row that also takes a stick or a trigger waits. Room: one line.
controls-capture-prompt-analog = Drücke eine Taste oder Controller-Taste, oder bewege einen Stick oder Trigger. Escape bricht ab, Entf löscht.
# Context: Controls tab, painted across a row that also takes a stick or a trigger while it waits. Room: ~48 characters, truncated.
controls-row-waiting-analog = Drücke eine Taste oder bewege einen Stick…
# Context: Controls tab, name of a row for one direction of a stick, a knob or a pedal. $control is its name, $way the direction. Room: ~24 characters.
controls-way-row = { $control }: { $way }
# Context: Controls tab, direction of a stick or the mouse, after its name. Room: ~10 characters.
controls-way-left = links
# Context: Controls tab, direction of a stick or the mouse, after its name. Room: ~10 characters.
controls-way-right = rechts
# Context: Controls tab, direction of a stick or the mouse, after its name. Room: ~10 characters.
controls-way-up = hoch
# Context: Controls tab, direction of a stick or the mouse, after its name. Room: ~10 characters.
controls-way-down = runter
# Context: Controls tab, a lever or slider moved towards its low end, after its name. Room: ~10 characters.
controls-way-lower = niedriger
# Context: Controls tab, a lever or slider moved towards its high end, after its name. Room: ~10 characters.
controls-way-higher = höher
# Context: Controls tab, a knob or wheel turned to the right, after its name. Room: ~16 characters.
controls-way-clockwise = im Uhrzeigersinn
# Context: Controls tab, a knob or wheel turned to the left, after its name. Room: ~18 characters.
controls-way-counterclockwise = gegen den Uhrzeigersinn
# Context: Controls tab, a controller's left stick in one direction. $number is the controller, from 1, $way the direction. Room: ~36 characters.
controls-source-left-stick = Controller { $number }, linker Stick: { $way }
# Context: Controls tab, a controller's right stick in one direction. $number is the controller, from 1, $way the direction. Room: ~36 characters.
controls-source-right-stick = Controller { $number }, rechter Stick: { $way }
# Context: Controls tab, a controller's left analog trigger. $number is the controller, from 1. Room: ~28 characters.
controls-source-left-trigger = Controller { $number }, linker Trigger
# Context: Controls tab, a controller's right analog trigger. $number is the controller, from 1. Room: ~28 characters.
controls-source-right-trigger = Controller { $number }, rechter Trigger
# Context: Controls tab, the mouse moved in one direction. $way is the direction. Room: ~20 characters.
controls-source-mouse = Maus: { $way }
# Context: Controls tab, what drives a control: how bright the game's picture is where the mouse pointer aims. Room: ~28 characters.
controls-source-pointer-light = Licht unter dem Zeiger
# Context: Controls tab, what drives a control: a click with the main mouse button on the game. Room: ~28 characters.
controls-source-pointer-press = Primäre Maustaste
# Context: Controls tab, warning under a row: its key is a hotkey too. $control is the key, $hotkey the action. Room: one line.
controls-also-hotkey = { $control } ist auch das Tastenkürzel für { $hotkey }.
# Context: Controls tab, warning under a row: its key or button is on another row too. $control is the key or button, $row the other row. Room: one line.
controls-also-row = { $control } liegt auch auf { $row }.
# Context: Controls tab, note when the waiting row is no longer on the page. Room: one line.
controls-row-gone = Nichts geändert.
# Context: Controls tab, note after Escape while a row waited. $row is the row's name. Room: one line.
controls-row-cancelled = Abgebrochen. { $row } bleibt unverändert.
# Context: Controls tab, note after Tab while a row waited. $row is the row's name. Room: one line.
controls-row-tab = Tab wechselt zwischen Bedienelementen und lässt sich nicht belegen. { $row } bleibt unverändert.
# Context: Controls tab, note after Delete cleared a row. $row is the row's name. Room: one line.
controls-row-unbound = { $row } ist jetzt nicht belegt.
# Context: Controls tab, note after a row got its control. $control is the key, button or stick, $row the row's name. Room: one line.
controls-row-bound = { $control } liegt jetzt auf { $row }.
# Context: Controls tab, button on the row of a stick, trigger or knob: opens its sensitivity, dead zone and direction. Room: ~10 characters.
controls-adjust = Anpassen
# Context: Controls tab, accessible name of "Adjust". $row is the row's name. Read by screen readers only.
controls-adjust-for = { $row } anpassen
# Context: Controls tab, slider in percent: how strongly a controller vibrates for the device in the port. Room: ~20 characters.
controls-vibration = Vibration
# Context: Controls tab, slider in percent: how strongly a controller vibrates for a unit plugged into the device. $unit is the unit's name. Room: ~32 characters.
controls-vibration-unit = Vibration, { $unit }
# Context: Controls tab, button beside the vibration slider: the player's controller vibrates for a moment. Room: ~12 characters.
controls-vibration-test = Testen
# Context: Controls tab, accessible name of "Test". $row is the name of the slider and its port. Read by screen readers only.
controls-vibration-test-for = { $row } testen
# Context: Controls tab, button that restores a port's default bindings. Room: ~20 characters.
controls-reset = Auf Standard zurücksetzen
# Context: Controls tab, accessible name of "Reset to defaults". $port is the port's name. Read by screen readers only.
controls-reset-for = { $port } auf Standard zurücksetzen
# Context: Controls tab, note after "Reset to defaults". $port is the port's name. Room: one line.
controls-reset-done = { $port } nutzt seine Standardbelegung.
# Context: Hotkeys page, the rewind button's row: name and accessible name. Room: ~24 characters.
controls-rewind-controller = Zurückspulen (Controller)
# Context: Hotkeys page, the rewind button's row while it waits. Room: ~28 characters.
controls-rewind-waiting = Drücke eine Controller-Taste…
# Context: Hotkeys page, accessible description of the rewind button's row. $binding is the button or "None". Read by screen readers only.
controls-binding-is = Belegung ist { $binding }.
# Context: Hotkeys page, note while the rewind button's row waits. Room: one line.
controls-rewind-prompt = Drücke eine Controller-Taste. Escape bricht ab, Entf löscht.
# Context: Hotkeys page, a shortcut row while it waits. Room: ~24 characters.
controls-hotkey-waiting = Drücke das neue Kürzel…
# Context: Hotkeys page, a shortcut row's accessible description. $key is the shortcut. Read by screen readers only.
controls-hotkey-description = Kürzel: { $key }.
# Context: Hotkeys page, a shortcut row's accessible description when it has no shortcut. Read by screen readers only.
controls-hotkey-description-none = Kürzel: keines.
# Context: Hotkeys page, note while a shortcut row waits. $action is the hotkey's name. Room: one line.
controls-hotkey-prompt = Drücke das neue Kürzel für { $action }. Escape bricht ab, Entf löscht.

## Game Boy / Game Boy Color boot ROM roles.

# Context: BIOS settings button on a Game Boy boot ROM row to switch back to the open boot ROM. Room: ~24 characters.
settings-bios-open-gb = Offenes Boot-ROM nutzen
# Context: Accessible name of "Use open boot ROM"; $slot is the BIOS row's name. Read by screen readers only.
settings-bios-open-gb-for = Offenes Boot-ROM für { $slot } nutzen
# Context: BIOS settings row and launch-failure text: early DMG-CPU 0 boot ROM. Room: ~32 characters.
settings-bios-slot-gb-dmg0 = Game Boy (DMG-0) Boot-ROM
# Context: BIOS settings row and launch-failure text: mainline DMG boot ROM. Room: ~32 characters.
settings-bios-slot-gb-dmg = Game Boy (DMG) Boot-ROM
# Context: BIOS settings row and launch-failure text: Game Boy Pocket boot ROM. Room: ~32 characters.
settings-bios-slot-gb-mgb = Game Boy Pocket (MGB) Boot-ROM
# Context: BIOS settings row and launch-failure text: Super Game Boy boot ROM. Room: ~32 characters.
settings-bios-slot-gb-sgb = Super Game Boy (SGB) Boot-ROM
# Context: BIOS settings row and launch-failure text: Super Game Boy 2 boot ROM. Room: ~32 characters.
settings-bios-slot-gb-sgb2 = Super Game Boy 2 (SGB2) Boot-ROM
# Context: BIOS settings row and launch-failure text: Super Game Boy SNES program BIOS. Room: ~40 characters.
settings-bios-slot-snes-sgb-bios = Super Game Boy (SGB) SNES-Programm-BIOS
# Context: BIOS settings row and launch-failure text: Super Game Boy 2 SNES program BIOS. Room: ~40 characters.
settings-bios-slot-snes-sgb2-bios = Super Game Boy 2 (SGB2) SNES-Programm-BIOS
# Context: BIOS settings row and launch-failure text: early CGB-0 boot ROM. Room: ~32 characters.
settings-bios-slot-gb-cgb0 = Game Boy Color (CGB-0) Boot-ROM
# Context: BIOS settings row and launch-failure text: mainline Game Boy Color boot ROM. Room: ~32 characters.
settings-bios-slot-gb-cgb = Game Boy Color (CGB) Boot-ROM
# Context: BIOS settings row and launch-failure text: Game Boy Advance compatibility boot ROM. Room: ~32 characters.
settings-bios-slot-gb-agb = Game Boy Advance (AGB) Boot-ROM

## Audio buffer target (M-NGCD / #1018).

# Context: Audio settings page, caption of the ring buffer target selector. Room: ~20 characters.
settings-audio-buffer-target = Pufferziel
# Context: Audio settings page, default ring buffer target choice; $ms is a number of milliseconds. Room: ~22 characters.
settings-audio-buffer-target-default = { $ms } ms (Standard)
# Context: Audio settings page, status line showing the active target; $ms is a number of milliseconds. Room: ~28 characters.
settings-audio-buffer-target-active = Aktives Ziel: { $ms } ms
# Context: Audio settings page, warning when the audio device buffer forces a larger target. Room: one line.
settings-audio-buffer-target-fallback-device = Das Audiogerät benötigt einen größeren Puffer.
# Context: Audio settings page, warning after repeated underruns raise the active target. Room: one line.
settings-audio-buffer-target-fallback-underruns = Das Ziel wurde nach wiederholten Aussetzern erhöht.
# Context: Audio settings page, help text under the buffer target selector. Room: two lines.
settings-audio-buffer-target-help = Niedrigere Ziele senken die Pufferlatenz. System und Audiogerät fügen eigene Puffer hinzu. Bei Bedarf oder Aussetzern steigt das Ziel automatisch.

## Neo Geo CD Universe BIOS card preparation (#272).

# Context: Neo Geo CD settings page, button label for the opt-in card setup action. Room: ~44 characters.
settings-ngcd-prepare-card = Karte für Universe BIOS auf CDZ vorbereiten
# Context: Neo Geo CD settings page, help text while card preparation is running. Room: one line.
settings-ngcd-prepare-card-busy = Speicherkarte wird vorbereitet…
# Context: Neo Geo CD settings page, help text when disabled because a Neo Geo CD game is running. Room: one line.
settings-ngcd-prepare-card-blocked = Schließe zuerst das laufende Neo Geo CD-Spiel.
# Context: Neo Geo CD settings page, help text under the opt-in card setup button. Room: two lines.
settings-ngcd-prepare-card-help = Startet Universe BIOS im Hintergrund, wählt CDZ und speichert die leere Karte. Vorhandene Daten bleiben erhalten.

## Atari Lynx boot ROM (Settings → BIOS).

# Context: BIOS settings row and launch-failure text: 512-byte stock Atari Lynx boot ROM. Room: ~28 characters.
settings-bios-slot-lynx-boot = Atari Lynx Boot-ROM
# Context: BIOS page: name of the Atari 7800 NTSC BIOS slot. Room: ~40 characters.
settings-bios-slot-a7800-ntsc-bios = Atari 7800 NTSC-BIOS
# Context: BIOS page: name of the Atari 7800 PAL BIOS slot. Room: ~40 characters.
settings-bios-slot-a7800-pal-bios = Atari 7800 PAL-BIOS
# Context: BIOS page: name of the ROM slot of the Atari 7800 High Score Cartridge, a product name. Room: ~40 characters.
settings-bios-slot-a7800-hsc-rom = Atari 7800 High Score Cartridge ROM

## Famicom Disk System BIOS (Settings → BIOS).

# Context: BIOS settings row and launch-failure text: 8,192-byte Famicom Disk System BIOS ROM. Room: ~28 characters.
settings-bios-slot-fds-bios = Famicom Disk System BIOS

## Libretro cores page and hosted core options (E3.8-2).

# Context: Settings page list and page heading: external libretro cores. Room: ~18 characters.
settings-page-libretro = Libretro-Kerne
# Context: Libretro cores page, intro under the heading. Room: one line.
settings-libretro-intro = Externe libretro-Kerne, Kernordner und Dateiendungszuordnungen verwalten.
# Context: Libretro cores page, heading of the core folders section. Room: ~20 characters.
settings-libretro-folders-heading = Kernordner
# Context: Libretro cores page, quiet note showing the built-in default core folder; $path is a filesystem path. Room: one line.
settings-libretro-default-dir = Standardordner: { $path }
# Context: Libretro cores page, shown when no extra core folders have been added. Room: one line.
settings-libretro-no-folders = Keine weiteren Kernordner hinzugefügt.
# Context: Libretro cores page, button beside a core folder that removes it from the search list. Room: ~10 characters.
settings-libretro-remove-folder = Entfernen
# Context: Libretro cores page, accessible name of Remove beside a core folder; $path is the folder path. Read by screen readers only.
settings-libretro-remove-folder-for = { $path } entfernen
# Context: Libretro cores page, button that opens the folder picker to add a cores folder. Room: ~16 characters.
settings-libretro-add-folder = Ordner hinzufügen…
# Context: Libretro cores page, button that rescans core folders for libretro cores. Room: ~12 characters.
settings-libretro-rescan = Neu suchen
# Context: Libretro cores page, Rescan button label and live status note while a scan runs. Room: ~12 characters.
settings-libretro-scanning = Suche läuft…
# Context: Libretro cores page, accessible name of Rescan while scanning. Read by screen readers only.
settings-libretro-rescan-scanning = Neu suchen, Suche läuft
# Context: Libretro cores page, heading of the discovered cores list. Room: ~20 characters.
settings-libretro-cores-heading = Installierte Kerne
# Context: Libretro cores page, empty state when no cores were found. Room: two lines.
settings-libretro-no-cores = Keine libretro-Kerne gefunden. Füge einen Ordner hinzu oder lege Kerne im Standardordner ab und wähle Neu suchen.
# Context: Libretro cores page, small chip on a core card when a matching .info file was loaded. Room: ~8 characters.
settings-libretro-info-badge = Info
# Context: Libretro cores page, small warning chip on a core card when no .info file was found. Room: ~12 characters.
settings-libretro-no-info-badge = Keine .info
# Context: Libretro cores page, line listing supported ROM file extensions; $extensions is a comma-separated list like ".nes, .unf". Room: one line.
settings-libretro-extensions = Endungen: { $extensions }
# Context: Libretro cores page, line summarizing required firmware for a core; $summary is host-provided text. Room: one line.
settings-libretro-firmware = Firmware: { $summary }
# Context: Libretro cores page, button that starts a core without a ROM (when the core supports contentless launch). Room: ~10 characters.
settings-libretro-launch = Starten
# Context: Libretro cores page, accessible name of Launch; $core is the core's display name. Read by screen readers only.
settings-libretro-launch-for = { $core } ohne Spiel starten
# Context: Libretro cores page, button that picks a ROM file to open with this core. Room: ~14 characters.
settings-libretro-open-rom = ROM öffnen…
# Context: Libretro cores page, accessible name of Open ROM…; $core is the core's display name. Read by screen readers only.
settings-libretro-open-rom-for = ROM mit { $core } öffnen
# Context: Libretro cores page, heading of the file extension associations table. Room: ~28 characters.
settings-libretro-assoc-heading = Dateiendungen
# Context: Libretro cores page, help line under Extension associations. Room: one line.
settings-libretro-assoc-help = Standard-libretro-Kern je Dateiendung wählen oder auf Auto / Fragen lassen.
# Context: Libretro cores page, empty state when no extension associations exist. Room: one line.
settings-libretro-no-assoc = Keine Dateiendungen zugeordnet.
# Context: Libretro cores page, dropdown choice meaning no fixed core is pinned for an extension. Room: ~14 characters.
settings-libretro-assoc-auto = Auto / Fragen
# Context: Libretro cores page, accessible name of an extension's core dropdown; $extension is such as ".nes". Read by screen readers only.
settings-libretro-assoc-for = Standard-libretro-Kern für { $extension }-Dateien
# Context: Game settings window for a hosted libretro core: page heading. Room: ~20 characters.
settings-libretro-options-heading = Kernoptionen
# Context: Game settings window for a hosted libretro core: heading for uncategorized options. Room: ~16 characters.
settings-libretro-options-general = Allgemein
# Context: Game settings window for a hosted libretro core: quiet line showing an option's default choice; $value is the choice label. Room: one line.
settings-libretro-option-default = Standard: { $value }
# Context: Game settings window for a hosted libretro core: button that clears a per-game override back to the default. Room: ~10 characters.
settings-libretro-option-reset = Zurücksetzen
# Context: Game settings window for a hosted libretro core: accessible name of Reset; $option is the option's label. Read by screen readers only.
settings-libretro-option-reset-for = { $option } zurücksetzen

# 3DO desktop settings and profile saves.
# Context: 3DO system settings section heading.
tdo-console = 3DO-Konsole
# Context: 3DO system settings help text under the console heading.
tdo-console-help = Das Modell bestimmt Region und Videonorm. Das Laufwerk läuft mit Originalgeschwindigkeit (bis zu 2×).
# Context: 3DO system settings label for the console model selector.
tdo-model = Konsolenmodell
# Context: 3DO system settings help text for the console model selector.
tdo-model-help = Wähle ein Modell oder lass es durch das gewählte System-ROM 1 bestimmen. Standard ist Panasonic FZ-1 USA.
# Context: 3DO system settings choice that detects the console model automatically.
tdo-auto = Automatisch
# Context: 3DO system settings label for the ARM CPU clock multiplier selector.
tdo-clock = ARM-Taktmultiplikator
# Context: 3DO system settings warning under the ARM clock multiplier selector.
tdo-clock-help = Multiplikatoren über 1× ändern das emulierte Timing. Hardcore, Rangliste und Verifizierung stehen dann nicht zur Verfügung.
# Context: 3DO system settings label for choosing where BIOS firmware is loaded from.
tdo-firmware-source = Firmware-Quelle
# Context: 3DO system settings help text for the firmware source selector.
tdo-firmware-source-help = Verwende die in den BIOS-Einstellungen gewählten Dateien oder suche im BIOS-Ordner nach den Originaldateien des Modells. Dateien werden am Inhalt erkannt.
# Context: 3DO firmware source option that uses the files chosen in BIOS settings.
tdo-firmware-configured = BIOS-Einstellungen
# Context: 3DO firmware source option that scans the BIOS folder and identifies files by content.
tdo-firmware-folder = BIOS-Ordner
# Context: 3DO BIOS settings validation error when an unsupported file is chosen; $role is the firmware slot name.
tdo-firmware-invalid = Wähle eine unterstützte Originaldatei für { $role }.
# Context: 3DO BIOS settings status label when a required firmware file has not been provided.
tdo-firmware-missing = Datei fehlt
# Context: 3DO BIOS settings note for firmware only needed by Japanese models.
tdo-firmware-optional = Für japanische Modelle
# Context: 3DO refusal message pointing the user to Settings → BIOS.
tdo-firmware-setup = Prüfe die 3DO-Firmware unter Einstellungen → BIOS.
# Context: 3DO refusal detail for missing firmware; $role is the firmware slot and $model is the console model.
tdo-firmware-required = Wähle { $role } für { $model } unter Einstellungen → BIOS oder lege die Datei im BIOS-Ordner ab. Der Dateiname ist beliebig.
# Context: 3DO refusal detail when no compatible stock firmware is known; $model is the selected console model.
tdo-firmware-unqualified = Wähle ein anderes Konsolenmodell. Für { $model } ist keine kompatible Original-Firmware erfasst.
# Context: 3DO controls page heading for a physical daisy-chained control port; $number is the port number.
tdo-port = Controller-Anschluss { $number }
# Context: 3DO controls page help text explaining mouse, light gun, Flightstick, and Arcade Pod mappings.
tdo-port-help = Tastenbelegungen findest du unter Steuerung. Maus und Lichtpistole folgen dem Zeiger. Beim Flightstick feuert X. Select + X wechselt von den Achsen zu Rundblickschalter und Schubregler. Beim Arcade-Pod wirft X eine Münze ein. Select schaltet Münze und Start auf Spieler 2 um.
# Context: 3DO control port device choice for an empty port.
tdo-device-none = Nicht verbunden
# Context: 3DO control port device choice for the standard controller.
tdo-device-pad = Standard-Controller
# Context: 3DO control port device choice for the 3DO mouse.
tdo-device-mouse = Maus
# Context: 3DO control port device choice for the light gun.
tdo-device-gun = Lichtpistole
# Context: 3DO control port device choice for the Flightstick.
tdo-device-flightstick = Flightstick
# Context: 3DO control port device choice for the Arcade Stick.
tdo-device-arcade-stick = Arcade-Stick
# Context: 3DO control port device choice for the Extended Arcade Pod.
tdo-device-arcade-pod = Erweiterter Arcade-Pod
# Context: Game menu item that boots a 3DO console without a disc inserted.
tdo-start-console = 3DO (ohne Disc)
# Context: Dialog and button title for managing saved files inside a 3DO NVRAM volume.
tdo-nvram = 3DO-Spielstände verwalten
# Context: Button in the 3DO save manager that reloads the NVRAM directory.
tdo-nvram-reload = Spielstände aktualisieren
# Context: Notice in the 3DO save manager when the console profile is running and cannot delete saves.
tdo-nvram-in-use = Schließe vor dem Löschen das Spiel, das dieses Konsolenprofil verwendet.
# Context: Empty-state text in the 3DO save manager when no NVRAM volume exists yet.
tdo-nvram-empty = Für dieses Konsolenprofil wurde noch kein Speicherabbild gesichert.
# Context: Error text in the 3DO save manager when the NVRAM volume cannot be parsed.
tdo-nvram-invalid = Das Speicherabbild ist unformatiert oder beschädigt.
# Context: Free-space readout in the 3DO save manager; $bytes is the free byte count.
tdo-nvram-free = { $bytes } Bytes frei
# Context: Row label for one file inside 3DO NVRAM; $name is the save name and $bytes is its size in bytes.
tdo-nvram-file = { $name } · { $bytes } Bytes
# Context: Button in the 3DO save manager to export one save file.
tdo-nvram-export = Spielstand exportieren
# Context: Button in the 3DO save manager to delete one save file.
tdo-nvram-delete = Spielstand löschen
# Context: Confirmation button in the 3DO save manager before permanently deleting a save.
tdo-nvram-confirm = Löschen bestätigen
# Context: Button that exports the running session's working 3DO NVRAM image.
tdo-nvram-working-export = Aktuellen 3DO-NVRAM exportieren
# Context: Confirmation message after exporting 3DO NVRAM.
tdo-nvram-exported = 3DO-NVRAM exportiert.
# Context: Validation error when the chosen NVRAM export path overwrites the console profile file.
tdo-nvram-export-profile = Wähle ein anderes Ziel für die Arbeitskopie. Dieser Pfad gehört zum Konsolenprofil.
# Context: Control binding label for the 3DO Fire action (light gun / Flightstick).
tdo-control-fire = Feuer
# Context: Control binding label for the 3DO Arcade Pod coin action.
tdo-control-coin = Münze

## PC Engine CD.

# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-syscard1 = CD-ROM² System Card 1.0
# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-syscard2 = CD-ROM² System Card 2.x
# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-syscard2-us = TurboGrafx CD System Card 2.0
# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-syscard3 = Super CD-ROM² System Card 3.0
# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-syscard3-us = Super System Card 3.0
# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-gecard-blue = Blaue Games-Express-Karte
# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-gecard-green = Grüne Games-Express-Karte
# Context: BIOS list status of a PC Engine CD boot card with no file. Room: ~16 characters.
pce-bios-missing = Nicht gefunden
# Context: BIOS list status: the file has the wrong size; $expected is in KiB, $actual in bytes. Room: one line.
pce-bios-size = Falsche Größe: { $actual } Bytes statt { $expected } KiB
# Context: BIOS list status: the file is no known boot card. Room: one line.
pce-bios-unknown = Unbekannter Dump
# Context: BIOS list status: the file is another card; $found is that card's name. Room: one line.
pce-bios-mismatch = Das ist { $found }

# Context: BIOS settings row: firmware of the NEC module for the Pioneer LaserActive. Product name. Room: ~44 characters.
settings-bios-slot-pce-nec-pac = LaserActive NEC-PAC
# Context: BIOS settings row and launch-failure text: LaserActive NEC PAC firmware. Room: one line.
pce-ld-bios-missing = Keine NEC-PAC-Firmware gefunden.
# Context: BIOS settings row and launch-failure text: LaserActive NEC PAC firmware. Room: one line.
pce-ld-bios-invalid = Wähle ein geprüftes NEC-PAC-Firmware-Abbild mit 512 KiB.
# Context: BIOS settings row and launch-failure text: LaserActive NEC PAC firmware. Room: one line.
pce-ld-bios-region = Die gewählte Firmware ({ $found }) gehört zu einer anderen Region.
# Context: BIOS settings row and launch-failure text: LaserActive NEC PAC firmware. Room: one line.
pce-ld-bios-required = LD-ROM² benötigt die NEC-PAC-Firmware für diese Region.
# Context: Launch failure: the LaserDisc image cannot be used. Room: one line.
pce-ld-media-invalid = Das LD-ROM²-Abbild konnte nicht geöffnet werden.

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Cartridge section, Atari 5200 games: help above the cartridge type menu. Auto is the menu choice. Room: two lines.
settings-cartridge-help-a5200 = Auto nutzt, was über die Datei bekannt ist. Wähle einen Typ, wenn das Spiel nicht startet oder falsch aussieht.
# Context: BIOS settings row and launch-failure text: the Atari 5200 BIOS file. Room: ~32 characters.
settings-bios-slot-a5200-stock-bios = Atari 5200 Original-BIOS
# Context: BIOS settings, detail text of the Atari 5200 stock BIOS row. "Stock BIOS" is the choice of the Boot BIOS option. Room: one or two lines.
settings-bios-detail-a5200-stock-bios = Für den Modus „Original-BIOS“ und Integritätsprüfungen erforderlich.

## Game Boy Advance BIOS (Settings → BIOS).

# Context: BIOS settings row and launch-failure text: the Game Boy Advance BIOS. Room: ~32 characters.
settings-bios-slot-gba-bios = Game Boy Advance BIOS

## Atari Jaguar and Jaguar CD (issue #718).

# Context: BIOS settings row and launch-failure text: the Jaguar console boot ROM. Room: ~32 characters.
settings-bios-slot-jag-boot = Jaguar-Boot-ROM
# Context: BIOS settings row and launch-failure text: the Jaguar DSP wave table ROM. Room: ~32 characters.
settings-bios-slot-jag-wave = Jaguar-DSP-Wellenform-ROM
# Context: BIOS settings row and launch-failure text: the retail Jaguar CD BIOS. Room: ~32 characters.
settings-bios-slot-jag-cd-bios = BIOS des Jaguar CD · Serie
# Context: BIOS settings row and launch-failure text: the developer Jaguar CD BIOS. Room: ~32 characters.
settings-bios-slot-jag-cd-bios-developer = BIOS des Jaguar CD · Entwickler
# Context: BIOS settings row and launch-failure text: the Memory Track save cartridge image. Room: ~32 characters.
settings-bios-slot-jag-memory-track = Memory-Track-Modul
# Context: Title of the Jaguar save manager window. Room: ~28 characters.
jag-saves-title = Jaguar-Spielstände
# Context: Settings button that opens the Jaguar save manager. Room: ~32 characters.
jag-saves-open = Jaguar-Spielstände verwalten
# Context: Button in the Jaguar save manager that reads the files again. Room: ~24 characters.
jag-saves-reload = Neu laden
# Context: Help line under the Jaguar save images. Room: two lines.
jag-saves-backup-note = Beim Importieren und Löschen bleibt die vorherige Datei daneben erhalten, mit der Endung .bak.
# Context: Jaguar save manager: this save has no file yet. Room: ~40 characters.
jag-saves-empty = Noch nichts gespeichert.
# Context: Jaguar save manager: file size; $bytes is a byte count. Room: ~24 characters.
jag-saves-size = { $bytes } Bytes
# Context: Jaguar save manager: a running game holds this save. Room: two lines.
jag-saves-in-use = Beende das laufende Spiel, bevor du diesen Spielstand importierst oder löschst.
# Context: Button: copy one Jaguar save to a chosen file. Room: ~20 characters.
jag-saves-export = Exportieren
# Context: Button: replace one Jaguar save with a chosen file. Room: ~20 characters.
jag-saves-import = Importieren
# Context: Button: delete one Jaguar save. Room: ~20 characters.
jag-saves-delete = Löschen
# Context: Second press that confirms deleting a Jaguar save. Room: ~24 characters.
jag-saves-confirm-delete = Löschen bestätigen
# Context: Name of the save memory inside the Jaguar CD unit. Room: one line.
jag-saves-cd-eeprom = EEPROM des CD-Laufwerks (alle Discs)
# Context: Name of the Memory Track save cartridge memory. Room: one line.
jag-saves-memory-track = Memory Track (alle Discs)
# Context: Name of the save memory on a Jaguar cartridge. Room: one line.
jag-saves-cartridge = Modul-EEPROM
# Context: Jaguar save manager: the cartridge has no save memory. Room: one line.
jag-saves-none = Dieses Modul kann keine Spielstände speichern.
# Context: Jaguar save manager for a disc game without the Memory Track save cartridge. Room: two lines.
jag-saves-no-memory-track = Kein Memory Track eingesetzt. Wähle sein Modulabbild unter Einstellungen → BIOS und prüfe die Einstellung Memory Track.
# Context: Jaguar save manager opened without a game. Room: two lines.
jag-saves-choose-game = Öffne die Spieleinstellungen, um den Modul-Spielstand zu verwalten.
# Context: Import error: the chosen file has the wrong size; $expected and $found are byte counts. Room: two lines.
jag-saves-wrong-size = Die Datei hat { $found } Bytes, dieser Spielstand braucht aber { $expected }.
# Context: Confirmation after exporting a Jaguar save. Room: one line.
jag-saves-exported = Spielstand exportiert.
# Context: Confirmation after importing a Jaguar save. Room: one line.
jag-saves-imported = Spielstand importiert.
# Context: Confirmation after deleting a Jaguar save. Room: one line.
jag-saves-deleted = Spielstand gelöscht.

# Context: Global General settings toggle for loading game media into host memory.
settings-preload-game = Spiel vorab in den RAM laden

# Context: Help below the game preload toggle. The budget is shared across discs.
settings-preload-game-help = Lädt ab dem nächsten Start das ganze Spiel in den Arbeitsspeicher, um Ruckler bei langsamen Netzwerken oder Festplatten zu vermeiden. Der Start kann länger dauern. Daten über 2 GiB werden beim Spielen nachgeladen.

# Context: Game data notice when the preload budget runs out.
settings-preload-limit = Dieses Spiel überschreitet das Ladelimit von 2 GiB. Einige Daten werden beim Spielen nachgeladen.

# Context: Game data notice after a preload read or allocation failure.
settings-preload-unavailable = TopEmu konnte das Spiel nicht vollständig lesen oder nicht genug Speicher reservieren. Einige Daten werden beim Spielen nachgeladen.
