# SPDX-License-Identifier: MPL-2.0
### German (de) translation of locales/en-US/living_room.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: Living-room home screen, heading of the game shelf. Room: ~20 characters at a large size.
living-room-library = Bibliothek
# Context: Living-room button hint: the controller button that starts the selected game. Room: ~8 characters.
living-room-hint-play = Spielen
# Context: Living-room button hint: the controller button that goes back. Room: ~8 characters.
living-room-hint-back = Zurück

## Controller controls named by position (ADR-0024 §5.4). Screen readers and
## translated text use these, never a vendor's printed label.

# Context: Name of the bottom face button on any controller, read by screen readers and used in hints when the pad type is unknown. Room: ~16 characters.
pad-control-south = Untere Taste
# Context: Name of the right face button on any controller. Room: ~16 characters.
pad-control-east = Rechte Taste
# Context: Name of the left face button on any controller. Room: ~16 characters.
pad-control-west = Linke Taste
# Context: Name of the top face button on any controller. Room: ~16 characters.
pad-control-north = Obere Taste
# Context: Name of the left shoulder (bumper) button on a controller. Room: ~16 characters.
pad-control-left-shoulder = Linke Schulter
# Context: Name of the right shoulder (bumper) button on a controller. Room: ~16 characters.
pad-control-right-shoulder = Rechte Schulter
# Context: Name of the left analog trigger on a controller. Room: ~16 characters.
pad-control-left-trigger = Linker Trigger
# Context: Name of the right analog trigger on a controller. Room: ~16 characters.
pad-control-right-trigger = Rechter Trigger
# Context: Name of the small left-centre button (Back, Select or View) on a controller. Room: ~16 characters.
pad-control-back = Zurück-Taste
# Context: Name of the small right-centre button (Start, Menu or Options) on a controller. Room: ~16 characters.
pad-control-start = Start-Taste
# Context: Name of the central system button (Guide or Home) on a controller. Room: ~16 characters.
pad-control-guide = Guide-Taste
# Context: Name of the directional pad on a controller. Room: ~16 characters.
pad-control-dpad = Steuerkreuz
# Context: Name of the left analog stick on a controller. Room: ~16 characters.
pad-control-left-stick = Linker Stick
# Context: Name of the right analog stick on a controller. Room: ~16 characters.
pad-control-right-stick = Rechter Stick

## Living-room screens (UX-D2). Read from a sofa: short words, large type.

# Context: Product name at the top-left of every living-room screen. Keep the brand as is. Room: ~12 characters.
living-room-wordmark = TopEmu
# Context: Living-room top bar, the name of the start screen. Room: ~16 characters.
living-room-home = Start
# Context: Living-room Home when the library has no games. Room: ~120 characters over three lines.
living-room-empty = Noch keine Spiele. Drücke Start, um das Menü zu öffnen und einen Spieleordner hinzuzufügen.
# Context: Living-room Home, the caption under the focused shelf naming the shelf below it. $shelf is a shelf name such as "Mega Drive". Room: ~40 characters.
living-room-next-shelf = Als Nächstes: { $shelf }
# Context: Living-room Home shelf of the games played last, with their latest save states. Room: ~24 characters.
living-room-shelf-continue = Weiterspielen
# Context: Living-room Home shelf of the games added to the library last. Room: ~24 characters.
living-room-shelf-recent = Neu hinzugefügt
# Context: Living-room Home shelf of the games the player marked as favourites. Room: ~24 characters.
living-room-shelf-favourites = Favoriten
# Context: Living-room badge under a game's title when the player marked it as a favourite. Room: ~16 characters.
living-room-favourite-badge = Favorit
# Context: Living-room game page status while the game starts. Room: ~16 characters.
living-room-starting = Startet…
# Context: Living-room game page status while the game waits for a file that a cloud service downloads; $file is the file's name, never translated. Room: one line.
living-room-downloading = { $file } wird aus der Cloud geladen…

