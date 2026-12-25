# Context: Name returned for an explicitly opened headless or MCP session.
a8-system-name = Atari XEGS

# Context: Additional guidance for a missing or invalid stock firmware image in a headless launch.
a8-firmware-help = { $detail } Proporciona un firmware reconocido de Atari XEGS con bios o bios_dir.

# Context: Additional guidance when the cartridge resolver cannot choose a cartridge scheme.
a8-cartridge-help = { $detail } Proporciona un cartucho de Atari XEGS e indica cart_type si la detección es ambigua.

# Context: Refusal when cartridge identification names another Atari console.
a8-cartridge-family = Este cartucho pertenece a otro sistema. Proporciona un cartucho de Atari XEGS.

# Context: Refusal when the selected device is unavailable on an Atari XEGS controller port.
a8-invalid-port = El puerto { $port } de Atari XEGS no admite { $device }. Elige empty, joystick o paddles.

# Context: Usage of the headless Atari XEGS command in command-line help.
a8-headless-usage = topemu --headless --a8 CARTUCHO|- FOTOGRAMAS [opciones XEGS de top-run --help]

# Context: An MCP request supplied XEGS options with a different system selected.
a8-mcp-options = Indica system a8 para usar las opciones de Atari XEGS.

# Context: An MCP request supplied a cartridge inside the XEGS options object.
a8-mcp-cartridge = Proporciona el cartucho de Atari XEGS en path.

# Context: An MCP request supplied both the general bios argument and an XEGS firmware option.
a8-mcp-firmware = Proporciona el firmware de Atari XEGS en bios o en las opciones de a8.

# Context: Name of the Atari XEGS debugger tab with the PIA ports and the memory map. Room: ~16 characters.
debug-a8-system = PIA y mapa

# Context: Atari XEGS PIA and memory map tab, when the machine cannot be read now.
debug-a8-unavailable = La PIA y el mapa de memoria no están disponibles en este punto.

# Context: Atari XEGS PIA table, column heading: port name. Room: ~10 characters.
debug-a8-port = Puerto

# Context: Atari XEGS PIA table, column heading: the value a CPU read returns. Room: ~10 characters.
debug-a8-read = Lectura

# Context: Atari XEGS PIA table, column heading: output latch. Room: ~10 characters.
debug-a8-latch = Latch

# Context: Atari XEGS PIA table, column heading: data direction register. Room: ~10 characters.
debug-a8-direction = Dirección

# Context: Atari XEGS PIA table, column heading: control register. Room: ~10 characters.
debug-a8-control = Control

# Context: Atari XEGS PIA tab. The value of PORTB that the memory mapper senses. $value is a hexadecimal byte.
debug-a8-mapping = PORTB en el mapeador de memoria: { $value }

# Context: Atari XEGS PIA tab, when last-writer tracking is off.
debug-a8-writer-off = Activa el seguimiento del último escritor para ver qué escribió PORTB.

# Context: Atari XEGS PIA tab, when no write to PORTB happened since last-writer tracking started.
debug-a8-writer-before = No se ha escrito en PORTB desde que empezó el seguimiento.

# Context: Atari XEGS PIA tab. The instruction that last wrote PORTB. $pc is its address, $value the byte and $tick the machine time.
debug-a8-writer-pc = Última escritura en PORTB en { $pc }: { $value }, tick { $tick }

# Context: Atari XEGS PIA tab. The last write to PORTB, when its instruction is unknown. $value is the byte and $tick the machine time.
debug-a8-writer-other = Última escritura en PORTB: { $value }, tick { $tick }

# Context: Atari XEGS PIA tab, heading of the memory map table.
debug-a8-map = Mapa de memoria

# Context: Atari XEGS memory map. SALLY is the CPU and ANTIC the display chip.
debug-a8-map-note = SALLY y ANTIC comparten este mapa.

# Context: Atari XEGS memory map entry: operating system ROM. Room: ~24 characters.
debug-a8-os = ROM del SO

# Context: Atari XEGS memory map entry: the self-test part of the OS ROM. Room: ~24 characters.
debug-a8-self-test = ROM de autotest

# Context: Atari XEGS memory map entry: built-in BASIC ROM. Room: ~24 characters.
debug-a8-basic = ROM de BASIC

# Context: Atari XEGS memory map entry: ROM of the built-in game. Room: ~24 characters.
debug-a8-game = ROM del juego integrado

# Context: Atari XEGS memory map entry: cartridge ROM. Room: ~24 characters.
debug-a8-cartridge = ROM del cartucho

# Context: Atari XEGS memory map entry: cartridge ROM. $bank is the selected bank number. Room: ~24 characters.
debug-a8-cartridge-bank = ROM del cartucho, banco { $bank }

