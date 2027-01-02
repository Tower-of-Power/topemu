# SPDX-License-Identifier: MPL-2.0
### German (de) translation of locales/en-US/shell.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# The product name. A term: never translated, referenced as { -product-name }.
-product-name = TopEmu

## Game menu (UX-A2): opening, the session, states and Quit.

# Context: Menu bar title of the Game menu. Room: ~10 characters.
shell-menu-game = Spiel
# Context: Game menu item that opens the game file picker. The toolbar button says the same without the ellipsis. Room: ~24 characters.
shell-menu-open-game = Spiel öffnen…
# Context: Game menu submenu that lists the consoles that start on their BIOS alone, without a game. Also heads the library systems list's context menu. Room: ~32 characters.
shell-menu-start-console = Konsole ohne Spiel starten
# Context: Item of Start console without a game: a Mega LD (LaserActive) set to the USA, with an empty tray. Room: ~24 characters.
shell-menu-console-mega-ld-usa = Mega LD (USA)
# Context: Item of Start console without a game: a Mega LD (LaserActive) set to Japan, with an empty tray. Room: ~24 characters.
shell-menu-console-mega-ld-japan = Mega LD (Japan)
# Context: Item of Start console without a game: a Neo Geo CD with no disc. Room: ~24 characters.
shell-menu-console-neo-geo-cd = Neo Geo CD
# Context: Game menu submenu, shown only with a disc drive: the tray and the discs. Room: ~16 characters.
shell-menu-disc = Disc
# Context: Game menu item that steps the game back, as the toolbar's Rewind button does. Same text as that button. Room: ~16 characters.
shell-menu-rewind = Zurückspulen
# Context: Game menu item that turns fast-forward on or off. Same text as the toolbar button. Room: ~16 characters.
shell-menu-fast-forward = Vorspulen
# Context: Game menu item that saves the state to the selected slot. Same text as the toolbar button. Room: ~16 characters.
shell-menu-save-state = Zustand speichern
# Context: Game menu item that loads the state of the selected slot. Same text as the toolbar button. Room: ~16 characters.
shell-menu-load-state = Zustand laden
# Context: Accessible description of Save state and Load state: the slot they act on. Read by screen readers only.
shell-menu-state-slot = Slot { $slot }
# Context: Game menu item that opens the state slots dialog. Room: ~24 characters.
shell-menu-state-slots = Zustands-Slots…
# Context: Title of the dialog that lists the state slots, with their pictures. Room: ~24 characters.
shell-slots-title = Zustands-Slots
# Context: Game menu item that saves a screenshot. Same text as the toolbar button. Room: ~16 characters.
shell-menu-screenshot = Screenshot
# Context: Game menu item that quits the application. Room: ~24 characters.
shell-menu-quit = Beenden

## Settings menu. Migrated in UX-B1.

# Context: Settings menu item that opens the global Settings window. Room: ~24 characters.
shell-menu-open-settings = Einstellungen öffnen…
# Context: Settings menu item that opens Settings on the Controls page. Same name as the page. Room: ~24 characters.
shell-menu-controls = Steuerung

## View menu (UX-A2).

# Context: View menu item that hides every part of the interface but the game, for screen capture (OBS and the like). Escape brings it back. Room: ~32 characters.
shell-menu-hide-interface = Oberfläche ausblenden (Aufnahme)
# Context: View menu item and command palette entry that switches to the living room, the full-screen interface for a TV and a controller (UX-D5). Room: ~24 characters.
shell-menu-living-room = Wohnzimmer

## Tools menu (UX-A2).

# Context: Tools menu item that looks up fan-made ROM hacks of the running game. Never the emulator's Accuracy workarounds. Room: ~24 characters.
shell-menu-rom-hacks = ROM-Hacks…
# Context: Tools menu item and item of a library game's context menu. Asks for an IPS, BPS, UPS or xdelta file and starts the game with it applied. Room: ~28 characters.
shell-menu-apply-patch-file = Patch-Datei anwenden…
# Context: Tools menu item, shown while a patched game runs. Asks where to write a copy of the patched ROM. Room: ~28 characters.
shell-menu-export-patched-rom = Gepatchtes ROM exportieren…
# Context: Tools menu item. Starts recording the player's input, with the present state of the game, to a movie file. Room: ~28 characters.
shell-menu-record-movie = Film ab hier aufnehmen
# Context: Tooltip of the menu item shell-menu-record-movie. "Saved state" is the same thing as a save state slot. Room: two lines.
shell-menu-record-movie-help = Die Filmdatei enthält einen gespeicherten Zustand des Spiels. Eine Aufnahme ab dem Einschalten enthält keinen.
# Context: Tools menu item. Starts the running game again and records the player's input from that power-on to a movie file. Room: ~28 characters.
shell-menu-record-movie-start = Film ab dem Einschalten aufnehmen
# Context: Tooltip of the menu item shell-menu-record-movie-start. "From here" is the other command, shell-menu-record-movie. Room: two lines.
shell-menu-record-movie-start-help = Die Filmdatei enthält keinen gespeicherten Zustand des Spiels. Eine Aufnahme ab hier enthält einen.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list: this machine has no recording. Room: two lines.
shell-movie-no-system = Filme dieses Spiels können noch nicht aufgenommen werden.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list. $part is the name of an accessory or a chip, such as "XBAND" or "Super Game Boy", and is not translated. Room: two lines.
shell-movie-no-part = Mit { $part } können noch keine Filme aufgenommen werden.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list. "Accurate" is the execution profile (execution-exact). Room: two lines.
shell-movie-no-lighter = Filme erfordern „Präzise“. Wähle „Präzise“ in den Spieleinstellungen und öffne das Spiel erneut.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list: the game uses a modem. Room: two lines.
shell-movie-no-line = Ein Film kann nicht festhalten, was über die Modemleitung kommt.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list: several consoles run together over a link cable. Room: two lines.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list: cheats are on. Room: two lines.
shell-movie-no-cheats = Cheats haben dieses Spiel verändert. Nimm stattdessen ab dem Einschalten auf.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list: the user changed the game's memory in the debugger, or used a cheat that is off now. Room: two lines.
shell-movie-no-modified = Der Debugger oder ein Cheat hat dieses Spiel verändert. Nimm stattdessen ab dem Einschalten auf.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list, for "Record movie from power-on": the game runs from a patch or another source that is not a file alone. Room: two lines.
shell-movie-no-restart = Dieses Spiel lässt sich nicht aus seiner Datei neu starten. Nimm stattdessen ab hier auf.
# Context: Tools menu item while a movie records. Ends the recording and writes the file. Room: ~28 characters.
shell-menu-stop-movie = Film beenden und sichern
# Context: Tools menu item while a movie plays. Ends the playback; the game goes on live. Room: ~28 characters.
shell-menu-stop-playback = Filmwiedergabe beenden
# Context: Tools menu item. Asks for a movie file and plays it on the running game. Room: ~28 characters.
shell-menu-play-movie = Film abspielen…

## Input roll

# Context: Tools menu and title of the movie input editor.
shell-roll-title = Eingabetabelle
# Context: Short label in the movie input editor.
shell-roll-current = Aktueller Zug { $turn }
# Context: The edit invalidated the displayed machine state.
shell-roll-stale = Zum Aktualisieren einen Zug ansteuern
# Context: Movie end turn and number of timeline edits.
shell-roll-counts = Ende { $end } · Neuaufnahmen { $count }
# Context: Writes the entire edited movie and ends the paused preview.
shell-roll-finish = Film speichern und schließen
# Context: Short label in the movie input editor.
shell-roll-turn = Zug
# Context: Short label in the movie input editor.
shell-roll-show = Anzeigen
# Context: Short label in the movie input editor.
shell-roll-seek = Ansteuern
# Context: Short label in the movie input editor.
shell-roll-markers = Marken
# Context: Short label in the movie input editor.
shell-roll-hold = Tasten halten
# Context: Short label in the movie input editor.
shell-roll-insert = Zeilen einfügen
# Context: Short label in the movie input editor.
shell-roll-delete = Zeilen löschen
# Context: Short label in the movie input editor.
shell-roll-marker = Marke
# Context: Short label in the movie input editor.
shell-roll-set = Marke setzen
# Context: Short label in the movie input editor.
shell-roll-remove = Marke entfernen
# Context: The input roll is waiting for a movie command to finish.
shell-roll-busy = Film wird aktualisiert…
# Context: Help above the editable grid. Keep the two symbols.
shell-roll-hint = Zug auswählen. Taste durch Klicken oder Ziehen ändern. → Aktueller Zug   ◆ Schlüsselbild
# Context: Column counting records other than gamepad samples.
shell-roll-others = Sonstige
# Context: Heading above one group of gamepad buttons. Both numbers start at one.
shell-roll-pad = Platz { $seat } · Anschluss { $port }
# Context: Short label in the movie input editor.
shell-roll-end = Ende
# Context: Short label in the movie input editor.
shell-roll-apply = Übernehmen
# Context: Short label in the movie input editor.
shell-roll-mouse = Maus
# Context: Short label in the movie input editor.
shell-roll-gun = Lichtpistole
# Context: Short label in the movie input editor.
shell-roll-paddle = Drehregler
# Context: Short label in the movie input editor.
shell-roll-device = Controller
# Context: Short label in the movie input editor.
shell-roll-keyboard = Tastatur
# Context: Short label in the movie input editor.
shell-roll-buttons = Tasten
# Context: Short label in the movie input editor.
shell-roll-offscreen = Außer Bild
# Context: Short label in the movie input editor.
shell-roll-fire = Feuer
# Context: Short label in the movie input editor.
shell-roll-held = Gedrückt
# Context: Short label in the movie input editor.
shell-roll-reset = Zurücksetzen
# Context: Short label in the movie input editor.
shell-roll-seat = Platz { $seat }
# Context: Short label in the movie input editor.
shell-roll-field = Halbbild
# Context: Help in the read-only field view of linked machines.
shell-roll-live = Live-Eingaben je Halbbild, neueste zuerst. Maschinen starten oder weiterschalten, um Eingaben zu sehen.

## Status line chips (UX-A2).

# Context: Status line chip shown when one emulator approximation (HACK-00xx) was used. Not fan ROM hacks. Room: ~24 characters.
shell-chip-accuracy-workaround = Näherung
# Context: Compact status line label for one emulator approximation when the bar is narrow. Room: ~14 characters.
shell-chip-accuracy-workaround-short = Näherung
# Context: Status line chip shown when several emulator approximations (HACK-00xx) were used. Not fan ROM hacks. Room: ~24 characters.
shell-chip-accuracy-workarounds = Näherungen
# Context: Compact status line label for several emulator approximations when the bar is narrow. Room: ~14 characters.
shell-chip-accuracy-workarounds-short = Näherungen

## Quiet play (UX-A3).

# Context: Status line chip of the Player view with no game running, in place of "Ready": how many games the library lists. Room: ~16 characters.
shell-chip-game-count = { $count ->
        [0] Keine Spiele
        [one] { $count } Spiel
       *[other] { $count } Spiele
    }
# Context: Notice over the paused game after the player asked to save the state while no completed picture exists (just after loading a state). The save is written by itself as soon as the game runs again. Room: ~60 characters.
shell-notice-save-queued = Slot { $slot } wird gespeichert, sobald das Spiel weiterläuft.
# Context: Short-lived notice after the player locked time in the compare view. Room: one or two lines.
shell-notice-lock-on = Zeit gekoppelt. Laufen, Pausieren, Zurückspulen und Speichern gelten für beide Spiele.
# Context: Short-lived notice after time was unlocked in the compare view. Room: one line.
shell-notice-lock-off = Zeit entkoppelt. Jedes Spiel läuft für sich.
# Context: Short-lived notice; $slot is the slot's number. Room: one line.
shell-notice-both-saved = Beide Bildschirme: Slot { $slot } gespeichert
# Context: Short-lived notice; $slot is the slot's number. Room: one line.
shell-notice-both-loaded = Beide Bildschirme: Slot { $slot } geladen
# Context: Notice when Apply patch file failed; $error is one sentence saying why, sometimes technical and in English. Room: one or two lines.
shell-notice-patch-failed = Der Patch wurde nicht angewendet. { $error }
# Context: The reason in shell-notice-patch-failed when the game is a disc, a PC-FX program or a Neo Geo set. Room: one or two lines.
shell-notice-patch-not-one-rom = Das geht nur bei Spielen aus einer einzigen ROM-Datei, nicht bei Discs oder Sets für Neo Geo.
# Context: The reason in shell-notice-patch-failed when the patched ROM equals the original. "It" is the patch. Room: one line.
shell-notice-patch-no-change = Er ändert dieses Spiel nicht.
# Context: Notice after a game started with a patch that holds no checksum, such as IPS. Room: two lines.
shell-notice-patch-unchecked = Dieser Patch erkennt nicht, ob dies das richtige ROM ist. Läuft das Spiel fehlerhaft, probiere eine andere Version davon.
# Context: Short-lived notice after Export patched ROM wrote the file; $file is its name. Room: one line.
shell-notice-patched-rom-exported = { $file } exportiert
# Context: Notice when the file chosen for Export patched ROM is the unpatched game itself, which is never overwritten. Room: one or two lines.
shell-notice-patched-rom-original = Wähle eine andere Datei. Dies ist das Originalspiel.
# Context: Notice when Export patched ROM ended without a result. Room: one or two lines.
shell-notice-patched-rom-stopped = Das gepatchte ROM wurde nicht geschrieben. Der Export wurde abgebrochen.
# Context: Notice after a movie recording ended; $file is the file name. Room: one or two lines.
shell-notice-movie-saved = Film gespeichert: { $file }
# Context: Error when a movie recording could not be written; $error is the reason. Room: one or two lines.
shell-notice-movie-not-saved = Der Film wurde nicht gespeichert: { $error }
# Context: Error when the game refuses to record or play a movie, or refuses a command during one; $reason is an English phrase. Room: one or two lines.
shell-notice-movie-refused = Film: { $reason }
# Context: Title of the dialog when a movie stops before its end. Room: ~40 characters.
shell-notice-movie-stopped = Der Film wurde angehalten
# Context: Notice at the end of a movie that matched everywhere. Room: one line.
shell-notice-movie-reproduced = Der Film ist zu Ende. Das Spiel stimmte überein.
# Context: Notice at the end of a movie; $turn is the field of the first difference. Room: one line.
shell-notice-movie-ended-diverged = Der Film ist zu Ende. Die erste Abweichung war bei Halbbild { $turn }.
# Context: Notice at the end of a movie that could not be confirmed. Room: one line.
shell-notice-movie-ended-unchecked = Der Film ist zu Ende. Das Ergebnis ist nicht bestätigt.
# Context: Follows the notice at the end of a movie. The game runs without the save file. Room: two lines.
shell-notice-movie-go-on = Setze fort, um weiterzuspielen. Dein Spielstand wird erst nach einem Neustart des Spiels wieder verwendet.
# Context: Dialog line when the game went another way than the movie, seen at field $turn. Room: one line.
shell-notice-movie-diverged = Bei Halbbild { $turn } ist das Spiel nicht dort, wo der Film war.
# Context: Dialog line; $turn is the last field where game and movie agreed. Room: one line.
shell-notice-movie-last-match = Zuletzt stimmten sie bei Halbbild { $turn } überein.
# Context: Dialog line when game and movie never agreed. Room: one line.
shell-notice-movie-never-matched = Sie stimmten nie überein.
# Context: Dialog line after the one that says when game and movie last matched. $profile is the name of an execution profile, such as execution-exact. Room: one line.
shell-notice-movie-profile = Der Film wurde im Profil „{ $profile }“ aufgenommen.
# Context: Last dialog line: what resuming does. Room: one line.
shell-notice-movie-diverged-go-on = Setze fort, um den Rest ohne Vergleich zu sehen.
# Context: Dialog line when the game refused an input of the movie at field $turn; $error is technical. Room: two lines.
shell-notice-movie-event-refused = Das Spiel lehnte eine Eingabe des Films bei Halbbild { $turn } ab: { $error }
# Context: Reason why a movie cannot play on the running game. Room: one line.
shell-notice-movie-not-here = dieses Spiel kann keine Filme abspielen
# Context: Reason why a movie does not play on the running Magnavox Odyssey game: another game card was in the console. Room: one line.
shell-notice-movie-other-card = der Film wurde mit einer anderen Karte aufgenommen
# Context: Reason why a file does not open as a movie; $error is technical. Room: one line.
shell-notice-movie-unreadable = die Datei ist kein lesbarer Film ({ $error })
# Context: Notice after something failed while time was locked; $error is the technical reason in English. Room: one or two lines.
shell-notice-both-failed = Beide Bildschirme: Das hat nicht geklappt. { $error }
# Context: Title of a dialog: locking or unlocking time was not possible. Room: one line.
shell-notice-lock-refused-title = Die Zeitkopplung wurde nicht geändert
# Context: Dialog text: why time cannot be locked. Hardcore is the achievements mode without save states. Room: one or two lines.
shell-notice-lock-hardcore = Schalte zuerst Hardcore aus. Zwei Spiele auf einer Zeitachse zählen nicht für Erfolge.
# Context: Dialog text: why time cannot be locked; $title is a game's name. Room: one or two lines.
shell-notice-lock-media = „{ $title }“ nutzt ein Medium oder einen Core, den dieser Modus nicht neu starten kann.
# Context: Dialog text: why time cannot be locked or unlocked now; $title is a game's name. Room: one or two lines.
shell-notice-lock-no-state = Die Stelle in „{ $title }“ konnte nicht gesichert werden. Lass das Spiel kurz laufen und versuche es erneut.
# Context: Short-lived notice when an Atari 5200 game starts on the built-in open BIOS because the original one is not available. Room: one or two lines.
shell-notice-a5200-open-bios = Original-BIOS nicht verfügbar. Das eingebaute offene Atari 5200-BIOS wird verwendet.
# Context: Short-lived notice when the player opens an archive that holds several games and the first one starts; $title is that game's name. Room: two lines.
shell-notice-archive-first = „{ $title }“ wurde gestartet, das erste von mehreren Spielen in diesem Archiv. Füge den Ordner zur Bibliothek hinzu, um ein anderes zu wählen.

## Quick menu and background session (UX-A4).

# Context: Game menu item that keeps the running game alive and paused and shows the library in front of it. Also the quick menu's last item. Room: ~24 characters.
shell-menu-back-to-library = Zurück zur Bibliothek
# Context: Game menu item, in place of Back to library while a game waits behind the library: brings it back in front. Room: ~24 characters.
shell-menu-return-to-game = Zurück zum Spiel
# Context: Title of the quick menu that Escape or the controller's Guide button opens over the paused game. Room: ~24 characters.
shell-quick-menu-title = Schnellmenü
# Context: Quick menu item that closes the menu and lets the game run again. Room: ~24 characters.
shell-quick-menu-resume = Fortsetzen
# Context: Quick menu item that restarts the game, as the console's reset button does. Room: ~24 characters.
shell-quick-menu-reset = Reset
# Context: Quick menu item that opens the Settings window over the game. Room: ~24 characters.
shell-quick-menu-settings = Einstellungen
# Context: Line in the quick menu while the game finishes its picture and pauses, before the items appear (a fraction of a second). Room: ~32 characters.
shell-quick-menu-pausing = Spiel wird pausiert…
# Context: Line in the quick menu after Save state was chosen when no completed picture existed: the save is written as soon as the game runs again. Room: ~40 characters.
shell-quick-menu-save-queued = Speichert beim Fortsetzen
# Context: Controller hint at the foot of the quick menu, after the D-pad's name or glyph: moving between items. Room: ~10 characters.
shell-quick-menu-hint-move = Bewegen
# Context: Controller hint at the foot of the quick menu, after the South button's glyph: choosing the selected item. Room: ~10 characters.
shell-quick-menu-hint-select = Wählen
# Context: Controller hint at the foot of the quick menu, after the East button's glyph: closing the menu and playing on. Room: ~10 characters.
shell-quick-menu-hint-resume = Weiter
# Context: What a screen reader says for one controller hint of the quick menu; $control is the control named by its position ("South button"), $action one of the hint words above. Read by screen readers only.
shell-quick-menu-hint = { $control }: { $action }
# Context: Label at the start of the strip on top of the library while a game waits behind it, before the game's title. Room: ~16 characters.
shell-now-playing = Läuft gerade
# Context: Button of the Now playing strip that brings the waiting game back in front. Room: ~12 characters.
shell-now-playing-resume = Weiter
# Context: Button of the Now playing strip that ends the waiting game, as Game > Stop does. Room: ~12 characters.
shell-now-playing-stop = Stopp
# Context: What a screen reader says for the Now playing strip; $title is the waiting game's title. Read by screen readers only.
shell-now-playing-region = Läuft gerade: { $title }

## Help menu. Migrated in UX-B1.

# Context: Help menu item that opens the About dialog. Room: ~24 characters.
shell-menu-about = Über { -product-name }

## Audio output notices (UX-A9).

# Context: Notice when the chosen audio output device cannot be opened; $device is its name; $error is the system's reason. Room: one line.
shell-audio-device-fallback = { $device } ist nicht verfügbar ({ $error }). Der Ton läuft über das Standardgerät des Systems.
# Context: Notice when the chosen audio output device is unplugged while playing; $device is its name. Room: one line.
shell-audio-device-unplugged = { $device } wurde getrennt. Der Ton läuft jetzt über das Standardgerät des Systems.
# Context: Notice when the chosen audio driver does not start; $driver is its name; $error is SDL's reason. Room: one line.
shell-audio-driver-failed = Der Audiotreiber { $driver } ist nicht gestartet ({ $error }). Der automatische Treiber wird verwendet.
# Context: Notice when an audio output change is made while the Music editor owns the output. Room: one line.
shell-audio-change-after-music = Die Audioausgabe wechselt, wenn du Musik schließt.
# Context: Notice when the audio output cannot be reopened after a change; $error is the system's reason. Room: one line.
shell-audio-reopen-failed = Die Audioausgabe konnte nicht erneut geöffnet werden: { $error }

## Command palette (UX-A6).

# Context: Title of the command palette, the searchable list of commands that Ctrl+K (⌘K on macOS) opens over the window. Room: ~24 characters.
shell-palette-title = Befehlspalette
# Context: Accessible name of the command palette's search box. Read by screen readers only.
shell-palette-search = Befehle suchen
# Context: Placeholder text in the empty search box of the command palette. Room: ~40 characters.
shell-palette-search-hint = Tippen, um Befehle zu filtern
# Context: Line in the command palette when no command matches the search text. Room: ~32 characters.
shell-palette-empty = Kein Befehl passt
# Context: Keyboard hint at the foot of the command palette. Room: one line.
shell-palette-hint = Auf und Ab bewegen, Enter führt aus, Escape schließt
# Context: Section name at the right of a command palette row, and searched with it: the Game menu's commands. Same as the menu title. Room: ~10 characters.
shell-palette-section-game = Spiel
# Context: Section name at the right of a command palette row: the Settings menu's commands. Same as the menu title. Room: ~10 characters.
shell-palette-section-settings = Einstellungen
# Context: Section name at the right of a command palette row: the View menu's commands. Same as the menu title. Room: ~10 characters.
shell-palette-section-view = Ansicht
# Context: Section name at the right of a command palette row: the Tools menu's commands. Same as the menu title. Room: ~10 characters.
shell-palette-section-tools = Werkzeuge
# Context: Section name at the right of a command palette row: the Debug menu's commands (Developer view only). Same as the menu title. Room: ~10 characters.
shell-palette-section-debug = Debug
# Context: Section name at the right of a command palette row: the Help menu's commands. Same as the menu title. Room: ~10 characters.
shell-palette-section-help = Hilfe
# Context: Command palette row that chooses a cassette recording for the Atari 2600 Supercharger. Same as the Game menu item. Room: ~32 characters.
shell-palette-open-tape = Kassette öffnen…
# Context: Command palette row that opens the Neo Geo memory card and cabinet manager. Same as the Game menu item. Room: ~32 characters.
shell-palette-neo-geo-manager = Memory Card & Automat…
# Context: Command palette row that opens the RetroAchievements drawer. Same as the Game menu item. Room: ~32 characters.
shell-palette-achievements = Erfolge
# Context: Command palette row that ends the running game, as Game > Stop does. Room: ~32 characters.
shell-palette-stop = Stopp
# Context: Command palette row that opens Settings on the BIOS page. Same as the Settings menu item. Room: ~32 characters.
shell-palette-bios = BIOS…
# Context: Command palette row that opens the settings of the running or selected game. Same as the Settings menu item. Room: ~32 characters.
shell-palette-game-settings = Spieleinstellungen…
# Context: Command palette row that scans the library folders again. Same as the View menu item. Room: ~32 characters.
shell-palette-refresh-library = Bibliothek aktualisieren
# Context: Command palette row that shows or hides the toolbar, as the View menu's Toolbar check box does. Room: ~32 characters.
shell-palette-toolbar = Werkzeugleiste ein- oder ausblenden
# Context: Command palette row that shows or hides the cheats panel, as the View menu's Cheats check box does. Room: ~32 characters.
shell-palette-cheats = Cheats ein- oder ausblenden
# Context: Command palette row, Developer view only, that shows or hides the performance panel, as the View menu's Performance check box does. Room: ~40 characters.
shell-palette-performance-panel = Leistungsanzeige ein- oder ausblenden
# Context: Command palette row that enters or leaves fullscreen. Same as the View menu item. Room: ~32 characters.
shell-palette-fullscreen = Vollbild
# Context: Command palette row that turns integer scaling of the picture on or off. Same as the View menu item. Room: ~32 characters.
shell-palette-integer-scaling = Ganzzahlige Skalierung
# Context: View menu item and command palette row: opens the window for the player's own image over the picture of the game, like the plastic sheets once put on a television. Room: ~32 characters.
shell-menu-screen-overlay = Bildschirmfolie…
# Context: Command palette row, shown only while the shader is off after a failure, that tries the chosen shader again. Room: ~32 characters.
shell-palette-retry-shader = Shader wieder einschalten
# Context: Command palette row, Developer view only, that opens the Music editor. Same as the Tools menu item. Room: ~32 characters.
shell-palette-music = Musik
# Context: Command palette row, Developer view only, that chooses a second game to run beside the current one. Same as the Tools menu item. Room: ~40 characters.
shell-palette-compare = Mit anderem Spiel vergleichen…
# Context: Command palette row, shown while two games are compared, that ends the comparison. Same as the Tools menu item. Room: ~32 characters.
shell-palette-leave-compare = Vergleich beenden
# Context: Command palette row, Developer view only, that records 120 seconds of performance data. Same as the Debug menu item. Room: ~40 characters.
shell-palette-record-performance = Leistung aufzeichnen (120 s)
# Context: Command palette row, Developer view only, shown while a performance recording runs: it stops the recording. Room: ~40 characters.
shell-palette-stop-recording = Leistungsaufzeichnung beenden
# Context: Command palette row, Developer view only, that opens the debugger workspace beside the game. Same as the Debug menu item. Room: ~32 characters.
shell-palette-open-debugger = Debugger öffnen
# Context: Command palette row, Developer view only, shown while the debugger workspace is open: it closes it. Room: ~32 characters.
shell-palette-close-debugger = Debugger schließen
# Context: Command palette row, Developer view only, that opens the debugger with one layout preset; $preset is the preset's name (Debug, Graphics or Audio, below). Room: ~40 characters.
shell-palette-debugger-preset = Debugger-Layout: { $preset }
# Context: Command palette row, Developer view only, that opens a memory window. Same as the Debug menu item. Room: ~32 characters.
shell-palette-memory = Speicher
# Context: Command palette row, Developer view only, that opens the event viewer. Same as the Debug menu item. Room: ~32 characters.
shell-palette-event-viewer = Ereignisanzeige
# Context: Command palette row, Developer view only, shown while the event viewer is open: it closes it. Room: ~32 characters.
shell-palette-close-event-viewer = Ereignisanzeige schließen
# Context: Command palette row, Developer view only, that turns integrity mode on (no debugger, no state edits). Same as the Debug menu item. Room: ~32 characters.
shell-palette-integrity-on = Integritätsmodus einschalten
# Context: Command palette row, Developer view only, shown while integrity mode is on: it turns it off. Room: ~32 characters.
shell-palette-integrity-off = Integritätsmodus ausschalten
# Context: Command palette row in the Player view that switches to the Developer view, as Help > Developer tools does. Room: ~32 characters.
shell-palette-developer-tools-on = Entwicklerwerkzeuge zeigen
# Context: Command palette row in the Developer view that switches back to the Player view, as Help > Developer tools does. Room: ~32 characters.
shell-palette-developer-tools-off = Entwicklerwerkzeuge ausblenden

## Debugger layout presets (UX-A6).

# Context: Label before the three layout preset buttons at the top of the debugger workspace, and the accessible name of the group. Room: ~12 characters.
shell-debugger-layout = Layout
# Context: Debugger button that steps a Jaguar GPU branch and its delay slot.
shell-debugger-step-delay-slot = Sprung und Delay-Slot ausführen
# Context: Debugger layout preset button: the CPU workspace (registers, memory, listing, breakpoints). Also the $preset of "Debugger layout: { $preset }". Room: ~10 characters.
shell-debugger-preset-debug = Debug
# Context: Debugger layout preset button: the graphics viewers (raster, sprite chip, video hardware). Also the $preset of "Debugger layout: { $preset }". Room: ~10 characters.
shell-debugger-preset-graphics = Grafik
# Context: Debugger layout preset button: the sound chip viewers. Also the $preset of "Debugger layout: { $preset }". Room: ~10 characters.
shell-debugger-preset-audio = Audio
# Context: Tooltip of the Debug layout preset button, also read by screen readers. Room: one line.
shell-debugger-preset-debug-description = Register, Speicher, Listing und Haltepunkte, dem Programmzähler folgend
# Context: Tooltip of the Graphics layout preset button, also read by screen readers. Room: one line.
shell-debugger-preset-graphics-description = Die Anzeige des Videochips dieses Systems: Raster, Sprites oder Kacheln
# Context: Tooltip of the Audio layout preset button, also read by screen readers. Room: one line.
shell-debugger-preset-audio-description = Die Anzeige des Soundchips dieses Systems

## Menu bar titles and the remaining menu items (UX-B1).

