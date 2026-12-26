# SPDX-License-Identifier: MPL-2.0
### Atari 7800 family.

# Context: Launch-failure reason: this Atari 7800 cartridge has a separate music chip and the files with its music are missing. BupChip is the chip's name; .cdf is a file extension. Room: a paragraph.
error-a7800-music-missing = This cartridge needs the music files of its BupChip. Put the .cdf file and the music files it names in the same folder as the game.
# Context: Launch-failure reason: the music files of an Atari 7800 cartridge were found, but one is missing, damaged or of the wrong kind. The details name the file. BupChip is a chip's name. Room: a paragraph.
error-a7800-music-damaged = The music files for this cartridge's BupChip cannot be used. Copy them again from the original set.
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): the song that plays; $number counts from 0. Room: ~20 characters.
debug-a7800-bupchip-song = Song { $number }
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): shown in place of the song number when no song plays. Room: ~20 characters.
debug-a7800-bupchip-stopped = No song
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): the music volume; $volume is 0 to 127. Room: ~20 characters.
debug-a7800-bupchip-volume = Volume { $volume }
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): shown while the game has paused the music. Room: ~12 characters.
debug-a7800-bupchip-paused = Paused
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): column header for the number of the instrument a voice plays. Room: ~12 characters.
debug-a7800-bupchip-instrument = Instrument
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): column header for the loudness a voice's script has set, −128 to 127. Room: ~10 characters.
debug-a7800-bupchip-level = Level
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): column header for the place in the sample that a voice has reached. Room: ~10 characters.
debug-a7800-bupchip-position = Position

# Context: Launch failure for a raw Atari 7800 image. The player can choose the board. Room: a paragraph.
error-a7800-board-needed = Automatic board selection needs an A78 header or a known SHA-1 hash. Choose a board in the Cartridge section of the game’s settings.