# Context: Living-room button hint: the controller button that opens the selected game's page. Room: ~10 characters.
living-room-hint-open = Öffnen
# Context: Living-room button hint: the controller button that activates the selected item. Room: ~10 characters.
living-room-hint-select = Wählen
# Context: Living-room button hint: the shoulder buttons that jump between console shelves. Room: ~10 characters.
living-room-hint-consoles = Konsolen
# Context: Living-room button hint: the controller button that opens search. Room: ~10 characters.
living-room-hint-search = Suchen
# Context: Living-room button hint: the controller button that opens the menu. Room: ~10 characters.
living-room-hint-menu = Menü
# Context: Living-room button hint in the picture viewer: the D-pad moves to the previous or next picture. Room: ~10 characters.
living-room-hint-browse = Blättern

# Context: Living-room game page button: start the game from its latest save state. Room: ~14 characters.
living-room-action-continue = Fortsetzen
# Context: Living-room game page button: start the game from the beginning. Room: ~14 characters.
living-room-action-play = Spielen
# Context: Living-room game page button: mark the game as a favourite. Room: ~24 characters.
living-room-action-favourite = Zu Favoriten
# Context: Living-room game page button: unmark the game as a favourite. Room: ~24 characters.
living-room-action-unfavourite = Favorit entfernen
# Context: Living-room game page button: set up the controllers for this game. Room: ~14 characters.
living-room-action-controllers = Controller
# Context: Living-room game page section of the game's save states. Room: ~16 characters.
living-room-section-states = Zustände
# Context: Living-room game page section of the game's music tracks. Room: ~16 characters.
living-room-section-soundtrack = Soundtrack
# Context: Living-room game page section of the game's box art and screenshots. Room: ~16 characters.
living-room-section-pictures = Bilder
# Context: Living-room game page section of the running game's cheats. Room: ~16 characters.
living-room-section-cheats = Cheats
# Context: Living-room save state tile. $number is the slot number, 1 to 10. Room: ~10 characters.
living-room-slot = Slot { $number }
# Context: Living-room soundtrack tile of a track with no name. $number counts from 1. Room: ~12 characters.
living-room-track = Titel { $number }
# Context: Living-room soundtrack tile state of the track playing now. Room: ~10 characters.
living-room-track-playing = Läuft
# Context: Living-room soundtrack tile state of the selected track while paused. Room: ~10 characters.
living-room-track-paused = Pausiert
# Context: Living-room cheat tile state: the cheat is on. Room: ~6 characters.
living-room-cheat-on = An
# Context: Living-room cheat tile state: the cheat is off. Room: ~6 characters.
living-room-cheat-off = Aus
# Context: Living-room picture viewer, which picture of how many. Room: ~12 characters.
living-room-picture-position = { $index } von { $count }

