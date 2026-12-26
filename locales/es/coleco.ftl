# SPDX-License-Identifier: MPL-2.0

# Context: Game details and settings, cartridge line: a plain cartridge; $size is in kilobytes. Room: ~40 characters.
coleco-board-standard = Cartucho de { $size } KB
# Context: Game details and settings, cartridge line: a MegaCart, a bank-switched board made by hobbyists; MegaCart is a name; $size is in kilobytes. Room: ~40 characters.
coleco-board-megacart = MegaCart de { $size } KB
# Context: Game details and settings, cartridge line: the bank-switched board Activision made; $size is in kilobytes. Room: ~40 characters.
coleco-board-activision = Cartucho Activision de { $size } KB
# Context: ColecoVision General tab, which console to emulate. Room: ~24 characters.
option-coleco-video = Perfil de consola
    .help = Elige la norma de vídeo. Cada consola necesita su propia BIOS.
# Context: Console profile choice, original 60 Hz console. Room: ~24 characters.
option-coleco-video-ntsc = 60 Hz (NTSC)
# Context: Console profile choice, European 50 Hz console. Room: ~24 characters.
option-coleco-video-pal = 50 Hz (PAL)
# Context: ColecoVision expansion fitted at power-on. Room: ~24 characters.
option-coleco-sgm = Super Game Module
    .help = Añade 32 KB de RAM y un chip de sonido AY-3-8910.
# Context: Start without the expansion. Room: ~24 characters.
option-coleco-sgm-off = Desactivado
# Context: Start with the expansion. Room: ~24 characters.
option-coleco-sgm-on = Activado
# Context: Controller setup at power-on. Room: ~24 characters.
option-coleco-controllers = Mandos
    .help = El Roller Controller usa ambos puertos y permite usar los dos mandos de mano.
# Context: The two controllers supplied with the console. Room: ~24 characters.
option-coleco-controllers-hands = Mandos de mano
# Context: The trackball unit that connects to both ports. Room: ~24 characters.
option-coleco-controllers-roller = Mando de bola
# Context: Cartridge hardware override, including the save chip. Room: ~28 characters.
option-coleco-board = Placa del cartucho
    .help = El modo automático detecta la placa. Para guardar en Activision de 64 KB, elige la EEPROM.
