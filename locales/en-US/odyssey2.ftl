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