# Context: Menu bar title of the Settings menu. Room: ~10 characters.
shell-menu-settings = Einstellungen
# Context: Menu bar title of the View menu. Room: ~10 characters.
shell-menu-view = Ansicht
# Context: Menu bar title of the Tools menu. Room: ~10 characters.
shell-menu-tools = Werkzeuge
# Context: Menu bar title of the Debug menu, Developer view only. Room: ~10 characters.
shell-menu-debug = Debug
# Context: Menu bar title of the Help menu. Room: ~10 characters.
shell-menu-help = Hilfe
# Context: Menu bar title of the Console menu, shown while an Atari 2600 or 7800 runs: its console switches. Room: ~10 characters.
shell-menu-console = Konsole
# Context: Game menu item and toolbar button that pauses the running game. Same text in both. Room: ~12 characters.
shell-menu-pause = Pause
# Context: Game menu item and toolbar button that lets the paused game run again. Same text in both. Room: ~12 characters.
shell-menu-resume = Weiter
# Context: Game menu item and toolbar button, in place of Reset while an Atari 2600 or 7800 runs: turns the console off and on. Also the first button of the console switches bar. Room: ~12 characters.
shell-menu-power = Ein/Aus
# Context: Game menu submenu, shown for a 32X cartridge or a game paired with a Mega CD disc: the disc that plays with it. Room: ~24 characters.
shell-menu-mega-cd-pairing = Mega CD koppeln
# Context: Game menu submenu for a cartridge that can play with a companion disc. Room: ~24 characters.
shell-menu-companion-disc = Begleit-Disc
# Context: Game menu item, Mega CD and PC Engine: reads the console's backup RAM from a file. Room: ~24 characters.
shell-menu-import-backup-ram = Backup-RAM importieren…
# Context: Game menu item, Mega CD and PC Engine: writes the console's backup RAM to a file. Room: ~24 characters.
shell-menu-export-backup-ram = Backup-RAM exportieren…
# Context: Game menu item, PC Engine: reads the Tennokoe Bank save card from a file. Room: ~32 characters.
shell-menu-import-tennokoe-bank = Tennokoe Bank importieren…
# Context: Game menu item, PC Engine: writes the Tennokoe Bank save card to a file. Room: ~32 characters.
shell-menu-export-tennokoe-bank = Tennokoe Bank exportieren…
# Context: Game menu item, PC Engine: reads the Memory Base 128 from a file. Room: ~32 characters.
shell-menu-import-memory-base = Memory Base 128 importieren…
# Context: Game menu item, PC Engine: writes the Memory Base 128 to a file. Room: ~32 characters.
shell-menu-export-memory-base = Memory Base 128 exportieren…
# Context: Game menu item, GBA e-Reader only: reads a card file and swipes it; e-Reader is the product name. Room: ~24 characters.
shell-menu-scan-ereader-card = e-Reader-Karte einlesen…
# Context: Game menu and command palette item: shows which memory card is in each slot of the console. Room: ~24 characters.
shell-menu-memory-cards = Speicherkarten…
# Context: Heading of the memory cards of a game, in the Saves tab and as a window title. Room: ~24 characters.
memory-cards-title = Speicherkarten
# Context: Memory cards of a game (Saves tab and the window over the game): choice, the card that all games of the console share in this slot. Room: ~28 characters.
memory-cards-shared = Gemeinsame Karte
# Context: Memory cards of a game (Saves tab and the window over the game): choice, the shared card of another slot; $slot is its name, such as "Memory card slot 2". Room: ~40 characters.
memory-cards-shared-of = Gemeinsame Karte · { $slot }
# Context: Memory cards of a game (Saves tab and the window over the game): choice, nothing in the slot. Room: ~28 characters.
memory-cards-none = Keine Karte
# Context: Memory cards of a game (Saves tab and the window over the game): choice, makes an empty card and puts it in. Room: ~28 characters.
memory-cards-new = Neue Karte für dieses Spiel
# Context: Memory cards of a game (Saves tab and the window over the game): shown in place of a title when the chosen card is not known. Room: ~28 characters.
memory-cards-missing = Unbekannte Karte
# Context: Memory cards of a game (Saves tab and the window over the game): a card without a title; $number is an 8-digit hexadecimal identifier. Room: ~28 characters.
memory-cards-numbered = Karte { $number }
# Context: Memory cards of a game (Saves tab and the window over the game): button, reads a card from a file and puts it in. Room: ~14 characters.
memory-cards-import = Importieren…
# Context: Memory cards of a game (Saves tab and the window over the game): button, writes a copy of the card to a file. Room: ~14 characters.
memory-cards-export = Exportieren…
# Context: Memory cards of a game (Saves tab and the window over the game): below a new card, which the game or the console formats. Room: one line.
memory-cards-unformatted = Neue Karte. Noch ist nichts darauf gespeichert.
# Context: Memory cards of a game (Saves tab and the window over the game): how full the card is; $used and $free are counts of blocks, the unit of the console. Room: one line.
memory-cards-blocks = Blöcke: { $used } belegt, { $free } frei
# Context: Memory cards of a game (Saves tab and the window over the game): one save on the card; $title is the name that its game gave it, $blocks its size in blocks. Room: one line, cut at the end.
memory-cards-file = { $title } · { $blocks }
# Context: Memory cards of a game (Saves tab): button, deletes the chosen save from the card after a question. Room: ~14 characters.
memory-cards-delete = Löschen…
# Context: Memory cards of a game (Saves tab): button, copies the chosen save to the card named above it. Room: ~14 characters.
memory-cards-copy = Kopieren
# Context: Memory cards of a game (Saves tab): button, moves the chosen save to the card named above it after a question. Room: ~14 characters.
memory-cards-move = Verschieben…
# Context: Memory cards of a game (Saves tab): label of the list of cards that the chosen save can be copied or moved to. Room: ~28 characters.
memory-cards-other-card = Kopieren oder verschieben nach
# Context: Memory cards of a game (Saves tab): asked before a save is deleted; $title is the name of the save. Room: a paragraph.
memory-cards-delete-question = „{ $title }“ von dieser Karte löschen? Vorher kommt eine Kopie der ganzen Karte zu den Sicherungen.
# Context: Memory cards of a game (Saves tab): button that deletes the save, below memory-cards-delete-question. Room: ~14 characters.
memory-cards-delete-confirm = Löschen
# Context: Memory cards of a game (Saves tab): asked before a save is moved; $title is the name of the save, $card the title of the other card. Room: a paragraph.
memory-cards-move-question = „{ $title }“ auf „{ $card }“ verschieben? Danach ist der Spielstand nicht mehr auf dieser Karte. Vorher kommen Kopien beider Karten zu den Sicherungen.
# Context: Memory cards of a game (Saves tab): button that moves the save, below memory-cards-move-question. Room: ~14 characters.
memory-cards-move-confirm = Verschieben
# Context: Memory cards of a game (Saves tab): message after a save was deleted. Room: one line.
memory-cards-file-deleted = Spielstand gelöscht
# Context: Memory cards of a game (Saves tab): message after a save was copied. Room: one line.
memory-cards-file-copied = Spielstand kopiert
# Context: Memory cards of a game (Saves tab): message after a save was moved. Room: one line.
memory-cards-file-moved = Spielstand verschoben
# Context: Memory cards of a game (Saves tab): message, the card is in the console of a game that runs, so it does not change. Room: a paragraph.
memory-cards-busy = Ein laufendes Spiel benutzt diese Karte. Schließe das Spiel und versuche es noch einmal.
# Context: Memory cards of a game (Saves tab): message, the card changed since its saves were listed. Room: a paragraph.
memory-cards-file-gone = Dieser Spielstand ist nicht mehr auf der Karte. Sieh dir die Liste noch einmal an.
# Context: Memory cards of a game (Saves tab): message, the other card has a save with the same name. Room: a paragraph.
memory-cards-file-there = Die andere Karte hat diesen Spielstand schon. Lösche ihn dort zuerst.
# Context: Memory cards of a game (Saves tab): message, a card is new, and a game or the console formats it at the first save. Room: a paragraph.
memory-cards-file-new-card = Die andere Karte ist neu. Speichere zuerst aus einem Spiel darauf, damit sie formatiert wird.
# Context: Memory cards of a game (Saves tab): message, the save does not fit; $needed and $free are counts of blocks, the unit of the console. Room: a paragraph.
memory-cards-file-full = Die andere Karte ist zu voll. Der Spielstand braucht { $needed } Blöcke, und { $free } sind frei.
# Context: Memory cards of a game (Saves tab): message, the card or the save on it is damaged, so nothing was changed. Room: a paragraph.
memory-cards-file-damaged = Die Karte oder dieser Spielstand ist beschädigt. Es wurde nichts geändert.
# Context: Memory cards of a game (Saves tab and the window over the game): the card's own file does not have the size of a card. Room: a paragraph.
memory-cards-damaged = Diese Karte kann nicht benutzt werden. Ihre Datei hat die falsche Größe.
# Context: Memory cards of a game (Saves tab and the window over the game): the stored choice for the slot cannot be read. Room: a paragraph.
memory-cards-setting = Die für diesen Steckplatz gewählte Karte ist unbekannt. Wähle eine andere.
# Context: Memory cards of a game (Saves tab and the window over the game): message, the chosen card is already in another slot; $slot is that slot's name. Room: a paragraph.
memory-cards-in-use = Diese Karte steckt bereits in: { $slot }. Eine Karte kann nur in einem Steckplatz sein.
# Context: Memory cards of a game (Saves tab and the window over the game): message, the running console did not take the card; $slot is the slot's name. Room: a paragraph.
memory-cards-refused = Die Karte konnte nicht gewechselt werden in: { $slot }.
# Context: Memory cards of a game (Saves tab and the window over the game): message, the file to import has another size than a card; $found and $expected are counts of bytes. Room: a paragraph.
memory-cards-import-size = Diese Datei ist keine Speicherkarte für diese Konsole. Sie hat { $found } Bytes, eine Karte hat { $expected }.
# Context: Memory cards of a game (Saves tab and the window over the game): message, the file to import has the size of a card and other contents. Room: a paragraph.
memory-cards-import-other = Diese Datei ist keine Speicherkarte für diese Konsole. Die Größe stimmt, aber der Inhalt ist keine Karte.
# Context: Memory cards of a game (Saves tab and the window over the game): message after a copy of the card was written. Room: one line.
memory-cards-exported = Speicherkarte exportiert
# Context: Memory cards of a game (Saves tab and the window over the game): message, the copy cannot go into the folder of the program's own saves. Room: a paragraph.
memory-cards-export-live = Wähle einen anderen Ordner als den für Spielstände. Dort liegen die Karten, die TopEmu benutzt.
# Context: Memory cards of a game (Saves tab and the window over the game): message, a copy was asked for a slot without a card, or with a card that has no file yet. Room: a paragraph.
memory-cards-export-empty = In diesem Steckplatz gibt es keine Karte zum Exportieren, oder es ist noch nichts darauf gespeichert.
# Context: Message: a state was saved with other memory cards in the console; $number is the state's slot. Room: a paragraph.
memory-cards-state = Slot { $number } wurde mit anderen Speicherkarten in der Konsole gespeichert.
# Context: Message: a state was saved while a memory card slot was empty; $number is the state's slot, $slot the name of the card slot. Room: a paragraph.
memory-cards-state-empty = Slot { $number } wurde ohne Karte gespeichert in: { $slot }. Nimm die Karte heraus und lade erneut.
# Context: Message: a state was saved with another memory card; $number is the state's slot, $card the title of the card, $slot the name of the card slot. Room: a paragraph.
memory-cards-state-other = Slot { $number } wurde mit der Karte „{ $card }“ gespeichert in: { $slot }. Setze diese Karte ein und lade erneut.
# Context: Message: a state was saved with a memory card that is no longer there; $number is the state's slot, $slot the name of the card slot. Room: a paragraph.
memory-cards-state-missing = Slot { $number } wurde mit einer Karte gespeichert, die nicht mehr da ist, in: { $slot }.
# Context: Button below memory-cards-state-other: puts that memory card in and loads the state. Room: ~24 characters.
memory-cards-state-put-in = Einlegen und laden
# Context: Button below memory-cards-state-empty: takes the memory card out and loads the state. Room: ~24 characters.
memory-cards-state-take-out = Entnehmen und laden
# Context: Game menu and command palette item: shows the clock that the console or the cartridge keeps. Room: ~24 characters.
shell-menu-clock = Uhr…
# Context: Title of the Clock window over a game: the clock that the console or the cartridge keeps. Room: ~24 characters.
clock-title = Uhr
# Context: Clock window over a game: in place of the date, when the clock holds no real date. Room: ~32 characters.
clock-no-date = Kein gültiges Datum
# Context: Clock window over a game: a length of time, or a clock that counts days instead of a date. $days is a count, $time hours, minutes and seconds such as 04:05:06. Room: ~32 characters.
clock-span =
    { $days ->
        [one] { $days } Tag, { $time }
       *[other] { $days } Tage, { $time }
    }
# Context: Clock window over a game: where the date came from when the game started. $source is host (the time of this computer), fixed (the fixed date of the settings) or entered (a date typed by the player). Room: one line.
clock-source =
    { $source ->
        [host] Beim Start: Systemzeit
        [fixed] Beim Start: festes Datum
       *[entered] Beim Start: eingegebenes Datum
    }
# Context: Clock window over a game: how long the game was closed, which its saved clock caught up at the start; $span is clock-span. Room: one line.
clock-away = Beim Start vorgestellt um: { $span }
# Context: Clock window over a game: button, sets the clock to the time of this computer. Room: ~32 characters.
clock-set-now = Auf jetzt stellen
# Context: Clock window over a game: label of the field where the player types a date and a time. Room: ~32 characters.
clock-set-label = Datum und Uhrzeit
# Context: Clock window over a game: button beside that field, sets the clock to the typed date. Room: ~14 characters.
clock-set = Stellen
# Context: Clock window over a game: below the field when it does not hold a date; $example is a date in the form that the field takes. Room: one line.
clock-set-form = Datum eingeben wie { $example }
# Context: Clock window over a game: label of the number and the unit of time to advance the clock by. Room: ~32 characters.
clock-advance-label = Vorstellen um
# Context: Clock window over a game: button, moves the clock ahead by that time. Room: ~14 characters.
clock-advance = Vorstellen
# Context: Clock window over a game: choice of the unit beside the number to advance by. $unit is minutes, hours or days. Room: ~12 characters.
clock-unit =
    { $unit ->
        [minutes] Minuten
        [hours] Stunden
       *[days] Tage
    }
# Context: Clock window over a game: message, the running game did not take the change: a movie plays, or the session allows no changes. Room: a paragraph.
clock-refused = Die Uhr konnte nicht geändert werden. Ein Film oder die Regeln dieser Sitzung lassen es nicht zu.
# Context: Message after a start: the clock of this computer is earlier than at the last save, so the clock of the game did not move. Room: a paragraph.
clock-notice-went-back = Die Uhr dieses Computers steht vor dem Zeitpunkt des letzten Speicherns. Die Uhr des Spiels läuft dort weiter, wo sie war.
# Context: Message after a start: the save has a clock but does not say when it was written. "Clock" is the title of the window. Room: a paragraph.
clock-notice-no-stamp = Dieser Spielstand sagt nicht, wann er geschrieben wurde. Die Uhr des Spiels läuft daher ab ihrem eigenen Datum weiter. Mit Spiel → Uhr lässt sie sich auf jetzt stellen.
# Context: Game menu and command palette item, only while the saves of the game no longer reach their file: writes the present ones to it. save-detached-loaded and save-detached-replaced quote it. Room: ~28 characters.
shell-menu-keep-saves = Diese Speicherdaten behalten
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: nothing is in it yet. Room: one line.
console-memory-new = Wie neu. Darin ist noch nichts gespeichert.
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: what it is. Room: two lines.
console-memory-shared = Diesen Speicher behält die Konsole. Alle ihre Spiele teilen ihn.
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: button, asks before it erases. Room: ~20 characters.
console-memory-reset = Zurücksetzen…
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: the question before the reset, above console-memory-confirm and console-memory-cancel. Room: a paragraph.
console-memory-question = Löschen, was diese Konsole für alle ihre Spiele behält? Eine Kopie kommt in die Sicherungen. Daten in Modulen, auf Karten und in Zuständen bleiben.
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: button, erases it. Room: ~14 characters.
console-memory-confirm = Löschen
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: button, leaves it as it is. Room: ~14 characters.
console-memory-cancel = Abbrechen
# Context: Message after the memory of a console was erased. Room: one line.
console-memory-done = Der Speicher der Konsole ist wie neu
# Context: Message: the memory of a console cannot be erased while a game runs on it. Room: a paragraph.
console-memory-in-use = Ein laufendes Spiel benutzt diesen Speicher. Schließe das Spiel und versuche es dann erneut.
# Context: Help menu check item that switches between the Player and the Developer view. Room: ~24 characters.
shell-menu-developer-tools = Entwicklerwerkzeuge
# Context: What a screen reader says about the Developer tools check item. Read by screen readers only.
shell-menu-developer-tools-description = Zeigt den Debugger, Einzelbildschritte, die Anzeigen und die Entwicklerwerkzeuge.
# Context: Shortcut column of the View menu's Hide interface item: Escape brings the interface back. Room: ~12 characters.
shell-menu-hide-interface-shortcut = Esc beendet
# Context: What a screen reader says about the Hide interface item. Read by screen readers only.
shell-menu-hide-interface-description = Blendet die Oberfläche für Aufnahmen aus. Drücke Escape, um sie zurückzuholen.
# Context: View menu check item that shows or hides the toolbar. Room: ~16 characters.
shell-menu-toolbar = Werkzeugleiste
# Context: View menu, why the Toolbar check item is ticked and cannot be changed in fullscreen: tooltip and accessible description. Room: one line.
shell-menu-toolbar-fullscreen = Im Vollbild erscheint die Werkzeugleiste immer zusammen mit der Menüleiste.
# Context: View menu check item that shows or hides the cheats panel. Room: ~16 characters.
shell-menu-cheats = Cheats
# Context: View menu check item, Developer view only, that shows or hides the performance panel. Room: ~16 characters.
shell-menu-performance = Leistung
# Context: Game menu submenu for local link cable sessions.
shell-menu-link-consoles = Konsolen verbinden
# Context: Command palette action. $console is the console name. Room: ~30 characters.
shell-palette-link-console = { $console } verbinden
# Context: Game menu item that links two Game Gears by their link cable, each with a cartridge. Room: ~24 characters.
shell-menu-link-game-gears = Zwei Game Gears verbinden
# Context: Game menu submenu while two Game Gears are linked: which one's sound plays. Room: ~16 characters.
shell-menu-audio-focus = Audiofokus
# Context: Radio item of Audio focus: the sound of the left Game Gear. Room: ~24 characters.
shell-menu-game-gear-a-left = Game Gear A (links)
# Context: Radio item of Audio focus: the sound of the right Game Gear. Room: ~24 characters.
shell-menu-game-gear-b-right = Game Gear B (rechts)
# Context: View menu submenu while two Game Gears are linked: which screens are shown. Room: ~24 characters.
shell-menu-game-gear-screens = Game Gear: Bildschirme
# Context: Radio item of Game Gear screens: both screens next to each other. Room: ~24 characters.
shell-menu-side-by-side = Nebeneinander
# Context: Radio item of Game Gear screens: the left Game Gear's screen alone. Room: ~24 characters.
shell-menu-game-gear-a-only = Nur Game Gear A
# Context: Radio item of Game Gear screens: the right Game Gear's screen alone. Room: ~24 characters.
shell-menu-game-gear-b-only = Nur Game Gear B
# Context: View menu submenu, enabled while a 32X game runs: which pictures the window shows. Room: ~24 characters.
shell-menu-mars-view = 32X-Videoansicht
# Context: Radio item of 32X video view: the mixed picture, as a TV shows it. Room: ~24 characters.
shell-mars-view-composite = Gemischt
# Context: Radio item of 32X video view: the Mega Drive's own layer alone. Room: ~24 characters.
shell-mars-view-mega-drive = Nur Mega Drive
# Context: Radio item of 32X video view: the 32X's own layer alone. Room: ~24 characters.
shell-mars-view-mars = Nur 32X
# Context: Radio item of 32X video view: the Mega Drive and 32X layers next to each other. Room: ~24 characters.
shell-mars-view-side-by-side = Nebeneinander
# Context: Check item of 32X video view, shown with the side-by-side view: adds the mixed picture as a third pane. Room: ~32 characters.
shell-mars-view-composite-pane = Nebeneinander + gemischt
# Context: Caption painted over the third pane of the 32X side-by-side view: the mixed picture. The other panes say Mega Drive and 32X, never translated. Room: ~12 characters.
shell-mars-pane-composite = Gemischt
# Context: Line in the middle of the game area until the game draws its first picture. Room: one line.
shell-waiting-first-frame = Warte auf das erste Bild…
# Context: Line under Record performance in the Debug menu and in the performance panel while recording; $seconds is the time recorded so far, of 120. Room: ~16 characters.
shell-recording-progress = ● { $seconds } s / 120 s

## Mouse and keyboard capture (UX-B1).

# Context: Menu bar title while the emulated mouse holds the pointer. Room: ~16 characters.
shell-menu-mouse-captured = Maus gefangen
# Context: Menu bar title of the mouse menu while a game with a mouse runs and the pointer is free. Room: ~16 characters.
shell-menu-mouse-input = Mauseingabe
# Context: Help line in the mouse menu while the pointer is captured. Ctrl+Shift+M is a key name and stays as it is. Room: one line.
shell-mouse-release-help = Strg+Umschalt+M gibt die Maus frei.
# Context: Help line in the mouse menu while the pointer is free. Ctrl+Shift+M is a key name and stays as it is. Room: one line.
shell-mouse-capture-help = Strg+Umschalt+M fängt die Maus in diesem Fenster.
# Context: Help line in the mouse menu: how the emulated mouse's buttons map. Mega Mouse is a product name. Room: a short paragraph.
shell-mouse-buttons-help = Linke und rechte Maustaste sind die Maustasten. Mega Mouse nutzt auch die mittlere Taste. Enter drückt Start, wenn kein Pad diese Taste belegt.
# Context: Mouse menu item that gives the pointer back to the desktop. Room: ~24 characters.
shell-menu-release-mouse = Maus freigeben
# Context: Mouse menu item that gives the pointer to the emulated mouse. Room: ~24 characters.
shell-menu-capture-mouse = Maus fangen
# Context: Menu bar title while the emulated Mega Drive keyboard holds the keyboard. Room: ~20 characters.
shell-menu-keyboard-captured = Tastatur gefangen
# Context: Menu bar title of the keyboard menu while a game with an emulated keyboard runs and the keyboard is free. Room: ~20 characters.
shell-menu-keyboard-input = Tastatureingabe
# Context: Menu bar title of the SC-3000 keyboard menu. SC-3000 is a computer's name, never translated. Room: ~20 characters.
shell-menu-sc3000-input = SC-3000-Eingabe
# Context: Keyboard menu item that gives the keyboard back to the interface, Mega Drive keyboard; the key names stay as they are. Room: ~32 characters.
shell-menu-release-keyboard-md = Tastatur freigeben (Strg+Alt+Esc)
# Context: Keyboard menu item that gives the keyboard back to the interface, SC-3000; the key name stays as it is. Room: ~32 characters.
shell-menu-release-keyboard = Tastatur freigeben (Esc)
# Context: Keyboard menu item that gives the keyboard to the emulated computer. Room: ~24 characters.
shell-menu-capture-keyboard = Tastatur fangen
# Context: Chip over the bottom of the picture while the emulated mouse holds the pointer. Room: ~16 characters.
shell-capture-mouse-captured = Maus gefangen
# Context: Chip over the bottom of the picture for a few seconds after a game with a mouse starts. Room: ~16 characters.
shell-capture-mouse-available = Maus verfügbar
# Context: Hint above the Mouse captured chip. Ctrl+Shift+M is a key name and stays as it is. Room: one line.
shell-capture-mouse-release-hint = Strg+Umschalt+M gibt die Maus frei
# Context: Hint above the Mouse available chip. Ctrl+Shift+M is a key name and stays as it is. Room: one line.
shell-capture-mouse-capture-hint = Strg+Umschalt+M fängt die Maus
# Context: Chip over the bottom of the picture while the emulated keyboard holds the keyboard. Room: ~20 characters.
shell-capture-keyboard-captured = Tastatur gefangen
# Context: Hint above the Keyboard captured chip. Ctrl+Alt+Esc is a key name and stays as it is. Room: one line.
shell-capture-keyboard-release-hint = Strg+Alt+Esc gibt die Tastatur frei
# Context: Hotkey name on the Hotkeys page and command palette for toggling typing mode. Room: ~24 characters.
shell-hotkey-type-in-game = Im Spiel tippen
# Context: Menu bar, quick menu, palette and panel button to start typing on a guest keyboard. Room: ~24 characters.
shell-menu-type-in-game = Im Spiel tippen
# Context: Menu, quick menu and palette item to start typing on one of two guest keyboards. Room: ~40 characters.
shell-menu-type-in-game-device = Im Spiel tippen — { $device }
# Context: Menu bar item to leave typing mode; $keys is the release shortcut. Room: ~40 characters.
shell-menu-stop-typing = Tippen beenden ({ $keys })
# Context: Palette, quick menu and panel button to leave typing mode. Room: ~28 characters.
shell-menu-stop-typing-plain = Tippen im Spiel beenden
# Context: Palette and quick menu item to stop typing on one of two keyboards. Room: ~40 characters.
shell-menu-stop-typing-device = Tippen beenden — { $device }
# Context: Menu bar item to stop typing on one of two keyboards; $keys is the release shortcut. Room: ~48 characters.
shell-menu-stop-typing-device-keys = Tippen beenden — { $device } ({ $keys })
# Context: Status chip over the game while typing mode is active; $device names the guest keyboard. Room: ~32 characters.
shell-typing-active = Tippen: { $device }
# Context: Help line under the typing-mode chip; $keys names the release chord or Esc. Room: ~56 characters.
shell-typing-release-hint = { $keys } oder Tastatur-Menü beendet Tippen
# Context: Combined release keys when plain Esc also leaves typing mode; $chord is Ctrl+Alt+Esc or Control+Option+Esc. Room: ~32 characters.
shell-typing-keys-escape = Esc oder { $chord }

## Disc menu and Achievements item (UX-B1).

# Context: Disc submenu item that opens the console's disc tray. Room: ~16 characters.
shell-menu-open-tray = Lade öffnen
# Context: Disc submenu item that closes the console's disc tray. Room: ~16 characters.
shell-menu-close-tray = Lade schließen
# Context: Game menu submenu for Famicom Disk System disk-side controls. Room: ~12 characters.
shell-menu-disk = Disk
# Context: FDS Disk submenu item that ejects the disk. Room: ~16 characters.
shell-menu-eject-disk = Disk auswerfen
# Context: FDS Disk submenu item that inserts the selected disk side. Room: ~16 characters.
shell-menu-insert-disk = Disk einlegen
# Context: FDS Disk submenu item fallback for a disk side without a custom label; $number counts from 1. Room: ~16 characters.
shell-menu-disk-side = Seite { $number }
# Context: Tooltip of a disabled FDS disk side while a disk is still inserted. Room: one line.
shell-menu-fds-side-closed = Disk auswerfen, um die Seite zu wechseln.
# Context: Disc submenu, Mega LD only: the LaserDisc sides to turn to. Room: ~16 characters.
shell-menu-flip-side = Seite wenden
# Context: Tooltip of the disabled Flip side submenu while the tray is closed. Room: one line.
shell-menu-flip-side-closed = Öffne die Lade, um die Seite zu wechseln.
# Context: Disc submenu item for the disc or side now in the tray; $title is its name from the disc set. Room: ~32 characters.
shell-menu-disc-selected = { $title } ✓
# Context: Disc submenu item, and status line chip, for an empty tray. Room: ~16 characters.
shell-menu-no-disc = Keine Disc
# Context: Disabled Disc submenu item while no disc set is open. Room: ~16 characters.
shell-menu-disc-placeholder = Disc…
# Context: Tooltip of the disabled Disc… item on a Mega LD. MMI is a file type, never translated. Room: one line.
shell-menu-disc-mega-ld-hint = Öffne eine MMI-Datei, um eine LaserDisc abzuspielen.
# Context: Tooltip of the disabled Disc… item on a Mega CD. M3U is a file type, never translated. Room: one line.
shell-menu-disc-mega-cd-hint = Öffne ein Disc-Image oder eine M3U-Playlist, um eine neue Sitzung für das Mega CD mit diesem Disc-Satz zu starten.
# Context: Disc submenu item and status line chip for a disc of a set without its own name; $number counts from 1. Room: ~16 characters.
shell-menu-disc-number = Disc { $number }
# Context: Disabled Game menu item when RetroAchievements cannot run in this session. Room: ~32 characters.
shell-menu-achievements-unavailable = Erfolge (nicht verfügbar)
# Context: Tooltip and screen reader description of Achievements (Unavailable). Room: one line.
shell-menu-achievements-unavailable-reason = RetroAchievements ist in dieser Sitzung nicht verfügbar.
# Context: Game menu item while signed out of RetroAchievements. Room: ~32 characters.
shell-menu-achievements-signed-out = Erfolge (abgemeldet)
# Context: Tooltip and screen reader description of Achievements (Signed out). Room: one line.
shell-menu-achievements-signed-out-reason = Melde dich unter Einstellungen → RetroAchievements an.

## Debug menu (UX-B1).

# Context: Quiet line in the Debug menu while a Mega CD game runs: what that session cannot do. Room: one line.
shell-debugger-notice-mega-cd = Zurückspulen, Run-Ahead und Debugger nicht verfügbar.
# Context: Quiet line in the Debug menu while a 32X CD game runs with the Accurate profile. Room: one line.
shell-debugger-notice-32x-cd = Zurückspulen und Run-Ahead nicht verfügbar.
# Context: Quiet line in the Debug menu while a 32X CD game runs without the Accurate profile. Accurate is the name of an accuracy setting. Room: one line.
shell-debugger-notice-32x-cd-exact = Der Debugger für 32X CD erfordert Präzise.
# Context: Quiet line in the Debug menu while a Mega LD game runs. Room: one line.
shell-debugger-notice-mega-ld = Debugger für Mega LD nicht verfügbar.
# Context: Debug menu item and command palette row that opens the video chip's colour palette viewer. VDP is a chip name, never translated. Room: ~32 characters.
shell-viewer-palette = VDP-Palette
# Context: Debug menu item and command palette row: the Mega Drive VDP's tile viewer. VDP and VRAM are chip names. Room: ~32 characters.
shell-viewer-tiles = VDP-VRAM-Kacheln
# Context: Debug menu item and command palette row: the Mega Drive VDP's background plane viewer. Room: ~32 characters.
shell-viewer-planes = VDP-Ebenen
# Context: Debug menu item and command palette row: the VDP's sprite viewer. Room: ~32 characters.
shell-viewer-sprites = VDP-Sprites
# Context: Debug menu item and command palette row: the Mega Drive VDP's register viewer. VSRAM is a memory's name. Room: ~32 characters.
shell-viewer-registers = VDP-Register und VSRAM
# Context: Debug menu item and command palette row: the Master System VDP's pattern viewer. Room: ~32 characters.
shell-viewer-sms-tiles = VDP-VRAM-Muster
# Context: Debug menu item and command palette row: the Master System VDP's name table viewer. Room: ~32 characters.
shell-viewer-sms-planes = VDP-Namenstabelle
# Context: Debug menu item and command palette row: the Master System VDP's register viewer. Room: ~32 characters.
shell-viewer-sms-registers = VDP-Register

## Hotkey actions: menu items, the command palette and the Hotkeys page (UX-B1).

