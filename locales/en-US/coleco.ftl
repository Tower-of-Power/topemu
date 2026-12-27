# SPDX-License-Identifier: MPL-2.0

# Context: Game details and settings, cartridge line: a plain cartridge; $size is in kilobytes. Room: ~40 characters.
coleco-board-standard = { $size } KB cartridge
# Context: Game details and settings, cartridge line: a MegaCart, a bank-switched board made by hobbyists; MegaCart is a name; $size is in kilobytes. Room: ~40 characters.
coleco-board-megacart = { $size } KB MegaCart
# Context: Game details and settings, cartridge line: the bank-switched board Activision made; $size is in kilobytes. Room: ~40 characters.
coleco-board-activision = { $size } KB Activision cartridge
# Context: ColecoVision General tab, which console to emulate. Room: ~24 characters.
option-coleco-video = Console profile
    .help = Choose the video standard. Each console needs its own BIOS.
# Context: Console profile choice, original 60 Hz console. Room: ~24 characters.
option-coleco-video-ntsc = 60 Hz (NTSC)
# Context: Console profile choice, European 50 Hz console. Room: ~24 characters.
option-coleco-video-pal = 50 Hz (PAL)
# Context: ColecoVision expansion fitted at power-on. Room: ~24 characters.
option-coleco-sgm = Super Game Module
    .help = Add 32 KB of RAM and an AY-3-8910 sound chip.
# Context: Start without the expansion. Room: ~24 characters.
option-coleco-sgm-off = Off
# Context: Start with the expansion. Room: ~24 characters.
option-coleco-sgm-on = On
# Context: Controller setup at power-on. Room: ~24 characters.
option-coleco-controllers = Controllers
    .help = The Roller Controller uses both ports and keeps both hand controllers.
# Context: The two controllers supplied with the console. Room: ~24 characters.
option-coleco-controllers-hands = Hand Controllers
# Context: The trackball unit that connects to both ports. Room: ~24 characters.
option-coleco-controllers-roller = Roller Controller
# Context: Cartridge hardware override, including the save chip. Room: ~28 characters.
option-coleco-board = Cartridge board
    .help = Automatic detects the board. Select the EEPROM for 64 KB Activision saves.