# Context: Atari XEGS memory map entry: addresses that switch the cartridge bank. Room: ~24 characters.
debug-a8-cartridge-control = Control del cartucho

# Context: Atari XEGS memory map entry: addresses left for expansion devices. Room: ~24 characters.
debug-a8-expansion = Expansión

# Context: Atari XEGS cartridge type with no known board name; $number is its catalogue number. Room: ~40 characters.
a8-type-other = Cartucho de tipo { $number }

# Context: Atari XEGS cartridge type: $board is a board maker or family name, not translated; $size is in KB. Room: ~40 characters.
a8-type-named = Cartucho { $board }, { $size } KB

# Context: Atari XEGS cartridge type: a plain cartridge without bank switching; $size is in KB. Room: ~40 characters.
a8-type-standard = Estándar, { $size } KB

# Context: Atari XEGS cartridge type: a plain cartridge seen in the lower half of the cartridge area; $size is in KB. Room: ~40 characters.
a8-type-low = Banco inferior, { $size } KB

# Context: Atari XEGS cartridge type: a bank-switched XEGS board (XEGS is a name, not translated); $size is in KB. Room: ~40 characters.
a8-type-banked = XEGS con bancos, { $size } KB

# Context: Atari XEGS cartridge type: the other wiring of a bank-switched XEGS board; $size is in KB. Room: ~40 characters.
a8-type-banked-alternate = XEGS con bancos, variante, { $size } KB

# Context: Atari XEGS cartridge type: a bank-switched XEGS board that the program can turn off; $size is in KB. Room: ~40 characters.
a8-type-banked-switchable = XEGS con bancos, desconectable, { $size } KB

# Context: Atari XEGS cartridge type: a file holding the chip contents in the order the chip stores them; $board is a board name, $size is in KB. Room: ~40 characters.
a8-type-raw = Cartucho { $board }, orden original del chip, { $size } KB

# Context: Window and library title of a console started without a cartridge, running its built-in game.
a8-start-game-name = Atari XEGS (juego integrado)

# Context: Window and library title of a console started without a cartridge, running its built-in BASIC (a name, not translated).
a8-start-basic-name = Atari XEGS (BASIC)

# Context: Entry of the "Start console without a game" menu: the Atari XEGS with its built-in game. Room: ~40 characters.
a8-menu-start-game = Atari XEGS (juego integrado)

# Context: Entry of the "Start console without a game" menu: the Atari XEGS in its built-in BASIC. Room: ~40 characters.
a8-menu-start-basic = Atari XEGS (BASIC)

# Context: Title of the Atari XEGS cartridge type dialog; $title is the game file name. Room: one or two lines.
a8-type-title = Elige el tipo de cartucho de { $title }

# Context: Body of the Atari XEGS cartridge type dialog. Room: three lines.
a8-type-body = Este archivo encaja en más de un tipo de cartucho. Si el juego no arranca o se ve mal, cambia el tipo en sus ajustes.

# Context: Launch-failure reason: no Atari XEGS operating system ROM was found. "Settings → BIOS" is the screen. Room: a paragraph.
a8-error-firmware-os = No se ha encontrado el firmware de Atari XEGS. Añade la ROM combinada de 32 KB, o la ROM del sistema operativo de 16 KB, en Ajustes → BIOS.

# Context: Launch-failure reason: BASIC (a name, not translated) was asked for and its ROM was not found. Room: a paragraph.
a8-error-firmware-basic = No se ha encontrado Atari BASIC. Añade la ROM de BASIC de 8 KB, o la ROM combinada de 32 KB, en Ajustes → BIOS.

# Context: Launch-failure reason: the built-in game was asked for and its ROM was not found. Room: a paragraph.
a8-error-firmware-game = No se ha encontrado el juego integrado. Añade la ROM del juego de 8 KB, o la ROM combinada de 32 KB, en Ajustes → BIOS.

# Context: Launch-failure reason: a firmware file exists but cannot be used; $slot names it and $detail is the cause. Room: a paragraph.
a8-error-firmware-unusable = { -product-name } no ha podido usar { $slot }. Revisa el archivo en Ajustes → BIOS. { $detail }

# Context: Launch-failure reason: an Atari XEGS cartridge file is cut short. Room: a paragraph.
a8-error-cart-truncated = Este archivo está incompleto. Consigue una copia completa del juego.

# Context: Launch-failure reason: the file header names a cartridge type that is not supported; $number is that type. Room: a paragraph.
a8-error-cart-unsupported = Este archivo es de un cartucho de tipo { $number }, que no es compatible.