# Context: Hotkey action and menu item that restarts the game, as the console's reset button does. Room: ~32 characters.
shell-hotkey-reset = Reset
# Context: Hotkey action that pauses or resumes the game. Room: ~32 characters.
shell-hotkey-toggle-pause = Pause / Weiter
# Context: Hotkey action and Debug menu item that runs the paused game for one frame. Room: ~32 characters.
shell-hotkey-advance-frame = Einzelbild weiter
# Context: Hotkey action and Debug menu item that steps the game back by one field (half a frame). Room: ~32 characters.
shell-hotkey-rewind-field = Ein Halbbild zurückspulen
# Context: Hotkey action that loads the selected state slot. Room: ~32 characters.
shell-hotkey-load-slot = Gewählten Slot laden
# Context: Hotkey action that saves to the selected state slot. Room: ~32 characters.
shell-hotkey-save-slot = In gewählten Slot speichern
# Context: Hotkey action that selects the previous state slot. Room: ~32 characters.
shell-hotkey-previous-slot = Vorheriger Slot
# Context: Hotkey action that selects the next state slot. Room: ~32 characters.
shell-hotkey-next-slot = Nächster Slot
# Context: Hotkey action and Debug menu item that lets the game run on from a debugger stop. Room: ~32 characters.
shell-hotkey-continue = Fortfahren
# Context: Hotkey action and Debug menu item that runs one CPU instruction. Room: ~32 characters.
shell-hotkey-step-instruction = Einzelne Anweisung
# Context: Hotkey action that saves a screenshot. Room: ~32 characters.
shell-hotkey-screenshot = Screenshot aufnehmen
# Context: Hotkey action: rewinds while the key is held. Room: ~32 characters.
shell-hotkey-rewind-hold = Zurückspulen (halten)
# Context: Hotkey action: fast-forwards while the key is held. Room: ~32 characters.
shell-hotkey-fast-forward-hold = Vorspulen (halten)
# Context: Hotkey action: turns fast-forward on or off. Room: ~32 characters.
shell-hotkey-fast-forward-toggle = Vorspulen (umschalten)
# Context: Hotkey action: reloads the Justifier light gun. Justifier is a product name. Room: ~32 characters.
shell-hotkey-justifier-reload = Justifier nachladen
# Context: Hotkey action that raises the volume. Room: ~32 characters.
shell-hotkey-volume-up = Lauter
# Context: Hotkey action that lowers the volume. Room: ~32 characters.
shell-hotkey-volume-down = Leiser
# Context: Hotkey action that steps through the 32X video views. Room: ~32 characters.
shell-hotkey-cycle-32x-view = 32X-Videoansicht wechseln
# Context: Hotkey action and Console menu item: the Atari 2600's Game Reset switch, the 7800's Reset switch. Room: ~40 characters.
shell-hotkey-console-game-reset = Atari Game Reset
# Context: Hotkey action and Console menu item: the Select switch of the Atari 2600 and 7800. Room: ~40 characters.
shell-hotkey-console-select = Atari Select
# Context: Hotkey action: flips the Atari 2600's TV type switch between Color and black and white. Room: ~40 characters.
shell-hotkey-console-tv-type = Atari 2600 TV-Typ (Farbe / S/W)
# Context: Hotkey action: flips the left difficulty switch of the Atari 2600 or 7800. Room: ~40 characters.
shell-hotkey-console-left-difficulty = Atari linke Schwierigkeit (A / B)
# Context: Hotkey action: flips the right difficulty switch of the Atari 2600 or 7800. Room: ~40 characters.
shell-hotkey-console-right-difficulty = Atari rechte Schwierigkeit (A / B)
# Context: Hotkey action and Console menu item: the Atari 7800's Pause button, which the game reads. It does not pause the emulator. Room: ~40 characters.
shell-hotkey-console-pause = Atari 7800 Pause
# Context: Hotkey action and Game menu item: the Neo Geo Pocket's Power switch, which ends the game. Room: ~32 characters.
shell-hotkey-pocket-power = Neo Geo Pocket Ein/Aus
# Context: Hotkey action and Game menu item: the Neo Geo arcade cabinet's first coin slot. Room: ~32 characters.
shell-hotkey-neogeo-coin1 = Neo Geo Münze 1
# Context: Hotkey action and Game menu item: the Neo Geo arcade cabinet's second coin slot. Room: ~32 characters.
shell-hotkey-neogeo-coin2 = Neo Geo Münze 2
# Context: Hotkey action and Game menu item: the Neo Geo arcade board's Test switch. Room: ~32 characters.
shell-hotkey-neogeo-test = Neo Geo Testschalter
# Context: Hotkey action and Game menu item: the Neo Geo arcade cabinet's Service button. Room: ~32 characters.
shell-hotkey-neogeo-service = Neo Geo Servicetaste
# Context: Hotkey action: makes screen 1 of the compare view wait while the other plays, or lets it play again. Room: ~32 characters.
shell-hotkey-compare-hold-one = Vergleich: Bildschirm 1 wartet
# Context: Hotkey action: the same for screen 2. Room: ~32 characters.
shell-hotkey-compare-hold-two = Vergleich: Bildschirm 2 wartet
# Context: Hotkey action: runs one frame of screen 1 of the compare view while paused. Room: ~32 characters.
shell-hotkey-compare-advance-one = Vergleich: Bildschirm 1 weiter
# Context: Hotkey action: the same for screen 2. Room: ~32 characters.
shell-hotkey-compare-advance-two = Vergleich: Bildschirm 2 weiter
# Context: Hotkey action: enters or leaves fullscreen. Room: ~32 characters.
shell-hotkey-fullscreen = Vollbild

## Toolbar (UX-B1).

# Context: What a screen reader says for the toolbar. Read by screen readers only.
shell-toolbar-region = Emulatorbefehle
# Context: Toolbar button that opens the game file picker. The Game menu item says the same with an ellipsis. Room: ~12 characters under the icon.
shell-toolbar-open-game = Spiel öffnen
# Context: Toolbar button that opens the settings of the running or selected game. Room: ~14 characters under the icon.
shell-toolbar-game-settings = Spieleinstellungen
# Context: Toolbar button that opens the global Settings window. Room: ~12 characters under the icon.
shell-toolbar-settings = Einstellungen
# Context: What a screen reader says for the toolbar's Settings button. Read by screen readers only.
shell-toolbar-open-settings-name = Einstellungen öffnen
# Context: What a screen reader says for the toolbar's Game settings button. Read by screen readers only.
shell-toolbar-open-game-settings-name = Spieleinstellungen öffnen
# Context: Tooltip of the disabled Game settings button with no game running and none selected. Room: one line.
shell-toolbar-game-settings-needs-game = Starte ein Spiel oder wähle eines in der Bibliothek, um seine Einstellungen zu ändern.
# Context: Tooltip of the disabled Game settings button while a disc player runs with no disc. Room: one line.
shell-toolbar-game-settings-no-disc = Ein Player ohne Disc hat keine Spieleinstellungen.
# Context: Tooltip of the disabled Rewind button while a companion disc plays. Room: one line.
shell-toolbar-rewind-unavailable = Zurückspulen ist mit einer Begleit-Disc nicht verfügbar.
# Context: Tooltip of a toolbar button held down to act; $title is the button's name, $key the key that does the same, never translated. Room: one line.
shell-toolbar-hint-hold = { $title } ({ $key } halten)
# Context: Tooltip of a toolbar button; $title is the button's name, $key the key that does the same, never translated. Room: one line.
shell-toolbar-hint-key = { $title } ({ $key })
# Context: What a screen reader says about the Rewind buttons of the toolbar and the compare view. Read by screen readers only.
shell-rewind-hold-description = Halten zum Zurückspulen. Mit Enter auslösen, um ein Halbbild zurückzugehen.
# Context: Tooltip and screen reader description of the disabled Save state command while the game is stopped inside a frame in the debugger. Advance frame names the Debug menu item. Room: one line.
shell-save-needs-picture = Speichern braucht ein fertiges Bild. Wähle zuerst Einzelbild weiter.
# Context: The same reason inside the State slots dialog, under its buttons. Room: two lines.
shell-save-needs-picture-in-picker = Speichern braucht ein fertiges Bild. Schließe diesen Dialog und wähle Einzelbild weiter.

## Status line chips (UX-B1). A chip is a few words; its description is the tooltip and what a screen reader says.

# Context: Status line chip while a game loads; $title is the game's title. Room: ~40 characters with the title.
shell-chip-loading = Lade { $title }…
# Context: Status line chip while a game takes more than a second to load; $title is the game's title, $seconds whole seconds. Room: ~40 characters with the title.
shell-chip-loading-seconds = Lade { $title }… { $seconds } s
# Context: Description of the Loading chip; $title is the game's title. Room: a sentence or two.
shell-chip-loading-description = { -product-name } bereitet { $title } vor. Es startet, sobald es bereit ist, oder ein Dialog erklärt, warum es nicht ging.
# Context: Status line chip while a game waits for a file that a cloud service (iCloud, OneDrive) downloads; $title is the game's title, $seconds whole seconds, $file the file's name, never translated. Room: ~60 characters with the names.
shell-chip-loading-cloud = Lade { $title }… { $seconds } s, { $file } wird aus der Cloud geladen
# Context: Description of the same chip; $file is the file's name, $title the game's title. Room: a sentence or two.
shell-chip-loading-cloud-description = { $file } liegt nur in der Cloud, nicht auf diesem Computer. { $title } startet, sobald der Download fertig ist.
# Context: Description of the Cancel launch button beside the Loading chip; $title is the game's title. Room: a sentence or two.
shell-chip-cancel-launch-description = Nicht länger auf { $title } warten. Das laufende Spiel läuft weiter.
# Context: Status line chip after writes of the game's save memory failed; $count is how many. Room: ~32 characters.
shell-chip-save-failures = { $count ->
        [one] Spielspeicher: 1 Schreibfehler
       *[other] Spielspeicher: { $count } Schreibfehler
    }
# Context: Description of the Save RAM chip; $count is how many writes failed. Room: a sentence or two.
shell-chip-save-failures-description = { $count ->
        [one] Der letzte Schreibvorgang in den Spielspeicher ist fehlgeschlagen. Er wird wiederholt.
       *[other] Die letzten { $count } Schreibvorgänge in den Spielspeicher sind fehlgeschlagen. Sie werden wiederholt.
    }
# Context: Status line chip when the chosen shader was turned off after a failure. Room: ~16 characters.
shell-chip-shader-off = Shader aus
# Context: Description of the Shader off chip; $reason is a sentence saying why, View and Turn the shader back on name the menu and its item. Room: a sentence or two.
shell-chip-shader-off-description = { $reason } Ansicht, Shader wieder einschalten, versucht es erneut.
# Context: Status line chip while a different sound mix or a muted sound source is chosen. Room: ~16 characters.
shell-chip-audio-mix = Audiomix
# Context: Description of the Audio mix chip. Room: one sentence.
shell-chip-audio-mix-description = Ein anderes Mix-Profil oder eine stummgeschaltete Quelle ist aktiv.
# Context: Status line chip while integrity mode is on (no debugger, no state edits). Room: ~16 characters.
shell-chip-integrity = Integritätsmodus
# Context: Description of the Integrity mode chip. Room: one sentence.
shell-chip-integrity-description = Laden, Zurückspulen und Hack-Änderungen werden abgelehnt.
# Context: Status line chip, Developer view: the selected state slot; $slot is its number. Also the notice when the slot changes. Room: ~10 characters.
shell-chip-slot = Slot { $slot }
# Context: Description of the Slot chip. Room: one sentence.
shell-chip-slot-description = Der gewählte Speicher-Slot.
# Context: Status line chip when the preferred video backend failed and another draws; $backend is its name (Vulkan, Metal…), never translated. Room: ~24 characters.
shell-chip-video-fallback = Video { $backend } (Ersatz)
# Context: Description of the video fallback chip; $backend is the backend's name. Room: a sentence or two.
shell-chip-video-fallback-description = Das bevorzugte Video-Backend ist fehlgeschlagen. Es wird mit { $backend } gezeichnet.
# Context: Status line chip, Developer view: the video backend; $backend is its name, never translated. Room: ~20 characters.
shell-chip-video = Video { $backend }
# Context: Description of the video chip; $backend is the backend's name. Room: one sentence.
shell-chip-video-description = Es wird mit { $backend } gezeichnet.
# Context: Status line chip for a cartridge's bank-switching scheme (Atari 2600); $short is the scheme's name, never translated, $source where it came from (below). Room: ~32 characters.
shell-chip-scheme = Schema { $short } · { $source }
# Context: Status line chip for a cartridge's board; $short names its chips (SRAM, EEPROM), never translated, $source where the reading came from (below). Room: ~32 characters.
shell-chip-board = Platine { $short } · { $source }
# Context: Description of the board chip; $board names the whole board, $source says how it was identified (below, lowercase). Room: a sentence.
shell-chip-board-description = Modulplatine: { $board }, { $source }.
# Context: Status line chip after external debug edits changed the running session. Room: ~16 characters.
shell-chip-debug-modified = Debug-geändert
# Context: Description of the Debug-modified chip. Room: one sentence.
shell-chip-debug-modified-description = Externe Debug-Änderungen haben diese Sitzung verändert.
# Context: Status line chip, a short abbreviation for "debugger", while the debugger can stop the game. Room: ~4 characters.
shell-chip-debugger-armed = DBG
# Context: Description of the DBG chip. Room: one sentence.
shell-chip-debugger-armed-description = Der Debugger ist scharf: Ein Haltepunkt oder Schritt kann das Spiel anhalten.
# Context: Status line chip while a movie records; $turn counts the recorded fields. Room: ~12 characters.
shell-chip-movie = REC { $turn }
# Context: Description of the movie chip; $turn is the number of recorded fields and $rerecords how often the player went back and recorded again. Room: two lines.
shell-chip-movie-description = Film wird aufgenommen: { $turn } Halbbilder, { $rerecords } Neuaufnahmen. Auswählen, um ihn zu beenden und zu speichern.
# Context: Added to the description of the movie chip after a debugger write. Room: one sentence.
shell-chip-movie-tainted = Der Debugger hat das Spiel während dieser Aufnahme verändert.
# Context: Status line chip while a movie plays; $turn counts the fields played. Room: ~12 characters.
shell-chip-movie-playing = PLAY { $turn }
# Context: Description of the chip while a movie plays; $turn of $end fields, $rerecords how often it was recorded again. Room: two lines.
shell-chip-movie-playing-description = Film läuft: Halbbild { $turn } von { $end }, { $rerecords } Neuaufnahmen. Auswählen, um ihn zu beenden.
# Context: Status line chip while the game is paused at the end of a movie. Room: ~12 characters.
shell-chip-movie-ended = FILMENDE
# Context: Description of that chip; $end is the number of fields. Room: one sentence.
shell-chip-movie-ended-description = Der Film endete nach { $end } Halbbildern. Setze fort, um weiterzuspielen.
# Context: Added to the description of the movie chip after the game went another way than the movie. Room: one sentence.
shell-chip-movie-diverged = Das Spiel ist vom Film abgewichen.
# Context: Added to the description of the movie chip when the game is not compared with the movie. Room: one sentence.
shell-chip-movie-unchecked = Das Spiel wird nicht mit dem Film verglichen.
# Context: Status line chip: how much rewind history is kept; $seconds has one decimal. Room: ~20 characters.
shell-chip-rewind = Zurückspulen { $seconds } s
# Context: Status line chip while rewinding: the history left; $seconds has one decimal. Room: ~20 characters.
shell-chip-rewinding = Spult zurück { $seconds } s
# Context: Status line chip when the rewind memory budget shortened the history; $seconds has one decimal. Room: ~28 characters.
shell-chip-rewind-limited = Zurückspulen { $seconds } s · RAM-Limit
# Context: Status line chip while rewinding a history the memory budget shortened; $seconds has one decimal. Room: ~28 characters.
shell-chip-rewinding-limited = Spult zurück { $seconds } s · RAM-Limit
# Context: Description of the rewind chip. Room: one sentence.
shell-chip-rewind-description = Verbleibende Zeit zum Zurückspulen.
# Context: Description of the rewind chip when the memory budget shortened the history. Room: one sentence.
shell-chip-rewind-limited-description = Das RAM-Budget fürs Zurückspulen hat den verfügbaren Verlauf gekürzt.
# Context: Status line chip while fast-forward runs with no speed cap and no measurement yet. FF abbreviates fast-forward. Room: ~16 characters.
shell-chip-fast-forward-unlimited = FF unbegrenzt
# Context: Status line chip while fast-forward runs; $speed is the speed multiple (2.5). FF abbreviates fast-forward. Room: ~10 characters.
shell-chip-fast-forward = FF ×{ $speed }
# Context: Description of the fast-forward chip. Room: one sentence.
shell-chip-fast-forward-description = Vorspulen ist an.
# Context: Description of the Accuracy workaround chips; $names lists the workarounds by id and title, never translated. Room: a paragraph.
shell-chip-accuracy-workarounds-description = Der Emulator hat Näherungen für Verhalten genutzt, das noch an echter Hardware gemessen werden muss. { $names }.
# Context: Description of the idle chips (Ready, the game count). Room: one sentence.
shell-chip-idle-description = Es läuft kein Spiel.
# Context: Status line chip, Developer view, with no game running. Room: ~10 characters.
shell-chip-ready = Bereit
# Context: Status line chip on a console whose games start with buttons on its own case. It must be true at any moment, so it does not say that the console waits. $buttons lists them with the key that presses each, as in "Time (1): A · Start (4): Enter". Choosing the chip opens the Console controls window. Room: ~50 characters besides the list.
shell-chip-start-buttons = Konsolentasten: { $buttons }
# Context: The same chip in a narrow window. Room: ~24 characters.
shell-chip-start-buttons-short = Konsolentasten
# Context: Description of that chip. "Console controls" is the window of console-panel-title. Room: two sentences.
shell-chip-start-buttons-description = Die Konsole startet ihre Spiele mit den Tasten am Gehäuse. Auswählen, um „Konsolenregler“ zu öffnen: Dort stehen alle Belegungen, und die Maus drückt die Tasten.
# Context: Status chip for a keyboard or keypad. $keys names the bound host keys, $panel the panel that opens on click. Room: ~50 characters.
shell-chip-start-keys = Starttasten · { $keys } · { $panel }
# Context: Same chip in a narrow window or with no host binding. $panel is the clickable panel's name. Room: ~30 characters.
shell-chip-start-keys-short = Starttasten · { $panel }
# Context: Tooltip and screen reader description of the start keys chip. Room: two sentences.
shell-chip-start-keys-description = Auswählen, um eine Taste mit der Maus zu drücken. Alle Belegungen stehen unter Einstellungen → Steuerung.
# Context: Status line chip while the game is paused. Room: ~10 characters.
shell-chip-paused = Pausiert
# Context: Description of the Paused chip. Room: one sentence.
shell-chip-paused-description = Das Spiel ist pausiert.
# Context: Description of the status line chip Waiting (shell-compare-waiting) under one of two machines that run side by side. Room: one sentence.
shell-chip-waiting-description = Dieser Bildschirm wartet, während der andere läuft.
# Context: Last status line chip of a narrow bar; $count is how many more chips had no room. Its tooltip lists them. Room: ~4 characters.
shell-chip-more = +{ $count }
# Context: Status line chip: the emulation speed; $percent is a whole percentage with its sign ("98 %"). Room: ~12 characters.
shell-chip-speed = Tempo { $percent }
# Context: Description of the speed chip at full speed; $percent as in the chip. Room: one sentence.
shell-chip-speed-full-description = Läuft mit { $percent }, volles Tempo.
# Context: Description of the speed chip below full speed; $percent as in the chip. Room: one sentence.
shell-chip-speed-slow-description = Läuft mit { $percent }, unter vollem Tempo.
# Context: Status line chip, Developer view, while the speed is not measured yet. Room: ~10 characters.
shell-chip-speed-measuring = Tempo …
# Context: Description of the Speed … chip. Room: one sentence.
shell-chip-speed-measuring-description = Tempo wird gemessen.
# Context: Status line chip while no sound plays. Room: ~16 characters.
shell-chip-audio-muted = Ton stumm
# Context: Description of Audio muted when sound playback is off. Room: one sentence.
shell-chip-audio-off-description = Die Tonwiedergabe ist aus.
# Context: Description of Audio muted under one of two machines that run side by side, while only the other one is heard. Room: one sentence.
shell-chip-audio-other-screen-description = Stumm: Der Ton kommt vom anderen Bildschirm.
# Context: Description of Audio muted while rewinding. Room: one sentence.
shell-chip-audio-rewind-description = Beim Zurückspulen ist der Ton stumm.
# Context: Description of Audio muted while paused or starting. Room: one sentence.
shell-chip-audio-paused-description = In der Pause und beim Start ist der Ton stumm.
# Context: Status line chip while the sound is slowed to follow a slow game. Room: ~16 characters.
shell-chip-audio-slowed = Ton verlangsamt
# Context: Description of Audio slowed. Room: one sentence.
shell-chip-audio-slowed-description = Der Ton wird passend verlangsamt und klingt daher tiefer.
# Context: Status line chip while the sound settles after the game is back to speed. Room: ~16 characters.
shell-chip-audio-recovering = Ton erholt sich
# Context: Description of Audio recovering. Room: one sentence.
shell-chip-audio-recovering-description = Das Spieltempo ist wieder im Rahmen. Der Ton stabilisiert sich.
# Context: Status line chip while the sound runs faster with a fast game. Room: ~16 characters.
shell-chip-audio-sped-up = Ton beschleunigt
# Context: Description of Audio sped up. Room: one sentence.
shell-chip-audio-sped-up-description = Der Ton läuft mit dem Spiel schneller und klingt daher höher.
# Context: Status line chip, Developer view, while sound plays normally. Room: ~16 characters.
shell-chip-audio-on = Ton an
# Context: Description of Audio on. Room: one sentence.
shell-chip-audio-on-description = Der Ton wird wiedergegeben.
# Context: Status line chip while the disc tray is open. Room: ~12 characters.
shell-chip-tray-open = Lade offen
# Context: Status line chip while the Famicom Disk System disk is ejected. Room: ~16 characters.
shell-chip-disk-ejected = Disk ausgeworfen
# Context: Status line chip when the LaserDisc picture cannot be decoded. Room: ~32 characters.
shell-chip-laserdisc-video = LaserDisc-Video fehlt
# Context: Description of the LaserDisc video chip. Room: one sentence.
shell-chip-laserdisc-video-description = Das angeforderte LaserDisc-Bild konnte nicht dekodiert werden.

## Where a cartridge board reading came from: the board chip's $source (UX-B1).

# Context: $source of the board chip: read from the cartridge's configuration files. Room: ~20 characters.
shell-board-source-cartridge-files = Moduldateien
# Context: $source of the board chip: a board with no mapper. Room: ~20 characters.
shell-board-source-linear = Einfach linear
# Context: $source of the board chip: guessed from the cartridge's header. Room: ~20 characters.
shell-board-source-header = Aus Header
# Context: $source of the board chip: an unverified board. Room: ~20 characters.
shell-board-source-unverified = Ungeprüft
# Context: $source of the board chip: the save hardware is unknown, so saves are off. Room: ~20 characters.
shell-board-source-save-disabled = Speichern aus
# Context: $source of the board chip: a known exception in the catalogue. Room: ~20 characters.
shell-board-source-exception = Bekannte Ausnahme
# Context: $source of the board chip: a verified board revision. Room: ~20 characters.
shell-board-source-revision = Geprüfte Revision
# Context: $source of the board chip: chosen by the player in the game's settings. Room: ~20 characters.
shell-board-source-explicit = Gewählt
# Context: $source of the scheme chip: named by the cartridge catalogue. Room: ~20 characters.
shell-board-source-catalogue = Katalog
# Context: $source of the scheme chip: named by the file's name. Room: ~20 characters.
shell-board-source-file-name = Dateiname
# Context: $source of the scheme chip: read from the cartridge image. Room: ~20 characters.
shell-board-source-detected = Erkannt
# Context: $source of the board chip's description, lowercase, after "Cartridge board: <board>,". Room: one clause.
shell-board-source-cartridge-files-description = anhand der Konfigurationsdateien des Moduls erkannt
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-linear-description = einfache lineare Platine
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-header-description = aus dem Header des Moduls abgeleitet
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-unverified-description = ungeprüfte Platine, mit den üblichen Header-Regeln
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-save-disabled-description = Speicherhardware unbekannt — Speichern aus
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-exception-description = passt zu einer bekannten Platinenausnahme
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-revision-description = passt zu einer geprüften Platinenrevision
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-explicit-description = in den Einstellungen dieses Spiels gewählt
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-catalogue-description = vom Modulkatalog benannt
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-file-name-description = vom Dateinamen benannt
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-detected-description = aus dem Spiel-Image gelesen

## RetroAchievements status line pill (UX-B1). RA abbreviates RetroAchievements, a service's name.

# Context: Status line pill while signed out of RetroAchievements. Room: ~20 characters.
shell-ra-pill-signed-out = RA: Abgemeldet
# Context: Status line pill while connecting to RetroAchievements. Room: ~20 characters.
shell-ra-pill-connecting = RA: Verbinde
# Context: Status line pill in Softcore mode (achievements with save states allowed). Room: ~20 characters.
shell-ra-pill-softcore = RA: Softcore
# Context: Status line pill in Hardcore mode (no save states or rewind). Room: ~20 characters.
shell-ra-pill-hardcore = RA: Hardcore
# Context: Status line pill when this session cannot earn Hardcore achievements. Room: ~20 characters.
shell-ra-pill-ineligible = RA: Nicht zulässig
# Context: Status line pill while RetroAchievements cannot be reached. Room: ~20 characters.
shell-ra-pill-offline = RA: Offline
# Context: Status line pill with the game's Rich Presence line; $pill is one of the pills above, $presence the game's own text, never translated. Room: ~60 characters.
shell-ra-pill-presence = { $pill } · { $presence }
# Context: Tooltip of the RA: Signed out pill. Room: one line.
shell-ra-signed-out-description = Von RetroAchievements abgemeldet. Klicke, um Erfolge zu öffnen.
# Context: Tooltip of the RA: Connecting pill. Room: one line.
shell-ra-connecting-description = Verbinde mit RetroAchievements. Klicke, um Erfolge zu öffnen.
# Context: Tooltip of the RA: Softcore pill. Room: one line.
shell-ra-softcore-description = Der Softcore-Modus von RetroAchievements ist aktiv. Klicke, um Erfolge zu öffnen.
# Context: Tooltip of the RA: Hardcore pill. Room: one line.
shell-ra-hardcore-description = Der Hardcore-Modus von RetroAchievements ist aktiv. Klicke, um Erfolge zu öffnen.
# Context: Tooltip of the RA: Ineligible pill. Room: one line.
shell-ra-ineligible-description = Diese Sitzung ist für den Hardcore-Modus von RetroAchievements nicht zulässig. Klicke, um Erfolge zu öffnen.
# Context: Tooltip of the RA: Offline pill. Room: one line.
shell-ra-offline-description = RetroAchievements ist offline. Klicke, um Erfolge zu öffnen.
# Context: Line of the RetroAchievements pill's tooltip; $presence is the game's own Rich Presence text, never translated. Room: one line.
shell-ra-rich-presence = Rich Presence: { $presence }

## Notices over the picture and the guest diagnostic toast (UX-B1).

# Context: Button of the notice after a screenshot: opens its folder. Room: ~16 characters.
shell-notice-show-in-folder = Im Ordner zeigen
# Context: Button of the notice after a movie was saved: puts the path of the file on the clipboard. Room: ~16 characters.
shell-notice-copy-path = Pfad kopieren
# Context: Line of the Developer view's guest diagnostic toast, before Copy prompt. The prompt itself stays in English on purpose. Room: one line.
shell-guest-prompt-offer = { -product-name } kann einen Prompt schreiben, der deinen KI-Assistenten bittet, es zu beheben.
# Context: Button of the guest diagnostic toast: copies an English prompt for an AI assistant. Room: ~16 characters.
shell-guest-copy-prompt = Prompt kopieren
# Context: Button of the guest diagnostic toast that hides it; the note stays in the game's Details. Room: ~10 characters.
shell-guest-close = Schließen
# Context: Chip of the guest diagnostic toast for two seconds after Copy prompt. Room: ~10 characters.
shell-guest-copied = Kopiert

## State slots dialog (UX-B1).

# Context: State slots dialog line when no slot holds a save. Room: one line.
shell-slots-empty = Noch keine gespeicherten Zustände.
# Context: State slots dialog, quiet line under "No saved states yet.". Room: one line.
shell-slots-empty-help = Wähle einen Slot und speichere den aktuellen Zustand.
# Context: Row of the state slot list for a slot with a save; $slot is its number. Room: ~18 characters.
shell-slots-row-saved = Slot { $slot } · Belegt
# Context: Row of the state slot list for an empty slot; $slot is its number. Room: ~18 characters.
shell-slots-row-empty = Slot { $slot } · Leer
# Context: State slots dialog button that loads the selected slot. Room: ~10 characters.
shell-slots-load = Laden
# Context: State slots dialog button that saves to the selected slot. Room: ~10 characters.
shell-slots-save = Speichern
# Context: State slots dialog button that closes it. Room: ~10 characters.
shell-slots-close = Schließen
# Context: State slots dialog question before replacing a save; $slot is the slot's number. Room: one line.
shell-slots-replace-question = Slot { $slot } ist schon belegt. Ersetzen?
# Context: State slots dialog button that replaces the save after the question. Room: ~10 characters.
shell-slots-replace = Ersetzen
# Context: What a screen reader says for the picture of a saved state. Read by screen readers only.
shell-slots-thumbnail = Vorschaubild des Spielstands
# Context: Placeholder in the picture frame of the State slots dialog for a slot without a picture. Room: ~16 characters.
shell-slots-no-preview = Keine Vorschau
# Context: State slots dialog: when the selected slot was saved; $saved is a date or "2 hours ago", already formatted. Room: one line.
shell-slots-saved-at = Gespeichert { $saved }
# Context: State slots dialog, quiet line: the frame the save was made at; $field is a count of fields (half frames). Room: one line.
shell-slots-field = Halbbild { $field }

## Compare view (UX-B1). Screen 1 is the running game, screen 2 the second game beside it.

