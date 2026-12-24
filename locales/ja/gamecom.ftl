# SPDX-License-Identifier: MPL-2.0
### Japanese (ja) translation of locales/en-US/gamecom.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: BIOS page and launch-failure text: name of the ROM inside the Game.com's processor. Room: ~40 characters.
settings-bios-slot-gamecom-internal = Game.com 内蔵 ROM
# Context: BIOS page and launch-failure text: name of the Game.com's second ROM, the one with its built-in programs. Room: ~40 characters.
settings-bios-slot-gamecom-system = Game.com システム ROM
# Context: One firmware image in error-gamecom-firmware-missing and error-gamecom-firmware-unusable; $slot is the slot's name, $size is a plain number, $sha1 is 40 characters. Room: a line.
error-gamecom-firmware-image = { $slot }、{ $size } バイト、SHA-1 { $sha1 }
# Context: Launch-failure reason: one or both of the Game.com's own ROM images were not found; $images lists them, each as error-gamecom-firmware-image. Room: a paragraph.
error-gamecom-firmware-missing = Game.com のゲームには本体の ROM イメージが必要です。見つからないもの: { $images }。設定 → BIOS で追加してください。
# Context: Launch-failure reason: the file chosen for a Game.com ROM slot cannot be used; $image is error-gamecom-firmware-image and $detail a technical sentence. Room: a paragraph.
error-gamecom-firmware-unusable = この Game.com の ROM イメージに選択されたファイルは使用できません: { $image }。設定 → BIOS で正しいファイルを選択してください。{ $detail }
# Context: Launch-failure reason: a Game.com cartridge file has no contents. Room: a paragraph.
error-gamecom-cart-empty = このカートリッジファイルは空です。
# Context: Launch-failure reason: the file is not the size of any Game.com cartridge; $size is the size in bytes as plain digits. Room: a paragraph.
error-gamecom-cart-size = このファイルは { $size } バイトで、Game.com のカートリッジの大きさではありません。
# Context: Game.com setting: which of the two consoles runs the game. Room: ~28 characters.
option-gamecom-model = 本体
    .help = ゲームを動かす本体です。次にゲームを起動したときに変わります。
# Context: Game.com console choice: the first console. Its name. Room: ~28 characters.
option-gamecom-model-original = Game.com
# Context: Game.com console choice: the smaller second console. Its name. Room: ~28 characters.
option-gamecom-model-pocket-pro = Game.com Pocket Pro
# Context: Game.com setting: the colors of the screen's five shades. Room: ~28 characters.
option-gamecom-palette = 画面の色
    .help = 画面の 5 段階の濃さの色です。
# Context: Game.com screen colors: the tint of the real LCD. Room: ~28 characters.
option-gamecom-palette-lcd = 実機の画面に近い色
# Context: Game.com screen colors: plain grays without a tint. Room: ~28 characters.
option-gamecom-palette-grey = グレー
control-gamecom-up = 上
control-gamecom-down = 下
control-gamecom-left = 左
control-gamecom-right = 右
control-gamecom-a = A
control-gamecom-b = B
control-gamecom-c = C
control-gamecom-d = D
control-gamecom-menu = メニュー
control-gamecom-pause = ポーズ
control-gamecom-sound = サウンド
control-gamecom-power = 電源
