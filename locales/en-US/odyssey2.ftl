# SPDX-License-Identifier: MPL-2.0
### Magnavox Odyssey² / Philips Videopac family.

## The family's settings.

# Context: Odyssey² General tab, which console to emulate. Room: ~24 characters.
option-odyssey2-model = Console
    .help = The console that runs the cartridge. The C52 has its own firmware.
# Context: Odyssey² console choice: the North American console. A product name, never translated. Room: ~32 characters.
option-odyssey2-model-odyssey2 = Magnavox Odyssey² (NTSC)
# Context: Odyssey² console choice: the European console. A product name, never translated. Room: ~32 characters.
option-odyssey2-model-g7000 = Philips Videopac G7000 (PAL)
# Context: Odyssey² console choice: the French console. A product name, never translated. Room: ~32 characters.
option-odyssey2-model-c52 = Philips C52 (PAL)
# Context: Odyssey² console choice: the Brazilian console, sold as Philips Odyssey. Only the country is translated. Room: ~32 characters.
option-odyssey2-model-brazil = Philips Odyssey (NTSC, Brazil)
# Context: Odyssey² Joystick group, switch. Room: ~24 characters.
option-odyssey2-swap-joysticks = Swap joysticks
    .help = Exchange the left and the right joystick.

## The family's console ROMs on the BIOS page.

# Context: BIOS page: name of the Odyssey² and Videopac G7000 firmware slot. Room: ~40 characters.
settings-bios-slot-odyssey2-firmware = Odyssey² / Videopac G7000 firmware
# Context: BIOS page: name of the Philips C52 firmware slot. Room: ~40 characters.
settings-bios-slot-odyssey2-c52-firmware = Videopac C52 firmware
# Context: BIOS page: name of the slot for the character shapes inside the Odyssey² video chip. Room: ~40 characters.
settings-bios-slot-odyssey2-characters = Odyssey² / Videopac character ROM

## Launch failures.

# Context: Launch-failure reason: a console ROM of the Odyssey² was not found. $slot names it, $bytes is its length, $sha1 its digest. Room: a paragraph.
error-odyssey2-firmware-missing = { $slot } was not found. It has { $bytes } bytes and SHA-1 { $sha1 }. Choose it in Settings → BIOS.
# Context: Launch-failure reason: the file chosen for a console ROM of the Odyssey² is another file. $slot names the ROM, $bytes and $sha1 are the length and digest it needs, $found and $found_sha1 those of the chosen file. Room: a paragraph.
error-odyssey2-firmware-wrong = The file selected for { $slot } has { $found } bytes and SHA-1 { $found_sha1 }. { $bytes } bytes with SHA-1 { $sha1 } are required. Choose the matching image in Settings → BIOS.
# Context: Launch-failure reason: the file chosen for a console ROM of the Odyssey² could not be read. $slot names the ROM, $detail is the OS error. Room: a paragraph.
error-odyssey2-firmware-unreadable = { -product-name } could not read { $slot }. Check the file in Settings → BIOS. { $detail }

## The on-screen keyboard.

# Context: Title of the window with the keys of the Odyssey² keyboard. Room: ~20 characters.
odyssey2-keyboard-title = Console keyboard

## The debugger.

# Context: Odyssey² debugger, tab for the video and sound chip. Room: ~16 characters.
debug-odyssey2-video = Video chip
# Context: Odyssey² debugger, video chip page, shown when there is no data yet. Room: a line.
debug-odyssey2-video-none = The video chip is unavailable at this point.
# Context: Odyssey² debugger, video chip page, one line of switches. Each value is On or Off. Objects are sprites and characters; dots are drawn at the crossings of the grid; fill widens the vertical bars of the grid. Room: a line.
debug-odyssey2-switches = Objects: { $objects } · Grid: { $grid } · Grid dots: { $dots } · Grid fill: { $fill }
# Context: Odyssey² debugger, video chip page, state of a switch. Room: ~8 characters.
debug-odyssey2-on = On
# Context: Odyssey² debugger, video chip page, state of a switch. Room: ~8 characters.
debug-odyssey2-off = Off
# Context: Odyssey² debugger, video chip page, name beside the background colour. Room: ~16 characters.
debug-odyssey2-background = Background
# Context: Odyssey² debugger, video chip page, name of the grid of bars behind the objects, beside its colour and over its picture. Room: ~16 characters.
debug-odyssey2-grid = Grid
# Context: Odyssey² debugger, video chip page, heading over the table of the four sprites. Room: ~16 characters.
debug-odyssey2-sprites = Sprites
# Context: Odyssey² debugger, video chip page, one sprite in a list of collisions, $number is 0 to 3. Room: ~16 characters.
debug-odyssey2-sprite = Sprite { $number }
# Context: Odyssey² debugger, video chip page, heading over the table of the twelve characters from the character ROM, and their name in a list of collisions. Room: ~16 characters.
debug-odyssey2-characters = Characters
# Context: Odyssey² debugger, video chip page, heading over the table of the quads: four characters that move together. Room: ~24 characters.
debug-odyssey2-quads = Groups of four
# Context: Odyssey² debugger, video chip page, the vertical bars of the grid in a list of collisions. Room: ~20 characters.
debug-odyssey2-vertical = Vertical grid
# Context: Odyssey² debugger, video chip page, the horizontal bars of the grid in a list of collisions. Room: ~20 characters.
debug-odyssey2-horizontal = Horizontal grid
# Context: Odyssey² debugger, video chip page, a signal from outside the chip in a list of collisions. Room: ~20 characters.
debug-odyssey2-external = External signal
# Context: Odyssey² debugger, video chip page, $objects lists the objects whose collisions the program asked for. Room: a line.
debug-odyssey2-tested = Collisions tested with: { $objects }
# Context: Odyssey² debugger, video chip page, $objects lists the objects that touched a tested object since the program last read the register. Room: a line.
debug-odyssey2-met = Touched since the last read: { $objects }
# Context: Odyssey² debugger, video chip page, the sound generator. $state and $noise are On or Off, $volume is 0 to 15, $lines is 4 or 16: the picture lines between two steps of the sound. Room: a line.
debug-odyssey2-sound = Sound: { $state } · Volume { $volume } · Noise: { $noise } · A step every { $lines } lines
# Context: Odyssey² debugger, video chip page, the sprite is drawn half a pixel to the right. Room: ~24 characters.
debug-odyssey2-shift-all = Half a pixel right
# Context: Odyssey² debugger, video chip page, rows 0, 2, 4 and 6 of the sprite are drawn half a pixel to the right. Room: ~24 characters.
debug-odyssey2-shift-even = Even rows half a pixel
# Context: Odyssey² debugger, video chip page, rows 1, 3, 5 and 7 of the sprite are drawn half a pixel to the right. Room: ~24 characters.
debug-odyssey2-shift-odd = Odd rows half a pixel