# Context: Living-room list answer that leaves the screen without choosing. Room: ~24 characters.
living-room-back = Zurück
# Context: Living-room first run, title of the language screen. Room: ~30 characters.
living-room-first-run-language-title = Wähle deine Sprache
# Context: Living-room first run, the language screen's explanation. Room: ~120 characters.
living-room-first-run-language-message = Du kannst sie später unter Einstellungen ändern.
# Context: Living-room first run, title of the screen that asks for the games folder. Room: ~30 characters.
living-room-first-run-folders-title = Wo sind deine Spiele?
# Context: Living-room first run, the folders screen's explanation. Room: ~160 characters.
living-room-first-run-folders-message = Wähle den Ordner mit deinen Spieldateien. TopEmu listet jedes Spiel auf, das es dort findet, und verändert die Dateien nie.
# Context: Living-room first run answer that opens the folder browser. Room: ~30 characters.
living-room-first-run-choose-folder = Ordner wählen
# Context: Living-room first run answer that skips choosing a folder. Room: ~30 characters.
living-room-first-run-skip = Vorerst überspringen
# Context: Living-room first run, title of the controllers screen. Room: ~30 characters.
living-room-first-run-pads-title = Dein Controller ist bereit
# Context: Living-room first run, the controllers screen's explanation. Room: ~160 characters.
living-room-first-run-pads-message = Damit bewegst du dich durch die Bibliothek. Seine Tasten kannst du später über die Controller-Schaltfläche jedes Spiels ändern.
# Context: Living-room first run answer that ends the first run and shows Home. Room: ~30 characters.
living-room-first-run-done = Los geht’s
# Context: Living-room title when a game needs a BIOS file that is missing. Room: ~40 characters.
living-room-bios-title = Eine BIOS-Datei fehlt
# Context: Living-room missing BIOS explanation. $system is a console name; $detail is a sentence that names the BIOS file and its SHA-1 hash. Room: ~240 characters.
living-room-bios-message = { $system } braucht eine BIOS-Datei. { $detail } Wähle den Ordner, der sie enthält.
# Context: Living-room missing BIOS answer that opens the folder browser. Room: ~30 characters.
living-room-bios-choose = BIOS-Ordner wählen
# Context: Living-room title when the player must choose which disc or file to start. Room: ~40 characters.
living-room-media-title = Wähle, was starten soll
# Context: Living-room title when a game could not start. Room: ~40 characters.
living-room-launch-error-title = Das Spiel konnte nicht starten
# Context: Living-room answer that tries to start the game again. Room: ~30 characters.
living-room-retry = Erneut versuchen
# Context: Living-room answer that opens the folder browser to pick a different game file. Room: ~30 characters.
living-room-choose-file = Andere Datei wählen
# Context: Living-room title when Continue started the game but could not load its save state. Room: ~40 characters.
living-room-continue-failed-title = Dein Spielstand konnte nicht geladen werden
# Context: Living-room answer that starts the game from the beginning instead. Room: ~30 characters.
living-room-play-from-start = Von vorn spielen

# Context: Living-room folder browser title when choosing a folder of games. Room: ~30 characters.
living-room-folders-title-library = Spieleordner wählen
# Context: Living-room folder browser title when choosing the BIOS folder. Room: ~30 characters.
living-room-folders-title-bios = BIOS-Ordner wählen
# Context: Living-room folder browser title when choosing one game file. Room: ~30 characters.
living-room-folders-title-file = Spieldatei wählen
# Context: Living-room folder browser, the message at the starting places (home folder, drives). Room: ~80 characters.
living-room-folders-places = Beginne an einem dieser Orte.
# Context: Living-room folder browser when there is no place to start from. Room: ~80 characters.
living-room-folders-none = Keine Ordner verfügbar.
# Context: Living-room folder browser when the folder shown holds nothing to choose. Room: ~80 characters.
living-room-folders-empty = In diesem Ordner gibt es nichts zu wählen.
# Context: Living-room folder browser row that chooses the folder shown. Room: ~30 characters.
living-room-folders-use = Diesen Ordner nutzen
# Context: Living-room folder browser row that shows the parent folder. Room: ~30 characters.
living-room-folders-up = Eine Ebene höher
# Context: Living-room folder browser, what a screen reader adds to a folder row. Room: ~12 characters.
living-room-folders-folder = Ordner
# Context: Living-room folder browser, what a screen reader adds to a file row. Room: ~12 characters.
living-room-folders-file = Datei

## The quick menu over a running game (UX-D3, ADR-0024 §6).

