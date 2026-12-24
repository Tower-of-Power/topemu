# SPDX-License-Identifier: MPL-2.0
### Text specific to the Tiger Game.com and the Pocket Pro.

# Context: BIOS page and launch-failure text: name of the ROM inside the Game.com's processor. Room: ~40 characters.
settings-bios-slot-gamecom-internal = Game.com internal ROM
# Context: BIOS page and launch-failure text: name of the Game.com's second ROM, the one with its built-in programs. Room: ~40 characters.
settings-bios-slot-gamecom-system = Game.com system ROM
# Context: One firmware image in error-gamecom-firmware-missing and error-gamecom-firmware-unusable; $slot is the slot's name, $size is a plain number, $sha1 is 40 characters. Room: a line.
error-gamecom-firmware-image = { $slot }, { $size } bytes, SHA-1 { $sha1 }
# Context: Launch-failure reason: one or both of the Game.com's own ROM images were not found; $images lists them, each as error-gamecom-firmware-image. Room: a paragraph.
error-gamecom-firmware-missing = Game.com games need the console's own ROM images. Not found: { $images }. Add them in Settings → BIOS.
# Context: Launch-failure reason: the file chosen for a Game.com ROM slot cannot be used; $image is error-gamecom-firmware-image and $detail a technical sentence. Room: a paragraph.
error-gamecom-firmware-unusable = The file chosen for this Game.com ROM image cannot be used: { $image }. Choose the right one in Settings → BIOS. { $detail }
# Context: Launch-failure reason: a Game.com cartridge file has no contents. Room: a paragraph.
error-gamecom-cart-empty = This cartridge file is empty.
# Context: Launch-failure reason: the file is not the size of any Game.com cartridge; $size is the size in bytes as plain digits. Room: a paragraph.
error-gamecom-cart-size = This file is { $size } bytes, which is not the size of a Game.com cartridge.
# Context: Game.com setting: which of the two consoles runs the game. Room: ~28 characters.
option-gamecom-model = Console
    .help = The console that runs the game. It changes the next time the game starts.
# Context: Game.com console choice: the first console. Its name. Room: ~28 characters.
option-gamecom-model-original = Game.com
# Context: Game.com console choice: the smaller second console. Its name. Room: ~28 characters.
option-gamecom-model-pocket-pro = Game.com Pocket Pro
# Context: Game.com setting: the colors of the screen's five shades. Room: ~28 characters.
option-gamecom-palette = Screen colors
    .help = The colors of the five shades of the screen.
# Context: Game.com screen colors: the tint of the real LCD. Room: ~28 characters.
option-gamecom-palette-lcd = Like the real screen
# Context: Game.com screen colors: plain grays without a tint. Room: ~28 characters.
option-gamecom-palette-grey = Gray

## Second cartridge slot.

# Context: Name of the Game.com's second cartridge slot, on the game's page (group library-attached) and inside launch-failure text. Room: ~24 characters.
library-slot-gamecom-second = Second cartridge slot
# Context: Launch-failure reason: the game was set up with a second cartridge, but the Pocket Pro has only one slot; $slot is library-slot-gamecom-second. Room: a paragraph.
error-gamecom-no-slot = The Game.com Pocket Pro has one cartridge slot. Take the cartridge out of “{ $slot }” on the game's page, or choose the Game.com as the console.