# Context: Determine the board from size and header. Room: ~28 characters.
option-coleco-board-auto = Automatic
# Context: Activision board without a save chip. Room: ~28 characters.
option-coleco-board-activision = Activision without EEPROM
# Context: Activision board and 24C02 save chip. Room: ~28 characters.
option-coleco-board-24c02 = Activision + 24C02
# Context: Activision board and 24C08 save chip. Room: ~28 characters.
option-coleco-board-24c08 = Activision + 24C08
# Context: Activision board and 24C16 save chip. Room: ~28 characters.
option-coleco-board-24c16 = Activision + 24C16
# Context: Activision board and 24C256 save chip. Room: ~28 characters.
option-coleco-board-24c256 = Activision + 24C256
# Context: BIOS settings row and launch-failure text, original console. Room: ~32 characters.
settings-bios-slot-coleco-bios = ColecoVision BIOS (60 Hz)
# Context: BIOS settings row and launch-failure text, European console. Room: ~32 characters.
settings-bios-slot-coleco-pal-bios = ColecoVision BIOS (50 Hz)
# Context: BIOS row detail for the original console. Room: one sentence.
settings-bios-detail-coleco-bios = For the 60 Hz console (NTSC).
# Context: BIOS row detail for the European console. Room: one sentence.
settings-bios-detail-coleco-pal-bios = For the 50 Hz console (PAL).
# Context: Launch-failure reason: a ColecoVision game opened without the console ROM; $slot names it. Room: a paragraph.
error-coleco-bios-missing = { $slot } was not found. Choose your copy in Settings → BIOS.
# Context: Launch-failure reason: the chosen ColecoVision console ROM cannot be used; $slot names it, $detail is the program's error. Room: a paragraph.
error-coleco-bios-unusable = { -product-name } could not use { $slot }. Check the file in Settings → BIOS. { $detail }
# Context: Launch-failure reason: a cartridge file that fits no known ColecoVision board. Room: a paragraph.
error-coleco-cartridge = The size of this file does not match any known ColecoVision cartridge. Check that the file is complete.
# Context: Name of a control of the ColecoVision Hand Controller: the stick, pushed up. Room: ~28 characters.
control-coleco-hand-up = Up
# Context: Name of a control of the ColecoVision Hand Controller: the stick, pushed down. Room: ~28 characters.
control-coleco-hand-down = Down
# Context: Name of a control of the ColecoVision Hand Controller: the stick, pushed left. Room: ~28 characters.
control-coleco-hand-left = Left
# Context: Name of a control of the ColecoVision Hand Controller: the stick, pushed right. Room: ~28 characters.
control-coleco-hand-right = Right
# Context: Name of a control of the ColecoVision Hand Controller: the button on its left side. Room: ~28 characters.
control-coleco-hand-left-button = Left button
# Context: Name of a control of the ColecoVision Hand Controller: the button on its right side. Room: ~28 characters.
control-coleco-hand-right-button = Right button
# Context: Name of a control of the ColecoVision Super Action Controller: the stick, pushed up. Room: ~28 characters.
control-coleco-super-action-up = Up
# Context: Name of a control of the ColecoVision Super Action Controller: the stick, pushed down. Room: ~28 characters.
control-coleco-super-action-down = Down
# Context: Name of a control of the ColecoVision Super Action Controller: the stick, pushed left. Room: ~28 characters.
control-coleco-super-action-left = Left
# Context: Name of a control of the ColecoVision Super Action Controller: the stick, pushed right. Room: ~28 characters.
control-coleco-super-action-right = Right
# Context: Name of a control of the ColecoVision Super Action Controller: the yellow button under the fingers. Room: ~28 characters.
control-coleco-super-action-yellow = Yellow button
# Context: Name of a control of the ColecoVision Super Action Controller: the red button under the fingers. Room: ~28 characters.
control-coleco-super-action-red = Red button
# Context: Name of a control of the ColecoVision Super Action Controller: the purple button under the fingers. Room: ~28 characters.
control-coleco-super-action-purple = Purple button
# Context: Name of a control of the ColecoVision Super Action Controller: the blue button under the fingers. Room: ~28 characters.
control-coleco-super-action-blue = Blue button
# Context: Name of a control of the ColecoVision Super Action Controller: the wheel on top that is spun with a finger. Room: ~28 characters.
control-coleco-super-action-roller = Speed roller
# Context: Name of a control of the ColecoVision steering wheel unit: the steering wheel. Room: ~28 characters.
control-coleco-driving-wheel = Steering wheel
# Context: Name of a control of the ColecoVision steering wheel unit: the foot pedal. Room: ~28 characters.
control-coleco-driving-pedal = Pedal
# Context: Name of a control of the ColecoVision Roller Controller: the stick of the hand controller in it, pushed up. Room: ~28 characters.
control-coleco-roller-up = Up
# Context: Name of a control of the ColecoVision Roller Controller: the stick of the hand controller in it, pushed down. Room: ~28 characters.
control-coleco-roller-down = Down
# Context: Name of a control of the ColecoVision Roller Controller: the stick of the hand controller in it, pushed left. Room: ~28 characters.
control-coleco-roller-left = Left
# Context: Name of a control of the ColecoVision Roller Controller: the stick of the hand controller in it, pushed right. Room: ~28 characters.
control-coleco-roller-right = Right
# Context: Name of a control of the ColecoVision Roller Controller: the left button. Room: ~28 characters.
control-coleco-roller-left-button = Left button
# Context: Name of a control of the ColecoVision Roller Controller: the right button. Room: ~28 characters.
control-coleco-roller-right-button = Right button
# Context: Name of a control of the ColecoVision Roller Controller: the ball, rolled left or right. Room: ~28 characters.
control-coleco-roller-ball-x = Ball, left and right
# Context: Name of a control of the ColecoVision Roller Controller: the ball, rolled up or down. Room: ~28 characters.
control-coleco-roller-ball-y = Ball, up and down
