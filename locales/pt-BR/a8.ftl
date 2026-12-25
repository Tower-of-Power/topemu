# Context: Name returned for an explicitly opened headless or MCP session.
a8-system-name = Atari XEGS

# Context: Additional guidance for a missing or invalid stock firmware image in a headless launch.
a8-firmware-help = { $detail } Forneça um firmware reconhecido do Atari XEGS em bios ou bios_dir.

# Context: Additional guidance when the cartridge resolver cannot choose a cartridge scheme.
a8-cartridge-help = { $detail } Forneça um cartucho do Atari XEGS e informe cart_type se a detecção for ambígua.

# Context: Refusal when cartridge identification names another Atari console.
a8-cartridge-family = Este cartucho pertence a outro sistema. Forneça um cartucho do Atari XEGS.

# Context: Refusal when the selected device is unavailable on an Atari XEGS controller port.
a8-invalid-port = A porta { $port } do Atari XEGS não aceita { $device }. Escolha empty, joystick ou paddles.

# Context: Usage of the headless Atari XEGS command in command-line help.
a8-headless-usage = topemu --headless --a8 CARTUCHO|- QUADROS [opções do XEGS em top-run --help]

# Context: An MCP request supplied XEGS options with a different system selected.
a8-mcp-options = Informe system a8 para usar as opções do Atari XEGS.

# Context: An MCP request supplied a cartridge inside the XEGS options object.
a8-mcp-cartridge = Forneça o cartucho do Atari XEGS em path.

# Context: An MCP request supplied both the general bios argument and an XEGS firmware option.
a8-mcp-firmware = Forneça o firmware do Atari XEGS em bios ou nas opções de a8.

# Context: Name of the Atari XEGS debugger tab with the PIA ports and the memory map. Room: ~16 characters.
debug-a8-system = PIA e mapa

# Context: Atari XEGS PIA and memory map tab, when the machine cannot be read now.
debug-a8-unavailable = A PIA e o mapa de memória não estão disponíveis neste ponto.

# Context: Atari XEGS PIA table, column heading: port name. Room: ~10 characters.
debug-a8-port = Porta

# Context: Atari XEGS PIA table, column heading: the value a CPU read returns. Room: ~10 characters.
debug-a8-read = Leitura

# Context: Atari XEGS PIA table, column heading: output latch. Room: ~10 characters.
debug-a8-latch = Latch

# Context: Atari XEGS PIA table, column heading: data direction register. Room: ~10 characters.
debug-a8-direction = Direção

# Context: Atari XEGS PIA table, column heading: control register. Room: ~10 characters.
debug-a8-control = Controle

# Context: Atari XEGS PIA tab. The value of PORTB that the memory mapper senses. $value is a hexadecimal byte.
debug-a8-mapping = PORTB no mapeador de memória: { $value }

# Context: Atari XEGS PIA tab, when last-writer tracking is off.
debug-a8-writer-off = Ative o rastreamento do último escritor para ver o que escreveu em PORTB.

# Context: Atari XEGS PIA tab, when no write to PORTB happened since last-writer tracking started.
debug-a8-writer-before = Nenhuma escrita em PORTB desde o início do rastreamento.

# Context: Atari XEGS PIA tab. The instruction that last wrote PORTB. $pc is its address, $value the byte and $tick the machine time.
debug-a8-writer-pc = Última escrita em PORTB em { $pc }: { $value }, tick { $tick }

# Context: Atari XEGS PIA tab. The last write to PORTB, when its instruction is unknown. $value is the byte and $tick the machine time.
debug-a8-writer-other = Última escrita em PORTB: { $value }, tick { $tick }

# Context: Atari XEGS PIA tab, heading of the memory map table.
debug-a8-map = Mapa de memória

# Context: Atari XEGS memory map. SALLY is the CPU and ANTIC the display chip.
debug-a8-map-note = SALLY e ANTIC compartilham este mapa.

