# SPDX-License-Identifier: MPL-2.0

# Context: Launch-failure reason: a .jag, .abs or .cof file whose contents are not a Jaguar program. ABS, COFF and JagServer are file formats. Room: a paragraph.
error-not-jaguar = Diese Datei ist nicht für den Jaguar. { -product-name } hat ein Modulabbild (.j64, .jag oder .rom) oder ein ausführbares Programm im Format ABS, COFF oder JagServer erwartet. Wenn du weißt, dass es ein Jaguar-Modul ist, wähle sein Modulsystem und öffne es erneut.
# Context: Game details and settings, cartridge line, for an image without its first 8 KiB; $size is in megabytes. Room: ~40 characters.
jaguar-headerless-size = { $size }-MB-Modul ohne Boot-Header
# Context: Library table, list, grid and details badge: a cartridge image without its first 8 KiB, beside a whole image with the same title. Room: ~16 characters.
library-badge-no-boot-header = Ohne Boot-Header
# Context: Library row, a sentence for screen readers only.
library-row-no-boot-header = Ohne Boot-Header.
# Context: Game details and settings, cartridge line, for a program file; $format is ABS, COFF or JagServer. Room: ~32 characters.
jaguar-executable = { $format }-Programm
# Context: Notice when a game starts, shown for a few seconds. Room: ~100 characters.
shell-notice-jag-open-boot = Diese Moduldatei hat keinen Boot-Header, daher hat das Boot-ROM von TopEmu sie gestartet.
# Context: Notice when a game starts, shown for a few seconds. Room: ~100 characters.
shell-notice-jag-no-boot-rom = Es wurde kein Jaguar-Boot-ROM gefunden, daher hat das Boot-ROM von TopEmu dieses Modul gestartet.
# Context: Launch-failure reason: a program file (ABS, COFF or JagServer) without a development boot ROM. $newer and $older each name a boot ROM and the start of its SHA-1, $folder is a path. Room: a paragraph.
jaguar-need-development-boot = Das ist eine Programmdatei für den Jaguar, kein Modul. Sie startet nur mit dem Boot-ROM einer Entwicklerkonsole, und es wurde keines gefunden. Lege { $newer } oder { $older } in den BIOS-Ordner: { $folder }. Das Boot-ROM einer normalen Konsole kann sie nicht starten.
# Context: Launch-failure reason: the game's Boot ROM setting holds a name that this build does not have. $value is that name, not translated. Room: a paragraph.
jaguar-unknown-boot-rom = Diese Version von { -product-name } kennt die Boot-ROM-Einstellung „{ $value }“ nicht. Wähle in den Einstellungen dieses Spiels ein anderes Boot-ROM.

# Context: Jaguar General tab (advanced), the execution profile. Room: ~24 characters.
option-jag-execution-profile = Ausführungsprofil
    .help = „Am schnellsten“ benötigt weniger Rechenzeit. Präzise folgt dem Hardware-Timing Schritt für Schritt, ist deutlich langsamer und für Timing-Debugger und Integritätsnachweise erforderlich. Gilt beim Öffnen des Spiels.
# Context: Execution profile choice, also shown in the board's status detail.
option-jag-execution-profile-exact = Präzise
# Context: The native play schedule uses approximate timing. Use the Fastest label. Room: ~32 characters.
option-jag-execution-profile-play = Am schnellsten

# Context: An integrity claim was attempted while running the Fastest profile.
jaguar-claim-play = Für Integritätsnachweise ist das Jaguar-Profil Präzise erforderlich.
# Context: A savestate needs a different execution profile. The slot is a number.
jaguar-state-requires-exact = Speicherplatz { $slot } benötigt das Jaguar-Profil Präzise. Wähle Präzise und öffne das Spiel erneut.
# Context: A savestate needs the Fastest schedule. The slot is a number.
jaguar-state-requires-play = Speicherplatz { $slot } benötigt das Jaguar-Profil „Am schnellsten“. Öffne das Spiel mit diesem Profil in einer kompatiblen Version.

