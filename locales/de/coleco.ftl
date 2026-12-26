# SPDX-License-Identifier: MPL-2.0

# Context: Game details and settings, cartridge line: a plain cartridge; $size is in kilobytes. Room: ~40 characters.
coleco-board-standard = { $size }-KB-Modul
# Context: Game details and settings, cartridge line: a MegaCart, a bank-switched board made by hobbyists; MegaCart is a name; $size is in kilobytes. Room: ~40 characters.
coleco-board-megacart = MegaCart mit { $size } KB
# Context: Game details and settings, cartridge line: the bank-switched board Activision made; $size is in kilobytes. Room: ~40 characters.
coleco-board-activision = Activision-Modul mit { $size } KB
# Context: ColecoVision General tab, which console to emulate. Room: ~24 characters.
option-coleco-video = Konsolenprofil
    .help = Wähle die Fernsehnorm. Jede Konsole benötigt ihr eigenes BIOS.
# Context: Console profile choice, original 60 Hz console. Room: ~24 characters.
option-coleco-video-ntsc = 60 Hz (NTSC)
# Context: Console profile choice, European 50 Hz console. Room: ~24 characters.
option-coleco-video-pal = 50 Hz (PAL)
# Context: ColecoVision expansion fitted at power-on. Room: ~24 characters.
option-coleco-sgm = Super Game Module
    .help = Fügt 32 KB RAM und einen AY-3-8910-Soundchip hinzu.
# Context: Start without the expansion. Room: ~24 characters.
option-coleco-sgm-off = Aus
# Context: Start with the expansion. Room: ~24 characters.
option-coleco-sgm-on = Ein
# Context: Controller setup at power-on. Room: ~24 characters.
option-coleco-controllers = Controller
    .help = Der Roller Controller belegt beide Anschlüsse. Beide Handcontroller bleiben nutzbar.
# Context: The two controllers supplied with the console. Room: ~24 characters.
option-coleco-controllers-hands = Handcontroller
# Context: The trackball unit that connects to both ports. Room: ~24 characters.
option-coleco-controllers-roller = Roller Controller
# Context: Cartridge hardware override, including the save chip. Room: ~28 characters.
option-coleco-board = Modulplatine
    .help = Die Automatik erkennt die Platine. Zum Speichern auf 64-KB-Modulen von Activision das EEPROM auswählen.
# Context: Determine the board from size and header. Room: ~28 characters.
option-coleco-board-auto = Automatisch
# Context: Activision board without a save chip. Room: ~28 characters.
option-coleco-board-activision = Activision ohne EEPROM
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
settings-bios-detail-coleco-bios = Für die 60-Hz-Konsole (NTSC).
# Context: BIOS row detail for the European console. Room: one sentence.
settings-bios-detail-coleco-pal-bios = Für die 50-Hz-Konsole (PAL).
# Context: Launch-failure reason: a ColecoVision game opened without the console ROM; $slot names it. Room: a paragraph.
error-coleco-bios-missing = { $slot } wurde nicht gefunden. Wähle deine Kopie unter Einstellungen → BIOS.
# Context: Launch-failure reason: the chosen ColecoVision console ROM cannot be used; $slot names it, $detail is the program's error. Room: a paragraph.
error-coleco-bios-unusable = { -product-name } konnte { $slot } nicht verwenden. Prüfe die Datei unter Einstellungen → BIOS. { $detail }
# Context: Launch-failure reason: a cartridge file that fits no known ColecoVision board. Room: a paragraph.
error-coleco-cartridge = Die Größe dieser Datei passt zu keinem bekannten ColecoVision-Modul. Prüfe, ob die Datei vollständig ist.
# Context: Name of a control of the ColecoVision Hand Controller: the stick, pushed up. Room: ~28 characters.
control-coleco-hand-up = Oben
# Context: Name of a control of the ColecoVision Hand Controller: the stick, pushed down. Room: ~28 characters.
control-coleco-hand-down = Unten
# Context: Name of a control of the ColecoVision Hand Controller: the stick, pushed left. Room: ~28 characters.
control-coleco-hand-left = Links
# Context: Name of a control of the ColecoVision Hand Controller: the stick, pushed right. Room: ~28 characters.
control-coleco-hand-right = Rechts
# Context: Name of a control of the ColecoVision Hand Controller: the button on its left side. Room: ~28 characters.
control-coleco-hand-left-button = Linke Taste
# Context: Name of a control of the ColecoVision Hand Controller: the button on its right side. Room: ~28 characters.
control-coleco-hand-right-button = Rechte Taste
# Context: Name of a control of the ColecoVision Super Action Controller: the stick, pushed up. Room: ~28 characters.
control-coleco-super-action-up = Oben
# Context: Name of a control of the ColecoVision Super Action Controller: the stick, pushed down. Room: ~28 characters.
control-coleco-super-action-down = Unten
# Context: Name of a control of the ColecoVision Super Action Controller: the stick, pushed left. Room: ~28 characters.
control-coleco-super-action-left = Links
# Context: Name of a control of the ColecoVision Super Action Controller: the stick, pushed right. Room: ~28 characters.
control-coleco-super-action-right = Rechts
# Context: Name of a control of the ColecoVision Super Action Controller: the yellow button under the fingers. Room: ~28 characters.
control-coleco-super-action-yellow = Gelbe Taste
# Context: Name of a control of the ColecoVision Super Action Controller: the red button under the fingers. Room: ~28 characters.
control-coleco-super-action-red = Rote Taste
# Context: Name of a control of the ColecoVision Super Action Controller: the purple button under the fingers. Room: ~28 characters.
control-coleco-super-action-purple = Violette Taste
# Context: Name of a control of the ColecoVision Super Action Controller: the blue button under the fingers. Room: ~28 characters.
control-coleco-super-action-blue = Blaue Taste
# Context: Name of a control of the ColecoVision Super Action Controller: the wheel on top that is spun with a finger. Room: ~28 characters.
control-coleco-super-action-roller = Drehrolle
# Context: Name of a control of the ColecoVision steering wheel unit: the steering wheel. Room: ~28 characters.
control-coleco-driving-wheel = Lenkrad
# Context: Name of a control of the ColecoVision steering wheel unit: the foot pedal. Room: ~28 characters.
control-coleco-driving-pedal = Pedal
# Context: Name of a control of the ColecoVision Roller Controller: the stick of the hand controller in it, pushed up. Room: ~28 characters.
control-coleco-roller-up = Oben
# Context: Name of a control of the ColecoVision Roller Controller: the stick of the hand controller in it, pushed down. Room: ~28 characters.
control-coleco-roller-down = Unten
# Context: Name of a control of the ColecoVision Roller Controller: the stick of the hand controller in it, pushed left. Room: ~28 characters.
control-coleco-roller-left = Links
# Context: Name of a control of the ColecoVision Roller Controller: the stick of the hand controller in it, pushed right. Room: ~28 characters.
control-coleco-roller-right = Rechts
# Context: Name of a control of the ColecoVision Roller Controller: the left button. Room: ~28 characters.
control-coleco-roller-left-button = Linke Taste
# Context: Name of a control of the ColecoVision Roller Controller: the right button. Room: ~28 characters.
control-coleco-roller-right-button = Rechte Taste
# Context: Name of a control of the ColecoVision Roller Controller: the ball, rolled left or right. Room: ~28 characters.
control-coleco-roller-ball-x = Kugel, links und rechts
# Context: Name of a control of the ColecoVision Roller Controller: the ball, rolled up or down. Room: ~28 characters.
control-coleco-roller-ball-y = Kugel, oben und unten