# Context: Atari XEGS memory map entry: operating system ROM. Room: ~24 characters.
debug-a8-os = ROM do SO

# Context: Atari XEGS memory map entry: the self-test part of the OS ROM. Room: ~24 characters.
debug-a8-self-test = ROM de autoteste

# Context: Atari XEGS memory map entry: built-in BASIC ROM. Room: ~24 characters.
debug-a8-basic = ROM do BASIC

# Context: Atari XEGS memory map entry: ROM of the built-in game. Room: ~24 characters.
debug-a8-game = ROM do jogo embutido

# Context: Atari XEGS memory map entry: cartridge ROM. Room: ~24 characters.
debug-a8-cartridge = ROM do cartucho

# Context: Atari XEGS memory map entry: cartridge ROM. $bank is the selected bank number. Room: ~24 characters.
debug-a8-cartridge-bank = ROM do cartucho, banco { $bank }

# Context: Atari XEGS memory map entry: addresses that switch the cartridge bank. Room: ~24 characters.
debug-a8-cartridge-control = Controle do cartucho

# Context: Atari XEGS memory map entry: addresses left for expansion devices. Room: ~24 characters.
debug-a8-expansion = Expansão

# Context: Atari XEGS cartridge type with no known board name; $number is its catalogue number. Room: ~40 characters.
a8-type-other = Cartucho tipo { $number }

# Context: Atari XEGS cartridge type: $board is a board maker or family name, not translated; $size is in KB. Room: ~40 characters.
a8-type-named = Cartucho { $board }, { $size } KB

# Context: Atari XEGS cartridge type: a plain cartridge without bank switching; $size is in KB. Room: ~40 characters.
a8-type-standard = Padrão, { $size } KB

# Context: Atari XEGS cartridge type: a plain cartridge seen in the lower half of the cartridge area; $size is in KB. Room: ~40 characters.
a8-type-low = Banco inferior, { $size } KB

# Context: Atari XEGS cartridge type: a bank-switched XEGS board (XEGS is a name, not translated); $size is in KB. Room: ~40 characters.
a8-type-banked = XEGS com bancos, { $size } KB

# Context: Atari XEGS cartridge type: the other wiring of a bank-switched XEGS board; $size is in KB. Room: ~40 characters.
a8-type-banked-alternate = XEGS com bancos, variante, { $size } KB

# Context: Atari XEGS cartridge type: a bank-switched XEGS board that the program can turn off; $size is in KB. Room: ~40 characters.
a8-type-banked-switchable = XEGS com bancos, desligável, { $size } KB

# Context: Atari XEGS cartridge type: a file holding the chip contents in the order the chip stores them; $board is a board name, $size is in KB. Room: ~40 characters.
a8-type-raw = Cartucho { $board }, ordem bruta do chip, { $size } KB

# Context: Window and library title of a console started without a cartridge, running its built-in game.
a8-start-game-name = Atari XEGS (jogo embutido)

# Context: Window and library title of a console started without a cartridge, running its built-in BASIC (a name, not translated).
a8-start-basic-name = Atari XEGS (BASIC)

# Context: Entry of the "Start console without a game" menu: the Atari XEGS with its built-in game. Room: ~40 characters.
a8-menu-start-game = Atari XEGS (jogo embutido)

# Context: Entry of the "Start console without a game" menu: the Atari XEGS in its built-in BASIC. Room: ~40 characters.
a8-menu-start-basic = Atari XEGS (BASIC)

# Context: Title of the Atari XEGS cartridge type dialog; $title is the game file name. Room: one or two lines.
a8-type-title = Escolha o tipo de cartucho de { $title }

# Context: Body of the Atari XEGS cartridge type dialog. Room: three lines.
a8-type-body = Este arquivo serve em mais de um tipo de cartucho. Se o jogo não iniciar ou parecer errado, mude o tipo nas configurações dele.

