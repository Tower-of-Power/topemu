# SPDX-License-Identifier: MPL-2.0

# Context: ColecoVision controls, what is plugged into controller port 1. Room: ~24 characters.
option-coleco-port1 = Controller an Port 1
    .help = Was an diesem Port der Konsole angeschlossen ist.
# Context: ColecoVision controls, a choice of Port 1 controller. The English name is a product name. Room: ~40 characters.
option-coleco-port1-hand = Hand Controller
# Context: ColecoVision controls, a choice of Port 1 controller. The English name is a product name. Room: ~40 characters.
option-coleco-port1-super-action = Super Action Controller
# Context: ColecoVision controls, a choice of Port 1 controller. The English name is a product name. Room: ~40 characters.
option-coleco-port1-driving = Expansion Module #2 (Lenkrad)
# Context: ColecoVision controls, a choice of Port 1 controller. The English name is a product name. Room: ~40 characters.
option-coleco-port1-roller = Roller Controller (belegt beide Ports)
# Context: ColecoVision controls, a choice of Port 1 controller. Room: ~40 characters.
option-coleco-port1-none = Nichts angeschlossen
# Context: ColecoVision controls, what is plugged into controller port 2. Room: ~24 characters.
option-coleco-port2 = Controller an Port 2
    .help = Was an diesem Port der Konsole angeschlossen ist.
# Context: ColecoVision controls, a choice of Port 2 controller. The English name is a product name. Room: ~40 characters.
option-coleco-port2-hand = Hand Controller
# Context: ColecoVision controls, a choice of Port 2 controller. The English name is a product name. Room: ~40 characters.
option-coleco-port2-super-action = Super Action Controller
# Context: ColecoVision controls, a choice of Port 2 controller. The English name is a product name. Room: ~40 characters.
option-coleco-port2-driving = Expansion Module #2 (Lenkrad)
# Context: ColecoVision controls, a choice of Port 2 controller. Room: ~40 characters.
option-coleco-port2-none = Nichts angeschlossen
# Context: Game details and settings, cartridge line: a plain cartridge; $size is in kilobytes. Room: ~40 characters.
coleco-board-standard = { $size }-KB-Modul
# Context: Game details and settings, cartridge line: a MegaCart, a bank-switched board made by hobbyists; MegaCart is a name; $size is in kilobytes. Room: ~40 characters.
coleco-board-megacart = MegaCart mit { $size } KB
# Context: Game details and settings, cartridge line: the bank-switched board Activision made; $size is in kilobytes. Room: ~40 characters.
coleco-board-activision = Activision-Modul mit { $size } KB
# Context: BIOS settings row and launch-failure text: the console ROM of the ColecoVision. Room: ~32 characters.
settings-bios-slot-coleco-bios = ColecoVision BIOS
# Context: Launch-failure reason: a ColecoVision game opened without the console ROM; $slot names it. Room: a paragraph.
error-coleco-bios-missing = { $slot } wurde nicht gefunden. Wähle deine Kopie unter Einstellungen → BIOS.
# Context: Launch-failure reason: the chosen ColecoVision console ROM cannot be used; $slot names it, $detail is the program's error. Room: a paragraph.
error-coleco-bios-unusable = { -product-name } konnte { $slot } nicht verwenden. Prüfe die Datei unter Einstellungen → BIOS. { $detail }
# Context: Launch-failure reason: a cartridge file that fits no known ColecoVision board. Room: a paragraph.
error-coleco-cartridge = Die Größe dieser Datei passt zu keinem bekannten ColecoVision-Modul. Prüfe, ob die Datei vollständig ist.