# Context: What a screen reader says for the status bar under one of the two pictures; $screen is 1 or 2. Read by screen readers only.
shell-compare-status = Status von Bildschirm { $screen }
# Context: What a screen reader says for the compare view's middle column. Read by screen readers only.
shell-compare-region = Vergleichsbefehle
# Context: Name and tooltip of the screen button of the screen that has the controllers and audio; $screen is 1 or 2. Room: one line.
shell-compare-activate-active = Bildschirm { $screen }: hat Controller und Ton
# Context: Name and tooltip of the screen button that gives that screen the controllers and audio; $screen is 1 or 2. Room: one line.
shell-compare-activate = Bildschirm { $screen }: Controller und Ton geben
# Context: Name and tooltip of a compare button; $screen is 1 or 2, $slot the selected slot's number. Room: one line.
shell-compare-load = Bildschirm { $screen }: Zustand aus Slot { $slot } laden
# Context: Name and tooltip of a compare button; $screen is 1 or 2, $slot the selected slot's number. Room: one line.
shell-compare-save = Bildschirm { $screen }: Zustand in Slot { $slot } speichern
# Context: Name and tooltip of a compare button held to rewind; $screen is 1 or 2. Room: one line.
shell-compare-rewind = Bildschirm { $screen }: Zurückspulen (halten)
# Context: Name and tooltip of a compare button that runs one frame; $screen is 1 or 2. Room: one line.
shell-compare-step = Bildschirm { $screen }: ein Bild weiter
# Context: Name and tooltip of a compare button that lets a paused screen run; $screen is 1 or 2. Room: one line.
shell-compare-resume = Bildschirm { $screen }: Weiter
# Context: Name and tooltip of a compare button that pauses a screen; $screen is 1 or 2. Room: one line.
shell-compare-pause = Bildschirm { $screen }: Pause
# Context: Name and tooltip of the Sync controllers button while it is on. Room: one line.
shell-compare-sync-on = Controller synchronisieren: beide Bildschirme erhalten die Controller
# Context: Name and tooltip of the Sync controllers button while it is off. Room: one line.
shell-compare-sync-off = Controller synchronisieren: nur der gewählte Bildschirm erhält die Controller
# Context: Name and tooltip of the compare button that chooses another second game. Room: one line.
shell-compare-change-game = Anderes Spiel für Bildschirm 2 wählen…
# Context: Name and tooltip of the compare button that ends the comparison. Room: one line.
shell-compare-leave = Vergleich beenden: Bildschirm 2 schließen
# Context: Tooltip of a disabled compare Rewind button. Room: one line.
shell-compare-no-rewind = Diese Sitzung hat noch keinen Verlauf zum Zurückspulen.
# Context: Name and tooltip of the Lock time button while it is on. While locked, both games run on one shared timeline and pause, rewind and save together. Room: one line.
shell-compare-lock-on = Zeit koppeln: beide Spiele laufen auf einer Zeitachse
# Context: Name and tooltip of the Lock time button while it is off. Room: one line.
shell-compare-lock-off = Zeit koppeln: jedes Spiel läuft für sich
# Context: Name and tooltip of the screen button of the screen that has the controllers, while time is locked; $screen is 1 or 2. Room: one line.
shell-compare-takes-pads = Bildschirm { $screen }: hat die Controller
# Context: Name and tooltip of the screen button that gives that screen the controllers, while time is locked; $screen is 1 or 2. Room: one line.
shell-compare-give-pads = Bildschirm { $screen }: Controller geben
# Context: Name and tooltip of the button that gives each screen a player of its own, while it is on. Room: one line.
shell-compare-each-on = Je ein Controller: Spieler 1 auf Bildschirm 1, Spieler 2 auf Bildschirm 2
# Context: Name and tooltip of the button that gives each screen a player of its own, while it is off. Room: one line.
shell-compare-each-off = Je ein Controller: Spieler 2 bekommt Bildschirm 2
# Context: Name and tooltip of the button that makes one screen wait while the other plays, to line both games up; $screen is 1 or 2. Room: one line.
shell-compare-hold = Bildschirm { $screen }: warten, während der andere läuft
# Context: Name and tooltip of the same button while that screen waits; $screen is 1 or 2. Room: one line.
shell-compare-release = Bildschirm { $screen }: wartet, wieder laufen lassen
# Context: Name and tooltip of the button that runs one frame of one screen while the other stands still; $screen is 1 or 2. Room: one line.
shell-compare-advance = Bildschirm { $screen }: nur diesen ein Bild weiter
# Context: Tooltip of a disabled button that only works while both games are paused. Room: one line.
shell-compare-needs-pause = Zuerst pausieren.
# Context: Tooltip of a disabled button, and a short notice, in the moment after time is locked while both games return to where they were. Room: one line.
shell-compare-rejoining = Beide Spiele kehren noch an ihre Stelle zurück.
# Context: Name and tooltip of the Same clock button while it is on. Both games have a clock of their own, as in a cartridge. Room: one line.
shell-compare-clock-on = Gleiche Uhr: eine Änderung an einer Uhr gilt für beide Spiele
# Context: Name and tooltip of the Same clock button while it is off. Turning it on sets both clocks. Room: one line.
shell-compare-clock-off = Gleiche Uhr: die Uhren beider Spiele auf die Zeit dieses Computers stellen
# Context: Tooltip of the disabled Same clock button, and a short notice when a clock could not be changed, while one screen waits. Room: one line.
shell-compare-clock-waits = Ein Bildschirm wartet. Lass ihn zuerst weiterlaufen, damit sich beide Uhren ändern können.
# Context: Message while two games run beside each other with the Same clock button on: one game took a change of the clock and the other did not, so the button went off; $screen is 1 or 2. Room: a paragraph.
shell-compare-clock-apart = Die Uhr von Bildschirm { $screen } hat die Änderung nicht übernommen. Die beiden Spiele haben nicht mehr die gleiche Uhr.
# Context: Name and tooltip of the pause button for both games while time is locked. Room: one line.
shell-compare-both-pause = Beide Bildschirme: Pause
# Context: Name and tooltip of the pause button for both games while they are paused. Room: one line.
shell-compare-both-resume = Beide Bildschirme: Weiter
# Context: Name and tooltip of a button held to rewind both games together. Room: one line.
shell-compare-both-rewind = Beide Bildschirme: Zurückspulen (halten)
# Context: Name and tooltip of the button that loads both games from one slot; $slot is its number. Room: one line.
shell-compare-both-load = Beide Bildschirme: Zustand aus Slot { $slot } laden
# Context: Name and tooltip of the button that saves both games to one slot; $slot is its number. Room: one line.
shell-compare-both-save = Beide Bildschirme: Zustand in Slot { $slot } speichern
# Context: Tooltip of the disabled load button: the two games have no save together in that slot. Room: one line.
shell-compare-slot-empty = Diese beiden Spiele haben in diesem Slot keinen gemeinsamen Spielstand.
# Context: Label over the picture of a screen that waits while the other one plays. Room: ~12 characters.
shell-compare-waiting = Wartet
# Context: Label and accessible name of the slider that fades between the sound of the two screens. Room: ~20 characters.
shell-compare-balance = Tonbalance
# Context: Label at the slider end where only screen 1 is heard. Room: ~12 characters.
shell-compare-balance-one = Bildschirm 1
# Context: Label at the slider end where only screen 2 is heard. Room: ~12 characters.
shell-compare-balance-two = Bildschirm 2
# Context: Button that puts the sound slider back in the middle: screen 1 in the left speaker, screen 2 in the right one. Room: ~12 characters.
shell-compare-balance-split = Teilen

## Performance panel, Developer view (UX-B1). Numbers arrive formatted.

# Context: Heading of the performance panel. Room: ~20 characters.
shell-performance-title = Leistung
# Context: Performance panel: the emulation speed; $percent is a whole number. Room: ~16 characters.
shell-performance-speed = { $percent }% Tempo
# Context: Performance panel: the time one field may take; $ms has two decimals. Room: ~20 characters.
shell-performance-budget = { $ms } ms Budget
# Context: Performance panel: audio buffer use; $queued and $capacity are sample counts, $underruns a count. Room: one line.
shell-performance-audio = Audio   { $queued } / { $capacity } Samples · { $underruns } Unterläufe
# Context: Performance panel, quiet line: CPU instructions per field from the Linux performance counters; $thousands is in thousands. Linux PMU is a technical name. Room: one line.
shell-performance-host-instructions = Linux PMU · { $thousands }k Instr. / einfaches Halbbild
# Context: Performance panel, quiet line: timings are measured by the host's clock. Room: one line.
shell-performance-wall-time = Echtzeit des Hosts
# Context: Performance panel, Mega LD: core time per field. Room: ~16 characters.
shell-performance-mld-core = Kern / Halbbild
# Context: Performance panel, Mega LD: the 95th percentile of the compositor's time. Room: ~16 characters.
shell-performance-mld-compositor = Compositor p95
# Context: Performance panel, Mega LD: video frames not decoded in time; $count is a count. Room: one line.
shell-performance-mld-decode-misses = Dekodierfehler   { $count }
# Context: Performance panel, Mega LD: video frames ready ahead of time; $count is a count. Room: one line.
shell-performance-mld-prefetch-hits = Vorab-Treffer   { $count }
# Context: Performance panel section heading: time per emulated chip. Room: one line.
shell-performance-components = Bildbudget nach Komponente
# Context: Performance panel line before the first measured field. Room: one line.
shell-performance-waiting = Warte auf ein Halbbild…
# Context: Performance panel, quiet line; $fields is how many fields were sampled. Room: one line.
shell-performance-mean = Mittel aus { $fields } Halbbildern · Kern-Thread
# Context: Performance panel, quiet line: what the percentages are of. Room: one line.
shell-performance-percent-note = Prozent des gemessenen Halbbilds + Kernwartezeit
# Context: Performance panel, one chip's time; $ms has two decimals, $percent is padded to three places. Room: ~16 characters, monospaced.
shell-performance-row = { $ms } ms  { $percent }%
# Context: Performance panel, collapsible section: work counts per field. Room: one line.
shell-performance-work = Arbeit pro Halbbild
# Context: Performance panel section heading: the presenter thread's timings. Room: one line.
shell-performance-presenter = Präsentations-Thread (überlappt Kernwartezeit)
# Context: Performance panel button that records 120 seconds of performance data. Room: ~16 characters.
shell-performance-record = Aufzeichnen
# Context: Performance panel button that stops the recording. Room: ~16 characters.
shell-performance-stop-recording = Aufzeichnung beenden
# Context: Performance panel, quiet line: the latest frame interval; $ms has one decimal. Room: one line.
shell-performance-frame-interval = Bildintervall   { $ms } ms
# Context: Performance panel reading; $name is a measurement's name, $ms has two decimals. Room: one line.
shell-performance-reading = { $name }   { $ms } ms
# Context: Performance panel reading without a measurement; $name is the measurement's name. n/a means not available. Room: one line.
shell-performance-reading-na = { $name }   k. A.

## Cheats panel (UX-B1).

# Context: Heading of the cheats panel. Room: ~20 characters.
shell-cheats-title = Cheats
# Context: Cheats panel line for a system without a cheat engine. Room: two lines.
shell-cheats-unsupported = Für dieses System gibt es noch keine Cheats.
# Context: Cheats panel line for a session without a cartridge. ROM and RAM codes are the two kinds of codes. Room: two lines.
shell-cheats-no-rom = ROM-Codes sind in dieser Sitzung nicht verfügbar (kein Modul). RAM-Codes wirken weiterhin.
# Context: Cheats panel heading of the form that adds a code. Room: ~20 characters.
shell-cheats-add-title = Code hinzufügen
# Context: Placeholder of the cheat name field. "Infinite rings" is an example cheat name. Room: ~36 characters.
shell-cheats-name-hint = Name, zum Beispiel Unendlich Ringe
# Context: Placeholder of the cheat code field. $code is an example code. Room: ~36 characters.
shell-cheats-code-hint = Code, zum Beispiel { $code }
# Context: Cheat code format: Game Genie, a product name, normally kept. Room: ~20 characters.
shell-cheats-kind-game-genie = Game Genie
# Context: Cheat code format: Pro Action Replay, a product name, normally kept. Room: ~20 characters.
shell-cheats-kind-par = Pro Action Replay
# Context: Cheat code format: a code that writes the console's RAM. Room: ~20 characters.
shell-cheats-kind-ram = RAM-Code
# Context: Cheats panel code format for Game Boy Advance: the device is detected from the code. Room: ~32 characters.
shell-cheats-kind-gba-auto = GameShark / CodeBreaker (auto)
# Context: Cheats panel code format; a product name. Room: ~32 characters.
shell-cheats-kind-code-breaker = CodeBreaker
# Context: Cheats panel code format; a product name. Room: ~32 characters.
shell-cheats-kind-action-replay-v1 = Action Replay v1/v2
# Context: Cheats panel code format; a product name. Room: ~32 characters.
shell-cheats-kind-action-replay-v3 = Action Replay v3
# Context: Cheats panel code format; a product name. Room: ~32 characters.
shell-cheats-kind-action-replay-v1-raw = Action Replay v1/v2 roh
# Context: Cheats panel code format; a product name. Room: ~32 characters.
shell-cheats-kind-action-replay-v3-raw = Action Replay v3 roh
# Context: Cheats panel code format: a raw cartridge patch. Room: ~24 characters.
shell-cheats-kind-rom = ROM-Patch
# Context: Placeholder of the multi-line code box for Game Boy Advance. Room: ~32 characters.
shell-cheats-list-hint = Ein Code pro Zeile
# Context: Cheats panel button that adds the code typed above. Room: ~16 characters.
shell-cheats-add = Code hinzufügen
# Context: Cheats panel, quiet line at the bottom. SHA-1 is a checksum's name. Room: two lines.
shell-cheats-footer = Aktive Cheats wirken ab dem nächsten Halbbild. Deine Codes werden mit diesem Spiel gespeichert, nach dem SHA-1 seines ROMs.
# Context: Cheats panel line when no cheat is listed. Room: one line.
shell-cheats-empty = Für dieses Spiel sind noch keine Cheats bekannt.
# Context: Cheats panel, quiet line under "No cheats are known for this game yet.". Room: two lines.
shell-cheats-empty-help = Codes aus der Spieldatenbank erscheinen hier. Du kannst unten auch eigene hinzufügen.
# Context: Button beside a code the player added: deletes it. Room: ~10 characters.
shell-cheats-remove = Entfernen
# Context: Tooltip of Remove. Room: one line.
shell-cheats-remove-hint = Diesen Code für dieses Spiel löschen
# Context: Error under the add form when the name is empty. Room: one line.
shell-cheats-error-no-name = Gib dem Code einen Namen.
# Context: Error under the add form for a ROM code in a session without a cartridge. Room: one line.
shell-cheats-error-no-rom = ROM-Codes sind in dieser Sitzung nicht verfügbar.
# Context: Error under the add form for a RAM code in a session that cannot apply one. Room: one line.
shell-cheats-error-no-ram = RAM-Codes sind in dieser Sitzung nicht verfügbar.

## Supercharger cassette deck (Atari 2600) (UX-B1).

# Context: What a screen reader says for the tape deck bar under the picture. Read by screen readers only.
shell-tape-region = Kassettendeck
# Context: Label at the start of the tape deck bar. Room: ~8 characters.
shell-tape-label = Band
# Context: Tape deck button and Tape menu item: starts reading the tape. Room: ~10 characters.
shell-tape-play = Play
# Context: Tape deck button and Tape menu item: stops the tape. Room: ~10 characters.
shell-tape-stop = Stopp
# Context: Tape deck button and Tape menu item: goes back to the tape's start. Room: ~10 characters.
shell-tape-rewind = Zurückspulen
# Context: What a screen reader says for the tape deck's Play button, told apart from the toolbar's. Read by screen readers only.
shell-tape-play-name = Kassette abspielen
# Context: What a screen reader says for the tape deck's Stop button. Read by screen readers only.
shell-tape-stop-name = Kassette stoppen
# Context: What a screen reader says for the tape deck's Rewind button. Read by screen readers only.
shell-tape-rewind-name = Kassette zurückspulen
# Context: Tooltip of the tape deck's Play button. Room: one line.
shell-tape-play-hint = Beginnt, das Band zu lesen.
# Context: Tooltip of the tape deck's Stop button. Room: one line.
shell-tape-stop-hint = Hält das Band an, wo es ist.
# Context: Tooltip of the tape deck's Rewind button. Room: one line.
shell-tape-rewind-hint = Anhalten und zum Bandanfang zurückspulen.
# Context: Label before the numbered load buttons of a tape that holds several loads. Room: ~8 characters.
shell-tape-load-label = Laden
# Context: What a screen reader says for a numbered load button; $load is its number, $loads how many there are. Read by screen readers only.
shell-tape-load-name = Ladeteil { $load } von { $loads }
# Context: Tooltip of a numbered load button; $load is its number, $loads how many there are. Room: one line.
shell-tape-load-hint = Ladeteil { $load } von { $loads }. Zum Anfang dieses Ladeteils springen.
# Context: Tape deck: the head's position; $position and $length are minutes:seconds. Room: ~16 characters.
shell-tape-progress = { $position } von { $length }
# Context: Tape deck line while the game waits for any load. Room: one line.
shell-tape-waiting = Das Spiel wartet auf einen Ladeteil. Wähle einen und drücke Play.
# Context: Tape deck line while the game waits for one load; $id is the load's number on the tape. Room: one line.
shell-tape-waiting-id = Das Spiel verlangt den Ladeteil mit ID { $id }. Wähle ihn und drücke Play.
# Context: Console menu submenu with the tape deck's controls. Room: ~10 characters.
shell-menu-tape = Band
# Context: Radio item of the Tape submenu; $load is the load's number. Room: ~10 characters.
shell-menu-tape-load = Ladeteil { $load }

## Atari 2600 and 7800 console switches (UX-B1). Game Reset, Reset, Select and Pause are printed on the console; keep them as the console's own words where a translation exists.

# Context: What a screen reader says for the console switches bar under the picture. Read by screen readers only.
shell-console-region = Konsolenschalter
# Context: Label at the start of the console switches bar. Room: ~10 characters.
shell-console-label = Konsole
# Context: Tooltip of the console bar's Power button. Room: one line.
shell-console-power-hint = Konsole aus- und wieder einschalten.
# Context: Tooltip of the momentary Game Reset and Select buttons. Room: one line.
shell-console-press-hint = Drücken und loslassen.
# Context: Tooltip of a switch the SECAM console does not wire. Room: one line.
shell-console-secam = Eine SECAM-Konsole ignoriert diesen Schalter.
# Context: Console switch name: the momentary Game Reset switch. Room: ~12 characters.
shell-console-game-reset = Game Reset
# Context: Console switch name: the Atari 7800's momentary Reset button. Room: ~12 characters.
shell-console-reset = Reset
# Context: Console switch name: the Atari 7800's momentary Pause button, read by the game. Room: ~12 characters.
shell-console-pause = Pause
# Context: Tooltip of the Atari 7800's Pause button. Room: one line.
shell-console-pause-hint = Drücken und loslassen. Das Spiel entscheidet, was die Taste bewirkt.
# Context: Console switch name: the momentary Select switch. Room: ~12 characters.
shell-console-select = Select
# Context: Console switch name: TV type, Color or black and white. Room: ~16 characters.
shell-console-tv-type = TV-Typ
# Context: Console switch name: the left player's difficulty. Room: ~16 characters.
shell-console-left-difficulty = Links Schwierigk.
# Context: Console switch name: the right player's difficulty. Room: ~16 characters.
shell-console-right-difficulty = Rechts Schwierigk.
# Context: Position of the TV type switch: colour picture. Room: ~6 characters on a button.
shell-console-color = Farbe
# Context: Position of the TV type switch: black and white picture. Room: ~6 characters on a button.
shell-console-bw = S/W
# Context: Position A of a difficulty switch, as printed on the console. Room: ~3 characters on a button.
shell-console-a = A
# Context: Position B of a difficulty switch, as printed on the console. Room: ~3 characters on a button.
shell-console-b = B
# Context: Position A of a difficulty switch in a tooltip or menu: the harder setting. Room: ~16 characters.
shell-console-a-pro = A (Profi)
# Context: Position B of a difficulty switch in a tooltip or menu: the easier setting. Room: ~16 characters.
shell-console-b-amateur = B (Amateur)
# Context: What a screen reader says for one position button; $switch is the switch's name, $position the position. Read by screen readers only.
shell-console-switch-position = { $switch } { $position }
# Context: Tooltip of a position button; $switch is the switch's name, $position the position's name. Room: one line.
shell-console-flip-hint = { $switch } { $position }. Schalter umlegen.
# Context: A console tooltip followed by its key; $what is the tooltip's sentence, $key the key, never translated. Room: one line.
shell-console-shortcut-hint = { $what } Kürzel: { $key }.

## Who the interface is for (UX-B1).

# Context: Name of the Player view in the view selectors. Room: ~12 characters.
shell-audience-player = Spieler
# Context: Name of the Developer view in the view selectors. Room: ~12 characters.
shell-audience-developer = Entwickler
# Context: First-run answer to "How will you use TopEmu?": the Player view. Room: ~24 characters.
shell-audience-play-games = Spiele spielen
# Context: First-run answer to "How will you use TopEmu?": the Developer view. Room: ~24 characters.
shell-audience-make-games = Spiele bauen oder debuggen

## Hosted libretro cores: menu, command palette and status bar (E3.8-2).

# Context: Game menu item and command palette row: pick a ROM and open it with a hosted libretro core. Room: ~32 characters.
shell-menu-open-with-libretro = Mit libretro-Kern öffnen…
# Context: Settings menu item and command palette row: open Settings on the Libretro cores page. Room: ~24 characters.
shell-menu-libretro-cores = Libretro-Kerne…
# Context: Status line chip while a hosted libretro core is running without a version string; $name is the core's name. Room: ~28 characters.
shell-chip-hosted-core = Kern: { $name }
# Context: Status line chip while a hosted libretro core is running; $name is the core's name, $version its version. Room: ~36 characters.
shell-chip-hosted-core-version = Kern: { $name } { $version }
# Context: Tooltip and screen reader description of the hosted core chip without a version; $name is the core's name. Room: one sentence.
shell-chip-hosted-core-description = Läuft mit libretro-Kern { $name }.
# Context: Tooltip and screen reader description of the hosted core chip; $name is the core's name, $version its version. Room: one sentence.
shell-chip-hosted-core-version-description = Läuft mit libretro-Kern { $name } { $version }.
# Context: Hosted core chip tooltip appending a serialization note; $base is the description sentence above, $note is the host note. Room: two sentences.
shell-chip-hosted-core-serialization = { $base } { $note }

## PC-FX audio and CD debugger
# Context: Debugger panel name, in the panel menu and on its tab: the PC-FX sound chip. A hardware name. Room: ~16 characters.
shell-pcfx-audio = SoundBox
# Context: Debugger panel name, in the panel menu and on its tab: the PC-FX disc drive and its KING controller. Room: ~16 characters.
shell-pcfx-cd = KING-CD
# Context: KING CD debugger panel, value of the phase row: the SCSI data-out phase, host to drive. Also used by the PC Engine CD panel. Room: ~20 characters.
shell-pcfx-data-out = Datenausgabe
# Context: KING CD debugger panel, value of the phase row: the SCSI message-out phase, host to drive. Also used by the PC Engine CD panel. Room: ~20 characters.
shell-pcfx-message-out = Nachrichtenausgabe
# Context: KING CD debugger panel, value of the CD-DA row: audio playback is in fast scan. Also used by the PC Engine CD panel. Room: ~16 characters.
shell-pcfx-scanning = Suchlauf
# Context: SoundBox debugger panel, row label for two numbers: clocks to the next ADPCM nibble and the next tick of the base rate, both in half clocks. Room: ~48 characters.
shell-pcfx-adpcm-timing = Nibble-Countdown / nächster Basistakt (halbe Takte)
# Context: SoundBox debugger panel, row label for a running count of the ADPCM words read from memory. Room: ~28 characters.
shell-pcfx-adpcm-words = Gelesene ADPCM-Wörter
# Context: SoundBox debugger panel, row label of one ADPCM channel: the word being decoded and which 4-bit part of it comes next. Room: ~32 characters.
shell-pcfx-adpcm-word-nibble = Gepuffertes Wort / nächstes Nibble
# Context: SoundBox debugger panel, row label of one ADPCM channel: the change still to be applied to the output and the base ticks left to apply it. Room: ~36 characters.
shell-pcfx-adpcm-step = Ausstehender Schritt / verbleibende Basistakte
# Context: KING CD debugger panel, row label: the next audio sector to play, as a block number and as minutes, seconds and frames. Keep LBA and MSF. Room: ~36 characters.
shell-pcfx-next-audio = Nächster Audiosektor (LBA / MSF)
# Context: KING CD debugger panel, row label: the next data sector to read, as a block number, as a disc time, and the clocks until it arrives. Keep LBA and MSF. Room: ~48 characters.
shell-pcfx-next-read = Nächster Datensektor (LBA / MSF / verbleibende Takte)
# Context: KING CD debugger panel, row label: the position of the current sample inside its audio sector. Room: ~28 characters.
shell-pcfx-cd-sample = CD-DA-Sampleindex
# Context: KING CD debugger panel, heading above the bytes and name of the last SCSI command. Room: ~32 characters.
shell-pcfx-cdb = SCSI-Befehlsbytes
# Context: KING CD debugger panel, title of a collapsible section listing the SCSI registers of the KING chip. Room: ~32 characters.
shell-pcfx-king-registers = KING-SCSI-Register
# Context: SoundBox debugger panel, row label for two running counts: stereo CD audio samples received, and those that were not silence. Also in the KING CD panel. Room: ~36 characters.
shell-pcfx-cdda-pairs = CD-DA-Paare / Paare ungleich null
# Context: KING CD debugger panel, row label for the drive's status byte and its sense (error) bytes. Room: ~28 characters.
shell-pcfx-scsi-status = SCSI-Status / Sense

# Context: Debugger tab: PC Engine sound generator and ADPCM state. Chip names stay as they are. Room: ~20 characters.
shell-pce-audio = PSG / ADPCM
# Context: Debugger tab: PC Engine CD drive state. Product name. Room: ~20 characters.
shell-pce-cd = CD-ROM²
# Context: Note beside the channel mute boxes: muting changes what is heard, not the emulation. Room: one line.
shell-pce-listening = Stummschalten betrifft nur die Wiedergabe.
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-channel = Kanal { $n }
# Context: Checkbox: silence one sound channel. Room: ~12 characters.
shell-pce-mute = Stumm
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-off = Aus
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-dda = Direkte DAC-Ausgabe
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-noise = Rauschen
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-wave = Wellenform
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-psg-counter = Zähler { $counter } · Periode { $period }
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-wave-position = Wellenform-RAM [{ $position }] · { $wave }
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-playing = Wiedergabe
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-stopped = Gestoppt
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-paused = Pausiert
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-inactive = Inaktiv
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-pointers = Adresse / Lesen / Schreiben
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-length = Länge
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-decoder = Prädiktor / Schrittindex
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-nibble = Halbbyte
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-low = Niederwertig
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-high = Höherwertig
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-buffers = Lese- / Schreibpuffer
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-adpcm-timing = Lese- / Schreib- / DMA- / Phasentakt
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-adpcm-phase = Decoderphase
# Context: Checkbox that starts recording CD bus phases and data sectors. Room: ~44 characters.
shell-pce-cd-trace = CD-Phasen und Datensektoren aufzeichnen
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-toc = Inhaltsverzeichnis
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-commands = Letzte Befehle
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-unknown-command = Unbekannter Befehl
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-phases = Phasenverlauf
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-sectors = Datensektorverlauf
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-sector-columns = Referenztakt · LBA · MSF · Ergebnis
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-sector-read = Gelesen
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-sector-unreadable = Nicht lesbar
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-port = Port
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-base = Basis
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-offset = Versatz
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-increment = Inkrement
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-address = Adresse
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-tick = Referenztakt
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-phase = Busphase
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-position = Position (LBA / MSF)
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-cd-sample = CD-DA-Sample / Subcode-Symbol
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-disc = Disc
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-tray-open = Lade offen
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-no-disc = Keine Disc
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-bram = BRAM
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-locked = Gesperrt
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-unlocked = Entsperrt
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-next-sector = Nächster Datensektor (LBA / MSF / Takt)
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-queue = Verbleibende Sektoren / FIFO-Bytes
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-fader = Faderregister / verbleibende Takte
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-track = Titel
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-kind = Typ
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-data = Daten
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-audio-track = Audio
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-lead-out = Lead-out
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-bus-free = Bus frei
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-command = Befehl
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-busy = Belegt
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-data-in = Dateneingang
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-status = Status
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-message-in = Nachrichteneingang
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-arcade = Arcade Card
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-arcade-ram = Arcade-Card-RAM
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-arcade-ports = Arcade-Card-Ports

## Atari chip debugger pages (GTIA and POKEY).

# Context: GTIA page when the registers cannot be read. Room: one line.
shell-gtia-unavailable = Die GTIA-Anzeigen sind an diesem Schnitt nicht verfügbar.
# Context: GTIA page heading over the colour register swatches. Room: ~24 characters.
shell-gtia-colours = Farbregister
# Context: GTIA page heading over the player and missile table. Room: ~30 characters.
shell-gtia-objects = Spieler und Geschosse
# Context: Column heading: the player or missile. Room: ~10 characters.
shell-gtia-object = Objekt
# Context: Column heading: horizontal position. Room: ~10 characters.
shell-gtia-position = Position
# Context: Column heading: size multiplier. Room: ~10 characters.
shell-gtia-width = Breite
# Context: Column heading: graphics bits. Room: ~10 characters.
shell-gtia-graphics = Grafik
# Context: Shown when the four missiles act as a fifth player. Room: one line.
shell-gtia-fifth = Die Geschosse bilden einen fünften Spieler.
# Context: Shown when overlapping players mix their colours. Room: one line.
shell-gtia-multicolour = Überlappende Spieler mischen ihre Farben.
# Context: GTIA page heading over the collision matrix. Room: ~24 characters.
shell-gtia-collisions = Kollisionen
# Context: GTIA page heading of the debug render. Room: ~24 characters.
shell-gtia-render = Debug-Darstellung
# Context: Checkbox that turns the debug render on. Room: ~40 characters.
shell-gtia-render-show = Debug-Darstellung anzeigen
# Context: Note under the debug render checkbox. Room: a paragraph.
shell-gtia-render-note = Ein paralleles Bild mit festen Farben je Objekt. Es ändert weder das Spielbild noch die Emulation.
# Context: Debug render view choice: visible area only. Room: ~20 characters.
shell-gtia-render-window = Bildfenster
# Context: Debug render view choice: whole raster. Room: ~24 characters.
shell-gtia-render-raw = Jeder Farbtakt
# Context: Shown before the first frame exists. Room: one line.
shell-gtia-render-waiting = Führe ein Halbbild aus, um das Bild zu sehen.
# Context: Debug render layer toggle. Room: ~20 characters.
shell-gtia-layer-background = Hintergrund
# Context: Debug render layer toggle for data of GTIA modes 9 and 11. Room: ~24 characters.
shell-gtia-layer-mode-data = GTIA-Modusdaten
# Context: Legend of the debug render: blanked area. Room: ~20 characters.
shell-gtia-render-blank = Austastung
# Context: Legend of the debug render: priority conflict drawn black by the chip. Room: ~24 characters.
shell-gtia-render-conflict = Prioritätskonflikt
# Context: POKEY page when the chip cannot be read. Room: one line.
shell-pokey-unavailable = Die POKEY-Anzeigen sind an diesem Schnitt nicht verfügbar.
# Context: Heading of one sound channel; $number is 1 to 4. Room: ~16 characters.
shell-pokey-channel = Kanal { $number }
# Context: Checkbox that silences a channel. Room: ~10 characters.
shell-pokey-mute = Stumm
# Context: Checkbox that plays only the chosen channels. Room: ~10 characters.
shell-pokey-solo = Solo
# Context: Note above the channels. Room: one line.
shell-pokey-mix-note = Stumm und Solo wirken nur auf die Wiedergabe. Solo hat Vorrang.
# Context: Button that clears mute and solo. Room: ~30 characters.
shell-pokey-reset = Stumm und Solo zurücksetzen
# Context: Channel waveform: a plain square wave. Room: ~24 characters.
shell-pokey-tone-pure = Reiner Ton
# Context: Channel waveform: a square wave with gaps. Room: ~24 characters.
shell-pokey-tone-gated = Getorter Ton
# Context: Channel waveform: noise from the 9 or 17 bit generator. Room: ~30 characters.
shell-pokey-noise-long = Rauschen mit langem Polynom
# Context: Channel waveform: noise from the 4 bit generator. Room: ~24 characters.
shell-pokey-noise-poly4 = 4-Bit-Rauschen
# Context: Channel holds its level without a waveform. Room: ~24 characters.
shell-pokey-volume-only = Nur Lautstärke
# Context: Channel volume and current output level, both 0 to 15. Room: one line.
shell-pokey-volume = Lautstärke { $volume } · Ausgang { $level }
# Context: Channel divider clock and current count. Room: one line.
shell-pokey-clock = Takt { $clock } · Zähler { $counter }
# Context: Value of the divider clock: the chip's own clock. Room: ~20 characters.
shell-pokey-clock-input = Chip-Eingang
# Context: Value of the divider clock: the paired channel. Room: ~20 characters.
shell-pokey-clock-linked = Partnerkanal
# Context: Channel is the low byte of a 16-bit pair. Room: one line.
shell-pokey-low-of-pair = Niedere Hälfte eines gekoppelten Paars
# Context: Input clocks between two pulses of a channel. Room: one line.
shell-pokey-period = Periode { $clocks } Takte
# Context: POKEY page heading over the interrupt table. Room: ~24 characters.
shell-pokey-irq = Interrupts
# Context: Column heading: interrupt enabled. Room: ~12 characters.
shell-pokey-enabled = Aktiviert
# Context: Column heading: interrupt waiting. Room: ~12 characters.
shell-pokey-pending = Ausstehend
# Context: POKEY page heading over the paddle inputs. Room: ~24 characters.
shell-pokey-pots = Poti-Eingänge
# Context: A pot input is still being measured. Room: ~14 characters.
shell-pokey-pot-tracking = zählt
# Context: A pot input has crossed its threshold. Room: ~20 characters.
shell-pokey-pot-above = über der Schwelle
# Context: POKEY page heading over keyboard and serial status. Room: ~40 characters.
shell-pokey-keyboard = Tastatur- und Serienstatus
# Context: Status flag set. Room: one line.
shell-pokey-framing-error = Serieller Rahmenfehler
# Context: Status flag set. Room: one line.
shell-pokey-key-overrun = Tastaturüberlauf
# Context: Status flag set. Room: one line.
shell-pokey-serial-overrun = Serieller Überlauf
# Context: The serial input pin reads high. Room: one line.
shell-pokey-serial-high = Serieller Eingang ist high
# Context: Status flag set. Room: one line.
shell-pokey-shift-down = Umschalttaste gedrückt
# Context: Status flag set. Room: one line.
shell-pokey-key-down = Eine Taste ist gedrückt
# Context: Status flag set. Room: one line.
shell-pokey-serial-busy = Serieller Eingang ist belegt