# Context: Launch-failure reason: the cartridge type saved for this game does not fit its file. "Cartridge type" and "Auto" are settings labels. Room: a paragraph.
a8-error-cart-wrong-choice = El tipo de cartucho elegido para este juego no encaja con el archivo. En los ajustes del juego, pon Tipo de cartucho en Auto.

# Context: Launch-failure reason: the file size matches no Atari XEGS cartridge; $bytes is the size. Room: a paragraph.
a8-error-cart-size = Este archivo ocupa { $bytes } bytes, que no es el tamaño de un cartucho de Atari XEGS.

# Context: Launch-failure reason: the file fits several Atari XEGS cartridge types. Room: a paragraph.
a8-error-cart-ambiguous = Este archivo encaja en más de un tipo de cartucho. Elige el tipo en los ajustes del juego.

# Context: Console switch name: the momentary Start key of the Atari XEGS, as printed on the console. Room: ~12 characters.
a8-console-start = Start

# Context: Console switch name: the momentary Option key of the Atari XEGS, as printed on the console. Room: ~12 characters.
a8-console-option = Option

# Context: Tooltip of the Atari XEGS Reset button. Room: one line.
a8-console-reset-hint = Pulsa el botón Reset de la consola. La máquina no se apaga.

# Context: Checkbox and menu item: whether the XEGS keyboard is plugged into the console. Room: ~16 characters.
a8-console-keyboard = Teclado

# Context: Tooltip of the Keyboard checkbox of the Atari XEGS. Room: one line.
a8-console-keyboard-hint = Conecta o desconecta el teclado de XEGS.

# Context: Button and menu item that opens the on-screen keyboard. Room: ~24 characters.
a8-console-screen-keyboard = Teclado en pantalla

# Context: Title of the Atari XEGS on-screen keyboard window. Room: ~24 characters.
a8-keyboard-title = Teclado XEGS

# Context: On-screen keyboard window, when the keyboard is unplugged from the console. Room: one line.
a8-keyboard-detached = El teclado no está conectado a la consola.

# Context: On-screen keyboard window button that plugs the keyboard in. Room: ~16 characters.
a8-keyboard-attach = Conectar

# Context: Help line under the on-screen keyboard. Shift and Control are key names, not translated. Room: two lines.
a8-keyboard-hint = Shift y Control quedan activos para la siguiente tecla. Con un mando, muévete con la cruceta, pulsa con el botón de confirmar y cierra con el botón de volver.

# Context: Atari XEGS General tab: the television standard of the console. Room: ~24 characters.
option-a8-video = Estándar de TV
    .help = Las consolas NTSC se vendieron en América, las PAL en Europa.

# Context: Television standard choice. Room: ~8 characters.
option-a8-video-ntsc = NTSC

# Context: Television standard choice. Room: ~8 characters.
option-a8-video-pal = PAL

# Context: Atari XEGS General tab: run-ahead, an input lag reduction. Room: ~24 characters.
option-a8-run-ahead = Run-ahead
    .help = Muestra antes los fotogramas para ocultar el retardo.

# Context: Run-ahead choice. Room: ~16 characters.
option-a8-run-ahead-0 = Desactivado

# Context: Run-ahead choice. Room: ~16 characters.
option-a8-run-ahead-1 = Un fotograma

# Context: Run-ahead choice. Room: ~16 characters.
option-a8-run-ahead-2 = Dos fotogramas

# Context: Atari XEGS Controls tab: the device plugged into port 1. Room: ~24 characters.
option-a8-port1 = Puerto 1
    .help = Lo que está conectado a este puerto de la consola.

# Context: Choice of the Atari XEGS port 1 option. Room: ~28 characters.
option-a8-port1-joystick = Joystick

# Context: Choice of the Atari XEGS port 1 option. Room: ~28 characters.
option-a8-port1-paddles = Paddles Atari

# Context: Choice of the Atari XEGS port 1 option. Room: ~28 characters.
option-a8-port1-lightgun = Pistola de luz XG-1

# Context: Choice of the Atari XEGS port 1 option. Room: ~28 characters.
option-a8-port1-empty = Nada

# Context: Atari XEGS Controls tab: the device plugged into port 2. Room: ~24 characters.
option-a8-port2 = Puerto 2
    .help = Lo que está conectado a este puerto de la consola.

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
    .help = El teclado de XEGS se conecta a la consola. Automático lo conecta para BASIC.

# Context: Keyboard choice. Room: ~16 characters.
option-a8-keyboard-auto = Automático

# Context: Keyboard choice: plugged in. Room: ~16 characters.
option-a8-keyboard-attached = Conectado

# Context: Keyboard choice: unplugged. Room: ~16 characters.
option-a8-keyboard-detached = Quitado

# Context: Atari XEGS Video tab: the borders around the picture. Room: ~24 characters.
option-a8-crop = Bordes
    .help = «Ocultos» muestra el área de TV. «Visibles» incluye los bordes de sobreexploración.