# Context: Launch-failure reason: no Atari XEGS operating system ROM was found. "Settings → BIOS" is the screen. Room: a paragraph.
a8-error-firmware-os = O firmware do Atari XEGS não foi encontrado. Adicione a ROM combinada de 32 KB, ou a ROM do sistema operacional de 16 KB, em Configurações → BIOS.

# Context: Launch-failure reason: BASIC (a name, not translated) was asked for and its ROM was not found. Room: a paragraph.
a8-error-firmware-basic = O Atari BASIC não foi encontrado. Adicione a ROM do BASIC de 8 KB, ou a ROM combinada de 32 KB, em Configurações → BIOS.

# Context: Launch-failure reason: the built-in game was asked for and its ROM was not found. Room: a paragraph.
a8-error-firmware-game = O jogo embutido não foi encontrado. Adicione a ROM do jogo de 8 KB, ou a ROM combinada de 32 KB, em Configurações → BIOS.

# Context: Launch-failure reason: a firmware file exists but cannot be used; $slot names it and $detail is the cause. Room: a paragraph.
a8-error-firmware-unusable = O { -product-name } não conseguiu usar { $slot }. Verifique o arquivo em Configurações → BIOS. { $detail }

# Context: Launch-failure reason: an Atari XEGS cartridge file is cut short. Room: a paragraph.
a8-error-cart-truncated = Este arquivo está incompleto. Consiga uma cópia completa do jogo.

# Context: Launch-failure reason: the file header names a cartridge type that is not supported; $number is that type. Room: a paragraph.
a8-error-cart-unsupported = Este arquivo é de um cartucho tipo { $number }, que não é compatível.

# Context: Launch-failure reason: the cartridge type saved for this game does not fit its file. "Cartridge type" and "Auto" are settings labels. Room: a paragraph.
a8-error-cart-wrong-choice = O tipo de cartucho escolhido para este jogo não serve para o arquivo. Nas configurações do jogo, coloque Tipo de cartucho em Automático.

# Context: Launch-failure reason: the file size matches no Atari XEGS cartridge; $bytes is the size. Room: a paragraph.
a8-error-cart-size = Este arquivo tem { $bytes } bytes, que não é o tamanho de um cartucho de Atari XEGS.

# Context: Launch-failure reason: the file fits several Atari XEGS cartridge types. Room: a paragraph.
a8-error-cart-ambiguous = Este arquivo serve em mais de um tipo de cartucho. Escolha o tipo nas configurações do jogo.

# Context: Console switch name: the momentary Start key of the Atari XEGS, as printed on the console. Room: ~12 characters.
a8-console-start = Start

# Context: Console switch name: the momentary Option key of the Atari XEGS, as printed on the console. Room: ~12 characters.
a8-console-option = Option

# Context: Tooltip of the Atari XEGS Reset button. Room: one line.
a8-console-reset-hint = Pressiona o botão Reset do console. A máquina não é desligada.

# Context: Checkbox and menu item: whether the XEGS keyboard is plugged into the console. Room: ~16 characters.
a8-console-keyboard = Teclado

# Context: Tooltip of the Keyboard checkbox of the Atari XEGS. Room: one line.
a8-console-keyboard-hint = Conecta o teclado do XEGS ao console ou desconecta.

# Context: Button and menu item that opens the on-screen keyboard. Room: ~24 characters.
a8-console-screen-keyboard = Teclado na tela

# Context: Title of the Atari XEGS on-screen keyboard window. Room: ~24 characters.
a8-keyboard-title = Teclado do XEGS

# Context: On-screen keyboard window, when the keyboard is unplugged from the console. Room: one line.
a8-keyboard-detached = O teclado não está conectado ao console.

# Context: On-screen keyboard window button that plugs the keyboard in. Room: ~16 characters.
a8-keyboard-attach = Conectar

# Context: Help line under the on-screen keyboard. Shift and Control are key names, not translated. Room: two lines.
a8-keyboard-hint = Shift e Control ficam ativos para a próxima tecla. Com um controle, mova com o direcional, aperte com o botão de confirmar e feche com o botão de voltar.

