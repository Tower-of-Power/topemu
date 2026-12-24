# SPDX-License-Identifier: MPL-2.0

# Context: ColecoVision controls, what is plugged into controller port 1. Room: ~24 characters.
option-coleco-port1 = ポート 1 のコントローラー
    .help = 本体のこのポートに接続するものです。
# Context: ColecoVision controls, a choice of Port 1 controller. The English name is a product name. Room: ~40 characters.
option-coleco-port1-hand = Hand Controller
# Context: ColecoVision controls, a choice of Port 1 controller. The English name is a product name. Room: ~40 characters.
option-coleco-port1-super-action = Super Action Controller
# Context: ColecoVision controls, a choice of Port 1 controller. The English name is a product name. Room: ~40 characters.
option-coleco-port1-driving = Expansion Module #2（ハンドル）
# Context: ColecoVision controls, a choice of Port 1 controller. The English name is a product name. Room: ~40 characters.
option-coleco-port1-roller = Roller Controller（両ポートを使用）
# Context: ColecoVision controls, a choice of Port 1 controller. Room: ~40 characters.
option-coleco-port1-none = 未接続
# Context: ColecoVision controls, what is plugged into controller port 2. Room: ~24 characters.
option-coleco-port2 = ポート 2 のコントローラー
    .help = 本体のこのポートに接続するものです。
# Context: ColecoVision controls, a choice of Port 2 controller. The English name is a product name. Room: ~40 characters.
option-coleco-port2-hand = Hand Controller
# Context: ColecoVision controls, a choice of Port 2 controller. The English name is a product name. Room: ~40 characters.
option-coleco-port2-super-action = Super Action Controller
# Context: ColecoVision controls, a choice of Port 2 controller. The English name is a product name. Room: ~40 characters.
option-coleco-port2-driving = Expansion Module #2（ハンドル）
# Context: ColecoVision controls, a choice of Port 2 controller. Room: ~40 characters.
option-coleco-port2-none = 未接続
# Context: Game details and settings, cartridge line: a plain cartridge; $size is in kilobytes. Room: ~40 characters.
coleco-board-standard = { $size } KB カートリッジ
# Context: Game details and settings, cartridge line: a MegaCart, a bank-switched board made by hobbyists; MegaCart is a name; $size is in kilobytes. Room: ~40 characters.
coleco-board-megacart = { $size } KB MegaCart
# Context: Game details and settings, cartridge line: the bank-switched board Activision made; $size is in kilobytes. Room: ~40 characters.
coleco-board-activision = { $size } KB Activision カートリッジ
# Context: BIOS settings row and launch-failure text: the console ROM of the ColecoVision. Room: ~32 characters.
settings-bios-slot-coleco-bios = ColecoVision BIOS
# Context: Launch-failure reason: a ColecoVision game opened without the console ROM; $slot names it. Room: a paragraph.
error-coleco-bios-missing = { $slot } が見つかりません。「設定」→「BIOS」でお持ちのファイルを選んでください。
# Context: Launch-failure reason: the chosen ColecoVision console ROM cannot be used; $slot names it, $detail is the program's error. Room: a paragraph.
error-coleco-bios-unusable = { -product-name } は { $slot } を使えませんでした。「設定」→「BIOS」でファイルを確認してください。{ $detail }
# Context: Launch-failure reason: a cartridge file that fits no known ColecoVision board. Room: a paragraph.
error-coleco-cartridge = このファイルのサイズは、既知の ColecoVision カートリッジと一致しません。ファイルが完全か確認してください。