## PC Engine debugger symbols and guest output

# Context: Button: run to the next source line. Room: ~20 characters.
shell-debugger-pce-step-source = Quelltextschritt
# Context: Tooltip of the button that runs to the next source line. Room: one line.
shell-debugger-pce-step-source-help = Bis zur nächsten Quelltextzeile ausführen und Funktionsaufrufen folgen
# Context: Window title: text printed by the running PC Engine program. Room: ~40 characters.
shell-debugger-pce-console = PC-Engine-Debugkonsole
# Context: Placeholder of the breakpoint field; the words show the accepted forms. Room: ~40 characters.
shell-debugger-pce-break-hint = Datei:Zeile, Label oder Bank:Offset
# Context: Window title: names from the program's symbol file. Room: ~20 characters.
shell-debugger-pce-symbols = Symbole
# Context: Placeholder of the symbol search field. Room: ~30 characters.
shell-debugger-pce-symbol-search = Name, Adresse oder Datei
# Context: Symbol list: the search found nothing. Room: one line.
shell-debugger-pce-symbol-empty = Keine passenden Symbole.
# Context: Button in the PC Engine symbol list. Room: ~24 characters.
shell-debugger-pce-symbol-listing = Zum Listing springen
# Context: Button in the PC Engine symbol list. Room: ~24 characters.
shell-debugger-pce-symbol-break = Haltepunkt setzen
# Context: Button in the PC Engine symbol list. Room: ~24 characters.
shell-debugger-pce-symbol-memory = Im Speicher öffnen
# Context: Button in the PC Engine debug console. Room: ~24 characters.
shell-debugger-pce-copy = Alles kopieren
# Context: Button in the PC Engine debug console. Room: ~24 characters.
shell-debugger-pce-clear = Leeren
# Context: Debug console: how many old lines were removed. Room: ~40 characters.
shell-debugger-pce-dropped = { $count } Zeilen verworfen
# Context: Debug console: shown while nothing was printed. Room: one line.
shell-debugger-pce-waiting = Warte auf Debugausgabe der PC Engine.
# Context: Debug console field: CPU address whose writes are printed. Room: ~24 characters.
shell-debugger-pce-print-address = Schreibadresse
# Context: Button in the PC Engine debug console. Room: ~24 characters.
shell-debugger-pce-print-enable = Ausgaberegel aktivieren
# Context: Button in the PC Engine debug console. Room: ~24 characters.
shell-debugger-pce-print-disable = Deaktivieren
# Context: Debug console: which address is printed; $address is hexadecimal. Room: one line.
shell-debugger-pce-print-active = Schreibzugriffe auf { $address } ausgeben
# Context: Debug console: the typed address was not understood. Room: one line.
shell-debugger-pce-print-invalid = Eine hexadezimale CPU-Adresse oder Bank:Offset eingeben.
# Context: One line of the debug console; $edge is a time and $text comes from the program. Room: one line.
shell-debugger-pce-console-line = [{ $edge } PCE-Takte] { $text }
## PC Engine bus and IRQ timing.

# Context: PC Engine debugger timing panel label.
shell-pce-timing = Bus / IRQ
# Context: PC Engine debugger timing panel label.
shell-pce-timing-record = Timing aufzeichnen
# Context: PC Engine debugger timing panel label.
shell-pce-timing-clear = Verlauf löschen
# Context: PC Engine debugger timing panel label.
shell-pce-timing-counts = Lücken { $gaps } · Verdrängte Zeilen: { $waits } Wartezeiten, { $instructions } Befehle, { $irqs } IRQs
# Context: PC Engine debugger timing panel label.
shell-pce-timing-unit = Zeitangaben in Mastertakten. Neueste Zeilen zuerst.
# Context: PC Engine debugger timing panel label.
shell-pce-timing-waits = Video-Wartezeiten
# Context: PC Engine debugger timing panel label.
shell-pce-timing-instructions = Taktwechsel und Blocktransfers
# Context: PC Engine debugger timing panel label.
shell-pce-timing-irqs = IRQ-Latenz
# Context: PC Engine debugger timing panel label.
shell-pce-timing-access = Zugriff
# Context: PC Engine debugger timing panel label.
shell-pce-timing-request = Anfrage
# Context: PC Engine debugger timing panel label.
shell-pce-timing-strobe = Strobe
# Context: PC Engine debugger timing panel label.
shell-pce-timing-end = Ende
# Context: PC Engine debugger timing panel label.
shell-pce-timing-fixed = Fest
# Context: PC Engine debugger timing panel label.
shell-pce-timing-contention = Buskonflikt
# Context: PC Engine debugger timing panel label.
shell-pce-timing-read = Lesen
# Context: PC Engine debugger timing panel label.
shell-pce-timing-write = Schreiben
# Context: PC Engine debugger timing panel label.
shell-pce-timing-start = Beginn
# Context: PC Engine debugger timing panel label.
shell-pce-timing-duration = Dauer
# Context: PC Engine debugger timing panel label.
shell-pce-timing-cycle = Erster Zyklus
# Context: PC Engine debugger timing panel label.
shell-pce-timing-block-bytes = Gelesene / geschriebene Bytes
# Context: PC Engine debugger timing panel label.
shell-pce-timing-source = Quelle
# Context: PC Engine debugger timing panel label.
shell-pce-timing-asserted = Aktiv
# Context: PC Engine debugger timing panel label.
shell-pce-timing-eligible = Freigegeben
# Context: PC Engine debugger timing panel label.
shell-pce-timing-accepted = Angenommen
# Context: PC Engine debugger timing panel label.
shell-pce-timing-handler = Handler
# Context: PC Engine debugger timing panel label.
shell-pce-timing-timer = Timer

## PC Engine debugger diagnostics and coverage export.

# Context: PC Engine debugger panel that reports likely mistakes in the running program. Room: one line.
shell-pce-faults = Programmfehler
# Context: PC Engine debugger panel that reports likely mistakes in the running program. Room: one line.
shell-pce-faults-record = Prüfungen aktivieren
# Context: PC Engine debugger panel that reports likely mistakes in the running program. Room: one line.
shell-pce-faults-empty = Noch keine Befunde.
# Context: PC Engine debugger panel that reports likely mistakes in the running program. Room: one line.
shell-pce-faults-pad = Controller { $clocks } Mastertakte nach der Auswahl gelesen. Üblich sind etwa 27 Takte. Vorkommen { $count }.
# Context: PC Engine debugger panel that reports likely mistakes in the running program. Room: one line.
shell-pce-faults-palette = Palettenschreibzugriff während der aktiven Bildausgabe. Auf der Hardware sind Bildstörungen möglich. Vorkommen { $count }.
# Context: PC Engine debugger panel that reports likely mistakes in the running program. Room: one line.
shell-pce-faults-block = { $irq } wurde erkannt und während eines Blocktransfers zurückgenommen. Beobachtet für { $clocks } Mastertakte. Vorkommen { $count }.
# Context: PC Engine debugger diagnostic or coverage export control.
shell-pce-cdl-copy = ca65-Quelltext kopieren
# Context: PC Engine debugger diagnostic or coverage export control.
shell-pce-cdl-copied = Bankweise Abdeckung als ca65-Quelltext kopiert.
# Context: PC Engine debugger diagnostic or coverage export control.
shell-pce-cdl-export-error = Abdeckung wurde nicht exportiert.

## PC-FX debugger

# Context: Debugger panel name, in the panel menu and on its tab: the PC-FX video chips. Room: ~16 characters.
debug-fx-video = Video
# Context: Debugger panel name, in the panel menu and on its tab: the PC-FX chip event history. Room: ~16 characters.
debug-fx-events = Ereignisse
# Context: PC-FX video debugger panel, VDC pages, page button that shows the background tiles in video memory. Room: ~10 characters.
debug-fx-tiles = Kacheln
# Context: PC-FX video debugger panel, VDC pages, label of the number field that picks which group of 256 tiles to show. Room: ~14 characters.
debug-fx-tile-page = Kachelseite
# Context: PC-FX video debugger panel, VDC pages, label of the number field that picks the palette used to draw the tiles. Room: ~12 characters.
debug-fx-palette = Palette
# Context: PC-FX video debugger panel, VDC pages, label of the number field that picks the sprite to show. Room: ~12 characters.
debug-fx-sprite = Sprite
# Context: PC-FX video debugger panel, position of the raster beam; $line is the raster line, $clock the clock inside that line. Room: ~28 characters.
debug-fx-beam = Zeile { $line } · Takt { $clock }
# Context: PC-FX video debugger panel, title of the collapsible register list. Also a page button in the PC-FXGA Aurora panel. Room: ~14 characters.
debug-fx-registers = Register
# Context: PC-FX video debugger panel, HuC6261 page, column heading above the register names. Room: ~12 characters.
debug-fx-register = Register
# Context: PC-FX video debugger panel, button under a preview that saves it as a picture file; it opens a file picker. Room: ~16 characters.
debug-fx-save-png = PNG speichern…
# Context: PC-FX video debugger panel, warning shown under a preview when its picture file could not be made. Room: one line.
debug-fx-png-error = PNG konnte nicht kodiert werden.
# Context: PC-FX debugger panels, placeholder while the panel waits for its first data from the running console. Room: ~28 characters.
debug-fx-reading = Sitzung wird gelesen…
# Context: PC-FX video debugger panel, KING page, row label: the color mode number of the background layer. Room: ~16 characters.
debug-fx-mode = Modus
# Context: PC-FX video debugger panel, KING and HuC6261 pages, label of a layer's drawing priority number. Room: ~14 characters.
debug-fx-priority = Priorität
# Context: PC-FX video debugger panel, KING page, row label for the horizontal and vertical scroll of the layer. Room: ~18 characters.
debug-fx-scroll = Bildlauf X / Y
# Context: PC-FX video debugger panel, KING page, row label: size and memory bases of the layer's main tile map. Room: ~18 characters.
debug-fx-main = Hauptkarte
# Context: PC-FX video debugger panel, KING page, row label: size and memory bases of the layer's second tile map. Room: ~18 characters.
debug-fx-sub = Nebenkarte
# Context: PC-FX video debugger panel, KING page, row label, answered On or Off: whether the layer repeats past its edges. Room: ~22 characters.
debug-fx-wrap = Koordinaten umbrechen
# Context: PC-FX video debugger panel, KING page, row label of the rotation and scaling matrix; 8.8 is the fixed-point format, keep it. Room: ~24 characters.
debug-fx-matrix = Affine Matrix (8.8)
# Context: PC-FX video debugger panel, KING page, row label: the point the layer rotates and scales around. Room: ~20 characters.
debug-fx-center = Affines Zentrum
# Context: PC-FX video debugger panel, KING page, title of the collapsible list of memory-fetch instructions. Also a filter checkbox in the PC-FX events panel. Room: ~22 characters.
debug-fx-program = KING-Mikroprogramm
# Context: PC-FX video debugger panel, KING page, hint above the layer preview: the picture uses present memory and scroll values, not those of each past line. Room: one line.
debug-fx-king-preview = Die Vorschau nutzt für jede Zeile das aktuelle KRAM und die aktuellen Zeilenlatches.
# Context: PC-FX video debugger panel, KRAM page, label of the address field; addresses count 16-bit words. Room: ~18 characters.
debug-fx-word-address = Wortadresse
# Context: PC-FX video debugger panel, KRAM page, tooltip of the left arrow button. Room: ~20 characters.
debug-fx-previous = Vorherige Seite
# Context: PC-FX video debugger panel, KRAM page, tooltip of the right arrow button. Room: ~20 characters.
debug-fx-next = Nächste Seite
# Context: PC-FX video debugger panel, KRAM page, line above the memory table; $page is a number, $bank is A or B. Room: ~28 characters.
debug-fx-kram-location = Seite { $page } · Bank { $bank }
# Context: PC-FX debugger panels, value of a yes/no row: the feature is on. Room: ~8 characters.
debug-fx-on = An
# Context: PC-FX debugger panels, value of a yes/no row: the feature is off. Also the Rainbow decoder's state when it is disabled. Room: ~8 characters.
debug-fx-off = Aus
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder is waiting for work. Room: ~24 characters.
debug-fx-idle = Leerlauf
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder is looking for the byte that starts a block. Room: ~24 characters.
debug-fx-search-marker = Marker wird gesucht
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder is reading the byte that tells the block's type. Also the row label for that byte. Room: ~24 characters.
debug-fx-marker = Blockmarker
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder is reading the block's length. Room: ~24 characters.
debug-fx-block-size = Blockgröße wird gelesen
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder is reading the quantization tables. Room: ~24 characters.
debug-fx-tables = Tabellen werden gelesen
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder finished the block. Room: ~24 characters.
debug-fx-complete = Abgeschlossen
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the block's data is invalid. Room: ~24 characters.
debug-fx-malformed = Ungültiger Block
# Context: PC-FX video debugger panel, Rainbow page, decoder state: no valid block start was found. Also a row label answered On or Off. Room: ~24 characters.
debug-fx-no-header = Kein Header
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the data did not arrive in time. Room: ~24 characters.
debug-fx-underrun = Datenunterlauf
# Context: PC-FX video debugger panel, Rainbow page, row label: what the picture decoder is doing. Room: ~20 characters.
debug-fx-phase = Decoderphase
# Context: PC-FX video debugger panel, Rainbow page, row label for two numbers: lines left in the display window and the row being shown. Room: ~36 characters.
debug-fx-window-row = Restfenster / Ausgabezeile
# Context: PC-FX video debugger panel, Rainbow page, row label for two numbers: bytes left in the block and bytes searched for its start. Room: ~32 characters.
debug-fx-bytes = Restbytes / Gelesene Bytes
# Context: PC-FX video debugger panel, Rainbow page, row label: pixels decoded from run-length data. Keep RLE. Room: ~20 characters.
debug-fx-rle-pixels = RLE-Pixel
# Context: PC-FX video debugger panel, Rainbow page, row label for three numbers: the JPEG decoder's column, block and bit position. Room: ~32 characters.
debug-fx-jpeg-position = JPEG-Spalte / Block / Bits
# Context: PC-FX video debugger panel, Rainbow page, row label answered On or Off: the decoder started again at a marker. Room: ~22 characters.
debug-fx-marker-restart = Neustart am Marker
# Context: PC-FX video debugger panel, Rainbow page, shown instead of the preview before any picture strip was decoded. Room: ~40 characters.
debug-fx-no-strips = Noch keine dekodierten Streifen.
# Context: PC-FX video debugger panel, HuC6261 page, hint above the layer table: the rows follow the order in use, from the back layer to the front one. Room: one line.
debug-fx-mixer-order = Gültige Prioritätsreihenfolge von hinten nach vorn.
# Context: PC-FX video debugger panel, HuC6261 page, column heading above the layer names. Room: ~12 characters.
debug-fx-plane = Ebene
# Context: PC-FX video debugger panel, HuC6261 page, column heading answered On or Off: whether the layer is shown. Room: ~12 characters.
debug-fx-enabled = Aktiv
# Context: PC-FX video debugger panel, HuC6261 page, column heading: which pair of blending factors the layer uses. Room: ~14 characters.
debug-fx-blend-pair = Mischpaar
# Context: PC-FX video debugger panel, HuC6261 page, column heading: the first palette entry of the layer. Room: ~18 characters.
debug-fx-palette-offset = Palettenoffset
# Context: PC-FX video debugger panel, HuC6261 page, layer name: the background of the two VDC chips. Room: ~20 characters.
debug-fx-vdc-bg = VDC-Hintergrund
# Context: PC-FX video debugger panel, HuC6261 page, layer name: the sprites of the two VDC chips. Room: ~20 characters.
debug-fx-vdc-sprites = VDC-Sprites
# Context: PC-FX video debugger panel, HuC6261 page, column heading: the register value as last written. Room: ~12 characters.
debug-fx-live = Aktuell
# Context: PC-FX video debugger panel, HuC6261 page, column heading: the register value the chip is using now. Room: ~12 characters.
debug-fx-latched = Übernommen
# Context: PC-FX events debugger panel, button that starts recording events. Also in the PC-FXGA Aurora panel. Room: ~18 characters.
debug-fx-start = Aufzeichnung starten
# Context: PC-FX events debugger panel, button that stops recording events. Also in the PC-FXGA Aurora panel. Room: ~18 characters.
debug-fx-stop = Aufzeichnung stoppen
# Context: PC-FX events debugger panel, button that discards the recorded events. Also in the PC-FXGA Aurora panel. Room: ~18 characters.
debug-fx-clear = Verlauf löschen
# Context: PC-FX events debugger panel, hint shown while recording is off. "Start capture" is the button above it. Room: one line.
debug-fx-capture-hint = Starte die Aufzeichnung und setze die Ausführung fort oder führe einen Einzelschritt aus.
# Context: PC-FX events debugger panel, shown while recording is on but nothing was recorded. Room: one line.
debug-fx-no-events = Noch keine Ereignisse aufgezeichnet.
# Context: PC-FX events debugger panel, first choice of the Field list: always follow the newest field. Room: ~18 characters.
debug-fx-latest = Neuestes Halbbild
# Context: PC-FX events debugger panel, label of the list that picks the recorded video field (half of a frame). Room: ~10 characters.
debug-fx-field-picker = Halbbild
# Context: PC-FX events debugger panel, entry of the Field list; $field is its number, $tick the machine time it started at. Room: ~36 characters.
debug-fx-field = Halbbild { $field } · Tick { $tick }
# Context: PC-FX events debugger panel, warning when a field had more events than fit; $count is how many were lost. Room: ~32 characters.
debug-fx-dropped = Verworfene Ereignisse: { $count }
# Context: PC-FX events debugger panel, filter checkbox: writes to chip registers. Room: ~16 characters.
debug-fx-writes = Chip-Schreibzugriffe
# Context: PC-FX events debugger panel, filter checkbox: disc sectors read. Room: ~16 characters.
debug-fx-sectors = CD-Sektoren
# Context: PC-FX events debugger panel, filter checkbox: picture blocks of the Rainbow chip. Room: ~18 characters.
debug-fx-rainbow-blocks = Rainbow-Blöcke
# Context: PC-FX events debugger panel, filter checkbox and event text: the console was reset. A noun. Room: ~12 characters.
debug-fx-reset = Reset
# Context: PC-FX events debugger panel, name of the picture that places the events of a field by line and dot. Room: ~18 characters.
debug-fx-map = Halbbildkarte
# Context: PC-FX events debugger panel, note under the field map telling what its axes are. Keep the arrows. Room: ~48 characters.
debug-fx-axes = Zeile ↓ · Punkt ab Rasterflanke →
# Context: PC-FX events debugger panel, line above the event list; $count is the number of events left by the filters. Room: ~28 characters.
debug-fx-event-count = Angezeigte Ereignisse: { $count }
# Context: PC-FX events debugger panel, event detail, who made the write when it was not the console's processor: the emulator or debugger. Fills $actor of the next message. Room: ~12 characters.
debug-fx-host = Host
# Context: PC-FX events debugger panel, event detail of a write; $address is the hexadecimal address, $actor is "Host" or a V810 program address. Room: one line.
debug-fx-writer = Busadresse { $address } · Ausgelöst durch { $actor }
# Context: PC-FX events debugger panel, event detail of a KING memory fetch; $word is the memory word address or a dash, $accepted is On or Off. Room: one line.
debug-fx-fetch-detail = KRAM-Wort { $word } · Banktreffer { $accepted }
# Context: PC-FX events debugger panel, event detail, button that shows the instruction in the disassembly. Room: ~22 characters.
debug-fx-listing = Im Listing anzeigen
# Context: PC-FX events debugger panel, added after a field's name: recording started in the middle of it. Room: ~10 characters.
debug-fx-partial = Unvollständig
# Context: PC-FX events debugger panel, added after a field's name: the field has not ended yet. An adjective. Room: ~10 characters.
debug-fx-open = Offen
# Context: PC-FX events debugger panel, event text: a register write; $chip is a chip name, $port and $value are hexadecimal. Room: ~48 characters.
debug-fx-write = { $chip } schreiben { $port } ← { $value }
# Context: PC-FX events debugger panel, event text: the interrupt lines changed; $lines is hexadecimal, $level a number or a dash. Room: ~48 characters.
debug-fx-irq = IRQ-Leitungen { $lines } · V810-Pegel { $level }
# Context: PC-FX events debugger panel, event text: the processor took an interrupt; $code is its hexadecimal exception code. Room: ~32 characters.
debug-fx-irq-accept = V810 hat IRQ { $code } angenommen
# Context: PC-FX events debugger panel, event text: a DMA byte was acknowledged; $initiator is a chip name, $lane the byte's number, $address and $value are hexadecimal. Room: ~48 characters.
debug-fx-ack = { $initiator } ACK-Byte { $lane } · { $address } ← { $value }
# Context: PC-FX events debugger panel, event text: added after a DMA event: no memory exists at the address written. Room: ~28 characters.
debug-fx-unmapped = Nicht bestücktes Ziel
# Context: PC-FX events debugger panel, event text: sector kind, fills $kind of the CD sector event: a data sector. Room: ~10 characters.
debug-fx-data = Daten
# Context: PC-FX events debugger panel, event text: sector kind, fills $kind of the CD sector event: only the sector's header was read. Room: ~10 characters.
debug-fx-header = Header
# Context: PC-FX events debugger panel, event text: sector kind, fills $kind of the CD sector event: an audio sector. Room: ~10 characters.
debug-fx-audio = Audio
# Context: PC-FX events debugger panel, event text: a disc sector was read; $lba is its block number, $kind is Data, Header or Audio. Room: ~32 characters.
debug-fx-sector = CD-Sektor { $lba } · { $kind }
# Context: PC-FX events debugger panel, event text: the KING chip ran a fetch instruction; $slot is its number, $instruction is hexadecimal, $dot the position on the line. Room: ~52 characters.
debug-fx-slot = KING-Slot { $slot } · { $instruction } · Abrufpunkt { $dot }
# Context: PC-FX events debugger panel, event text: the Rainbow chip changed state on a picture block; $marker is hexadecimal, $state is a decoder state such as "Complete". Room: ~48 characters.
debug-fx-block = Rainbow-Block { $marker } · { $state }
# Context: PC-FX events debugger panel, event text: chip name, fills $chip of a write event: the gamepad ports. Room: ~20 characters.
debug-fx-input = Controlleranschlüsse
# Context: PC-FX events debugger panel, event text: chip name, fills $chip of a write event: the system control registers. Room: ~20 characters.
debug-fx-system = Systemsteuerung
# Context: PC-FX events debugger panel, event text: chip name, fills $chip of a write event: the timer. Room: ~12 characters.
debug-fx-timer = Timer

## Atari 5200 video debugger

# Context: Atari 5200 debugger, Display list and ANTIC DMA panels before any video frame was captured. Room: one line.
debug-a5200-wait = Führe den Atari 5200 aus oder gehe schrittweise vor, um die Videoaktivität zu erfassen.
# Context: Atari 5200 display list debugger: collapsible heading over the bytes the selected line reads. LMS is the ANTIC "load memory scan" instruction flag. Room: ~30 characters.
debug-a5200-screen-memory = LMS-Bildschirmspeicher
# Context: Atari 5200 display list debugger: collapsible heading over the pictures of the character sets. Room: ~24 characters.
debug-a5200-charset = Zeichensatz
# Context: Atari 5200 debugger: heading over the player/missile graphics, and the ANTIC DMA map legend entry for their fetches. Room: ~24 characters.
debug-a5200-player-missile = Spieler/Raketen
# Context: Atari 5200 display list debugger: player/missile graphics use one byte per scanline. Room: ~30 characters.
debug-a5200-single-line = Einzeilige Auflösung
# Context: Atari 5200 display list debugger: player/missile graphics use one byte per two scanlines. Room: ~30 characters.
debug-a5200-double-line = Zweizeilige Auflösung
# Context: Atari 5200 display list debugger: caption over the missile graphics column. Room: ~12 characters.
debug-a5200-missiles = Raketen
# Context: Atari 5200 display list debugger: caption over one player graphics column; $number is 0 to 3. Room: ~12 characters.
debug-a5200-player = Spieler { $number }
# Context: Row of the Atari 5200 display list: a blank-line instruction; $count is the number of blank scanlines, 1 to 8. Room: ~16 characters.
debug-a5200-blank = Leerzeilen × { $count }
# Context: Row of the Atari 5200 display list: an ANTIC graphics or text mode; $mode is one hex digit. Room: ~12 characters.
debug-a5200-mode = Modus { $mode }
# Context: Atari 5200 ANTIC DMA map, legend and cell details: the CPU had this cycle. Also used by the Atari 7800 DMA budget. Room: ~28 characters.
debug-a5200-cpu = CPU
# Context: Atari 5200 ANTIC DMA map, legend and cell details: memory refresh had this cycle. Room: ~28 characters.
debug-a5200-refresh = Speicherauffrischung
# Context: Atari 5200 ANTIC DMA map, legend and cell details: display list fetch. Also the name of the display list debugger tab. Room: ~28 characters.
debug-a5200-dl = Anzeigeliste
# Context: Atari 5200 ANTIC DMA map, legend and cell details: fetch of the address operand of a display list instruction. Room: ~28 characters.
debug-a5200-lms = LMS
# Context: Atari 5200 ANTIC DMA map, legend and cell details: fetch of a character code (which character to draw). Room: ~28 characters.
debug-a5200-name = Zeichencode
# Context: Atari 5200 ANTIC DMA map, legend and cell details: fetch of the pixel data of a character. Room: ~28 characters.
debug-a5200-data = Zeichendaten
# Context: Atari 5200 ANTIC DMA map, legend and cell details: one fetch serving as both character code and character data. Room: ~28 characters.
debug-a5200-name-data = Zeichencode und -daten
# Context: Atari 5200 ANTIC DMA map, legend and cell details: fetch of bitmap screen data. Room: ~28 characters.
debug-a5200-playfield = Spielfeld
# Context: Atari 5200 ANTIC DMA map, legend and cell details: the CPU was stopped by the WSYNC register. Also used by the Atari 7800 DMA budget. Room: ~28 characters.
debug-a5200-wsync = WSYNC
# Context: Atari 5200 ANTIC DMA map, legend and cell details: nobody used the cycle. Room: ~28 characters.
debug-a5200-idle = Leerlauf
# Context: Atari 5200 ANTIC DMA map, legend and cell details: the capture has no information about this cycle. Room: ~28 characters.
debug-a5200-unobserved = Nicht erfasst
# Context: Atari 5200 ANTIC DMA debugger: legend and event list entry for a CPU write to a hardware register. Room: ~24 characters.
debug-a5200-register-write = Registerschreibzugriff
# Context: Atari 5200 ANTIC DMA debugger: the non-maskable interrupt, in the legend and event list. A hardware signal name. Room: ~12 characters.
debug-a5200-nmi = NMI
# Context: Atari 5200 ANTIC DMA debugger: an interrupt request from the POKEY chip, in the legend and event list. Room: ~16 characters.
debug-a5200-irq = POKEY-IRQ
# Context: Atari 5200 ANTIC DMA debugger: selector for the page with the cycle-by-scanline map. Room: ~14 characters.
debug-a5200-grid = DMA-Raster
# Context: Name of the Atari 5200 debugger tab about the cycles ANTIC takes from the CPU. Room: ~14 characters.
debug-a5200-dma = ANTIC-DMA
# Context: Atari 5200 ANTIC DMA debugger: selector for the page listing register writes and interrupts. Room: ~14 characters.
debug-a5200-events = Ereignisse
# Context: Atari 5200 ANTIC DMA debugger: selector for the page counting CPU cycles per scanline. Also used by the Atari 7800 DMA budget. Room: ~14 characters.
debug-a5200-budget = Zyklusbudget
# Context: Button in the Atari 5200 and 7800 DMA debuggers: jump to the selected instruction in the disassembly. Room: ~24 characters.
debug-a5200-listing = Im Listing anzeigen
# Context: Atari 5200 ANTIC DMA debugger: the display list interrupt, in events and before its cycle count. A hardware name. Room: ~10 characters.
debug-a5200-dli = DLI
# Context: Atari 5200 ANTIC DMA debugger: the vertical blank interrupt, in events and before its cycle count. A hardware name. Room: ~10 characters.
debug-a5200-vbi = VBI
# Context: Atari 5200 ANTIC DMA debugger, event list: the moment the NMI line signals, followed by the interrupt name. Room: ~16 characters.
debug-a5200-edge = NMI-Flanke
# Context: Atari 5200 ANTIC DMA debugger, event list: the CPU started an interrupt handler, followed by its name and address. Room: ~22 characters.
debug-a5200-entry = Interrupt-Eintritt
# Context: Atari 5200 ANTIC DMA cycle budget: label before the count for the whole screen. Room: ~12 characters.
debug-a5200-screen = Bildschirm
# Context: Atari 5200 ANTIC DMA cycle budget: explains the "CPU/observed" number pairs below. Room: two lines.
debug-a5200-budget-description = CPU-Zyklen / erfasste Zyklen. DLI-Zeilen zählen auch zum Bildschirmbudget.
# Context: Atari 5200 ANTIC DMA debugger: empty state of the event list. Room: one line.
debug-a5200-no-events = Keine Registerschreibzugriffe oder Interrupts erfasst.

## PC-FXGA debugger

# Context: PC-FXGA Aurora debugger panel, page button for one of the two picture buffers; $buffer is 0 or 1. Room: ~20 characters.
debug-fxga-buffer = Bildpuffer { $buffer }
# Context: PC-FXGA Aurora debugger panel, page button for the depth buffer of the 3D chip. Room: ~12 characters.
debug-fxga-depth = Z-Puffer
# Context: PC-FXGA Aurora debugger panel, page button for the texture memory. Room: ~14 characters.
debug-fxga-texture = Textur-RAM
# Context: PC-FXGA Aurora debugger panel, label of the number field that picks the part of texture memory to show. Room: ~16 characters.
debug-fxga-bank = Texturbank
# Context: PC-FXGA Aurora debugger panel, position of the Aurora chip's raster beam; $line is the line, $dot the dot. Room: ~28 characters.
debug-fxga-beam = Aurora-Zeile { $line } · Bildpunkt { $dot }
# Context: PC-FXGA Aurora debugger panel, which picture buffer is on screen; $buffer is 0 or 1. Room: ~20 characters.
debug-fxga-front = Aktiver Bildpuffer: { $buffer }
# Context: PC-FXGA Aurora debugger panel, hint above the depth buffer preview: brightness stands for the upper 8 bits of the depth. Room: one line.
debug-fxga-depth-preview = Die Graustufe zeigt das obere Byte jedes Z-Werts.
# Context: PC-FXGA Aurora debugger panel, hint above the texture preview: brightness stands for the stored value; $bits is the size of one texel in bits. Room: one line.
debug-fxga-texture-preview = Die Graustufen zeigen die rohen { $bits }-Bit-Texel.
# Context: PC-FXGA Aurora debugger panel, title of the collapsible list with the results of the last 3D vertex transform. Room: ~24 characters.
debug-fxga-results = Transformationsergebnisse
# Context: PC-FXGA Aurora debugger panel, FIFO page, how full the command queue is; $used is a number of words out of 32. Keep FIFO. Room: ~24 characters.
debug-fxga-fifo = FIFO: { $used } / 32 Wörter
# Context: PC-FXGA Aurora debugger panel, FIFO page, the command being received; $header is hexadecimal, $received and $target count its words. Room: ~48 characters.
debug-fxga-packet = Paket { $header } · Datenwörter { $received } / { $target }
# Context: PC-FXGA Aurora debugger panel, FIFO page, heading above the list of the last commands. Room: ~20 characters.
debug-fxga-recent = Letzte Befehle
# Context: PC-FXGA Aurora debugger panel, FIFO page, shown while recording is on but no command has completed. Room: one line.
debug-fxga-no-commands = Seit Aufzeichnungsbeginn wurde kein Befehl abgeschlossen.
# Context: PC-FXGA Aurora debugger panel, FIFO page, hint shown while recording is off. Room: one line.
debug-fxga-capture-commands = Starte die Ereignisaufzeichnung, um abgeschlossene Befehle zu erfassen.
# Context: PC-FX events debugger panel, event text: the PC-FXGA Aurora chip changed the buffer on screen or its interrupts; $buffer is 0 or 1, $causes is hexadecimal. Room: ~40 characters.
debug-fxga-state = Aurora-Puffer { $buffer } · IRQ-Ursachen { $causes }
# Context: PC-FX events debugger panel, event text: the PC-FXGA Aurora chip completed a command; $code is its hexadecimal number, $words the count of words after its header. Also in the Aurora panel. Room: ~36 characters.
debug-fxga-command = Aurora-Befehl { $code } · { $words } Datenwörter

