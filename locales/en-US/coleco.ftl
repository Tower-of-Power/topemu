# SPDX-License-Identifier: MPL-2.0

# Context: Game details and settings, cartridge line: a plain cartridge; $size is in kilobytes. Room: ~40 characters.
coleco-board-standard = { $size } KB cartridge
# Context: Game details and settings, cartridge line: a MegaCart, a bank-switched board made by hobbyists; MegaCart is a name; $size is in kilobytes. Room: ~40 characters.
coleco-board-megacart = { $size } KB MegaCart
# Context: Game details and settings, cartridge line: the bank-switched board Activision made; $size is in kilobytes. Room: ~40 characters.
coleco-board-activision = { $size } KB Activision cartridge
# Context: BIOS settings row and launch-failure text: the console ROM of the ColecoVision. Room: ~32 characters.
settings-bios-slot-coleco-bios = ColecoVision BIOS
# Context: Launch-failure reason: a ColecoVision game opened without the console ROM; $slot names it. Room: a paragraph.
error-coleco-bios-missing = { $slot } was not found. Choose your copy in Settings → BIOS.
# Context: Launch-failure reason: the chosen ColecoVision console ROM cannot be used; $slot names it, $detail is the program's error. Room: a paragraph.
error-coleco-bios-unusable = { -product-name } could not use { $slot }. Check the file in Settings → BIOS. { $detail }
# Context: Launch-failure reason: a cartridge file that fits no known ColecoVision board. Room: a paragraph.
error-coleco-cartridge = The size of this file does not match any known ColecoVision cartridge. Check that the file is complete.