# Context: Living-room button hint on Home and a game page while a game runs in the background: Guide returns to it. Room: ~16 characters.
living-room-hint-return = Zurück zum Spiel
# Context: Living-room button hint: the D-pad moves between items. Room: ~10 characters.
living-room-hint-move = Bewegen
# Context: Living-room quick menu button hint: closes the menu and plays on. Room: ~10 characters.
living-room-hint-resume = Weiter
# Context: Living-room save states button hint: the button that saves into the selected slot. Room: ~10 characters.
living-room-hint-save = Speichern
# Context: Living-room save states button hint: the button that loads the selected slot and plays. Room: ~10 characters.
living-room-hint-load = Laden
# Context: Living-room button hint in the quick menu's display options and in Settings: the buttons that change the selected option or step a setting to its next value. Room: ~10 characters.
living-room-hint-change = Ändern
# Context: Living-room game page button while the game runs in the background: bring it back in front. Room: ~14 characters.
living-room-action-resume = Weiter
# Context: Living-room quick menu action: close the menu and play on. Room: ~24 characters.
living-room-quick-resume = Weiterspielen
# Context: Living-room quick menu action: save the game's state into the selected slot. Room: ~24 characters.
living-room-quick-save-state = Zustand speichern
# Context: Living-room quick menu action: load the selected slot's state and play. Room: ~24 characters.
living-room-quick-load-state = Zustand laden
# Context: Living-room quick menu action: open every save slot with its picture. Room: ~24 characters.
living-room-quick-states = Alle Zustände
# Context: Living-room quick menu action: step the game back one moment. Room: ~24 characters.
living-room-quick-rewind = Zurückspulen
# Context: Living-room quick menu action: restart the game, like the console's reset button. Room: ~24 characters.
living-room-quick-reset = Reset
# Context: Living-room quick menu action: shows the switches and knobs on the case of the emulated console. Room: ~24 characters.
living-room-quick-console-panel = Konsolenregler
# Context: Living-room quick menu action and panel title: which controller each player uses. Room: ~24 characters.
living-room-quick-controllers = Controller
# Context: Living-room quick menu action and panel title: picture options that change while playing. Room: ~24 characters.
living-room-quick-display = Anzeige
# Context: Living-room quick menu action: open the full settings over the paused game. Room: ~24 characters.
living-room-quick-settings = Einstellungen
# Context: Living-room quick menu action: leave the game paused in the background and show Home. Room: ~24 characters.
living-room-quick-back-home = Zurück zu Start
# Context: Living-room quick menu action and confirmation answer: end the game. Room: ~24 characters.
living-room-quick-quit = Spiel beenden
# Context: Living-room quick menu subtitle while the game is still pausing; nothing can be chosen yet. Room: ~40 characters.
living-room-quick-pausing = Pausiert…
# Context: Living-room quick menu subtitle. $facts is the console, year and region line, possibly empty. Room: ~60 characters.
living-room-quick-paused = Pausiert · { $facts }
# Context: Living-room quick menu subtitle when the game has no console, year or region line. Room: ~20 characters.
living-room-quick-paused-plain = Pausiert
# Context: Living-room quick menu, label above the running game's name. Room: ~20 characters.
living-room-quick-now-playing = Läuft gerade
# Context: Living-room quick menu: a save waits until the game runs again to be written. $number is the slot number. Room: ~60 characters.
living-room-quick-save-queued = Slot { $number } wird beim Fortsetzen gespeichert
# Context: Living-room save state tile: its save waits until the game runs again. Room: ~24 characters.
living-room-quick-save-queued-short = Speichert beim Fortsetzen
# Context: Living-room save state tile of a slot that holds a state with no known save time. Room: ~16 characters.
living-room-quick-slot-saved = Belegt
# Context: Living-room save state tile of a slot with no state. Room: ~16 characters.
living-room-quick-slot-empty = Leer
# Context: Living-room Controllers panel when the running game has no player rows to change. Room: ~120 characters.
living-room-quick-controllers-none = Für dieses Spiel gibt es hier keine Controller einzustellen. Nutze die Einstellungen für die Steuerung.
# Context: Living-room Controllers panel button: give this player the controller that presses it. Room: ~24 characters.
living-room-quick-use-controller = Diesen Controller nutzen
# Context: Living-room Controllers panel button: exchange controllers with another player. $player is that player's name, such as "Player 2". Room: ~24 characters.
living-room-quick-swap = Mit { $player } tauschen
# Context: Living-room Display panel option: scale the picture by whole multiples only. Room: ~30 characters.
living-room-quick-integer-scaling = Ganzzahlige Skalierung
# Context: Living-room Display panel option: the picture effect, such as scanlines. Room: ~30 characters.
living-room-quick-shader = Shader
# Context: Living-room Display panel value of an option that is on. Room: ~8 characters.
living-room-quick-value-on = An
# Context: Living-room Display panel value of an option that is off, and the shader preset Off. Room: ~8 characters.
living-room-quick-value-off = Aus
# Context: Living-room question before ending a game. $title is the game's name. Room: ~40 characters.
living-room-quick-quit-title = { $title } beenden?
# Context: Living-room question before ending a game, its explanation. Room: ~120 characters.
living-room-quick-quit-message = Fortschritt seit dem letzten Speichern geht verloren.
# Context: Living-room answer that keeps the game running instead of quitting. Room: ~24 characters.
living-room-quick-keep-playing = Weiterspielen

