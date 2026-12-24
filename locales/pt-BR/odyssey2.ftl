# SPDX-License-Identifier: MPL-2.0
### Magnavox Odyssey² / Philips Videopac family.

## The family's settings.

# Context: Odyssey² General tab, which console to emulate. Room: ~24 characters.
option-odyssey2-model = Console
    .help = O console que roda o cartucho. O C52 tem firmware próprio.
# Context: Odyssey² console choice: the North American console. A product name, never translated. Room: ~32 characters.
option-odyssey2-model-odyssey2 = Magnavox Odyssey² (NTSC)
# Context: Odyssey² console choice: the European console. A product name, never translated. Room: ~32 characters.
option-odyssey2-model-g7000 = Philips Videopac G7000 (PAL)
# Context: Odyssey² console choice: the French console. A product name, never translated. Room: ~32 characters.
option-odyssey2-model-c52 = Philips C52 (PAL)
# Context: Odyssey² console choice: the Brazilian console, sold as Philips Odyssey. Only the country is translated. Room: ~32 characters.
option-odyssey2-model-brazil = Philips Odyssey (NTSC, Brasil)
# Context: Odyssey² Joystick group, switch. Room: ~24 characters.
option-odyssey2-swap-joysticks = Trocar joysticks
    .help = Troca o joystick esquerdo com o direito.

## The family's console ROMs on the BIOS page.

# Context: BIOS page: name of the Odyssey² and Videopac G7000 firmware slot. Room: ~40 characters.
settings-bios-slot-odyssey2-firmware = Firmware do Odyssey² / Videopac G7000
# Context: BIOS page: name of the Philips C52 firmware slot. Room: ~40 characters.
settings-bios-slot-odyssey2-c52-firmware = Firmware do Videopac C52
# Context: BIOS page: name of the slot for the character shapes inside the Odyssey² video chip. Room: ~40 characters.
settings-bios-slot-odyssey2-characters = ROM de caracteres Odyssey² / Videopac

## Launch failures.

# Context: Launch-failure reason: a console ROM of the Odyssey² was not found. $slot names it, $bytes is its length, $sha1 its digest. Room: a paragraph.
error-odyssey2-firmware-missing = { $slot }: imagem não encontrada. Ela tem { $bytes } bytes e SHA-1 { $sha1 }. Escolha-a em Configurações → BIOS.
# Context: Launch-failure reason: the file chosen for a console ROM of the Odyssey² is another file. $slot names the ROM, $bytes and $sha1 are the length and digest it needs, $found and $found_sha1 those of the chosen file. Room: a paragraph.
error-odyssey2-firmware-wrong = O arquivo selecionado para { $slot } tem { $found } bytes e SHA-1 { $found_sha1 }. São necessários { $bytes } bytes com SHA-1 { $sha1 }. Escolha a imagem correta em Configurações → BIOS.
# Context: Launch-failure reason: the file chosen for a console ROM of the Odyssey² could not be read. $slot names the ROM, $detail is the OS error. Room: a paragraph.
error-odyssey2-firmware-unreadable = { -product-name } não conseguiu ler { $slot }. Verifique o arquivo em Configurações → BIOS. { $detail }

## The on-screen keyboard.

# Context: Title of the window with the keys of the Odyssey² keyboard. Room: ~20 characters.
odyssey2-keyboard-title = Teclado do console
