# SPDX-License-Identifier: MPL-2.0

# Context: Game details and settings, cartridge line: a plain cartridge; $size is in kilobytes. Room: ~40 characters.
coleco-board-standard = { $size } KB カートリッジ
# Context: Game details and settings, cartridge line: a MegaCart, a bank-switched board made by hobbyists; MegaCart is a name; $size is in kilobytes. Room: ~40 characters.
coleco-board-megacart = { $size } KB MegaCart
# Context: Game details and settings, cartridge line: the bank-switched board Activision made; $size is in kilobytes. Room: ~40 characters.
coleco-board-activision = { $size } KB Activision カートリッジ
# Context: ColecoVision General tab, which console to emulate. Room: ~24 characters.
option-coleco-video = 本体の種類
    .help = 映像方式を選びます。本体ごとに専用の BIOS が必要です。
# Context: Console profile choice, original 60 Hz console. Room: ~24 characters.
option-coleco-video-ntsc = 60 Hz（NTSC）
# Context: Console profile choice, European 50 Hz console. Room: ~24 characters.
option-coleco-video-pal = 50 Hz（PAL）
# Context: ColecoVision expansion fitted at power-on. Room: ~24 characters.
option-coleco-sgm = Super Game Module
    .help = 32 KB の RAM と AY-3-8910 音源を追加します。
# Context: Start without the expansion. Room: ~24 characters.
option-coleco-sgm-off = オフ
# Context: Start with the expansion. Room: ~24 characters.
option-coleco-sgm-on = オン
# Context: Controller setup at power-on. Room: ~24 characters.
option-coleco-controllers = コントローラー
    .help = ローラーコントローラーは両方の端子を使います。ハンドコントローラーも2台とも使えます。
# Context: The two controllers supplied with the console. Room: ~24 characters.
option-coleco-controllers-hands = ハンドコントローラー
# Context: The trackball unit that connects to both ports. Room: ~24 characters.
option-coleco-controllers-roller = ローラーコントローラー
# Context: Cartridge hardware override, including the save chip. Room: ~28 characters.
option-coleco-board = カートリッジ基板
    .help = 自動設定では基板を判別します。Activision の 64 KB カートリッジでセーブするには EEPROM を選んでください。