## Home menu (UX-D5): Start on any living-room screen.

# Context: Living-room top bar, the name of the menu the Start button opens. Room: ~16 characters.
living-room-menu = Menü
# Context: Living-room Home menu answer that leaves the living room for the desktop interface. Room: ~30 characters.
living-room-menu-desktop = Zum Desktop wechseln
# Context: Living-room Home menu answer that brings the game running in the background back. Room: ~30 characters.
living-room-menu-return = Zurück zum Spiel
# Context: Living-room Home menu answer that quits the application. Keep the brand as is. Room: ~30 characters.
living-room-menu-quit = TopEmu beenden
# Context: Living-room Home menu answer that opens the living room's Settings screen. Room: ~30 characters.
living-room-menu-settings = Einstellungen

## Settings, Controllers and Search (UX-D4): the settings tree, player
## controls and an on-screen keyboard, driven by a pad.

# Context: Living-room button hint: the D-pad steps the focused setting left or right. Room: ~10 characters.
living-room-hint-adjust = Anpassen
# Context: Living-room button hint: the shoulder buttons show the next tab of settings. Room: ~10 characters.
living-room-hint-tabs = Tabs
# Context: Living-room button hint: Guide cancels the wait for a button press. Room: ~10 characters.
living-room-hint-cancel = Abbrechen
# Context: Living-room button hint: Guide leaves the controller test. Room: ~12 characters.
living-room-hint-stop-test = Test beenden
# Context: Living-room button hint: the shoulder buttons show the next player's buttons. Room: ~10 characters.
living-room-hint-player = Nächster
# Context: Living-room button hint: the shoulder buttons move between player cards. Room: ~10 characters.
living-room-hint-players = Spieler
# Context: Living-room button hint: the button that types the focused key of the on-screen keyboard. Room: ~10 characters.
living-room-hint-type = Tippen
# Context: Living-room button hint: the button that deletes the last character typed. Room: ~10 characters.
living-room-hint-delete = Löschen
# Context: Living-room button hint: the button that types a space. Room: ~10 characters.
living-room-hint-space = Leerzeichen
# Context: Living-room button hint: the triggers jump to the games of the next or previous letter. Room: ~12 characters.
living-room-hint-letter = Zum Buchstaben

