# SPDX-License-Identifier: MPL-2.0
### Atari 7800 family.

# Context: Launch-failure reason: this Atari 7800 cartridge has a separate music chip and the files with its music are missing. BupChip is the chip's name; .cdf is a file extension. Room: a paragraph.
error-a7800-music-missing = Dieses Modul braucht die Musikdateien seines BupChip. Lege die .cdf-Datei und die darin genannten Musikdateien in denselben Ordner wie das Spiel.
# Context: Launch-failure reason: the music files of an Atari 7800 cartridge were found, but one is missing, damaged or of the wrong kind. The details name the file. BupChip is a chip's name. Room: a paragraph.
error-a7800-music-damaged = Die Musikdateien für den BupChip dieses Moduls sind nicht verwendbar. Kopiere sie erneut aus dem Originalsatz.
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): the song that plays; $number counts from 0. Room: ~20 characters.
debug-a7800-bupchip-song = Lied { $number }
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): shown in place of the song number when no song plays. Room: ~20 characters.
debug-a7800-bupchip-stopped = Kein Lied
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): the music volume; $volume is 0 to 127. Room: ~20 characters.
debug-a7800-bupchip-volume = Lautstärke { $volume }
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): shown while the game has paused the music. Room: ~12 characters.
debug-a7800-bupchip-paused = Pausiert
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): column header for the number of the instrument a voice plays. Room: ~12 characters.
debug-a7800-bupchip-instrument = Instrument
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): column header for the loudness a voice's script has set, −128 to 127. Room: ~10 characters.
debug-a7800-bupchip-level = Pegel
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): column header for the place in the sample that a voice has reached. Room: ~10 characters.
debug-a7800-bupchip-position = Position

# Context: Launch failure for a raw Atari 7800 image. The player can choose the board. Room: a paragraph.
error-a7800-board-needed = Die automatische Platinenauswahl erfordert einen A78-Header oder einen bekannten SHA-1-Hash. Wähle eine Platine im Abschnitt Modul der Spieleinstellungen.