# Context: Border choice. Room: ~16 characters.
option-a8-crop-active = Ocultos

# Context: Border choice. Room: ~16 characters.
option-a8-crop-full = Visibles

# Context: Atari XEGS Video tab: the shape of the picture. Room: ~24 characters.
option-a8-aspect = Proporción
    .help = La forma de la imagen.

# Context: Aspect choice: as on a television. Room: ~24 characters.
option-a8-aspect-television = TV

# Context: Aspect choice. Room: ~24 characters.
option-a8-aspect-square = Píxeles cuadrados

# Context: BIOS settings row and launch-failure text: the Atari XEGS operating system ROM. Room: ~32 characters.
settings-bios-slot-a8-os-16k = Sistema operativo de Atari XEGS

# Context: BIOS settings row and launch-failure text: the BASIC ROM. Room: ~32 characters.
settings-bios-slot-a8-basic = Atari BASIC

# Context: BIOS settings row and launch-failure text: the ROM of the built-in game. Room: ~32 characters.
settings-bios-slot-a8-xegs-game = Juego integrado de Atari XEGS

# Context: BIOS settings row and launch-failure text: one ROM holding the operating system, BASIC and the game. Room: ~32 characters.
settings-bios-slot-a8-xegs-combined = Firmware combinado de Atari XEGS

# Context: BIOS settings, detail text of an Atari XEGS firmware row. Room: one or two lines.
settings-bios-detail-a8-os-16k = La ROM de 16 KB del sistema operativo. No hace falta con la ROM combinada de 32 KB.

# Context: BIOS settings, detail text of an Atari XEGS firmware row. Room: one or two lines.
settings-bios-detail-a8-basic = La ROM de 8 KB de BASIC, necesaria para iniciar BASIC sin la ROM combinada.

# Context: BIOS settings, detail text of an Atari XEGS firmware row. Room: one or two lines.
settings-bios-detail-a8-xegs-game = La ROM de 8 KB del juego, necesaria para iniciar el juego integrado sin la ROM combinada.

# Context: BIOS settings, detail text of an Atari XEGS firmware row. Room: one or two lines.
settings-bios-detail-a8-xegs-combined = Una ROM de 32 KB con el sistema operativo, BASIC y el juego integrado.

# Context: Guest faults button to start tracking. Room: ~24 characters.
debug-a8-fault-start = Activar detectores

# Context: Guest faults button to stop tracking. Room: ~24 characters.
debug-a8-fault-stop = Parar detectores

# Context: Guest faults button to clear findings. Room: ~24 characters.
debug-a8-fault-clear = Borrar resultados

# Context: Guest faults hint displayed while tracking is off. Room: two lines.
debug-a8-fault-hint = Activa los detectores y ejecuta o avanza paso a paso para encontrar fallos.

# Context: Guest faults status displayed while tracking is on. Room: two lines.
debug-a8-fault-coverage = Cada regla guarda un resultado y cuenta las repeticiones. Al parar se descartan los resultados.

# Context: Instruction address in hexadecimal. SALLY is the CPU name. Room: ~32 characters.
debug-a8-fault-pc = Instrucción de SALLY { $pc }

# Context: Number of times the rule fired. Room: ~32 characters.
debug-a8-fault-count = Repeticiones: { $count }

# Context: Question at the end of the copied prompt. Room: a paragraph.
debug-a8-fault-prompt = Ayúdame a encontrar la causa de este resultado en Atari XEGS y sugiere un cambio si hace falta.

# Context: Title for a write ignored by firmware ROM. Room: ~48 characters.
debug-a8-fault-rom = Escritura ignorada por la ROM interna

# Context: Description of an ignored ROM write. $value and $address are hexadecimal.
debug-a8-fault-rom-text = SALLY escribió { $value } en { $address } mientras la ROM del firmware cubría la RAM de esa dirección. La escritura no cambió la RAM.

# Context: Title for a write to cartridge control while the slot is empty. Room: ~48 characters.
debug-a8-fault-empty-cart = Escritura en una ranura de cartucho vacía

# Context: Description of a write to an empty cartridge slot. $value and $address are hexadecimal.
debug-a8-fault-empty-cart-text = SALLY escribió { $value } en la dirección de control de cartucho { $address } sin que hubiera un cartucho insertado.

# Context: Title for a CPU halted on JAM. Room: ~48 characters.
debug-a8-fault-jam = La CPU se detuvo en un opcode JAM

# Context: Description of SALLY halting. $value and $address are hexadecimal.
debug-a8-fault-jam-text = SALLY leyó el opcode { $value } en { $address } y se detuvo hasta el reinicio.