# Context: Living-room Settings screen title. Room: ~20 characters.
living-room-settings-title = Einstellungen
# Context: Living-room Settings, the value of a setting that is on. Room: ~8 characters.
living-room-settings-on = An
# Context: Living-room Settings, the value of a setting that is off. Room: ~8 characters.
living-room-settings-off = Aus
# Context: Living-room Settings, a value in percent, such as a volume or an interface scale. Room: ~8 characters.
living-room-settings-percent = { $percent } %
# Context: Living-room Settings, a duration in milliseconds, such as the audio latency. Room: ~10 characters.
living-room-settings-milliseconds = { $milliseconds } ms
# Context: Living-room Settings page: the game folders and pictures. Room: ~20 characters.
living-room-settings-page-library = Bibliothek
# Context: Living-room Settings page: volume and audio output. Room: ~20 characters.
living-room-settings-page-audio = Audio
# Context: Living-room Settings page: video output. Room: ~20 characters.
living-room-settings-page-video = Video
# Context: Living-room Settings page: interface size, TV margins, motion and language. Room: ~20 characters.
living-room-settings-page-display = Anzeige
# Context: Living-room Settings, motion value: follow the operating system's reduce-motion setting. Room: ~20 characters.
living-room-settings-motion-os = Wie das System
# Context: Living-room Settings, motion value: all animations. Room: ~20 characters.
living-room-settings-motion-full = Voll
# Context: Living-room Settings, motion value: fewer animations. Room: ~20 characters.
living-room-settings-motion-reduced = Reduziert
# Context: Living-room Settings row that adds a games folder with the controller folder browser. Room: ~30 characters.
living-room-settings-add-folder = Spieleordner hinzufügen
# Context: Living-room Settings help line for adding a games folder. Room: ~90 characters.
living-room-settings-add-folder-help = Wähle mit dem Controller einen Spieleordner. Seine Spiele kommen in die Bibliothek.
# Context: Living-room Settings row that scans the games folders again. Room: ~30 characters.
living-room-settings-rescan = Ordner neu durchsuchen
# Context: Living-room Settings, the value shown while the folders are being scanned. Room: ~16 characters.
living-room-settings-scanning = Durchsuche…
# Context: Living-room Settings help line for scanning the folders again. Room: ~90 characters.
living-room-settings-rescan-help = Sucht nach Spielen, die zu deinen Ordnern hinzugefügt oder daraus entfernt wurden.
# Context: Living-room Settings row: download box art and screenshots from the internet. Room: ~30 characters.
living-room-settings-pictures = Bilder herunterladen
# Context: Living-room Settings help line for downloading pictures. Room: ~90 characters.
living-room-settings-pictures-help = Cover, Screenshots und Hintergründe für deine Spiele, auf diesem Computer gespeichert.
# Context: Living-room Settings row: look games up in the online games database. Room: ~30 characters.
living-room-settings-online = Spieldaten online
# Context: Living-room Settings help line for the online games database. Room: ~90 characters.
living-room-settings-online-help = Sucht online nach Namen, Jahren und Bildern deiner Spiele.
# Context: Living-room Settings, a folder row's value after the first press: the next press removes it. Room: ~24 characters.
living-room-settings-remove-again = Zum Entfernen erneut drücken
# Context: Living-room Settings help line for a games folder row. Room: ~90 characters.
living-room-settings-folder-help = Zweimal drücken, um diesen Ordner aus der Bibliothek zu entfernen. Seine Dateien bleiben, wo sie sind.
# Context: Living-room Settings row: the volume of everything TopEmu plays. Room: ~30 characters.
living-room-settings-volume = Lautstärke
# Context: Living-room Settings help line for the volume. Room: ~90 characters.
living-room-settings-volume-help = Links und rechts machen leiser und lauter.
# Context: Living-room Settings row: silence all sound. Room: ~30 characters.
living-room-settings-mute = Stumm
# Context: Living-room Settings help line for mute. Room: ~90 characters.
living-room-settings-mute-help = Schaltet alle Spiele und die Oberfläche stumm.
# Context: Living-room Settings row: the speakers or headphones sound plays on. Room: ~30 characters.
living-room-settings-device = Audioausgabe
# Context: Living-room Settings, audio output value: the operating system's default device. Room: ~24 characters.
living-room-settings-device-default = Systemstandard
# Context: Living-room Settings help line for the audio output. Room: ~90 characters.
living-room-settings-device-help = Wo der Ton läuft. Wechselt sofort.
# Context: Living-room Settings row: how far ahead sound is prepared. Room: ~30 characters.
living-room-settings-latency = Audiolatenz
# Context: Living-room Settings, audio latency value: chosen automatically. Room: ~16 characters.
living-room-settings-latency-auto = Automatisch
# Context: Living-room Settings help line for the audio latency. Room: ~90 characters.
living-room-settings-latency-help = Niedriger reagiert schneller; erhöhe sie, wenn der Ton knackt.
# Context: Living-room Settings row: wait for the display before showing each frame. Room: ~30 characters.
living-room-settings-vsync = Vertikale Synchronisation
# Context: Living-room Settings help line for vertical sync. Room: ~90 characters.
living-room-settings-vsync-help = Verhindert Bildrisse. Schalte sie nur aus, wenn Spiele träge reagieren.
# Context: Living-room Settings row: how large text and buttons are. Room: ~30 characters.
living-room-settings-scale = Oberflächengröße
# Context: Living-room Settings help line for the interface size. Room: ~90 characters.
living-room-settings-scale-help = Macht Text und Schaltflächen auf diesem Bildschirm größer oder kleiner.
# Context: Living-room Settings row: the empty margin kept around the edges of the TV. Room: ~30 characters.
living-room-settings-safe-area = TV-Ränder
# Context: Living-room Settings help line for the TV margins. Room: ~90 characters.
living-room-settings-safe-area-help = Erhöhe den Wert, wenn die Bildränder auf deinem Fernseher abgeschnitten sind.
# Context: Living-room Settings row: how much the interface animates. Room: ~30 characters.
living-room-settings-motion = Bewegung
# Context: Living-room Settings help line for motion. Room: ~90 characters.
living-room-settings-motion-help = Reduziert hält die Oberfläche ruhig: keine wachsenden Kacheln, keine gleitenden Regale.
# Context: Living-room Settings row: the language of the interface. Room: ~30 characters.
living-room-settings-language = Sprache
# Context: Living-room Settings help line for the language. Room: ~90 characters.
living-room-settings-language-help = Ändert die Sprache der Oberfläche sofort.
# Context: Living-room Settings row that opens the controllers screen of a console. Room: ~30 characters.
living-room-settings-controllers = Controller und Tasten
# Context: Living-room Settings help line for the controllers row; $system is a console name. Room: ~90 characters.
living-room-settings-controllers-help = Wähle, wer an { $system } mit welchem Controller spielt, und lege seine Tasten fest.
# Context: Living-room Settings help line for a setting that cannot change now; $help is the setting's own help. Room: ~90 characters.
living-room-settings-locked = Gesperrt: { $help }
# Context: Living-room Settings, a page with nothing to set. Room: ~90 characters.
living-room-settings-empty = Hier gibt es nichts einzustellen.