# Context: Determine the board from size and header. Room: ~28 characters.
option-coleco-board-auto = Automática
# Context: Activision board without a save chip. Room: ~28 characters.
option-coleco-board-activision = Activision sin EEPROM
# Context: Activision board and 24C02 save chip. Room: ~28 characters.
option-coleco-board-24c02 = Activision + 24C02
# Context: Activision board and 24C08 save chip. Room: ~28 characters.
option-coleco-board-24c08 = Activision + 24C08
# Context: Activision board and 24C16 save chip. Room: ~28 characters.
option-coleco-board-24c16 = Activision + 24C16
# Context: Activision board and 24C256 save chip. Room: ~28 characters.
option-coleco-board-24c256 = Activision + 24C256
# Context: BIOS settings row and launch-failure text, original console. Room: ~32 characters.
settings-bios-slot-coleco-bios = BIOS de ColecoVision (60 Hz)
# Context: BIOS settings row and launch-failure text, European console. Room: ~32 characters.
settings-bios-slot-coleco-pal-bios = BIOS de ColecoVision (50 Hz)
# Context: BIOS row detail for the original console. Room: one sentence.
settings-bios-detail-coleco-bios = Para la consola de 60 Hz (NTSC).
# Context: BIOS row detail for the European console. Room: one sentence.
settings-bios-detail-coleco-pal-bios = Para la consola de 50 Hz (PAL).
# Context: Launch-failure reason: a ColecoVision game opened without the console ROM; $slot names it. Room: a paragraph.
error-coleco-bios-missing = No se ha encontrado { $slot }. Elige tu copia en Ajustes → BIOS.
# Context: Launch-failure reason: the chosen ColecoVision console ROM cannot be used; $slot names it, $detail is the program's error. Room: a paragraph.
error-coleco-bios-unusable = { -product-name } no ha podido usar { $slot }. Revisa el archivo en Ajustes → BIOS. { $detail }
# Context: Launch-failure reason: a cartridge file that fits no known ColecoVision board. Room: a paragraph.
error-coleco-cartridge = El tamaño de este archivo no coincide con ningún cartucho de ColecoVision conocido. Comprueba que el archivo está completo.
# Context: Name of a control of the ColecoVision Hand Controller: the stick, pushed up. Room: ~28 characters.
control-coleco-hand-up = Arriba
# Context: Name of a control of the ColecoVision Hand Controller: the stick, pushed down. Room: ~28 characters.
control-coleco-hand-down = Abajo
# Context: Name of a control of the ColecoVision Hand Controller: the stick, pushed left. Room: ~28 characters.
control-coleco-hand-left = Izquierda
# Context: Name of a control of the ColecoVision Hand Controller: the stick, pushed right. Room: ~28 characters.
control-coleco-hand-right = Derecha
# Context: Name of a control of the ColecoVision Hand Controller: the button on its left side. Room: ~28 characters.
control-coleco-hand-left-button = Botón izquierdo
# Context: Name of a control of the ColecoVision Hand Controller: the button on its right side. Room: ~28 characters.
control-coleco-hand-right-button = Botón derecho
# Context: Name of a control of the ColecoVision Super Action Controller: the stick, pushed up. Room: ~28 characters.
control-coleco-super-action-up = Arriba
# Context: Name of a control of the ColecoVision Super Action Controller: the stick, pushed down. Room: ~28 characters.
control-coleco-super-action-down = Abajo
# Context: Name of a control of the ColecoVision Super Action Controller: the stick, pushed left. Room: ~28 characters.
control-coleco-super-action-left = Izquierda
# Context: Name of a control of the ColecoVision Super Action Controller: the stick, pushed right. Room: ~28 characters.
control-coleco-super-action-right = Derecha
# Context: Name of a control of the ColecoVision Super Action Controller: the yellow button under the fingers. Room: ~28 characters.
control-coleco-super-action-yellow = Botón amarillo
# Context: Name of a control of the ColecoVision Super Action Controller: the red button under the fingers. Room: ~28 characters.
control-coleco-super-action-red = Botón rojo
# Context: Name of a control of the ColecoVision Super Action Controller: the purple button under the fingers. Room: ~28 characters.
control-coleco-super-action-purple = Botón morado
# Context: Name of a control of the ColecoVision Super Action Controller: the blue button under the fingers. Room: ~28 characters.
control-coleco-super-action-blue = Botón azul
# Context: Name of a control of the ColecoVision Super Action Controller: the wheel on top that is spun with a finger. Room: ~28 characters.
control-coleco-super-action-roller = Rodillo
# Context: Name of a control of the ColecoVision steering wheel unit: the steering wheel. Room: ~28 characters.
control-coleco-driving-wheel = Volante
# Context: Name of a control of the ColecoVision steering wheel unit: the foot pedal. Room: ~28 characters.
control-coleco-driving-pedal = Pedal
# Context: Name of a control of the ColecoVision Roller Controller: the stick of the hand controller in it, pushed up. Room: ~28 characters.
control-coleco-roller-up = Arriba
# Context: Name of a control of the ColecoVision Roller Controller: the stick of the hand controller in it, pushed down. Room: ~28 characters.
control-coleco-roller-down = Abajo
# Context: Name of a control of the ColecoVision Roller Controller: the stick of the hand controller in it, pushed left. Room: ~28 characters.
control-coleco-roller-left = Izquierda
# Context: Name of a control of the ColecoVision Roller Controller: the stick of the hand controller in it, pushed right. Room: ~28 characters.
control-coleco-roller-right = Derecha
# Context: Name of a control of the ColecoVision Roller Controller: the left button. Room: ~28 characters.
control-coleco-roller-left-button = Botón izquierdo
# Context: Name of a control of the ColecoVision Roller Controller: the right button. Room: ~28 characters.
control-coleco-roller-right-button = Botón derecho
# Context: Name of a control of the ColecoVision Roller Controller: the ball, rolled left or right. Room: ~28 characters.
control-coleco-roller-ball-x = Bola, izquierda y derecha
# Context: Name of a control of the ColecoVision Roller Controller: the ball, rolled up or down. Room: ~28 characters.
control-coleco-roller-ball-y = Bola, arriba y abajo
