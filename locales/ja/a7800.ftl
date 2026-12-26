# SPDX-License-Identifier: MPL-2.0
### Atari 7800 family.

# Context: Launch-failure reason: this Atari 7800 cartridge has a separate music chip and the files with its music are missing. BupChip is the chip's name; .cdf is a file extension. Room: a paragraph.
error-a7800-music-missing = このカートリッジには BupChip の音楽ファイルが必要です。.cdf ファイルと、そこに書かれた音楽ファイルをゲームと同じフォルダーに置いてください。
# Context: Launch-failure reason: the music files of an Atari 7800 cartridge were found, but one is missing, damaged or of the wrong kind. The details name the file. BupChip is a chip's name. Room: a paragraph.
error-a7800-music-damaged = このカートリッジの BupChip 用音楽ファイルは使用できません。元のセットからもう一度コピーしてください。
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): the song that plays; $number counts from 0. Room: ~20 characters.
debug-a7800-bupchip-song = 曲 { $number }
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): shown in place of the song number when no song plays. Room: ~20 characters.
debug-a7800-bupchip-stopped = 曲なし
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): the music volume; $volume is 0 to 127. Room: ~20 characters.
debug-a7800-bupchip-volume = 音量 { $volume }
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): shown while the game has paused the music. Room: ~12 characters.
debug-a7800-bupchip-paused = 一時停止中
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): column header for the number of the instrument a voice plays. Room: ~12 characters.
debug-a7800-bupchip-instrument = 音色
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): column header for the loudness a voice's script has set, −128 to 127. Room: ~10 characters.
debug-a7800-bupchip-level = レベル
# Context: Atari 7800 debugger, audio panel, BupChip (a music chip on the cartridge): column header for the place in the sample that a voice has reached. Room: ~10 characters.
debug-a7800-bupchip-position = 位置

# Context: Launch failure for a raw Atari 7800 image. The player can choose the board. Room: a paragraph.
error-a7800-board-needed = 基板の自動選択には、A78ヘッダーまたは既知のSHA-1ハッシュが必要です。ゲーム設定のカートリッジ欄で基板を選択してください。
