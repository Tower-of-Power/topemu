# SPDX-License-Identifier: MPL-2.0
### Japanese (ja) translation of locales/en-US/channelf.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: BIOS page and launch-failure text: name of the first of the two system ROM chips of the Channel F. Room: ~40 characters.
settings-bios-slot-channelf-1 = Channel F ファームウェア ROM 1
# Context: BIOS page and launch-failure text: name of the second of the two system ROM chips of the Channel F. Room: ~40 characters.
settings-bios-slot-channelf-2 = Channel F ファームウェア ROM 2
# Context: One ROM chip in error-channelf-firmware-missing and error-channelf-firmware-unusable; $slot is the slot's name, $size is a plain number, $images holds chip names with their SHA-1, separated by slashes: any one of them will do. Room: a line.
error-channelf-firmware-image = { $slot }、{ $size } バイト: { $images }
# Context: Launch-failure reason: one or both of the Channel F's ROM images were not found; $images lists them, each as error-channelf-firmware-image. Room: a paragraph.
error-channelf-firmware-missing = Channel F のゲームには本体の 2 つの ROM イメージが必要です。見つからないもの: { $images }。設定 → BIOS で追加してください。
# Context: Launch-failure reason: the file chosen for a Channel F ROM slot cannot be used; $image is error-channelf-firmware-image and $detail a technical sentence. Room: a paragraph.
error-channelf-firmware-unusable = この Channel F の ROM イメージに選択されたファイルは使用できません: { $image }。設定 → BIOS で正しいファイルを選択してください。{ $detail }
# Context: Launch-failure reason: the cartridge file holds no program. Room: a paragraph.
error-channelf-cart-empty = このファイルにはカートリッジのプログラムがありません。
# Context: Launch-failure reason: the cartridge file is longer than any Channel F cartridge can be. Room: a paragraph.
error-channelf-cart-size = このファイルは Channel F のカートリッジには大きすぎます。
# Context: Launch-failure reason: a cartridge file in the .chf container ends too early or contradicts itself. Room: a paragraph.
error-channelf-cart-damaged = このカートリッジファイルは壊れているか、不完全です。
# Context: Launch-failure reason: the .chf file asks for a cartridge board, a chip or a format version that TopEmu does not know. Room: a paragraph.
error-channelf-cart-board = このカートリッジファイルには、エミュレートされていないカートリッジ基板が必要です。
# Context: Library, title of the Fairchild Channel F with no cartridge in it: the two games in its firmware. The names are those of the games: keep them. Room: ~60 characters, cut at the end if longer.
game-channelf-empty = 内蔵ゲーム: Tennis、Hockey