# Context: Determine the board from size and header. Room: ~28 characters.
option-coleco-board-auto = 自動
# Context: Activision board without a save chip. Room: ~28 characters.
option-coleco-board-activision = Activision（EEPROM なし）
# Context: Activision board and 24C02 save chip. Room: ~28 characters.
option-coleco-board-24c02 = Activision + 24C02
# Context: Activision board and 24C08 save chip. Room: ~28 characters.
option-coleco-board-24c08 = Activision + 24C08
# Context: Activision board and 24C16 save chip. Room: ~28 characters.
option-coleco-board-24c16 = Activision + 24C16
# Context: Activision board and 24C256 save chip. Room: ~28 characters.
option-coleco-board-24c256 = Activision + 24C256
# Context: BIOS settings row and launch-failure text, original console. Room: ~32 characters.
settings-bios-slot-coleco-bios = ColecoVision BIOS（60 Hz）
# Context: BIOS settings row and launch-failure text, European console. Room: ~32 characters.
settings-bios-slot-coleco-pal-bios = ColecoVision BIOS（50 Hz）
# Context: BIOS row detail for the original console. Room: one sentence.
settings-bios-detail-coleco-bios = 60 Hz（NTSC）本体用です。
# Context: BIOS row detail for the European console. Room: one sentence.
settings-bios-detail-coleco-pal-bios = 50 Hz（PAL）本体用です。
# Context: Launch-failure reason: a ColecoVision game opened without the console ROM; $slot names it. Room: a paragraph.
error-coleco-bios-missing = { $slot } が見つかりません。「設定」→「BIOS」でお持ちのファイルを選んでください。
# Context: Launch-failure reason: the chosen ColecoVision console ROM cannot be used; $slot names it, $detail is the program's error. Room: a paragraph.
error-coleco-bios-unusable = { -product-name } は { $slot } を使えませんでした。「設定」→「BIOS」でファイルを確認してください。{ $detail }
# Context: Launch-failure reason: a cartridge file that fits no known ColecoVision board. Room: a paragraph.
error-coleco-cartridge = このファイルのサイズは、既知の ColecoVision カートリッジと一致しません。ファイルが完全か確認してください。
# Context: Name of a control of the ColecoVision Hand Controller: the stick, pushed up. Room: ~28 characters.
control-coleco-hand-up = 上
# Context: Name of a control of the ColecoVision Hand Controller: the stick, pushed down. Room: ~28 characters.
control-coleco-hand-down = 下
# Context: Name of a control of the ColecoVision Hand Controller: the stick, pushed left. Room: ~28 characters.
control-coleco-hand-left = 左
# Context: Name of a control of the ColecoVision Hand Controller: the stick, pushed right. Room: ~28 characters.
control-coleco-hand-right = 右
# Context: Name of a control of the ColecoVision Hand Controller: the button on its left side. Room: ~28 characters.
control-coleco-hand-left-button = 左ボタン
# Context: Name of a control of the ColecoVision Hand Controller: the button on its right side. Room: ~28 characters.
control-coleco-hand-right-button = 右ボタン
# Context: Name of a control of the ColecoVision Super Action Controller: the stick, pushed up. Room: ~28 characters.
control-coleco-super-action-up = 上
# Context: Name of a control of the ColecoVision Super Action Controller: the stick, pushed down. Room: ~28 characters.
control-coleco-super-action-down = 下
# Context: Name of a control of the ColecoVision Super Action Controller: the stick, pushed left. Room: ~28 characters.
control-coleco-super-action-left = 左
# Context: Name of a control of the ColecoVision Super Action Controller: the stick, pushed right. Room: ~28 characters.
control-coleco-super-action-right = 右
# Context: Name of a control of the ColecoVision Super Action Controller: the yellow button under the fingers. Room: ~28 characters.
control-coleco-super-action-yellow = 黄ボタン
# Context: Name of a control of the ColecoVision Super Action Controller: the red button under the fingers. Room: ~28 characters.
control-coleco-super-action-red = 赤ボタン
# Context: Name of a control of the ColecoVision Super Action Controller: the purple button under the fingers. Room: ~28 characters.
control-coleco-super-action-purple = 紫ボタン
# Context: Name of a control of the ColecoVision Super Action Controller: the blue button under the fingers. Room: ~28 characters.
control-coleco-super-action-blue = 青ボタン
# Context: Name of a control of the ColecoVision Super Action Controller: the wheel on top that is spun with a finger. Room: ~28 characters.
control-coleco-super-action-roller = スピードローラー
# Context: Name of a control of the ColecoVision steering wheel unit: the steering wheel. Room: ~28 characters.
control-coleco-driving-wheel = ハンドル
# Context: Name of a control of the ColecoVision steering wheel unit: the foot pedal. Room: ~28 characters.
control-coleco-driving-pedal = ペダル
# Context: Name of a control of the ColecoVision Roller Controller: the stick of the hand controller in it, pushed up. Room: ~28 characters.
control-coleco-roller-up = 上
# Context: Name of a control of the ColecoVision Roller Controller: the stick of the hand controller in it, pushed down. Room: ~28 characters.
control-coleco-roller-down = 下
# Context: Name of a control of the ColecoVision Roller Controller: the stick of the hand controller in it, pushed left. Room: ~28 characters.
control-coleco-roller-left = 左
# Context: Name of a control of the ColecoVision Roller Controller: the stick of the hand controller in it, pushed right. Room: ~28 characters.
control-coleco-roller-right = 右
# Context: Name of a control of the ColecoVision Roller Controller: the left button. Room: ~28 characters.
control-coleco-roller-left-button = 左ボタン
# Context: Name of a control of the ColecoVision Roller Controller: the right button. Room: ~28 characters.
control-coleco-roller-right-button = 右ボタン
# Context: Name of a control of the ColecoVision Roller Controller: the ball, rolled left or right. Room: ~28 characters.
control-coleco-roller-ball-x = ボール: 左右
# Context: Name of a control of the ColecoVision Roller Controller: the ball, rolled up or down. Room: ~28 characters.
control-coleco-roller-ball-y = ボール: 上下
