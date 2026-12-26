# SPDX-License-Identifier: MPL-2.0
### Atari 7800 family.

# Context: Launch-failure reason: this Atari 7800 cartridge has a separate music chip and the files with its music are missing. BupChip is the chip's name; .cdf is a file extension. Room: a paragraph.
error-a7800-music-missing = Este cartucho necesita los archivos de música de su BupChip. Coloca el archivo .cdf y los archivos de música que nombra en la misma carpeta que el juego.
# Context: Launch-failure reason: the music files of an Atari 7800 cartridge were found, but one is missing, damaged or of the wrong kind. The details name the file. BupChip is a chip's name. Room: a paragraph.
error-a7800-music-damaged = Los archivos de música del BupChip de este cartucho no se pueden usar. Cópialos de nuevo desde el conjunto original.
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): the song that plays; $number counts from 0. Room: ~20 characters.
debug-a7800-bupchip-song = Canción { $number }
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): shown in place of the song number when no song plays. Room: ~20 characters.
debug-a7800-bupchip-stopped = Sin canción
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): the music volume; $volume is 0 to 127. Room: ~20 characters.
debug-a7800-bupchip-volume = Volumen { $volume }
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): shown while the game has paused the music. Room: ~12 characters.
debug-a7800-bupchip-paused = En pausa
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): column header for the number of the instrument a voice plays. Room: ~12 characters.
debug-a7800-bupchip-instrument = Instrumento
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): column header for the loudness a voice's script has set, −128 to 127. Room: ~10 characters.
debug-a7800-bupchip-level = Nivel
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): column header for the place in the sample that a voice has reached. Room: ~10 characters.
debug-a7800-bupchip-position = Posición

# Context: Launch failure for a raw Atari 7800 image. The player can choose the board. Room: a paragraph.
error-a7800-board-needed = Para elegir la placa automáticamente hace falta una cabecera A78 o un hash SHA-1 conocido. Elige una placa en la sección Cartucho de los ajustes del juego.