# Context: Atari XEGS General tab: the television standard of the console. Room: ~24 characters.
option-a8-video = Padrão de TV
    .help = Os consoles NTSC eram vendidos nas Américas, os PAL na Europa.

# Context: Television standard choice. Room: ~8 characters.
option-a8-video-ntsc = NTSC

# Context: Television standard choice. Room: ~8 characters.
option-a8-video-pal = PAL

# Context: Atari XEGS General tab: run-ahead, an input lag reduction. Room: ~24 characters.
option-a8-run-ahead = Run-ahead
    .help = Mostra os quadros antes para esconder o atraso dos controles.

# Context: Run-ahead choice. Room: ~16 characters.
option-a8-run-ahead-0 = Desligado

# Context: Run-ahead choice. Room: ~16 characters.
option-a8-run-ahead-1 = Um quadro

# Context: Run-ahead choice. Room: ~16 characters.
option-a8-run-ahead-2 = Dois quadros

# Context: Atari XEGS Controls tab: the device plugged into port 1. Room: ~24 characters.
option-a8-port1 = Porta 1
    .help = O que está conectado a esta porta do console.

# Context: Choice of the Atari XEGS port 1 option. Room: ~28 characters.
option-a8-port1-joystick = Joystick

# Context: Choice of the Atari XEGS port 1 option. Room: ~28 characters.
option-a8-port1-paddles = Paddles Atari

# Context: Choice of the Atari XEGS port 1 option. Room: ~28 characters.
option-a8-port1-lightgun = Pistola de luz XG-1

# Context: Choice of the Atari XEGS port 1 option. Room: ~28 characters.
option-a8-port1-empty = Nada

# Context: Atari XEGS Controls tab: the device plugged into port 2. Room: ~24 characters.
option-a8-port2 = Porta 2
    .help = O que está conectado a esta porta do console.

# Context: Choice of the Atari XEGS port 2 option. Room: ~28 characters.
option-a8-port2-joystick = Joystick

# Context: Choice of the Atari XEGS port 2 option. Room: ~28 characters.
option-a8-port2-paddles = Paddles Atari

# Context: Choice of the Atari XEGS port 2 option. Room: ~28 characters.
option-a8-port2-lightgun = Pistola de luz XG-1

# Context: Choice of the Atari XEGS port 2 option. Room: ~28 characters.
option-a8-port2-empty = Nada

# Context: Atari XEGS Controls tab: whether the keyboard peripheral is plugged in. Room: ~24 characters.
option-a8-keyboard = Teclado
    .help = O teclado do XEGS se conecta ao console. Automático o conecta para o BASIC.

# Context: Keyboard choice. Room: ~16 characters.
option-a8-keyboard-auto = Automático

# Context: Keyboard choice: plugged in. Room: ~16 characters.
option-a8-keyboard-attached = Conectado

# Context: Keyboard choice: unplugged. Room: ~16 characters.
option-a8-keyboard-detached = Removido

# Context: Atari XEGS Video tab: the borders around the picture. Room: ~24 characters.
option-a8-crop = Bordas
    .help = Ocultas mostra a área visível na TV. Visíveis inclui as bordas visíveis da área de overscan.

# Context: Border choice. Room: ~16 characters.
option-a8-crop-active = Ocultas

# Context: Border choice. Room: ~16 characters.
option-a8-crop-full = Visíveis

# Context: Atari XEGS Video tab: the shape of the picture. Room: ~24 characters.
option-a8-aspect = Proporção
    .help = O formato da imagem.

# Context: Aspect choice: as on a television. Room: ~24 characters.
option-a8-aspect-television = TV

# Context: Aspect choice. Room: ~24 characters.
option-a8-aspect-square = Pixels quadrados

# Context: BIOS settings row and launch-failure text: the Atari XEGS operating system ROM. Room: ~32 characters.
settings-bios-slot-a8-os-16k = Sistema operacional do Atari XEGS