## Atari 5200 guest diagnostics

# Context: Debugger tab that opens the panel listing likely bugs in the running game (the guest), not faults of the emulator. Room: ~24 characters.
debug-guest-faults = Programmfehler
# Context: Guest faults debugger panel: button that empties the list and lets every rule report again. Room: ~24 characters.
debug-guest-fault-again = Erneut melden
# Context: Guest faults debugger panel: note above the findings, on systems where the detectors have no start button. Room: one or two lines.
debug-guest-fault-open = Die Detektoren laufen, solange diese Seite geöffnet ist. Jede Regel meldet einmal.
# Context: Guest faults debugger panel: note when reads of memory the game never wrote cannot be detected. Room: one or two lines.
debug-guest-fault-no-ram = Prüfungen auf nicht initialisierten Speicher sind aus. Dafür müssen die Detektoren ab dem Einschalten laufen.
# Context: Guest faults debugger panel: empty state while the detectors run. Room: one line.
debug-guest-fault-empty = Noch keine Befunde.
# Context: Button in the Atari 5200 code and data coverage panel: copy the disassembly as source for the MADS assembler (a program name). Room: ~24 characters.
shell-a5200-cdl-copy-mads = MADS-Quelle kopieren
# Context: Note in the Atari 5200 code and data coverage panel after the assembler source was copied. Room: one line.
shell-a5200-cdl-copied = Der Modulquelltext wurde in die Zwischenablage kopiert.

# Context: Atari 5200 Guest faults panel: button that turns the fault detectors on. Room: ~24 characters.
debug-a5200-fault-start = Prüfungen starten
# Context: Atari 5200 Guest faults panel: button that turns the fault detectors off. Room: ~24 characters.
debug-a5200-fault-stop = Prüfungen stoppen
# Context: Atari 5200 Guest faults panel: button that empties the list of findings. Room: ~24 characters.
debug-a5200-fault-clear = Meldungen löschen
# Context: Atari 5200 Guest faults panel: hint shown when the detectors were started too late to check for reads of unwritten RAM. Room: one or two lines.
debug-a5200-fault-cold = Starte beim Einschalten, um RAM-Lesezugriffe vor dem ersten Schreiben zu erfassen.
# Context: Atari 5200 Guest faults panel: empty state while the detectors run. Room: one line.
debug-a5200-fault-empty = Noch keine Meldungen.
# Context: Atari 5200 Guest faults panel: title of a finding that may be intentional behaviour. Room: ~32 characters.
debug-a5200-observation = Beobachtung
# Context: Atari 5200 Guest faults panel: title of a finding that is likely a bug in the game. Room: ~32 characters.
debug-a5200-fault = Möglicher Programmfehler
# Context: Atari 5200 Guest faults panel: button under a finding that copies a question for an AI assistant. Room: ~24 characters.
debug-a5200-copy-prompt = Prompt kopieren
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): the display list wrapped within its 1 KiB page. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-list = ANTIC erreichte das Ende einer 1-KiB-Seite der Anzeigeliste und las das nächste Byte am Anfang derselben Seite. Das kann beabsichtigt sein.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): screen data wrapped within its 4 KiB page. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-screen = ANTIC erreichte das Ende einer 4-KiB-Seite der Bilddaten und las das nächste Byte am Anfang derselben Seite. Das kann beabsichtigt sein.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): a graphics base address has bits the hardware ignores. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-base = Der in PMBASE oder CHBASE geschriebene Wert setzt Bits, die ANTIC bei dieser Ausrichtung ignoriert.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): a display list interrupt nested inside another. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-dli = Ein Anzeigelisten-Interrupt trat ein, während der vorherige noch bearbeitet wurde. Prüfe, ob die Routine vor dem nächsten Interrupt zurückkehrt.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): the vertical blank handler overran. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-vbi = Die Routine für die vertikale Austastlücke lief beim Beginn der nächsten Austastlücke noch. Prüfe, wie viel Arbeit sie vor der Rückkehr erledigt.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): an interrupt vector was read before it was written. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-vector = Die Interrupt-Routine las ein Byte ihres RAM-Vektors, bevor es geschrieben wurde. Schreibe beide Bytes, bevor du den Interrupt freigibst.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): a POKEY interrupt was never acknowledged. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-irq = Dieselbe POKEY-Interruptquelle blieb beim dreimaligen Aufruf der Routine aktiv. Prüfe, wo die Routine diesen Interrupt quittiert.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): an analog controller position was read too early. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-pot = Das Spiel las ein POT-Register während der Messung. Warte auf eine Null im zugehörigen ALLPOT-Bit, wenn du den endgültigen Wert brauchst.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): RAM was read before it was written. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-ram = Die CPU las ein RAM-Byte, bevor es geschrieben wurde. Prüfe, wo das Programm dieses Byte initialisiert.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): the stack overflowed. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-stack = Mehr als 256 Stapelbytes waren noch belegt. Ein Schreibzugriff auf den Stapel überschrieb ein belegtes Byte. Prüfe die Stapeloperationen und Aufrufe ohne Rückkehr.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): the CPU stopped on a JAM instruction. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-jam = SALLY holte einen JAM-Befehl und stellte die Ausführung ein. Prüfe den Befehl und wie er erreicht wurde.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): a cartridge bank switch that looks accidental. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-hotspot = Ein Schreibzugriff traf einen Bankwahlschalter des Moduls. Er kam durch eine indizierte Adresse von außerhalb des Schalterbereichs oder durch einen zusätzlichen Schreibzyklus zustande. Prüfe die Adresse und ob die Umschaltung beabsichtigt war.
# Context: Atari 5200 Guest faults panel: where a finding happened. $address is a hex address, $frame and $line count the video frame and scanline, $slot is the machine cycle within the line. Room: one line.
debug-a5200-fault-facts = Adresse { $address } · Bild { $frame } · Zeile { $line } · Takt { $slot }
# Context: Atari 5200 Guest faults panel: the byte involved in a finding; $value is hex. Added after the location line. Room: ~20 characters.
debug-a5200-fault-value = Wert { $value }
# Context: Line of the copied Atari 5200 finding prompt: $pc is the address of the CPU instruction, maybe with a symbol name. Room: one line.
debug-a5200-fault-pc = CPU-Befehl { $pc }
# Context: Question ending the copied prompt for a finding that may be intentional; read by an AI assistant. Room: a paragraph.
debug-a5200-prompt-observation = Hilf mir zu prüfen, ob dieses Verhalten beim Atari 5200 beabsichtigt ist, und erkläre, was die Konsole dabei tut.
# Context: Question ending the copied prompt for a likely fault; read by an AI assistant. Room: a paragraph.
debug-a5200-prompt-fault = Hilf mir, die Ursache für diese Meldung beim Atari 5200 zu finden, und schlage bei Bedarf eine Änderung vor.
# Context: MARIA display list tab in the Atari 7800 debugger.
debug-a7800-dl = MARIA-Anzeigeliste

# Context: Empty state of the MARIA display list debugger.
debug-a7800-dl-wait = Warte auf MARIA-DMA…

# Context: Zone list heading in the MARIA display list debugger.
debug-a7800-zones = Zonen

# Context: Raster line selector in the MARIA display list debugger.
debug-a7800-lines = Rasterzeilen

# Context: Object list heading in the MARIA display list debugger.
debug-a7800-objects = Objekte

# Context: Heading above the indexed-colour object preview.
debug-a7800-object-preview = Objektvorschau (Palettenindizes)

# Context: Atari 7800 debugger toolbar: button that runs to the next line of the loaded source file.
shell-debugger-step-source = Quellschritt
# Context: Atari 7800 debugger toolbar: tooltip of the "Step source" button. It follows calls into subroutines.
shell-debugger-step-source-help = Zur nächsten Quellzeile laufen und in Aufrufe einsteigen

# Context: Atari 7800 debugger tab and headings above the recent opcode fetches.
debug-a7800-symbols = Symbole und Quellcode
# Context: Atari 7800 debugger, Symbols and source panel: column header for the SALLY (6502) CPU address of each recently fetched opcode.
debug-a7800-fetch-address = SALLY-Adresse
# Context: Atari 7800 debugger, Symbols and source panel: column header for the cartridge ROM offset each recently fetched opcode was read from.
debug-a7800-fetch-offset = ROM-Offset
# Context: Atari 7800 debugger, Symbols and source panel: shown in place of the recent opcode fetches table when nothing was captured.
debug-a7800-fetch-empty = In diesem Halbbild wurden keine Opcode-Abrufe erfasst.

## Atari 7800 graphics viewers

# Context: Debugger tab that opens the Atari 7800 graphics viewers (frame, character sheet, palettes, line buffers).
debug-a7800-gfx = Grafik
# Context: Atari 7800 debugger, Graphics panel: shown when the emulator cannot provide the graphics view at the current stopping point.
debug-a7800-gfx-unavailable = Die Grafikbetrachter sind an dieser Stelle nicht verfügbar.
# Context: Atari 7800 debugger, Graphics panel: tab showing the captured video frame.
debug-a7800-gfx-frame = Bild
# Context: Atari 7800 debugger, Graphics panel: tab showing cartridge graphics decoded from a chosen address, as pixels or as characters.
debug-a7800-gfx-sheet = Grafiken und Zeichen
# Context: Atari 7800 debugger, Graphics panel: tab showing the background colour and the eight MARIA palettes.
debug-a7800-gfx-palettes = Paletten
# Context: Atari 7800 debugger, Graphics panel: tab showing the contents of MARIA's two line RAM buffers.
debug-a7800-gfx-lines = Zeilenpuffer
# Context: Atari 7800 debugger, Graphics panel: warning that the capture buffer overflowed. { $count } is the number of records lost.
debug-a7800-gfx-dropped = { $count } Einträge passten nicht in die Aufzeichnung.
# Context: Atari 7800 debugger, Graphics panel: checkbox that draws an outline around each object on the captured frame.
debug-a7800-gfx-objects = Objektumrisse
# Context: Atari 7800 debugger, Graphics panel: checkbox that draws an outline around each display zone on the captured frame.
debug-a7800-gfx-zones = Zonenumrisse
# Context: Atari 7800 debugger, Graphics panel: note explaining black lines, which were displayed by the TIA (2600 video chip) and are not captured.
debug-a7800-gfx-tia = Einige aufgezeichnete Zeilen zeigten TIA-Video und sind hier schwarz.
# Context: Atari 7800 debugger, Graphics panel: shown instead of the frame before any frame has been captured.
debug-a7800-gfx-wait = Aufzeichnung starten, dann ausführen oder schrittweise fortfahren, um das Bild zu sehen.
# Context: Atari 7800 debugger, Graphics panel: label above the checkboxes that hide palettes, zones or objects from the drawn image only, without changing the game.
debug-a7800-gfx-hide = Nur in dieser Ansicht ausblenden
# Context: Atari 7800 debugger, Graphics panel: button that unhides every hidden palette, zone and object.
debug-a7800-gfx-show-all = Alles anzeigen
# Context: Atari 7800 debugger, Graphics panel: checkbox that hides one display zone. { $address } is the zone's hexadecimal address, such as $1F00.
debug-a7800-gfx-zone = Zone { $address }
# Context: Atari 7800 debugger, Graphics panel: checkbox that decodes the graphics as character (indirect) mode, where bytes are character codes.
debug-a7800-gfx-characters = Zeichen
# Context: Atari 7800 debugger, Graphics panel: label of the hexadecimal start address of the graphics being decoded.
debug-a7800-gfx-address = Adresse
# Context: Atari 7800 debugger, Graphics panel: label of the number input for how many bytes wide each decoded object is.
debug-a7800-gfx-bytes = Bytes Breite
# Context: Atari 7800 debugger, Graphics panel: label of the number input for how many scan lines tall each decoded object is.
debug-a7800-gfx-rows = Zeilen
# Context: Atari 7800 debugger, Graphics panel: label of the number input choosing which palette (0 to 7) colours the decoded graphics.
debug-a7800-gfx-palette = Palette
# Context: Atari 7800 debugger, Graphics panel: tag beside the line RAM buffer MARIA is currently displaying.
debug-a7800-gfx-shown = Auf dem Bildschirm
# Context: Atari 7800 debugger, Graphics panel: tag beside the line RAM buffer MARIA is currently filling for a later line.
debug-a7800-gfx-building = Im Aufbau
# Context: Debugger tab that opens the Atari 7800 memory, trace, code/data and profiler views.
debug-a7800-memory = Atari-7800-Speicher
# Context: Atari 7800 debugger, memory panel: memory region choice for the console's work RAM, including its mirrored addresses.
debug-a7800-ram = Konsolen-RAM und Spiegel
# Context: Atari 7800 debugger, memory panel: memory region choice for the RAM inside the RIOT (6532) chip.
debug-a7800-riot-ram = RIOT-RAM
# Context: Atari 7800 debugger, memory panel: memory region choice for the I/O and timer registers of the RIOT (6532) chip.
debug-a7800-riot-io = RIOT-Register
# Context: Atari 7800 debugger, memory panel: memory region choice for the registers of the MARIA video chip.
debug-a7800-maria = MARIA-Register
# Context: Atari 7800 debugger, memory panel: memory region choice for the recorded copy of values written to the write-only TIA registers.
debug-a7800-tia-shadow = TIA-Schreibspiegel
# Context: Atari 7800 debugger, memory panel: memory region choice for the cartridge's ROM.
debug-a7800-cart-rom = Modul-ROM
# Context: Atari 7800 debugger, memory panel: memory region choice for RAM on the cartridge.
debug-a7800-cart-ram = Modul-RAM
# Context: Atari 7800 debugger, memory panel: memory region choice for the console's BIOS ROM.
debug-a7800-bios = BIOS-ROM
# Context: Atari 7800 debugger, memory panel: memory region choice for the ROM of the High Score Cartridge (HSC).
debug-a7800-hsc-rom = HSC-ROM
# Context: Atari 7800 debugger, memory panel: memory region choice for the battery-backed save RAM of the High Score Cartridge (HSC).
debug-a7800-hsc-sram = HSC-SRAM
# Context: Atari 7800 debugger, memory panel: memory region choice for the RAM of the XM expansion module.
debug-a7800-xm-ram = XM-RAM
# Context: Atari 7800 debugger, memory panel: tab listing the captured execution and bus events.
debug-a7800-trace = Ablaufprotokoll
# Context: Atari 7800 debugger, memory panel: tab of the code/data log, which marks how each cartridge byte was used.
debug-a7800-cdl = Code / Daten
# Context: Atari 7800 debugger, memory panel: legend of the code/data log; each two-digit hexadecimal value is a flag bit. DLL is display list list, DL is display list.
debug-a7800-cdl-key = 01 CPU-Opcode · 02 CPU-Operand · 04 CPU-Daten · 08 DLL · 10 DL · 20 MARIA-Karte · 40 MARIA-Grafik
# Context: Atari 7800 debugger, memory panel: column headings above the profiler rows: program counter, storage location, instruction count, clock ticks spent.
debug-a7800-profile-columns = PC · Speicher · Befehle · Takte
# Context: Atari 7800 debugger, memory panel: placeholder in the search box for finding a byte value, typed in hexadecimal, in the memory view.
debug-a7800-find-byte = Hex-Byte suchen
# Context: Atari 7800 debugger, memory panel: heading above the last recorded SALLY CPU write to the selected byte.
debug-a7800-last-writer = Letzter Schreibzugriff
# Context: Atari 7800 debugger, memory panel: shown when the captured history holds no write to the selected byte.
debug-a7800-no-writer = Kein Schreibzugriff im aufgezeichneten Verlauf
# Context: Atari 7800 debugger, memory panel: label of the number input choosing which page of a long region or log is shown.
debug-a7800-bank = Bank
# Context: Atari 7800 debugger, memory panel: warning that trace records were lost; the number lost follows this text.
debug-a7800-dropped = Verworfene Einträge
## Atari 7800 DMA budget and events
# Context: Debugger tab and heading for MARIA's DMA time per scan line and the DMA and register events.
debug-a7800-dma-budget = DMA-Budget und Ereignisse
# Context: Atari 7800 debugger, DMA budget panel: shown before any DMA or register events have been captured.
debug-a7800-dma-wait = Starte den Atari 7800 oder führe einen Schritt aus, um DMA- und Registeraktivität zu erfassen.
# Context: Atari 7800 debugger, DMA budget panel: warning that the capture does not cover the whole frame. { $lost } is the number of records lost.
debug-a7800-dma-partial = Teilerfassung · { $lost } Einträge verworfen
# Context: Atari 7800 debugger, DMA budget panel: toggle that selects the grid of events by scan line and position, instead of the budget view.
debug-a7800-dma-grid = Ereignisraster
# Context: Atari 7800 debugger, DMA budget panel: legend entry and event label for time the CPU is stopped by MARIA's HALT signal.
debug-a7800-dma-halt = MARIA-HALT
# Context: Atari 7800 debugger, DMA budget panel: legend entry for where MARIA ran out of DMA time on a line.
debug-a7800-dma-overrun = Budgetgrenze
# Context: Atari 7800 debugger, DMA budget panel: label of the slider choosing which scan line's figures are shown.
debug-a7800-dma-line = Zeile
# Context: Atari 7800 debugger, DMA budget panel: figures for the chosen line. { $dma } is MARIA DMA time in dots, { $cpu } CPU cycles granted, { $slow } slow CPU cycles, { $seen } clock ticks captured.
debug-a7800-dma-line-budget = DMA { $dma } Punkte · CPU { $cpu } gewährte Zyklen · { $slow } langsame Zyklen · { $seen } erfasste Takte
# Context: Atari 7800 debugger, DMA budget panel: button that filters events to the line's display zone. { $address } is the hexadecimal DLL (display list list) entry address.
debug-a7800-dma-zone = Ereignisse für DLL { $address } anzeigen
# Context: Atari 7800 debugger, DMA budget panel: checkbox that shows DMA passes and CPU cycle events alongside register accesses.
debug-a7800-dma-timing = DMA- und CPU-Taktung
# Context: Atari 7800 debugger, DMA budget panel: button that removes the display zone filter. { $address } is the filtered hexadecimal DLL entry address.
debug-a7800-dma-clear-zone = DLL-Filter entfernen ({ $address })
# Context: Atari 7800 debugger, DMA budget panel: caption of the event grid: rows are scan lines, columns are clock ticks from the start of the line.
debug-a7800-dma-grid-axis = Zeile × Referenztakt innerhalb der Zeile
# Context: Atari 7800 debugger, DMA budget panel: button that clears the grid cell filter. { $line } is the selected scan line, { $tick } the selected tick within it.
debug-a7800-dma-show-all = Alle Ereignisse anzeigen (Auswahl { $line } × { $tick })
# Context: Atari 7800 debugger, DMA budget panel: checkbox filtering events of the MARIA video chip.
debug-a7800-dma-maria = MARIA
# Context: Atari 7800 debugger, DMA budget panel: checkbox filtering events of the TIA chip.
debug-a7800-dma-tia = TIA
# Context: Atari 7800 debugger, DMA budget panel: checkbox filtering events of the RIOT (6532) chip.
debug-a7800-dma-riot = RIOT
# Context: Atari 7800 debugger, DMA budget panel: checkbox filtering events of the POKEY sound chip.
debug-a7800-dma-pokey = POKEY
# Context: Atari 7800 debugger, DMA budget panel: checkbox filtering writes to the cartridge's bank switching registers.
debug-a7800-dma-bank = Bankregister
# Context: Atari 7800 debugger, DMA budget panel: why a DMA pass ended: it reached the end marker of the display list.
debug-a7800-dma-terminator = Endmarke
# Context: Atari 7800 debugger, DMA budget panel: why a DMA pass ended: DMA time ran out before the next object header could be read.
debug-a7800-dma-header-cutoff = Budget vor dem nächsten Header erschöpft
# Context: Atari 7800 debugger, DMA budget panel: why a DMA pass ended: DMA time ran out partway through an object's graphics.
debug-a7800-dma-graphics-cutoff = Aktuelles Objekt abgeschnitten
# Context: Atari 7800 debugger, DMA budget panel: event row for one MARIA DMA pass. { $request } is when DMA was requested, { $dots } its duration in dots, { $release } when the CPU is due to be released, { $cutoff } the translated reason it ended.
debug-a7800-dma-pass = DMA-Anfrage bei { $request } · { $dots } Punkte · Freigabe fällig bei { $release } · { $cutoff }
# Context: Atari 7800 debugger, DMA budget panel: event row for MARIA letting the CPU run again.
debug-a7800-dma-release = MARIA hat HALT freigegeben
# Context: Atari 7800 debugger, DMA budget panel: event row for MARIA raising a display list interrupt (DLI).
debug-a7800-dma-dli = DLI
# Context: Atari 7800 debugger, DMA budget panel: event label for a CPU cycle run at the slow clock speed.
debug-a7800-dma-slow = Langsamer CPU-Zyklus

# Atari 7800 guest observations
# Context: Debugger tab listing likely programming faults found in the running game.
debug-a7800-guest = Gastfehler
# Context: Atari 7800 debugger, Guest faults panel: button that clears what was already reported, so the faults can be reported again.
debug-a7800-guest-again = Erneut melden
# Context: Atari 7800 debugger, Guest faults panel: hint that reads of uninitialised RAM are only tracked if the console is restarted while this panel is open.
debug-a7800-guest-ram = Die Konsole mit geöffnetem Panel aus- und wieder einschalten, um die RAM-Initialisierung zu verfolgen.
# Context: Atari 7800 debugger, Guest faults panel: shown when no faults have been found.
debug-a7800-guest-empty = Bisher keine Beobachtungen.
# Context: Atari 7800 debugger, Guest faults panel: button that copies a fault description as a prompt for an AI assistant.
debug-a7800-guest-copy = Prompt kopieren
# Context: Debugger tab and heading showing the state of the Atari 7800 sound chips.
debug-a7800-audio = 7800-Audio
# Context: Atari 7800 debugger, audio panel: column header for the sound channel number.
debug-a7800-channel = Kanal
# Context: Atari 7800 debugger, audio panel: column header for a POKEY channel's counter, also the label before the two YM2151 timer values.
debug-a7800-timer = Timer
# Context: Atari 7800 debugger, audio panel: column header for the value a POKEY channel currently feeds to the digital-to-analog converter.
debug-a7800-dac = DAC
# Context: Atari 7800 debugger, audio panel: column header for the note and frequency a POKEY channel is playing.
debug-a7800-pitch = Tonhöhe
# Context: Atari 7800 debugger, audio panel: checkbox that silences one sound channel.
debug-a7800-mute = Stumm
# Context: Atari 7800 debugger, audio panel: checkbox that plays only the checked sound channels.
debug-a7800-solo = Solo
# Context: Atari 7800 debugger, audio panel: footnote under the POKEY tables about the accuracy of the pitch column; Φ2 is the chip's clock.
debug-a7800-pitch-hint = POKEY-Noten beziehen sich auf den nominalen schnellen Φ2-Takt. Langsame Buszyklen können die Tonhöhe senken.

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Game menu item and command palette row, Atari 5200 only: shows or hides the on-screen keypad. Room: ~24 characters.
shell-menu-keypad = Ziffernblock
# Context: Game menu item and command palette row, Atari 5200 only: opens joystick calibration. Room: ~28 characters.
shell-menu-calibrate-stick = Joystick kalibrieren…
# Context: Title of the on-screen keypad window (Atari 5200, Jaguar and others). Room: ~20 characters.
keypad-title = Ziffernblock
# Context: Title of the on-screen keyboard window, for a console that takes a keyboard. Room: ~20 characters.
keyboard-title = Tastatur
# Context: Keypad window: tab for the controller in one port of the console; $port is 1 to 4. Room: ~10 characters.
keypad-port = Port { $port }
# Context: Keypad window: tab for the keys on the console's own case, beside the tabs for its ports. Room: ~10 characters.
keypad-console = Konsole
# Context: Screen reader name of a keypad key: $key is the mark on the key, $name is what the game's manual calls it.
keypad-key-named = { $key }: { $name }
# Context: Screen reader name of the picture the player chose to show above the keypad.
keypad-picture-alt = Dein Bild für den Ziffernblock dieses Spiels
# Context: Keypad window button: opens joystick calibration. Room: ~28 characters.
keypad-calibrate = Joystick kalibrieren…
# Context: Keypad window button: picks a PNG file to show above the keys. Room: ~22 characters.
keypad-choose-picture = Bild wählen…
# Context: Keypad window button: stops showing the chosen picture. Room: ~22 characters.
keypad-remove-picture = Bild entfernen
# Context: Keypad window, help for players using a gamepad. South and East are button positions. Room: two lines.
keypad-pad-hint = Mit dem Steuerkreuz bewegen. Die untere Taste drückt das Feld und schließt. Die rechte schließt nur.
# Context: Keypad window: the chosen picture file cannot be shown. Room: two lines.
keypad-picture-unreadable = Dieses Bild kann nicht angezeigt werden. Wähle eine PNG-Datei.
# Context: Shown when the chosen keypad picture has a file name that cannot be stored. Room: one or two sentences.
keypad-picture-name = Dieser Dateiname kann nicht gespeichert werden. Benenne die Datei um und wähle sie erneut.
# Context: Keypad window checkbox: puts key outlines directly on the chosen card picture instead of below it. Room: ~24 characters.
keypad-keys-on-picture = Tasten auf dem Bild
# Context: Keypad window button: shows or hides the four inset sliders for Keys on the picture. Room: ~16 characters.
keypad-key-area = Tastenbereich
# Context: Keypad window slider: left inset of the key area on the card picture, in percent of width. Room: ~14 characters.
keypad-area-left = Links
# Context: Keypad window slider: top inset of the key area on the card picture, in percent of height. Room: ~14 characters.
keypad-area-top = Oben
# Context: Keypad window slider: right inset of the key area on the card picture, in percent of width. Room: ~14 characters.
keypad-area-right = Rechts
# Context: Keypad window slider: bottom inset of the key area on the card picture, in percent of height. Room: ~14 characters.
keypad-area-bottom = Unten
# Context: Title of the window with the player's own image over the picture of the game. Room: ~24 characters.
screen-overlay-title = Bildschirmfolie
# Context: Screen overlay window: checkbox that shows the image over the picture. Room: ~16 characters.
screen-overlay-show = Anzeigen
# Context: Screen overlay window: screen reader name of the list of the game's overlays.
screen-overlay-slot = Folie
# Context: Screen overlay window: one row of the list of overlays; $slot is its number, 1 to 8, and $file the name of its file. Room: ~28 characters.
screen-overlay-named = { $slot }: { $file }
# Context: Screen overlay window: stands for the file name in a row that has no file. Room: ~16 characters.
screen-overlay-empty = leer
# Context: Screen overlay window: help for a row that has no file. Room: three lines.
screen-overlay-empty-help = Wähle ein PNG-Bild, das wie eine Folie auf dem Fernseher über dem Bild liegt. Durchsichtige Bereiche lassen das Spiel durch.
# Context: Screen overlay window button: picks a PNG file. Room: ~22 characters.
screen-overlay-choose = Bild wählen…
# Context: Screen overlay window button: takes the image out of this row. The file is kept. Room: ~22 characters.
screen-overlay-remove = Entfernen
# Context: Screen overlay window: the chosen file cannot be shown. Room: two lines.
screen-overlay-unreadable = Dieses Bild kann nicht angezeigt werden. Wähle eine PNG-Datei.
# Context: Shown when the chosen overlay has a file name that cannot be stored. Room: one or two sentences.
screen-overlay-name = Dieser Dateiname kann nicht gespeichert werden. Benenne die Datei um und wähle sie erneut.
# Context: Screen overlay window: slider for the left edge of the image, in percent of the picture's width. Room: ~16 characters.
screen-overlay-left = Links
# Context: Screen overlay window: slider for the top edge of the image, in percent of the picture's height. Room: ~16 characters.
screen-overlay-top = Oben
# Context: Screen overlay window: slider for the width of the image, in percent of the picture's width. Room: ~16 characters.
screen-overlay-width = Breite
# Context: Screen overlay window: slider for the height of the image, in percent of the picture's height. Room: ~16 characters.
screen-overlay-height = Höhe
# Context: Screen overlay window: slider for how opaque the image is. Room: ~16 characters.
screen-overlay-opacity = Deckkraft
# Context: Screen overlay window: slider for the light of the room on the front of the image. Room: ~16 characters.
screen-overlay-room = Raumlicht
# Context: Screen overlay window: help under the room light slider. Room: three lines.
screen-overlay-room-help = Wie stark die Folie zu sehen ist, wo das Bild dunkel ist.
# Context: Screen overlay window button: puts the image back over the whole picture. Room: ~28 characters.
screen-overlay-reset = Ganzes Bild bedecken
# Context: Title of the joystick calibration dialog; $port is the console port, 1 to 4. Room: one line.
calibration-title = Joystick kalibrieren, Port { $port }
# Context: Title of the stick calibration dialog; $number is the player's controller, from 1. Room: one line.
calibration-title-left-stick = Controller { $number } kalibrieren, linker Stick
# Context: Title of the stick calibration dialog; $number is the player's controller, from 1. Room: one line.
calibration-title-right-stick = Controller { $number } kalibrieren, rechter Stick
# Context: Title of the dialog that adjusts one stick, trigger or knob. $control is the control and its port. Room: one line.
adjust-title = { $control } anpassen
# Context: Adjust dialog, above a bar that follows the player's stick or trigger; also the bar's accessible name. Room: one line.
adjust-place = Aktuelle Position
# Context: Adjust dialog, choice for a knob: it goes where the stick is. Room: ~26 characters.
adjust-follow = Dem Stick folgen
# Context: Adjust dialog, choice for a knob: it turns for as long as the stick is held. Room: ~26 characters.
adjust-turn = Drehen, solange gehalten
# Context: Adjust dialog, slider in percent: how far or fast the control moves. Room: ~20 characters.
adjust-sensitivity = Empfindlichkeit
# Context: Adjust dialog, slider in percent: travel near the rest of a stick or trigger that does nothing. Room: ~20 characters.
adjust-dead-zone = Totzone
# Context: Adjust dialog button: exchanges the control's two directions. Room: ~18 characters.
adjust-reverse = Umkehren
# Context: Adjust dialog button: puts the knob of the running game in its middle. Room: ~18 characters.
adjust-center = Mitte
# Context: Adjust dialog button: opens the calibration of the stick. Room: ~22 characters.
adjust-calibrate = Stick kalibrieren…
# Context: Adjust dialog button that closes it. Every change is already in use. Room: ~16 characters.
adjust-done = Fertig
# Context: Game menu item, command palette row and quick menu item: shows the switches and knobs on the case of the emulated console. Room: ~24 characters.
shell-menu-console-panel = Konsolenregler
# Context: Title of the window with the switches and knobs on the case of the emulated console. Room: ~24 characters.
console-panel-title = Konsolenregler
# Context: Console controls window: a switch is on. Room: ~8 characters.
console-panel-on = Ein
# Context: Console controls window: a switch is off. Room: ~8 characters.
console-panel-off = Aus
# Context: Console controls window, button beside a knob: puts it in its middle. Room: ~12 characters.
console-panel-center = Mitte
# Context: Console controls window, accessible name of "Center". $control is the knob. Read by screen readers only.
console-panel-center-for = { $control } in die Mitte stellen
# Context: One button in the list of shell-chip-start-buttons. $button is its name on the console, $key the key or controller button that presses it. Room: ~16 characters.
console-panel-button-key = { $button }: { $key }
# Context: Console controls window, help for players using a gamepad. South and East are button positions. Room: two lines.
console-panel-pad-hint = Hoch und runter wählt, links und rechts ändert. Die untere Taste schaltet oder stellt mittig. Die rechte schließt.
# Context: Same help when the window has only buttons to press. Room: two lines.
console-panel-pad-hint-buttons = Hoch und runter wählt. Die untere Taste drückt. Die rechte schließt.
# Context: Console controls window, while a recorded movie plays. Room: one line.
console-panel-movie = Der Film stellt diese Regler ein.
# Context: Joystick calibration, step 1. Room: two lines.
calibration-rest = Lass den Stick los und wähle dann Weiter.
# Context: Joystick calibration, step 2. Room: two lines.
calibration-circle = Bewege den Stick ein paarmal ganz im Kreis und wähle dann Speichern.
# Context: Joystick calibration, help for players using a gamepad. South and East are button positions. Room: two lines.
calibration-pad-hint = Untere Taste: Weiter oder Speichern. Rechte Taste: Abbrechen.
# Context: Joystick calibration button: go to step 2. Room: ~16 characters.
calibration-next = Weiter
# Context: Joystick calibration button: keep what was measured. Room: ~16 characters.
calibration-save = Speichern
# Context: Joystick calibration button: go back to step 1. Room: ~18 characters.
calibration-restart = Neu beginnen
# Context: Joystick calibration button: forget the measurements and use the standard range. Room: ~18 characters.
calibration-defaults = Standardwerte
# Context: Screen reader name of the square that shows where the stick is.
calibration-plot = Position des Sticks

