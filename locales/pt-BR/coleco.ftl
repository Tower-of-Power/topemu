# SPDX-License-Identifier: MPL-2.0

# Context: Game details and settings, cartridge line: a plain cartridge; $size is in kilobytes. Room: ~40 characters.
coleco-board-standard = Cartucho de { $size } KB
# Context: Game details and settings, cartridge line: a MegaCart, a bank-switched board made by hobbyists; MegaCart is a name; $size is in kilobytes. Room: ~40 characters.
coleco-board-megacart = MegaCart de { $size } KB
# Context: Game details and settings, cartridge line: the bank-switched board Activision made; $size is in kilobytes. Room: ~40 characters.
coleco-board-activision = Cartucho Activision de { $size } KB
# Context: ColecoVision General tab, which console to emulate. Room: ~24 characters.
option-coleco-video = Perfil do console
    .help = Escolha o padrão de vídeo. Cada console precisa da própria BIOS.
# Context: Console profile choice, original 60 Hz console. Room: ~24 characters.
option-coleco-video-ntsc = 60 Hz (NTSC)
# Context: Console profile choice, European 50 Hz console. Room: ~24 characters.
option-coleco-video-pal = 50 Hz (PAL)
# Context: ColecoVision expansion fitted at power-on. Room: ~24 characters.
option-coleco-sgm = Super Game Module
    .help = Adiciona 32 KB de RAM e um chip de som AY-3-8910.
# Context: Start without the expansion. Room: ~24 characters.
option-coleco-sgm-off = Desligado
# Context: Start with the expansion. Room: ~24 characters.
option-coleco-sgm-on = Ligado
# Context: Controller setup at power-on. Room: ~24 characters.
option-coleco-controllers = Controles
    .help = O Roller Controller usa as duas portas e permite usar os dois controles de mão.
# Context: The two controllers supplied with the console. Room: ~24 characters.
option-coleco-controllers-hands = Controles de mão
# Context: The trackball unit that connects to both ports. Room: ~24 characters.
option-coleco-controllers-roller = Controle de esfera
# Context: Cartridge hardware override, including the save chip. Room: ~28 characters.
option-coleco-board = Placa do cartucho
    .help = O modo automático identifica a placa. Para salvar em cartuchos Activision de 64 KB, escolha a EEPROM.