# Context: Living-room Controllers screen title; $system is a console name. Room: ~40 characters.
living-room-controllers-title = Controller · { $system }
# Context: Living-room Controllers row: give this player the controller of the next button pressed. Room: ~30 characters.
living-room-controllers-assign = Per Tastendruck zuweisen
# Context: Living-room Controllers help for assigning by press; $player is "Player 1" and so on. Room: ~90 characters.
living-room-controllers-assign-help = Drücke eine Taste auf dem Controller, den { $player } nutzen soll.
# Context: Living-room Controllers, full-screen prompt while waiting to assign a controller; $player is "Player 1" and so on. Room: ~60 characters.
living-room-controllers-assign-prompt = Drücke eine Taste auf dem Controller für { $player }
# Context: Living-room Controllers row: exchange controllers with another player; $player is "Player 2" and so on. Room: ~30 characters.
living-room-controllers-swap = Mit { $player } tauschen
# Context: Living-room Controllers help for swapping players; $player is "Player 2" and so on. Room: ~90 characters.
living-room-controllers-swap-help = Dieser Spieler und { $player } tauschen die Controller.
# Context: Living-room Controllers row: set every button one by one. Room: ~30 characters.
living-room-controllers-guided = Alle Tasten belegen
# Context: Living-room Controllers help for setting up all buttons. Room: ~90 characters.
living-room-controllers-guided-help = Drücke jede Taste, wenn du dazu aufgefordert wirst. Guide bricht ab; schon belegte Tasten bleiben.
# Context: Living-room Controllers, under the prompt during "Set up all buttons": which button of how many. Room: ~60 characters.
living-room-controllers-guided-progress = Taste { $step } von { $steps }. Guide bricht ab; schon belegte Tasten bleiben.
# Context: Living-room Controllers row: light up the buttons each press drives. Room: ~30 characters.
living-room-controllers-test = Tasten testen
# Context: Living-room Controllers help for testing buttons. Room: ~90 characters.
living-room-controllers-test-help = Drücke Tasten, um zu sehen, was sie tun. Guide beendet den Test.
# Context: Living-room Controllers row: return a player's buttons to the defaults. Room: ~30 characters.
living-room-controllers-reset = Zurücksetzen
# Context: Living-room Controllers help for the reset; $player is "Player 1" and so on. Room: ~90 characters.
living-room-controllers-reset-help = { $player } bekommt die Standardtasten zurück.
# Context: Living-room Controllers help for a button row. Room: ~90 characters.
living-room-controllers-binding-help = Wähle sie aus und drücke dann die gewünschte Taste.
# Context: Living-room Controllers, full-screen prompt while waiting for a button; $action is the console's button, such as "Start"; $player is "Player 1". Room: ~60 characters.
living-room-controllers-press = Drücke die Taste für { $action } bei { $player }
# Context: Living-room Controllers, under the prompt: how to cancel. Room: ~60 characters.
living-room-controllers-cancel-help = Drücke Guide zum Abbrechen.
# Context: Living-room Controllers, the note after a wait was cancelled. Room: ~60 characters.
living-room-controllers-cancelled = Abgebrochen. Nichts geändert.
# Context: Living-room Controllers, a button row's value while it waits for a press. Room: ~20 characters.
living-room-controllers-waiting = Warte…
# Context: Living-room Controllers, conflict answer: the other button takes this one's old control. Room: ~30 characters.
living-room-controllers-conflict-swap = Beide Tasten tauschen
# Context: Living-room Controllers, conflict answer: one control presses both buttons. Room: ~30 characters.
living-room-controllers-conflict-keep = Beide behalten
# Context: Living-room Controllers when the console has no player ports. Room: ~90 characters.
living-room-controllers-empty = Diese Konsole hat keine Controller zum Einstellen.