# Atari 5200 debugger
# Context: Atari 5200 memory viewer: name of the address space holding the last values written to the GTIA chip registers. Room: ~24 characters.
debug-a5200-gtia-shadow = GTIA-Schreibschatten
# Context: Atari 5200 memory viewer: name of the address space holding the last values written to the ANTIC chip registers. Room: ~24 characters.
debug-a5200-antic-shadow = ANTIC-Schreibschatten
# Context: Atari 5200 memory viewer: name of the address space holding the last values written to the POKEY chip registers. Room: ~24 characters.
debug-a5200-pokey-shadow = POKEY-Schreibschatten
# Context: Atari 5200 profiler: collapsible heading over the execution cost of each cartridge bank. Room: ~30 characters.
debug-a5200-profile-banks = Summen nach Modulbank
# Context: Atari 5200 profiler: name of the code that is in no cartridge bank. Room: ~16 characters.
debug-a5200-unbanked = Ohne Bank
# Context: Atari 5200 profiler: collapsible heading over the cost of each interrupt handler. Room: ~30 characters.
debug-a5200-profile-interrupts = Interrupt-Routinen
# Context: Atari 5200 profiler row: $name is a hex bank number or the unbanked label; $instructions counts executed instructions; $ticks counts master clock ticks. Room: one line.
debug-a5200-bank-cost = { $name } · { $instructions } Befehle · { $ticks } Systemtakte
# Context: Atari 5200 profiler row: $source is a hardware interrupt name, $address where the handler starts, $entries how often it ran, $ticks its master clock ticks including what it calls. Room: one line.
debug-a5200-handler-cost = { $source } bei { $address } · { $entries } Aufrufe · { $ticks } Systemtakte inklusive Unterroutinen

## PC Engine video viewers (#597).

# Context: Video debugger tab of a PC Engine game. Room: ~10 characters.
shell-debugger-pce-tab = Video
# Context: PC Engine video panel while the other video chip is being read. Room: one line.
shell-debugger-pce-reading = Sitzung wird gelesen…
# Context: PC Engine video panel when the viewers cannot be read. Room: one line.
shell-debugger-pce-unavailable = Die Videoansichten sind an diesem Haltepunkt nicht verfügbar.
# Context: Button that picks one of the two video chips of a SuperGrafx; VDC is the chip name. Room: ~8 characters.
shell-debugger-pce-vdc = VDC { $number }
# Context: Page button in the PC Engine video panel: tile graphics. Room: ~12 characters.
shell-debugger-pce-tiles = Kacheln
# Context: Page button and table column: color palette. Room: ~12 characters.
shell-debugger-pce-palette = Palette
# Context: Page button: chip registers. Room: ~12 characters.
shell-debugger-pce-registers = Register
# Context: Page button: per-line raster information. Room: ~12 characters.
shell-debugger-pce-raster = Raster
# Context: Choice of which tiles to show: the background's. Room: ~24 characters.
shell-debugger-pce-background-tiles = Hintergrundkacheln
# Context: Choice of which tiles to show: the 16×16 sprite blocks. Room: ~24 characters.
shell-debugger-pce-sprite-cells = Sprite-Zellen
# Context: Palette picker entry; $number is 0–15. Room: ~14 characters.
shell-debugger-pce-palette-number = Palette { $number }
# Context: Checkbox: draw sprite cells from the second pair of bit planes. Room: ~28 characters.
shell-debugger-pce-plane-pair = Zweites Ebenenpaar
# Context: Tooltip of a sprite cell; $cell and $address are hexadecimal numbers. Room: one line.
shell-debugger-pce-cell-hover = Zelle { $cell } · VRAM-Wort { $address }
# Context: Tooltip of a background tile; $tile and $address are hexadecimal numbers. Room: one line.
shell-debugger-pce-tile-hover = Kachel { $tile } · VRAM-Wort { $address }
# Context: Size of the background map (BAT) in tiles. Room: one line.
shell-debugger-pce-bat-size = BAT: { $width }×{ $height } Kacheln
# Context: Legend of the outline drawn on the map; BXR and BYR are register names. Room: one line.
shell-debugger-pce-bat-window = Rahmen: Bildschirmfenster bei BXR/BYR, läuft am Kartenrand um
# Context: Tooltip of a map cell; $tile is a hexadecimal number. Room: one line.
shell-debugger-pce-bat-hover = Spalte { $column }, Zeile { $row } · Kachel { $tile } · Palette { $palette }
# Context: Sprite page: no screen line exceeds the sprite limit. Room: one line.
shell-debugger-pce-no-overflow = Keine Zeile hat mehr als 16 Sprite-Zellen.
# Context: Sprite page warning; $lines is a list such as 3–5, 9. Room: one line.
shell-debugger-pce-overflow-lines = Zeilen über dem Sprite-Limit: { $lines }
# Context: Slider that picks the screen line to inspect. Room: ~20 characters.
shell-debugger-pce-display-line = Bildschirmzeile
# Context: Sprite use of the chosen screen line. Room: one line.
shell-debugger-pce-line-load = Zeile { $line }: { $cells } Zellen angefordert, höchstens { $limit } sichtbar
# Context: Note under the sprite counts; SATB is the sprite table. Room: two lines.
shell-debugger-pce-selection-note = Auswahl in SATB-Reihenfolge. Eine kurze Austastlücke kann weitere Zellen verwerfen.
# Context: Sprite table column: the sprite picture. Room: ~10 characters.
shell-debugger-pce-image = Bild
# Context: Sprite table column: width and height. Room: ~10 characters.
shell-debugger-pce-size = Größe
# Context: Sprite table column: pattern number. Room: ~10 characters.
shell-debugger-pce-pattern = Muster
# Context: Sprite table column: priority over the background. Room: ~12 characters.
shell-debugger-pce-priority = Priorität
# Context: Sprite table column: mirroring. Room: ~10 characters.
shell-debugger-pce-flip = Spiegelung
# Context: Sprite table column: state on the chosen screen line. Room: ~14 characters.
shell-debugger-pce-on-line = In dieser Zeile
# Context: Sprite priority value: drawn over the background. Room: ~10 characters.
shell-debugger-pce-front = Vorne
# Context: Sprite priority value: drawn behind the background. Room: ~10 characters.
shell-debugger-pce-behind = Hinten
# Context: Sprite state on the line: displayed. Room: ~12 characters.
shell-debugger-pce-shown = Sichtbar
# Context: Sprite state on the line: cut by the sprite limit. Room: ~12 characters.
shell-debugger-pce-sprite-dropped = Verworfen
# Context: Sprite state on the line: half cut by the sprite limit. Room: ~16 characters.
shell-debugger-pce-partly-dropped = Halb verworfen
# Context: Heading over the background colors. Room: ~28 characters.
shell-debugger-pce-background-palettes = Hintergrundpaletten
# Context: Heading over the sprite colors. Room: ~28 characters.
shell-debugger-pce-sprite-palettes = Sprite-Paletten
# Context: Tooltip of a color; $index and $value are hexadecimal numbers. Room: one line.
shell-debugger-pce-entry = Eintrag { $index } · Wert { $value }
# Context: Raster page: where the beam stopped; clocks are master clocks. Room: one line.
shell-debugger-pce-beam = Zeile { $line }, Takt { $clocks }, Rasterzähler { $counter }
# Context: Programmed horizontal display window in dots. Room: one line.
shell-debugger-pce-horizontal = Horizontal: Sync { $sync }, Beginn { $start }, Breite { $width }, Ende { $end } Punkte
# Context: Programmed vertical display window in lines. Room: one line.
shell-debugger-pce-vertical = Vertikal: Sync { $sync }, Beginn { $start }, Höhe { $height }, Ende { $end } Zeilen
# Context: Burst mode (display off for the whole field) is active. Room: one line.
shell-debugger-pce-burst-on = Burst-Modus: an
# Context: Burst mode is not active. Room: one line.
shell-debugger-pce-burst-off = Burst-Modus: aus
# Context: Registers of the VRAM copy (DMA); values are hexadecimal. Room: one line.
shell-debugger-pce-vram-dma = VRAM-DMA: Quelle { $source }, Ziel { $destination }, Länge { $length }
# Context: Sprite table copy that runs when requested. Room: one line.
shell-debugger-pce-satb-once = SATB-DMA: Quelle { $source }, auf Anforderung
# Context: Sprite table copy that runs every field. Room: one line.
shell-debugger-pce-satb-repeat = SATB-DMA: Quelle { $source }, in jedem Halbbild
# Context: Button that starts recording per-line information. Room: ~20 characters.
shell-debugger-pce-start-capture = Aufzeichnung starten
# Context: Button that stops the recording. Room: ~20 characters.
shell-debugger-pce-stop-capture = Aufzeichnung stoppen
# Context: Button that empties the recording. Room: ~20 characters.
shell-debugger-pce-clear-capture = Verlauf löschen
# Context: Note under the recording buttons. Room: two lines.
shell-debugger-pce-capture-hint = Nach dem Start ausführen oder schrittweise weitergehen. Stoppen oder Laden eines Spielstands verwirft die Zeilen.
# Context: Checkbox: show the field before the one in progress. Room: ~28 characters.
shell-debugger-pce-previous-field = Voriges Halbbild zeigen
# Context: Heading of the recorded lines; $field is the field number. Room: one line.
shell-debugger-pce-field = Halbbild { $field }
# Context: Raster table column: video line. Room: ~8 characters.
shell-debugger-pce-line = Zeile
# Context: Raster table column: the chip's raster counter. Room: ~10 characters.
shell-debugger-pce-counter = Zähler
# Context: Raster table column: display, blanking or burst. Room: ~10 characters.
shell-debugger-pce-state = Zustand
# Context: Raster table column: clock of the line where the raster interrupt fired. Room: ~12 characters.
shell-debugger-pce-compare-clock = RCR-Takt
# Context: Raster table value: burst mode. Room: ~10 characters.
shell-debugger-pce-burst = Burst
# Context: Raster table value: picture lines. Room: ~10 characters.
shell-debugger-pce-display = Bild
# Context: Raster table value: lines outside the picture. Room: ~10 characters.
shell-debugger-pce-blanking = Austastung
# Context: SuperGrafx priority chip: width of one of its two windows. Room: one line.
shell-debugger-pce-window = Breite von Fenster { $number }: { $width }
# Context: SuperGrafx: which video chip the ST0, ST1 and ST2 instructions write. Room: one line.
shell-debugger-pce-st-target = ST0–ST2 schreiben in VDC { $number }
# Context: Button that saves the shown graphics as a PNG file. Room: ~16 characters.
shell-debugger-pce-save-png = PNG speichern…
# Context: Context menu item: copy the picture. Room: ~24 characters.
shell-debugger-pce-copy-image = Bild kopieren
# Context: Context menu item: save the picture. Room: ~24 characters.
shell-debugger-pce-save-image = Bild speichern…

# Game Boy Advance debugger panels
# Context: GBA debugger, engine panels: state label of a channel, timer or DMA that is running now. Room: ~32 characters.
debug-gba-active = Aktiv
# Context: GBA debugger: button that writes the edited value. Room: ~32 characters.
debug-gba-apply = Anwenden
# Context: Title of the GBA audio debugger panel. Room: ~32 characters.
debug-gba-audio = GBA-Audio
# Context: GBA PPU panel: view of the two bitmap pages (modes 3 to 5). Room: ~32 characters.
debug-gba-bitmap = Bitmap-Seiten
# Context: GBA PPU panel: label before the number of the 16 KiB tile data block. Room: ~32 characters.
debug-gba-charblock = Zeichenblock
# Context: GBA events panel: button that forgets the collected events. Room: ~32 characters.
debug-gba-clear = Verlauf löschen
# Context: GBA debugger: the direct memory access engine. Keep the acronym. Room: ~32 characters.
debug-gba-dma = DMA
# Context: GBA events panel: label before the count of events that did not fit in the log. Room: ~32 characters.
debug-gba-dropped = Verworfene Ereignisse
# Context: GBA audio panel: volume envelope of a sound channel. Room: ~32 characters.
debug-gba-envelope = Hüllkurve
# Context: Title of the GBA events debugger panel. Room: ~32 characters.
debug-gba-events = GBA-Ereignisse
# Context: GBA events panel: label before the number of the video field. Room: ~32 characters.
debug-gba-field = Bildfeld
# Context: GBA events panel: event type, a Direct Sound FIFO asked for more data. Room: ~32 characters.
debug-gba-fifo-request = FIFO-Nachfüllanforderung
# Context: GBA debugger: the horizontal blanking period. Keep the term. Room: ~32 characters.
debug-gba-hblank = HBlank
# Context: Title of the GBA I/O register panel. Room: ~32 characters.
debug-gba-io = GBA-E/A
# Context: GBA events panel: event type, the program wrote an I/O register. Room: ~32 characters.
debug-gba-io-write = E/A-Schreibzugriff
# Context: GBA events panel: event type, an interrupt was requested. Room: ~32 characters.
debug-gba-irq = IRQ-Anforderung
# Context: GBA events panel: button that shows the newest field. Room: ~32 characters.
debug-gba-latest = Neuestes Bildfeld
# Context: GBA PPU panel: view of the separate picture layers. Room: ~32 characters.
debug-gba-layers = Ebenen
# Context: GBA debugger: label before a scanline number. Room: ~32 characters.
debug-gba-line = Zeile
# Context: GBA PPU panel: checkbox that redraws the line being displayed from the current registers. Room: ~32 characters.
debug-gba-line-preview = Aktuelle sichtbare Zeile neu zusammensetzen
# Context: GBA PPU panel: view of a background tile map. Room: ~32 characters.
debug-gba-map = Kachelkarte
# Context: GBA audio panel: checkbox that silences one channel in the speakers only; the emulated sound is unchanged. Room: ~32 characters.
debug-gba-mute = Wiedergabe stummschalten
# Context: GBA events panel: shown while the log is empty. Room: ~32 characters.
debug-gba-no-events = Zum Erfassen von Ereignissen ausführen oder schrittweise fortfahren.
# Context: GBA PPU panel: shown when the current video mode has no such picture. Room: ~32 characters.
debug-gba-no-image = Dieses Bild ist im aktuellen Modus nicht verfügbar.
# Context: GBA PPU panel: view of the sprite list. Room: ~32 characters.
debug-gba-oam = Objekte
# Context: GBA PPU panel: sprite drawing cycles a line needs against the cycles it has. Room: ~32 characters.
debug-gba-obj-cost = OAM-Zeilenbedarf / Budget (Takte)
# Context: GBA events panel: button that opens the panel of the engine behind the event. Room: ~32 characters.
debug-gba-open-engine = Einheit öffnen
# Context: GBA events panel: button that shows the instruction that caused the event. Room: ~32 characters.
debug-gba-open-instruction = Instruktion öffnen
# Context: GBA PPU panel: view of the color palette. Room: ~32 characters.
debug-gba-palette = Palette
# Context: GBA PPU panel: note under the palette, background colors are above and sprite colors below. Room: ~32 characters.
debug-gba-palette-banks = BG oben, OBJ unten
# Context: GBA audio panel: period of a sound channel. Room: ~32 characters.
debug-gba-period = Periode
# Context: GBA audio panel: follows a number, bytes of a FIFO sample word still to be played. Room: ~32 characters.
debug-gba-pipe-bytes = Bytes in der Wiedergabepipeline
# Context: Title of the GBA picture debugger panel. Room: ~32 characters.
debug-gba-ppu = GBA-PPU
# Context: GBA debugger: the cartridge prefetch buffer. Room: ~32 characters.
debug-gba-prefetch = Game-Pak-Prefetch
# Context: GBA events panel: legend of the raster chart, lines go down and dots go right; D+cycle is the notation used in the details. Room: ~32 characters.
debug-gba-raster-axis = Zeile ↓ · Punkt → · D+Takt in den Details
# Context: GBA debugger: label before the oscillator cycle at which an engine can run again. Room: ~32 characters.
debug-gba-ready = Bereit ab Oszillatortakt
# Context: GBA debugger: reload value of a timer or DMA counter. Room: ~32 characters.
debug-gba-reload = Nachladewert
# Context: GBA debugger: units a DMA channel still has to move. Room: ~32 characters.
debug-gba-remaining = Verbleibend
# Context: GBA debugger: state label of a DMA channel that may take the bus. Room: ~32 characters.
debug-gba-runnable = Ausführbar
# Context: GBA PPU panel: button that saves the picture shown, opens a file dialog. Room: ~32 characters.
debug-gba-save = PNG speichern…
# Context: GBA audio panel: label before the step number of the sound sequencer. Room: ~32 characters.
debug-gba-sequencer = Sequenzer-Schritt
# Context: GBA audio panel: checkbox that plays only this channel in the speakers. Room: ~32 characters.
debug-gba-solo = Solo in der Wiedergabe
# Context: GBA events panel: button that starts collecting events. Room: ~32 characters.
debug-gba-start = Aufzeichnung starten
# Context: GBA events panel: button that stops collecting events. Room: ~32 characters.
debug-gba-stop = Aufzeichnung stoppen
# Context: GBA PPU panel: view of the tile data. Room: ~32 characters.
debug-gba-tiles = Kacheln
# Context: GBA events panel: event type, a timer overflowed. Room: ~32 characters.
debug-gba-timer = Timerüberlauf
# Context: GBA audio panel: sample memory of the wave channel. Keep the term. Room: ~32 characters.
debug-gba-wave = Wellen-RAM
# Context: GBA PPU panel: checkbox that outlines the windows on the picture. Room: ~32 characters.
debug-gba-window-preview = Fensterrechtecke und abgetastetes OBJ-Fenster der aktuellen Zeile
# Context: GBA PPU panel: heading of the window and blending registers. Room: ~32 characters.
debug-gba-windows = Fenster und Farbmischung
# Context: GBA debugger: label before the video mode number or the mode of an engine. Room: ~32 characters.
debug-gba-mode = Modus
# Context: GBA PPU panel: label before the bitmap page number. Room: ~32 characters.
debug-gba-page = Seite
# Context: GBA PPU panel: DISPCNT bit that frees sprite memory during horizontal blanking. Room: ~32 characters.
debug-gba-hblank-obj = OBJ-Zugriff in HBlank
# Context: GBA PPU panel: DISPCNT bit, sprite tiles are laid out in one dimension. Room: ~32 characters.
debug-gba-obj-layout = OBJ 1D
# Context: GBA PPU panel: DISPCNT bit that turns the picture off. Room: ~32 characters.
debug-gba-blank = Erzwungene Austastung
# Context: GBA PPU panel: the current line equals the line chosen for the interrupt. Keep VCOUNT. Room: ~32 characters.
debug-gba-vcount-match = VCOUNT-Übereinstimmung
# Context: GBA PPU panel: drawing priority of a layer or sprite. Room: ~32 characters.
debug-gba-priority = Priorität
# Context: GBA PPU panel: the mosaic effect. Room: ~32 characters.
debug-gba-mosaic = Mosaik
# Context: GBA PPU panel: label before the number of the 2 KiB tile map block. Room: ~32 characters.
debug-gba-screenblock = Kartenblock
# Context: GBA PPU panel: an affine background repeats beyond its edges. Room: ~32 characters.
debug-gba-wrap = Umbruch
# Context: GBA PPU panel: size of a background or sprite. Room: ~32 characters.
debug-gba-size = Größe
# Context: GBA DMA registers: how the destination address changes. Room: ~32 characters.
debug-gba-dst-mode = Zielmodus
# Context: GBA DMA registers: how the source address changes. Room: ~32 characters.
debug-gba-src-mode = Quellmodus
# Context: GBA DMA registers: the channel starts again at the next trigger. Room: ~32 characters.
debug-gba-repeat = Wiederholung
# Context: GBA DMA registers: what triggers the transfer. Room: ~32 characters.
debug-gba-start-timing = Startzeitpunkt
# Context: GBA registers: enable bit of a channel or timer. Room: ~32 characters.
debug-gba-enable = Aktivierung
# Context: GBA timer registers: clock divider. Room: ~32 characters.
debug-gba-prescaler = Vorteiler
# Context: GBA timer registers: the timer counts the overflows of the timer before it. Room: ~32 characters.
debug-gba-cascade = Kaskade
# Context: GBA registers: WAITCNT bit that tells a Game Boy cartridge from a GBA one. Room: ~32 characters.
debug-gba-pak-type = Game-Pak-Typ
# Context: GBA events panel: event type, DMA refilled a Direct Sound FIFO. Room: ~32 characters.
debug-gba-fifo-refill = FIFO-Nachfüllung per DMA
# Context: GBA PPU panel: blending register value, no effect. Room: ~32 characters.
debug-gba-blend-none = Kein Farbeffekt
# Context: GBA PPU panel: blending register value, two layers are mixed. Room: ~32 characters.
debug-gba-blend-alpha = Alpha-Mischung
# Context: GBA PPU panel: blending register value, fade to white. Room: ~32 characters.
debug-gba-blend-light = Aufhellen
# Context: GBA PPU panel: blending register value, fade to black. Room: ~32 characters.
debug-gba-blend-dark = Abdunkeln
# Context: GBA debugger: button that starts editing a value. Room: ~32 characters.
debug-gba-edit = Bearbeiten
# Context: GBA debugger: input label, hexadecimal byte offset of the edit. Room: ~32 characters.
debug-gba-offset = Byte-Offset (hex)
# Context: GBA debugger: input label, hexadecimal 16-bit value of the edit. Room: ~32 characters.
debug-gba-word = Halbwort (hex)
## Atari 7800 CPU and bus

# Context: Debugger tab for the SALLY CPU's instructions and the bus events shared with MARIA.
debug-a7800-cpu-bus = CPU und Bus
# Context: Atari 7800 debugger, CPU and bus panel: button that runs until MARIA starts the next display zone.
debug-a7800-step-zone = Nächste Zone
# Context: Atari 7800 debugger, CPU and bus panel: button that runs until the next display list interrupt (DLI).
debug-a7800-next-dli = Nächster DLI
# Context: Atari 7800 debugger, CPU and bus panel: choice that lists individual bus events.
debug-a7800-bus-events = Busereignisse
# Context: Atari 7800 debugger, CPU and bus panel: choice that lists executed instructions.
debug-a7800-instructions = Befehle
# Context: Atari 7800 debugger, CPU and bus panel: shown before any activity has been captured.
debug-a7800-cpu-bus-waiting = Zum Aufzeichnen der CPU- und Busaktivität fortsetzen.
# Context: Atari 7800 debugger, CPU and bus panel: describes the capture. { $since } is the clock tick it starts at, { $dropped } the number of records lost.
debug-a7800-bus-coverage = Aufzeichnung ab Takt { $since } · { $dropped } verworfen
# Context: Atari 7800 debugger, CPU and bus panel: shown in an instruction row when the instruction's bytes could not be read, so it cannot be disassembled.
debug-a7800-bytes-unavailable = Befehlsbytes nicht verfügbar
# Context: Atari 7800 debugger, CPU and bus panel: tag on an event row where the CPU was given the bus for one access.
debug-a7800-grant = Freigabe
# Context: Atari 7800 debugger, CPU and bus panel: event row for the CPU being stopped. { $pin } is HALT or WSYNC, { $address } the hexadecimal address it was accessing, { $until } the tick it resumes.
debug-a7800-hold = { $pin } hält ${ $address } bis Takt { $until }
# Context: Atari 7800 debugger, CPU and bus panel: event row for MARIA giving the bus back to the CPU.
debug-a7800-bus-release = MARIA gibt den Bus frei
# Context: Atari 7800 debugger, CPU and bus panel: event row for a display list interrupt (DLI) reaching the CPU.
debug-a7800-dli-delivered = DLI ausgelöst
# Context: Atari 7800 debugger, CPU and bus panel: event row for the CPU entering an interrupt. { $pin } is NMI or IRQ, { $ticks } the delay in clock ticks.
debug-a7800-interrupt-latency = { $pin }-Eintritt · { $ticks } Takte
# Context: Atari 7800 debugger, CPU and bus panel: event row for the CPU entering an interrupt whose delay is unknown. { $pin } is NMI or IRQ.
debug-a7800-interrupt-unavailable = { $pin }-Eintritt · Latenz nicht verfügbar
# Context: Instruction in the Remote debugger section for an Atari 7800 game, above the server address.
debug-a7800-gdb-client = Mit einem lokalen GDB-Client mit MOS-6502-Unterstützung verbinden.

# Context: Atari 7800 debugger, memory panel: button in the code/data tab that copies the disassembled cartridge as DASM assembler source.
debug-a7800-dasm-copy = DASM-Quelltext kopieren
# Context: Atari 7800 debugger, memory panel: confirmation shown after the disassembly was copied to the clipboard.
debug-a7800-dasm-copied = Der disassemblierte Modulcode wurde in die Zwischenablage kopiert.
# Context: Atari 7800 debugger, memory panel: error shown when the disassembly could not be produced.
debug-a7800-dasm-error = Der disassemblierte Modulcode konnte nicht exportiert werden.

# Context: Atari 7800 debugger, memory panel: heading shown when editing the High Score Cartridge save RAM.
debug-a7800-score-editor = Highscore-Editor
# Context: Atari 7800 debugger, memory panel: warning under the high-score editor heading that all games use the same save and debugger edits are not kept afterwards.
debug-a7800-score-sram = Spiele teilen sich diesen Spielstand. Änderungen im Debugger bleiben in dieser Sitzung.
# Context: Atari 7800 debugger, memory panel: hint shown while the game is running and bytes cannot be edited.
debug-a7800-pause-to-edit = Zum Bearbeiten oder Einfrieren von Bytes pausieren.
# Context: Atari 7800 debugger, memory panel: hint shown when paused and no byte is selected.
debug-a7800-select-to-edit = Ein Byte im Raster auswählen, um einen Bereich zu bearbeiten oder einzufrieren.
# Context: Atari 7800 debugger, memory panel: placeholder in the text box for the new byte values in hexadecimal.
debug-a7800-edit-bytes = Hexadezimale Bytes
# Context: Atari 7800 debugger, memory panel: button that writes the typed bytes starting at the selected address.
debug-a7800-write-bytes = Bytes schreiben
# Context: Atari 7800 debugger, memory panel: label of the number input for how many bytes to freeze from the selected address.
debug-a7800-freeze-length = Einzufrierende Bytes
# Context: Atari 7800 debugger, memory panel: button that locks the selected bytes at their current values.
debug-a7800-freeze-bytes = Aktuelle Bytes einfrieren
# Context: Atari 7800 debugger, memory panel: button beside a frozen address range that releases it.
debug-a7800-unfreeze = Einfrieren beenden

## Atari Jaguar video viewers

# Context: Title and menu item of the debugger panel for sound output.
debug-jag-audio = Jaguar-Audio
# Context: Title and menu item of the debugger panel for the CD unit.
debug-jag-cd = Jaguar CD
# Context: Title and menu item of the debugger panel for the save memories.
debug-jag-saves = Speichergeräte
# Context: Title and menu item of the debugger panel for the controllers.
debug-jag-ports = Controlleranschlüsse
# Context: Device panels when the emulation stopped where the device cannot be read.
debug-jag-device-unavailable = Dieses Gerät ist am aktuellen Zeitpunkt nicht verfügbar.
# Context: Audio panel label: the serial clock in use. SCLK is a register name.
debug-jag-sclk = Effektiver SCLK
# Context: Audio panel, value of Effective SCLK: no clock is running.
debug-jag-sclk-idle = Inaktiv
# Context: Audio panel, value of Effective SCLK: the Jerry chip makes the clock.
debug-jag-sclk-internal = Jerry-Takt
# Context: Audio panel, value of Effective SCLK: the CD unit makes the clock.
debug-jag-sclk-external = Externer Takt
# Context: Audio panel, title of the graph with the console's sound. I²S is the link's name.
debug-jag-i2s-output = I²S-Ausgang
# Context: Audio panel, title of the graph with the disc's sound. CD-DA is the format's name.
debug-jag-cdda-input = CD-DA-Eingang
# Context: Audio panel graphs before any sound was recorded.
debug-jag-no-audio = Warte auf Audio-Samples
# Context: CD and audio panels, note above a list whose oldest entries are gone.
debug-jag-history-cut = { $count } ältere Einträge verworfen
# Context: CD panel label: the disc in the tray.
debug-jag-disc = Disc
# Context: CD panel, title of the list with waiting data. FIFO is the hardware's queue.
debug-jag-fifo = FIFO (32-Bit-Wörter)
# Context: CD panel label: the half of a queue entry that is kept for the next read.
debug-jag-fifo-low = Gespeichertes niederwertiges Wort
# Context: CD panel, title of one session's track list. TOC means table of contents.
debug-jag-toc-session = TOC von Sitzung { $session }
# Context: CD panel, title of the log of messages with the drive. DSA is the link's name.
debug-jag-dsa = DSA-Befehls- und Antwortprotokoll
# Context: Drive log, kind of entry: sent to the drive.
debug-jag-dsa-command = Befehl
# Context: Drive log, kind of entry: received from the drive.
debug-jag-dsa-response = Antwort
# Context: CD panel, disc number in the list of sectors read.
debug-jag-sector-disc = Disc { $disc }
# Context: Save devices panel, section title: the save memory in the cartridge.
debug-jag-cart-eeprom = Modul-EEPROM
# Context: Save devices panel, section title: the save memory in the CD unit.
debug-jag-cd-eeprom = CD-EEPROM
# Context: Save devices panel, section title. The product name of a save cartridge.
debug-jag-memory-track = Memory Track
# Context: Save devices panel, when the machine does not have this device.
debug-jag-save-unfitted = Dieses Speichergerät ist nicht vorhanden.
# Context: Save devices panel, size and number of the last change.
debug-jag-save-size = { $bytes } Byte · Generation { $generation }
# Context: Save devices panel, label of the field to jump to a hexadecimal position.
debug-jag-save-offset = Hex-Offset
# Context: Controller ports panel label: the button row that the game selected.
debug-jag-port-latch = Zeilenregister
# Context: Controller ports panel, title of one port.
debug-jag-port = Anschluss { $port }
# Context: Controller ports panel: nothing is connected.
debug-jag-port-empty = Leer
# Context: Controller ports panel, device name: the console's own controller.
debug-jag-port-pad = Jaguar-Pad
# Context: Controller ports panel, device name: an adapter for four controllers. A product name.
debug-jag-port-tap = Team Tap
# Context: Controller ports panel, device name: a controller with a turning knob.
debug-jag-port-rotary = Drehregler-Controller
# Context: Controller ports panel, device name: the knob controller with an identification part.
debug-jag-port-rotary-id = Drehregler-Controller mit ID-Diode
# Context: Controller ports panel, device name: an Atari ST mouse.
debug-jag-port-mouse-st = ST-Maus
# Context: Controller ports panel, device name: a Commodore Amiga mouse.
debug-jag-port-mouse-amiga = Amiga-Maus
# Context: Controller ports panel, device name: an Amiga mouse on an adapter for the Atari ST.
debug-jag-port-mouse-amiga-st = Amiga-Maus am ST-Adapter
# Context: Controller ports panel, state of a mouse or knob: position, movement left to report, buttons.
debug-jag-port-encoder = Phase X/Y { $x }/{ $y } · ausstehend { $dx }/{ $dy } · Tasten { $buttons }
# Context: Controller ports panel, title of the button grid. Pro buttons are extra buttons of a later controller.
debug-jag-port-matrix = Schaltermatrix Zeilen 0–3 · Pro-Tasten
# Context: Controller ports panel, one socket of the Team Tap adapter.
debug-jag-port-socket = Buchse { $socket }