# Context: A timing debugger command requires the reference model.
jaguar-debugger-requires-exact = Wähle „Präzise“ und öffne das Spiel erneut, um den Timing-Debugger des Jaguar zu verwenden.

# Context: A savestate requires the older build that created it. The slot is a number.
jaguar-state-requires-older-play = Speicherplatz { $slot } benötigt die frühere Jaguar-Version, die ihn erstellt hat.

## CD BIOS call trace

# Context: CD BIOS debugger heading for the current hardware used by the CD player and Virtual Light Machine.
debug-jag-player-live = CD-Player und VLM · aktuelle Hardwarewerte
# Context: CD BIOS debugger heading for a snapshot taken when the named function began. $call is its name.
debug-jag-player-entry = Hardware beim Eintritt in { $call }
# Context: The CD mechanism reset line is asserted while the console continues to run.
debug-jag-player-reset = Laufwerk im Reset
# Context: The CD drive is starting the disc motor.
debug-jag-player-spin-up = Läuft an
# Context: The CD drive is moving to a requested position.
debug-jag-player-seeking = Sucht Position
# Context: CD drive volume. $volume is the raw level, from 0 to 255.
debug-jag-player-volume = Lautstärke { $volume }/255
# Context: Position from CD subchannel Q. $track and $index are numbers, $kind is audio or data, $relative and $absolute are times in minutes, seconds and frames.
debug-jag-player-position = Q · Spur { $track } ({ $kind }) · Index { $index } · Spurzeit { $relative } · Disc-Zeit { $absolute }
# Context: No trustworthy position frame in the staged Q subchannel during playback or pause.
debug-jag-player-no-position = Keine gültige Q-Position

# Context: Title and menu item of the debugger panel that lists CD BIOS calls.
debug-jag-bios = CD-BIOS-Aufrufe
# Context: CD BIOS calls panel, explanation above the list. $3000 is a memory address.
debug-jag-bios-note = Aufrufe über die Sprungtabelle bei $3000. Die Namen folgen der Entwicklerdokumentation. Ein Programm mit eigenem Code an dieser Stelle erscheint ebenfalls.
# Context: CD BIOS calls panel when nothing was recorded.
debug-jag-bios-empty = Noch kein Aufruf aufgezeichnet. Lass das Spiel laufen, während diese Seite geöffnet ist.
# Context: CD BIOS calls panel: names of the six list columns, in order. Ticks are time units.
debug-jag-bios-columns = Start-Tick · Rücksprung zu · Aufruf · Argumente · Ergebnis · Dauer in Ticks
# Context: CD BIOS calls panel, duration column: the call has not returned.
debug-jag-bios-running = läuft
# Context: CD BIOS calls panel, duration column: a console reset ended the call.
debug-jag-bios-reset = Reset
# Context: CD BIOS calls panel, duration column: the program left the call without returning from it.
debug-jag-bios-abandoned = nicht zurückgekehrt
# Context: CD BIOS calls panel: heading above the drive commands and sectors seen during the selected call. $call is a function name.
debug-jag-bios-traffic = Laufwerksverkehr während { $call }
# Context: CD BIOS calls panel, selected call: the raw version value found in memory at $3004. $word is a hexadecimal number.
debug-jag-bios-version = Versionswort bei $3004: { $word }
# Context: CD BIOS calls panel, selected call: the drive did nothing in that time.
debug-jag-bios-no-traffic = Es wurde kein Laufwerksbefehl, keine Antwort und kein Sektor aufgezeichnet.
# Context: CD BIOS call argument: the drive speed.
debug-jag-bios-single = einfache Geschwindigkeit
# Context: CD BIOS call argument: the drive speed.
debug-jag-bios-double = doppelte Geschwindigkeit
# Context: CD BIOS call argument: the drive reads audio, not data.
debug-jag-bios-audio = Audio
# Context: CD BIOS call argument: the drive reads data, not audio.
debug-jag-bios-data = Daten
# Context: CD BIOS call argument: CD data is sent to Jerry, a chip.
debug-jag-bios-jerry-on = an Jerry
# Context: CD BIOS call argument: CD data is not sent to Jerry, a chip.
debug-jag-bios-jerry-off = nicht an Jerry
# Context: CD BIOS call argument: the call returns before the drive finishes.
debug-jag-bios-at-once = sofort zurück
# Context: CD BIOS call argument: the call waits for the drive.
debug-jag-bios-wait = warten
# Context: CD BIOS call argument: move to the position without storing data.
debug-jag-bios-seek = nur Suche