# Context: Living-room Search screen title. Room: ~20 characters.
living-room-search-title = Suche
# Context: Living-room Search, the query box before anything is typed. Room: ~30 characters.
living-room-search-placeholder = Spielname eingeben
# Context: Living-room Search, on-screen keyboard key that types a space. Room: ~10 characters.
living-room-search-space = Leer
# Context: Living-room Search, on-screen keyboard key that deletes the last character. Room: ~8 characters.
living-room-search-delete = Löschen
# Context: Living-room Search, on-screen keyboard key that empties the query. Room: ~8 characters.
living-room-search-clear = Leeren
# Context: Living-room Search, on-screen keyboard key that moves to the results. Room: ~8 characters.
living-room-search-done = Fertig
# Context: Living-room Search, how many games match. Room: ~24 characters.
living-room-search-count =
    { $count ->
        [0] Keine Spiele
        [one] 1 Spiel
       *[other] { $count } Spiele
    }
# Context: Living-room Search, what a screen reader adds to each key: the query so far and how many games match. Room: ~90 characters.
living-room-search-key-help = Suche: { $query }. { $count }.
# Context: Living-room Search when no game matches. Room: ~90 characters.
living-room-search-empty = Kein Spielname enthält deine Eingabe. Lösche einen Buchstaben oder versuche ein anderes Wort.

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Living-room quick menu action, Atari 5200 only: shows the on-screen keypad. Room: ~24 characters.
living-room-quick-keypad = Ziffernblock
