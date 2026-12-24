# SPDX-License-Identifier: MPL-2.0

# Context: ColecoVision controls, what is plugged into controller port 1. Room: ~24 characters.
option-coleco-port1 = Mando del puerto 1
    .help = Lo que está conectado a este puerto de la consola.
# Context: ColecoVision controls, a choice of Port 1 controller. The English name is a product name. Room: ~40 characters.
option-coleco-port1-hand = Mando manual (Hand Controller)
# Context: ColecoVision controls, a choice of Port 1 controller. The English name is a product name. Room: ~40 characters.
option-coleco-port1-super-action = Super Action Controller
# Context: ColecoVision controls, a choice of Port 1 controller. The English name is a product name. Room: ~40 characters.
option-coleco-port1-driving = Expansion Module #2 (volante)
# Context: ColecoVision controls, a choice of Port 1 controller. The English name is a product name. Room: ~40 characters.
option-coleco-port1-roller = Roller Controller (usa los dos puertos)
# Context: ColecoVision controls, a choice of Port 1 controller. Room: ~40 characters.
option-coleco-port1-none = Nada conectado
# Context: ColecoVision controls, what is plugged into controller port 2. Room: ~24 characters.
option-coleco-port2 = Mando del puerto 2
    .help = Lo que está conectado a este puerto de la consola.
# Context: ColecoVision controls, a choice of Port 2 controller. The English name is a product name. Room: ~40 characters.
option-coleco-port2-hand = Mando manual (Hand Controller)
# Context: ColecoVision controls, a choice of Port 2 controller. The English name is a product name. Room: ~40 characters.
option-coleco-port2-super-action = Super Action Controller
# Context: ColecoVision controls, a choice of Port 2 controller. The English name is a product name. Room: ~40 characters.
option-coleco-port2-driving = Expansion Module #2 (volante)
# Context: ColecoVision controls, a choice of Port 2 controller. Room: ~40 characters.
option-coleco-port2-none = Nada conectado
# Context: Game details and settings, cartridge line: a plain cartridge; $size is in kilobytes. Room: ~40 characters.
coleco-board-standard = Cartucho de { $size } KB
# Context: Game details and settings, cartridge line: a MegaCart, a bank-switched board made by hobbyists; MegaCart is a name; $size is in kilobytes. Room: ~40 characters.
coleco-board-megacart = MegaCart de { $size } KB
# Context: Game details and settings, cartridge line: the bank-switched board Activision made; $size is in kilobytes. Room: ~40 characters.
coleco-board-activision = Cartucho Activision de { $size } KB
# Context: BIOS settings row and launch-failure text: the console ROM of the ColecoVision. Room: ~32 characters.
settings-bios-slot-coleco-bios = BIOS de ColecoVision
# Context: Launch-failure reason: a ColecoVision game opened without the console ROM; $slot names it. Room: a paragraph.
error-coleco-bios-missing = No se ha encontrado { $slot }. Elige tu copia en Ajustes → BIOS.
# Context: Launch-failure reason: the chosen ColecoVision console ROM cannot be used; $slot names it, $detail is the program's error. Room: a paragraph.
error-coleco-bios-unusable = { -product-name } no ha podido usar { $slot }. Revisa el archivo en Ajustes → BIOS. { $detail }
# Context: Launch-failure reason: a cartridge file that fits no known ColecoVision board. Room: a paragraph.
error-coleco-cartridge = El tamaño de este archivo no coincide con ningún cartucho de ColecoVision conocido. Comprueba que el archivo está completo.