# Context: Determine the board from size and header. Room: ~28 characters.
option-coleco-board-auto = Automática
# Context: Activision board without a save chip. Room: ~28 characters.
option-coleco-board-activision = Activision sem EEPROM
# Context: Activision board and 24C02 save chip. Room: ~28 characters.
option-coleco-board-24c02 = Activision + 24C02
# Context: Activision board and 24C08 save chip. Room: ~28 characters.
option-coleco-board-24c08 = Activision + 24C08
# Context: Activision board and 24C16 save chip. Room: ~28 characters.
option-coleco-board-24c16 = Activision + 24C16
# Context: Activision board and 24C256 save chip. Room: ~28 characters.
option-coleco-board-24c256 = Activision + 24C256
# Context: BIOS settings row and launch-failure text, original console. Room: ~32 characters.
settings-bios-slot-coleco-bios = BIOS do ColecoVision (60 Hz)
# Context: BIOS settings row and launch-failure text, European console. Room: ~32 characters.
settings-bios-slot-coleco-pal-bios = BIOS do ColecoVision (50 Hz)
# Context: BIOS row detail for the original console. Room: one sentence.
settings-bios-detail-coleco-bios = Para o console de 60 Hz (NTSC).
# Context: BIOS row detail for the European console. Room: one sentence.
settings-bios-detail-coleco-pal-bios = Para o console de 50 Hz (PAL).
# Context: Launch-failure reason: a ColecoVision game opened without the console ROM; $slot names it. Room: a paragraph.
error-coleco-bios-missing = { $slot } não foi encontrada. Escolha a sua cópia em Configurações → BIOS.
# Context: Launch-failure reason: the chosen ColecoVision console ROM cannot be used; $slot names it, $detail is the program's error. Room: a paragraph.
error-coleco-bios-unusable = O { -product-name } não conseguiu usar { $slot }. Verifique o arquivo em Configurações → BIOS. { $detail }
# Context: Launch-failure reason: a cartridge file that fits no known ColecoVision board. Room: a paragraph.
error-coleco-cartridge = O tamanho deste arquivo não corresponde a nenhum cartucho de ColecoVision conhecido. Verifique se o arquivo está completo.
# Context: Name of a control of the ColecoVision Hand Controller: the stick, pushed up. Room: ~28 characters.
control-coleco-hand-up = Cima
# Context: Name of a control of the ColecoVision Hand Controller: the stick, pushed down. Room: ~28 characters.
control-coleco-hand-down = Baixo
# Context: Name of a control of the ColecoVision Hand Controller: the stick, pushed left. Room: ~28 characters.
control-coleco-hand-left = Esquerda
# Context: Name of a control of the ColecoVision Hand Controller: the stick, pushed right. Room: ~28 characters.
control-coleco-hand-right = Direita
# Context: Name of a control of the ColecoVision Hand Controller: the button on its left side. Room: ~28 characters.
control-coleco-hand-left-button = Botão esquerdo
# Context: Name of a control of the ColecoVision Hand Controller: the button on its right side. Room: ~28 characters.
control-coleco-hand-right-button = Botão direito
# Context: Name of a control of the ColecoVision Super Action Controller: the stick, pushed up. Room: ~28 characters.
control-coleco-super-action-up = Cima
# Context: Name of a control of the ColecoVision Super Action Controller: the stick, pushed down. Room: ~28 characters.
control-coleco-super-action-down = Baixo
# Context: Name of a control of the ColecoVision Super Action Controller: the stick, pushed left. Room: ~28 characters.
control-coleco-super-action-left = Esquerda
# Context: Name of a control of the ColecoVision Super Action Controller: the stick, pushed right. Room: ~28 characters.
control-coleco-super-action-right = Direita
# Context: Name of a control of the ColecoVision Super Action Controller: the yellow button under the fingers. Room: ~28 characters.
control-coleco-super-action-yellow = Botão amarelo
# Context: Name of a control of the ColecoVision Super Action Controller: the red button under the fingers. Room: ~28 characters.
control-coleco-super-action-red = Botão vermelho
# Context: Name of a control of the ColecoVision Super Action Controller: the purple button under the fingers. Room: ~28 characters.
control-coleco-super-action-purple = Botão roxo
# Context: Name of a control of the ColecoVision Super Action Controller: the blue button under the fingers. Room: ~28 characters.
control-coleco-super-action-blue = Botão azul
# Context: Name of a control of the ColecoVision Super Action Controller: the wheel on top that is spun with a finger. Room: ~28 characters.
control-coleco-super-action-roller = Rolete
# Context: Name of a control of the ColecoVision steering wheel unit: the steering wheel. Room: ~28 characters.
control-coleco-driving-wheel = Volante
# Context: Name of a control of the ColecoVision steering wheel unit: the foot pedal. Room: ~28 characters.
control-coleco-driving-pedal = Pedal
# Context: Name of a control of the ColecoVision Roller Controller: the stick of the hand controller in it, pushed up. Room: ~28 characters.
control-coleco-roller-up = Cima
# Context: Name of a control of the ColecoVision Roller Controller: the stick of the hand controller in it, pushed down. Room: ~28 characters.
control-coleco-roller-down = Baixo
# Context: Name of a control of the ColecoVision Roller Controller: the stick of the hand controller in it, pushed left. Room: ~28 characters.
control-coleco-roller-left = Esquerda
# Context: Name of a control of the ColecoVision Roller Controller: the stick of the hand controller in it, pushed right. Room: ~28 characters.
control-coleco-roller-right = Direita
# Context: Name of a control of the ColecoVision Roller Controller: the left button. Room: ~28 characters.
control-coleco-roller-left-button = Botão esquerdo
# Context: Name of a control of the ColecoVision Roller Controller: the right button. Room: ~28 characters.
control-coleco-roller-right-button = Botão direito
# Context: Name of a control of the ColecoVision Roller Controller: the ball, rolled left or right. Room: ~28 characters.
control-coleco-roller-ball-x = Bola, esquerda e direita
# Context: Name of a control of the ColecoVision Roller Controller: the ball, rolled up or down. Room: ~28 characters.
control-coleco-roller-ball-y = Bola, cima e baixo