# Context: Jaguar General tab, the circuit board the cartridge image is put on. Room: ~24 characters.
option-jag-cartridge-board = Modulplatine
    .help = Skunkboard benötigt Firmware unter Einstellungen → BIOS. Drücke auf dem grünen Bildschirm Oben, bei Spielen über 4 MB A und Oben. GameDrive unterstützt Abbilder bis 16 MB. Beide Platinen können Text in der Debugger-Konsole ausgeben. Die Optionen mit Dateien oder Speicherkarte laden eine optionale .jag.zip mit dem Namen des Spielstands aus dem Spielstandordner. In der Textkonsole kannst du Änderungen exportieren oder Eingaben an Skunkboard senden. Im Hardcore-Modus nicht verfügbar.
# Context: Cartridge board choice: the board games were sold on.
option-jag-cartridge-board-standard = Standard
# Context: Cartridge board choice: Skunkboard is a product name.
option-jag-cartridge-board-skunkboard = Skunkboard
# Context: Cartridge board choice: the Skunkboard, connected to a computer that shows the program's text. Room: ~32 characters.
option-jag-cartridge-board-skunkboard-console = Skunkboard mit Textkonsole
# Context: Cartridge board choice: GameDrive is a product name.
option-jag-cartridge-board-gamedrive = GameDrive
# Context: Cartridge board choice with file and keyboard services enabled.
option-jag-cartridge-board-skunkboard-files = Skunkboard mit Dateien und Eingabe
# Context: Cartridge board choice with a virtual memory card inserted.
option-jag-cartridge-board-gamedrive-card = GameDrive mit Speicherkarte
# Context: Text console button that saves a snapshot of all virtual files.
debug-jag-export = Dateien als ZIP exportieren…
# Context: Skunkboard text field label with maximum line length.
debug-jag-input = Eingabe (255 Byte)
# Context: Button to queue one line for the next Skunkboard input request.
debug-jag-send = Zeile senden
# Context: Launch error for an invalid development cartridge ZIP at $path.
jaguar-host-invalid = { $path } konnte nicht geladen werden. Verwende ein ZIP mit bis zu 32 Dateien und 512 KiB Daten. Die Namen müssen relative Pfade mit höchstens 64 Byte sein.
# Context: Debugger button and window title: text a program sends through its development cartridge. Room: ~24 characters.
debug-jag-console = Textkonsole
# Context: Debugger text console, checkbox that turns the console on.
debug-jag-console-capture = Text des Programms aufzeichnen
# Context: Debugger text console with no text yet.
debug-jag-console-waiting = Warten auf Text vom Programm.
# Context: Launch-failure reason: a development board is chosen and Hardcore is on. $board is Skunkboard or GameDrive. Room: a paragraph.
jaguar-board-hardcore = Ein { $board }-Modul kann im Hardcore-Modus von RetroAchievements nicht laufen. Schalte Hardcore aus oder wähle die Modulplatine Standard.
# Context: BIOS settings row and launch-failure text: the Skunkboard development cartridge's own program. Room: ~32 characters.
settings-bios-slot-jag-skunkboard = Skunkboard-Firmware
# Context: BIOS settings row, description of the Skunkboard firmware. Room: one line.
jaguar-bios-skunkboard-detail = Programm im Flash des Skunkboards. Optional, für Spiele mit dieser Platine.
# Context: Launch-failure reason: the Skunkboard is chosen without its firmware. $folder is a path. Room: a paragraph.
jaguar-need-skunkboard = Dieses Spiel ist auf das Skunkboard eingestellt, aber es wurde keine Skunkboard-Firmware gefunden. Wähle sie unter Einstellungen → BIOS oder lege sie in den BIOS-Ordner: { $folder }. Du kannst auch die Modulplatine Standard wählen.