# Context: Tab and title of the viewer for the picture's objects.
debug-jag-video-objects = Objekte
# Context: Tab and title of the viewer for the two buffers of one screen line.
debug-jag-video-line-buffers = Zeilenpuffer
# Context: Tab and title of the palette viewer. CLUT is the hardware's name.
debug-jag-video-clut = CLUT
# Context: Tab and title of the viewer for the beam position and video interrupts.
debug-jag-video-timing = Video-Timing
# Context: Video viewers when the emulation stopped where they cannot be read.
debug-jag-video-unavailable = Die Video-Ansichten sind an diesem Haltepunkt nicht verfügbar.
# Context: Objects viewer status line. OLP and OBF are register names.
debug-jag-video-status = OLP ${ $olp } · OBF { $flag } · { $lines } Zeilen aufgezeichnet
# Context: Objects viewer before any line was recorded.
debug-jag-video-no-pass = Noch kein Objektdurchlauf. Spiel laufen lassen oder schrittweise ausführen.
# Context: Objects viewer while recording is off.
debug-jag-video-start-frame = Aufzeichnung starten, dann ein Bild ausführen.
# Context: Objects viewer hint above the recorded picture.
debug-jag-video-click-pixel = Ein Pixel anklicken, um das Objekt zu finden, das es gezeichnet hat. Eine Reihe je aufgezeichneter Zeile.
# Context: Objects viewer button that saves the picture. The ellipsis means a file dialog follows.
debug-jag-video-save-png = PNG speichern…
# Context: Objects viewer, title of the graph with the time spent on each line.
debug-jag-video-line-cost = Kosten je Zeile (Systemtakte)
# Context: Tooltip on one line of the cost graph. VC is the line counter, a phrase is eight bytes.
debug-jag-video-line-row = VC { $vc } · { $objects } Objekte · { $phrases } Phrasen · { $ticks } Takte
# Context: State of a recorded line: the object list is still being processed.
debug-jag-video-line-running = läuft
# Context: State of a recorded line: the time ran out before the list ended.
debug-jag-video-line-cut-off = abgeschnitten
# Context: Objects viewer, title of the list for the chosen line. VC is the line counter.
debug-jag-video-list-at = Objektliste bei VC { $vc }
# Context: Objects viewer, note below a list that was shortened.
debug-jag-video-omitted = { $count } weitere Objekte nicht aufgeführt.
# Context: Object list header: where the object is in memory. Room: ~10 characters.
debug-jag-video-col-address = Adresse
# Context: Object list header: kind of object. Room: ~10 characters.
debug-jag-video-col-type = Typ
# Context: Object list header: remaining lines. Room: ~8 characters.
debug-jag-video-col-height = Höhe
# Context: Object list header: bits per pixel. Room: ~8 characters.
debug-jag-video-col-depth = Farbtiefe
# Context: Object list header: zoom factors. Room: ~10 characters.
debug-jag-video-col-scale = Skalierung
# Context: Object list header: option bits. Room: ~8 characters.
debug-jag-video-col-flags = Flags
# Context: Object list header: pixels written to the line. Room: ~8 characters.
debug-jag-video-col-words = Wörter
# Context: Object list header: time spent. Room: ~8 characters.
debug-jag-video-col-ticks = Takte
# Context: Object list header: result of a branch object. Room: ~12 characters.
debug-jag-video-col-branch = Verzweigung
# Context: Object list, condition of a branch object: the beam is in the second half of the line.
debug-jag-video-second-half = 2. Hälfte
# Context: Object list, condition of a branch object that is never true.
debug-jag-video-never = nie
# Context: Object list, a branch object that was followed. $target is an address.
debug-jag-video-taken = { $condition } → ${ $target } genommen
# Context: Object list, a branch object that was not followed. $target is an address.
debug-jag-video-not-taken = { $condition } → ${ $target } nicht genommen
# Context: Details of the chosen object, first line. Header and link are its fields in memory.
debug-jag-video-object-head = { $kind } bei ${ $address } · Header ${ $header } · Link ${ $link }
# Context: Details of the chosen object, second line. pitch, dwidth, iwidth, index and firstpix are field names.
debug-jag-video-object-data = Daten ${ $data } · pitch { $pitch } · dwidth { $dwidth } · iwidth { $iwidth } · index { $index } · firstpix { $first }
# Context: Details of the chosen object when none of its lines were drawn. OP is the Object Processor.
debug-jag-video-no-rows = Der OP hat die Zeilen dieses Objekts nicht erreicht.
# Context: Details of the chosen object when it has no picture to show.
debug-jag-video-no-bitmap = Keine Bitmap-Vorschau.
# Context: Title of the chosen object's picture, read from the current memory.
debug-jag-video-bitmap = Bitmap { $width }×{ $height } aus dem aktuellen Speicher
# Context: Result of a click on the picture: the object that drew that pixel. VC is the line counter.
debug-jag-video-pick-object = VC { $vc } Wort { $word }: Objekt { $index }, { $kind } bei ${ $address }
# Context: Result of a click on the picture: the object is not in the shortened list.
debug-jag-video-pick-past = VC { $vc } Wort { $word }: von einem Objekt jenseits der Listengrenze gezeichnet
# Context: Result of a click on the picture: only background is there.
debug-jag-video-pick-none = VC { $vc } Wort { $word }: kein Objekt hat es geschrieben
# Context: Line buffers viewer hint. VMODE is a register name.
debug-jag-video-lines-help = Je 720 Wörter, nach dem aktuellen VMODE dekodiert. Ein Wort anklicken.
# Context: Line buffers viewer, title of the buffer that is on screen now.
debug-jag-video-buffer-scan = Puffer { $name } · wird ausgegeben
# Context: Line buffers viewer, title of the buffer being filled. OP is the Object Processor.
debug-jag-video-buffer-write = Puffer { $name } · OP-Schreibpuffer
# Context: Line buffers viewer, the chosen word in buffers A and B.
debug-jag-video-word = Wort { $word } · A ${ $a } · B ${ $b }
# Context: Palette viewer, number and value of the chosen colour.
debug-jag-video-entry = Eintrag { $index } · ${ $value }
# Context: Video timing viewer: current beam position. HC and VC are counter names.
debug-jag-video-beam = Strahl: HC { $hc } (Hälfte { $half }) · VC { $vc } (Halbbild { $field })
# Context: Video timing viewer, beam position of one interrupt, after its sources. HC and VC are counter names.
debug-jag-video-irq-at = bei: HC { $hc } (Hälfte { $half }) · VC { $vc } (Halbbild { $field })
# Context: Video timing viewer: interrupts the game turned on. INT1 is a register name.
debug-jag-video-int-enabled = INT1 aktiviert: { $sources }
# Context: Video timing viewer: interrupts that wait for the processor. INT1 is a register name.
debug-jag-video-int-pending = INT1 anstehend: { $sources }
# Context: Video timing viewer, interrupt source: the line counter.
debug-jag-video-source-video = Video
# Context: Video timing viewer, interrupt source: a stop object of the Object Processor.
debug-jag-video-source-op-stop = OP-Stopp
# Context: Video timing viewer: the list of interrupt sources is empty.
debug-jag-video-none = keine
# Context: Video timing viewer, title of the interrupt log.
debug-jag-video-irqs = Ausgelöste Interrupts, neueste zuerst
# Context: Video timing viewer: recording is on and the interrupt log is empty.
debug-jag-video-irqs-empty = Keine aufgezeichnet.
# Context: Video timing viewer: recording is off, so there is no interrupt log.
debug-jag-video-irqs-start = Aufzeichnung starten, um sie zu erfassen.
# Context: Tab and title of the viewer for blitter commands. The blitter copies and fills memory.
debug-jag-blit-log = Blitter-Log
# Context: Blitter log choice: show the previous complete field.
debug-jag-blit-last-field = Letztes ganzes Halbbild
# Context: Blitter log choice: show the field that is still being drawn.
debug-jag-blit-running-field = Laufendes Halbbild
# Context: Blitter log status line: number of commands and their total time.
debug-jag-blit-status = Befehle: { $blits } · { $ticks } Ticks
# Context: Blitter log warning when recording began in the middle of a field.
debug-jag-blit-partial = Die Aufzeichnung begann mitten im Halbbild; frühere Befehle fehlen.
# Context: Blitter log warning when there were too many commands to keep.
debug-jag-blit-omitted = Gekürzt: { $count } Befehle fehlen.
# Context: Blitter log when the chosen field has no commands.
debug-jag-blit-empty = Kein Blitter-Befehl in diesem Halbbild.
# Context: One row of the blitter log: number, line, size, source and destination address generators, time.
debug-jag-blit-row = #{ $index } · VC { $vc } · { $size } · A{ $source } → A{ $destination } · { $ticks } Ticks
# Context: Blitter log, mark on a command that the game stopped.
debug-jag-blit-aborted = abgebrochen
# Context: Details of the chosen blitter command. $bits lists hardware flag names.
debug-jag-blit-mode = Befehl ${ $command } · { $bits }
# Context: Details of the chosen blitter command: colour shading and depth, each on or off.
debug-jag-blit-shading = Gouraud: { $gouraud } · Z: { $depth }
# Context: Value of Gouraud or Z in the blitter details.
debug-jag-blit-on = an
# Context: Value of Gouraud or Z in the blitter details.
debug-jag-blit-off = aus
# Context: Details of the chosen blitter command: where it reads. bpp means bits per pixel.
debug-jag-blit-source = Quelle A{ $generator }: Basis ${ $base } · Pixel ({ $x }, { $y }) · { $bpp } bpp · Breite { $width } · X-Schritt { $step }
# Context: Details of the chosen blitter command: where it writes. bpp means bits per pixel.
debug-jag-blit-destination = Ziel A{ $generator }: Basis ${ $base } · Pixel ({ $x }, { $y }) · { $bpp } bpp · Breite { $width } · X-Schritt { $step }
# Context: Value of X step in the blitter details: eight bytes at a time.
debug-jag-blit-step-phrase = Phrase
# Context: Value of X step in the blitter details: one pixel at a time.
debug-jag-blit-step-pixel = Pixel
# Context: Value of X step in the blitter details: the position does not move.
debug-jag-blit-step-hold = fest
# Context: Value of X step in the blitter details: a fractional amount set by the game.
debug-jag-blit-step-increment = Inkrement
# Context: Details of the chosen blitter command: time, memory accesses and beam position at the start.
debug-jag-blit-cost = { $ticks } Systemticks · { $reads } Lesezugriffe · { $writes } Schreibzugriffe · gestartet bei HC { $hc } VC { $vc }
# Context: Blitter details, title of the register table.
debug-jag-blit-registers = Register beim Start
# Context: Blitter viewer hint above the picture that marks a command's pixels.
debug-jag-blit-overlay = Aufgezeichnete Bildzeilen. Markierte Pixel zeigen Bytes, die dieser Befehl geschrieben hat; ein Phrasenzugriff zählt alle acht Bytes.
# Context: Blitter viewer when the command wrote nothing that is on screen.
debug-jag-blit-not-visible = Keine aufgezeichnete Bildzeile zeigt die geschriebenen Bytes.
# Context: Blitter viewer warning when a command wrote to too many places to record.
debug-jag-blit-spans-cut = Die Schreibbereiche überschritten die Grenze; die Markierungen sind unvollständig.

## PC Engine event viewer (#603).

# Context: Debugger tab: timeline of hardware events of the PC Engine. Room: ~14 characters.
shell-debugger-pce-events-tab = PCE-Ereignisse
# Context: Button that begins recording events. Room: ~20 characters.
shell-debugger-pce-events-start = Aufnahme starten
# Context: Button that stops recording events. Room: ~20 characters.
shell-debugger-pce-events-stop = Aufnahme stoppen
# Context: Button that empties the recorded history. Room: ~20 characters.
shell-debugger-pce-events-clear = Verlauf leeren
# Context: Shown while the event capture is off. Room: ~70 characters.
shell-debugger-pce-events-hint = Aufnahme starten, dann das Spiel laufen lassen oder schrittweise ausführen.
# Context: Shown while the recorded events are being fetched. Room: ~30 characters.
shell-debugger-pce-events-reading = Sitzung wird gelesen…
# Context: Shown when the capture is on and nothing was recorded yet. Room: ~50 characters.
shell-debugger-pce-events-empty = Noch keine Ereignisse. Spiel laufen lassen.
# Context: List entry that always shows the newest video field. Room: ~30 characters.
shell-debugger-pce-events-latest = Neuestes vollständiges Halbbild
# Context: Label of the list of video fields. Room: ~12 characters.
shell-debugger-pce-events-field-picker = Halbbild
# Context: One video field, numbered. Room: ~20 characters.
shell-debugger-pce-events-field = Halbbild { $field }
# Context: Mark on a video field recorded only in part. Room: ~12 characters.
shell-debugger-pce-events-partial = Teilweise
# Context: Warning: events beyond the limit were not kept. Room: ~50 characters.
shell-debugger-pce-events-lost = { $count } Ereignisse über dem Halbbild-Limit
# Context: Number of events listed below. Room: ~30 characters.
shell-debugger-pce-events-count = { $count } Ereignisse angezeigt
# Context: Accessible name of the plot of events by scanline and position. Room: ~40 characters.
shell-debugger-pce-events-map = PC-Engine-Halbbild-Ereignisraster
# Context: Caption of the plot: rows are scanlines, columns are master clocks. Room: ~40 characters.
shell-debugger-pce-events-axes = Zeile ↓ · Haupttakt →
# Context: Which CPU instruction was running when the event happened. Room: ~40 characters.
shell-debugger-pce-events-during = Während des Befehls bei { $address }
# Context: Button that opens the disassembly at that instruction. Room: ~24 characters.
shell-debugger-pce-events-listing = Im Listing zeigen
# Context: Filter checkbox: CPU writes to the video display controller. Room: ~16 characters.
shell-debugger-pce-events-vdc = VDC-Schreibzugriffe
# Context: Filter checkbox: CPU writes to the color encoder. Room: ~16 characters.
shell-debugger-pce-events-vce = VCE-Schreibzugriffe
# Context: Filter checkbox: CPU writes to the sound generator. Room: ~16 characters.
shell-debugger-pce-events-psg = PSG-Schreibzugriffe
# Context: Filter checkbox: interrupt activity. Room: ~16 characters.
shell-debugger-pce-events-irq = Interrupts
# Context: Filter checkbox: direct memory transfers. Room: ~16 characters.
shell-debugger-pce-events-dma = DMA
# Context: Filter checkbox: CD sectors delivered by the drive. Room: ~16 characters.
shell-debugger-pce-events-cd = CD-Sektoren
# Context: Filter checkbox: 4-bit samples of the ADPCM decoder. Room: ~16 characters.
shell-debugger-pce-events-adpcm = ADPCM-Nibbles
# Context: Event: the video controller raised status bits. Room: ~30 characters.
shell-debugger-pce-events-status = { $chip }-Status { $bits }
# Context: Event: an interrupt input became active. Room: ~30 characters.
shell-debugger-pce-events-asserted = { $line } aktiv
# Context: Event: an interrupt input became inactive. Room: ~30 characters.
shell-debugger-pce-events-released = { $line } freigegeben
# Context: Event: the timer asked for an interrupt. Room: ~30 characters.
shell-debugger-pce-events-timer-set = Timer-Anforderung gesetzt
# Context: Event: the timer interrupt request was cleared. Room: ~30 characters.
shell-debugger-pce-events-timer-clear = Timer-Anforderung gelöscht
# Context: Event: the CPU read an interrupt vector. Room: ~40 characters.
shell-debugger-pce-events-handler = Interruptvektor { $vector } → { $target }
# Context: Event: the drive delivered a data sector. Room: ~30 characters.
shell-debugger-pce-events-data-sector = Datensektor { $lba }
# Context: Event: playback reached an audio sector. Room: ~30 characters.
shell-debugger-pce-events-audio-sector = CD-DA-Sektor { $lba }
# Context: Event: the ADPCM decoder read a 4-bit sample. Room: ~40 characters.
shell-debugger-pce-events-nibble = ADPCM-Nibble { $value } von { $address }

# Context: Tab and title of the viewer that shows which chip used the main bus over time.
debug-jag-bus-timeline = Busarbitrierung
# Context: Bus timeline when the emulation stopped where it cannot be read.
debug-jag-bus-unavailable = Der Buszeitverlauf ist an diesem Haltepunkt nicht verfügbar.
# Context: Bus timeline, the period on show.
debug-jag-bus-field = Halbbild · Takte { $start }–{ $end }
# Context: Bus timeline warning when the field had too many entries. Occupancy is the summary table.
debug-jag-bus-truncated = Das Aufzeichnungslimit wurde erreicht. Die Auslastung gilt für das gesamte Halbbild.
# Context: Bus timeline, bus owner: the memory refresh.
debug-jag-bus-refresh = DRAM-Refresh
# Context: Bus timeline table header with three columns.
debug-jag-bus-columns = Referenztakte · Businhaber · Wartende Busmaster
# Context: Bus timeline, bus owner: nobody.
debug-jag-bus-idle = Leerlauf
# Context: Bus timeline entry: a memory bank opened another row.
debug-jag-bus-page = DRAM-Bank { $bank } · Zeile { $row } geöffnet
# Context: Bus timeline, label of the field for a memory address.
debug-jag-bus-address = DRAM-Adresse (hex)
# Context: Bus timeline error below the address field.
debug-jag-bus-invalid-address = Gib eine DRAM-Adresse zwischen $000000 und $1FFFFF ein.
# Context: Bus timeline button that shows the instruction that last wrote the address.
debug-jag-bus-writer-pc = Zum letzten Schreibbefehl bei { $pc }
# Context: Bus timeline result: a chip wrote the address without a processor. DMA is that kind of transfer.
debug-jag-bus-writer-dma = Letzter Schreibzugriff: DMA-Transfer { $beat } bei Takt { $at }
# Context: Bus timeline result: a write is known but not where it came from.
debug-jag-bus-writer-unknown = Der letzte Schreibzugriff wurde erfasst, der zugehörige Befehl ist unbekannt.
# Context: Bus timeline result: no write since recording began.
debug-jag-bus-writer-missing = Seit Takt { $from } wurde kein Schreibzugriff auf dieses Byte aufgezeichnet.

# Context: Atari 7800 debugger, audio panel: label before the YM2151 status register value.
debug-a7800-ym-status = Status
# Context: Atari 7800 debugger, audio panel: column header for which operators of a YM2151 channel are keyed on (playing).
debug-a7800-ym-key-on = Aktive Operatoren

# Context: Button that starts the search for programming mistakes in the running game.
debug-jag-fault-start = Detektoren starten
# Context: Button that stops the search for programming mistakes.
debug-jag-fault-stop = Detektoren stoppen
# Context: Button on a finding that lets its rule report once more.
debug-jag-fault-again = Erneut melden
# Context: Note in the panel with programming mistakes.
debug-jag-fault-coverage = Bis zu vier Meldungen pro Regel. Beim Stoppen werden die Ergebnisse gelöscht.
# Context: Panel with programming mistakes while its list is empty.
debug-jag-fault-empty = Noch keine Befunde.
# Context: Finding, first line: which processor used which address.
debug-jag-fault-at = { $cpu } bei { $address }.
# Context: Finding, second line: address of the instruction.
debug-jag-fault-pc = Anweisung bei { $pc }.
# Context: Finding with advice: a jump outside the chip's own memory (SRAM).
debug-jag-fault-jag-external-branch = Ein Sprung aus externem Speicher kann vorausgeladene Anweisungen beschädigen. Verschiebe den Sprung ins lokale SRAM.
# Context: Finding with advice: a jump right after another jump. The delay slot is the instruction after a jump.
debug-jag-fault-jag-slot-branch = Ein Sprung steht im Verzögerungsslot eines ausgeführten Sprungs. Verschiebe den zweiten Sprung aus dem Slot.
# Context: Finding with advice. MOVEI and MOVE PC are instruction names. The delay slot is the instruction after a jump.
debug-jag-fault-jag-slot-move = MOVEI oder MOVE PC steht im Verzögerungsslot eines ausgeführten Sprungs. Verschiebe die Anweisung aus dem Slot.
# Context: Finding with advice for step-by-step execution. MOVEI is an instruction name.
debug-jag-fault-jag-step-movei = Ein Einzelschritt in ein externes MOVEI kann die Prefetch-Warteschlange leeren. Führe eine Kopie im lokalen SRAM aus.
# Context: Finding with advice: an address that is not a multiple of the data size.
debug-jag-fault-jag-operand-alignment = Ein RISC-Operand war falsch ausgerichtet. Verwende die natürliche Ausrichtung.
# Context: Finding with advice: a write used a value before it was ready.
debug-jag-fault-jag-indexed-store = Ein indexierter Schreibzugriff las ein ausstehendes Ergebnis. Erzwinge zuerst eine Leseabhängigkeit.
# Context: Finding with advice: a late read replaces a newer value in the same register.
debug-jag-fault-jag-load-overwrite = Ein ausstehender externer Lesezugriff zielte auf dasselbe Register. Füge vor dem Überschreiben eine Leseabhängigkeit ein.
# Context: Finding with advice. DMAEN is the name of a control bit.
debug-jag-fault-jag-dsp-dma-store = Der DSP schrieb bei gesetztem DMAEN ein Langwort ins DRAM. Lösche DMAEN vor externen Zugriffen.
# Context: Finding with advice: the blitter was still busy. IDLE is the name of a status bit.
debug-jag-fault-jag-active-blitter-write = Blitter-Register wurden während eines Blits geändert. Warte vor dem Programmieren auf IDLE.
# Context: Finding with advice: a picture object at a wrong address.
debug-jag-fault-jag-object-alignment = Ein aktiver Bitmap-Header war falsch ausgerichtet. Richte feste Header an 16 und skalierte an 32 Bytes aus.
# Context: Finding with advice: a picture list without an end mark. STOP is an object name.
debug-jag-fault-jag-object-no-stop = Die Objektliste endete ohne STOP. Beende die durchlaufene Liste mit einem STOP-Objekt vom Typ 4.
# Context: Finding with advice: the save memory was locked. EWEN is a command name.
debug-jag-fault-jag-eeprom-protected = Ein Programmierbefehl erreichte ein schreibgeschütztes EEPROM. Sende vorher EWEN.

## Game Boy Advance link desk (ADR-0034 D14).

# Context: Heading of the Game Boy Advance link desk.
gba-link-title = Game-Boy-Advance-Verbindung
# Context: Button: leave the link desk.
gba-link-back = Zur Bibliothek
# Context: Button: pause the linked consoles.
gba-link-pause = Anhalten
# Context: Button: continue the paused consoles.
gba-link-resume = Weiter
# Context: Button: power off every linked console.
gba-link-end = Sitzung beenden
# Context: Label of the console count selector.
gba-link-consoles = Konsolen
# Context: Name of one linked console; $number is 1 to 4.
gba-link-console = Konsole { $number }
# Context: Title over the screen of the focused console; $number is 1 to 4.
gba-link-console-focus = Konsole { $number } · Fokus
# Context: Label of the choice between one window and a window per console.
gba-link-screens = Bildschirme
# Context: Choice: every console in one window.
gba-link-one-window = Ein Fenster
# Context: Choice: each console in a window of its own.
gba-link-windows = Ein Fenster pro Konsole
# Context: Checkbox: the console whose window is active is the one heard.
gba-link-follow-focus = Ton folgt dem aktiven Fenster
# Context: Checkbox: the gamepad or keys of console 1 drive whichever console has the focus.
gba-link-follow-controls = Steuerung von Konsole 1 folgt dem Fokus
# Context: Label of the choice of the focused console, which is heard; F6 and Alt are key names.
gba-link-focus = Fokus (F6 oder Alt+1–4)
# Context: Title of one console's window; $number is 1 to 4.
gba-link-window-title = Game Boy Advance — Konsole { $number }
# Context: Title of the window of the focused console.
gba-link-window-title-focus = Game Boy Advance — Konsole { $number } (Fokus)
# Context: Notice after the player closed one console's window.
gba-link-window-closed = Ein Konsolenfenster wurde geschlossen. Alle Konsolen werden wieder hier angezeigt.
# Context: Error for a console window; $reason is English text from the system.
gba-link-window-failed = Ein Konsolenfenster konnte nicht angezeigt werden: { $reason }
# Context: Notice: the linked consoles stopped on an error.
gba-link-stopped = Die Verbindungssitzung wurde angehalten.
# Context: Notice: a command was not accepted; $reason is English text from the program.
gba-link-refused = Die Verbindungssitzung hat den Befehl abgelehnt: { $reason }
# Context: Notice: the session started without sound; $reason is English text from the system.
gba-link-no-audio = Kein Audiogerät: { $reason }
# Context: Button: put the cartridge of the first console in every console.
gba-link-copy-cartridge = Modul von Konsole 1 überall verwenden
# Context: Button on a console: opens the file picker.
gba-link-choose-cartridge = Modul wählen…
# Context: Button on a console: empty its cartridge slot.
gba-link-remove-cartridge = Entfernen
# Context: Under a console without a cartridge. Single-Pak is Nintendo's name for one-cartridge multiplayer.
gba-link-empty-slot = Leerer Schacht: wartet auf einen Single-Pak-Download.
# Context: Explains the empty cartridge slot, in the setup of the link.
gba-link-download-hint = Eine Konsole ohne Modul startet das BIOS und kann ein Spiel von einer anderen empfangen.
# Context: Shown instead of the start button while every slot is empty.
gba-link-need-cartridge = Wähle ein Modul für mindestens eine Konsole.
# Context: Error: a multiboot (.mb) program was chosen as a cartridge.
gba-link-multiboot = Ein Multiboot-Programm ist kein Modul. Starte es aus der Bibliothek.
# Context: Button: power on every console on the cable.
gba-link-start = Verbindung starten
# Context: Shown until the first picture of the linked consoles.
gba-link-starting = Konsolen werden gestartet…
# Context: Shown in the main window while each console has its own.
gba-link-windows-live = Jede Konsole hat ihr eigenes Fenster.
# Context: Label before the controller assigned to one console.
gba-link-controls = Steuerung:
# Context: Controller choice: a gamepad; $number is 1 to 4.
gba-link-pad = Gamepad { $number }
# Context: Controller choice: a keyboard layout; $number is 1 to 3.
gba-link-keys = Tastatur { $number }
# Context: Controller choice: a gamepad and a keyboard layout together.
gba-link-pad-keys = Gamepad { $pad } + Tastatur { $keyboard }
# Context: Controller choice: nothing drives this console.
gba-link-unassigned = Nicht zugewiesen
# Context: Keys of keyboard 1, in the order: directions, B A, L R, Select, Start.
gba-link-keys-hint-first = Pfeile · Z X · A S · Rücktaste · Eingabe
# Context: Keys of keyboard 2, in the order: directions, B A, L R, Select, Start.
gba-link-keys-hint-second = I J K L · N M · U O · H · P
# Context: Keys of keyboard 3 (numeric keypad), in the order: directions, B A, L R, Select, Start.
gba-link-keys-hint-third = Ziffernblock 8 4 6 2 · 0 . · 7 9 · + · Eingabe

## Atari Jaguar and Jaguar CD (issue #718).

# Context: Performance panel heading: how the Jaguar processors share the memory bus. Room: ~32 characters.
shell-performance-jag-bus = Speicherbus je Prozessor
# Context: Performance panel note under the Jaguar bus heading. Room: two lines.
shell-performance-jag-note = Anteil eines Halbbilds, in dem der Bus belegt ist. Alle paar Sekunden wird ein Halbbild gezählt.
# Context: Performance panel line under one Jaguar processor; $percent of a field waiting for the bus, $transfers a count. Room: one line.
shell-performance-jag-wait = Wartezeit { $percent }% · { $transfers } Übertragungen

## Atari Jaguar, strings from earlier issues of the epic.

# Context: Title and menu item of the debugger panel that measures where the processors spend time.
shell-debugger-profiler = Profiler
# Context: Debugger panels, button that starts recording. Room: ~20 characters.
shell-debugger-capture-start = Aufzeichnung starten
# Context: Debugger panels, button that stops recording. Room: ~20 characters.
shell-debugger-capture-stop = Aufzeichnung stoppen
# Context: Debugger panels, button that empties the record. Room: ~20 characters.
shell-debugger-capture-clear = Verlauf leeren
# Context: Profiler summary line. Both values are counts.
shell-debugger-jag-profile-totals = { $instructions } Befehle · { $ticks } Referenz-Ticks
# Context: Profiler note that explains how a processor's time is counted.
shell-debugger-jag-profile-time = Gezählt wird vom Start bis zum Abschluss eines Befehls. Befehlszeiten können sich überlappen.
# Context: Profiler warning when the record has gaps. All values are counts.
shell-debugger-jag-profile-loss = Teilprofil · { $omitted } ausgelassene Ausführungen · { $unpaired } Abschlüsse ohne Start · { $abandoned } verworfene Starts
# Context: Profiler table header with three columns. Keep the spacing between them.
shell-debugger-jag-profile-columns = Adresse Ausführungen        Ticks
# Context: Title of the panel that shows how much each chip uses the main bus.
shell-debugger-jag-load = Busauslastung
# Context: Bus load panel, the measured period. $ticks is its length.
shell-debugger-jag-load-field = Letztes vollständiges Halbbild · { $ticks } Referenz-Ticks
# Context: Bus load table header: the chip that uses the bus. Room: ~16 characters.
shell-debugger-jag-load-master = Master
# Context: Bus load table header: percentage of time on the bus. Room: ~16 characters.
shell-debugger-jag-load-busy = Busanteil
# Context: Bus load table header: how often the chip got the bus. Room: ~16 characters.
shell-debugger-jag-load-grants = Zuteilungen
# Context: Bus load table header: time spent waiting for the bus. Room: ~16 characters.
shell-debugger-jag-load-wait = Warte-Ticks
# Context: Bus load panel before the first measurement.
shell-debugger-jag-load-waiting = Führe ein vollständiges Halbbild aus, um die Busauslastung zu sehen.
# Context: Bus load table row: the chip that builds the picture. A hardware name.
shell-debugger-jag-object-processor = Object Processor
# Context: Bus load table row: the chip that copies and fills memory. A hardware name.
shell-debugger-jag-blitter = Blitter