# Context: BIOS settings row and launch-failure text: the BASIC ROM. Room: ~32 characters.
settings-bios-slot-a8-basic = Atari BASIC

# Context: BIOS settings row and launch-failure text: the ROM of the built-in game. Room: ~32 characters.
settings-bios-slot-a8-xegs-game = Jogo embutido do Atari XEGS

# Context: BIOS settings row and launch-failure text: one ROM holding the operating system, BASIC and the game. Room: ~32 characters.
settings-bios-slot-a8-xegs-combined = Firmware combinado do Atari XEGS

# Context: BIOS settings, detail text of an Atari XEGS firmware row. Room: one or two lines.
settings-bios-detail-a8-os-16k = A ROM de 16 KB do sistema operacional. Desnecessária com a ROM combinada de 32 KB.

# Context: BIOS settings, detail text of an Atari XEGS firmware row. Room: one or two lines.
settings-bios-detail-a8-basic = A ROM de 8 KB do BASIC, necessária para iniciar o BASIC sem a ROM combinada.

# Context: BIOS settings, detail text of an Atari XEGS firmware row. Room: one or two lines.
settings-bios-detail-a8-xegs-game = A ROM de 8 KB do jogo, necessária para iniciar o jogo embutido sem a ROM combinada.

# Context: BIOS settings, detail text of an Atari XEGS firmware row. Room: one or two lines.
settings-bios-detail-a8-xegs-combined = Uma ROM de 32 KB com o sistema operacional, o BASIC e o jogo embutido.

# Context: Guest faults button to start tracking. Room: ~24 characters.
debug-a8-fault-start = Iniciar detectores

# Context: Guest faults button to stop tracking. Room: ~24 characters.
debug-a8-fault-stop = Parar detectores

# Context: Guest faults button to clear findings. Room: ~24 characters.
debug-a8-fault-clear = Limpar resultados

# Context: Guest faults hint displayed while tracking is off. Room: two lines.
debug-a8-fault-hint = Inicie os detectores e execute ou avance passo a passo para encontrar falhas.

# Context: Guest faults status displayed while tracking is on. Room: two lines.
debug-a8-fault-coverage = Cada regra mantém um resultado e conta as repetições. Parar os detectores descarta os resultados.

# Context: Instruction address in hexadecimal. SALLY is the CPU name. Room: ~32 characters.
debug-a8-fault-pc = Instrução da SALLY { $pc }

# Context: Number of times the rule fired. Room: ~32 characters.
debug-a8-fault-count = Ocorrências: { $count }

# Context: Question at the end of the copied prompt. Room: a paragraph.
debug-a8-fault-prompt = Me ajude a encontrar a causa deste resultado no Atari XEGS e sugira uma mudança, se for preciso.

# Context: Title for a write ignored by firmware ROM. Room: ~48 characters.
debug-a8-fault-rom = Escrita ignorada pela ROM do firmware

# Context: Description of an ignored ROM write. $value and $address are hexadecimal.
debug-a8-fault-rom-text = A SALLY escreveu { $value } em { $address } enquanto a ROM do firmware cobria a RAM nesse endereço. A escrita deixou a RAM intacta.

# Context: Title for a write to cartridge control while the slot is empty. Room: ~48 characters.
debug-a8-fault-empty-cart = Escrita em um slot de cartucho vazio

# Context: Description of a write to an empty cartridge slot. $value and $address are hexadecimal.
debug-a8-fault-empty-cart-text = A SALLY escreveu { $value } no endereço de controle do cartucho { $address } sem um cartucho inserido.

# Context: Title for a CPU halted on JAM. Room: ~48 characters.
debug-a8-fault-jam = A CPU parou em um opcode JAM

# Context: Description of SALLY halting. $value and $address are hexadecimal.
debug-a8-fault-jam-text = A SALLY leu o opcode { $value } em { $address } e parou até o próximo reset.
