# SPDX-License-Identifier: MPL-2.0
### Spanish (es) translation of locales/en-US/intv.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: BIOS page and launch-failure text: name of the system ROM (called the Executive) of the first Intellivision. Room: ~40 characters.
settings-bios-slot-intv-exec = ROM Executive de Intellivision
# Context: BIOS page and launch-failure text: name of the system ROM of the Intellivision that Sears sold. Room: ~40 characters.
settings-bios-slot-intv-exec-sears = ROM Executive del modelo de Sears
# Context: BIOS page and launch-failure text: name of the system ROM of the Intellivision II. Room: ~40 characters.
settings-bios-slot-intv-exec-2 = ROM Executive de Intellivision II
# Context: BIOS page and launch-failure text: name of the ROM that holds the Intellivision's letters and shapes. Room: ~40 characters.
settings-bios-slot-intv-grom = ROM de gráficos de Intellivision
# Context: BIOS page and launch error, resident speech ROM of the optional Intellivoice. Room for about 40 characters.
settings-bios-slot-intv-speech = ROM de voz de Intellivoice
# Context: BIOS page, description of the speech image. Room for one line.
settings-bios-detail-intv-speech = La ROM de 2048 bytes del procesador de voz SP0256-012.
# Context: One firmware image in error-intv-firmware-missing and error-intv-firmware-unusable; $slot is the slot's name, $size is a plain number, $sha1 is 40 characters. Room: a line.
error-intv-firmware-image = { $slot }, { $size } bytes, SHA-1 { $sha1 }
# Context: Launch-failure reason: one or both of the ROM images of the chosen Intellivision model were not found; $images lists them, each as error-intv-firmware-image. Room: a paragraph.
error-intv-firmware-missing = Los juegos de Intellivision necesitan las imágenes de ROM de la consola. No encontradas: { $images }. Añádelas en Ajustes → BIOS.
# Context: Launch-failure reason: the file chosen for an Intellivision ROM slot cannot be used; $image is error-intv-firmware-image and $detail a technical sentence. Room: a paragraph.
error-intv-firmware-unusable = El archivo elegido para esta imagen de ROM de Intellivision no se puede usar: { $image }. Elige el correcto en Ajustes → BIOS. { $detail }
# Context: Launch-failure reason: the file is empty, too large or an odd number of bytes; $size is the size in bytes as plain digits. Room: a paragraph.
error-intv-cart-size = Este archivo tiene { $size } bytes, que no es el tamaño de un cartucho de Intellivision.
# Context: Launch-failure reason: a cartridge file in the Intellicart container (.rom, or .bin) ends too early or fails its checksum. Room: a paragraph.
error-intv-cart-damaged = Este archivo de cartucho está dañado o incompleto.
# Context: Launch-failure reason: the .cfg text file next to the cartridge file, which says where its parts go in memory, has a mistake or asks for something unsupported. Room: a paragraph.
error-intv-cart-description = El archivo .cfg que acompaña a este cartucho no se puede usar. Corrígelo o muévelo a otro lugar para iniciar el juego sin él.
# Context: Launch-failure reason: the memory layout of the cartridge asks for more than the file has or uses addresses of the console. Room: a paragraph.
error-intv-cart-map = El mapa de memoria de este cartucho no encaja con su archivo o con la consola.
# Context: Launch-failure reason: the cartridge is made for JLP, a modern cartridge board with extra memory. JLP is its name. Room: a paragraph.
# Context: Intellivision setting: which console runs the game. The Executive ROM is the console's system ROM. Room: ~28 characters.
option-intv-model = Consola
    .help = La consola que ejecuta el juego. Cada una necesita su propia ROM Executive. Cambia la próxima vez que se inicie el juego.
# Context: Intellivision console choice: the first model. Its name. Room: ~28 characters.
option-intv-model-intellivision = Intellivision
# Context: Intellivision console choice: the model that Sears sold. Its name. Room: ~28 characters.
option-intv-model-sears = Sears Super Video Arcade
# Context: Intellivision console choice: the smaller, later model. Its name. Room: ~28 characters.
option-intv-model-intellivision-2 = Intellivision II
# Context: Console setting for the optional speech module. Intellivoice is the product name.
option-intv-voice = Intellivoice
    .help = Conecta el módulo de voz. Añade su ROM de voz en Ajustes → BIOS.
# Context: Board status when the speech module is attached.
intv-voice-connected = Intellivoice conectado.
# Context: Board status when the cartridge supports speech but the module is unplugged.
intv-voice-disconnected = Este cartucho usa voz. Activa Intellivoice en los ajustes de la consola para escucharla.
# Context: Intellivision setting: which boot firmware starts the console, the original ROMs or the free replacement that comes with TopEmu. Hardcore, Ranked and Verify are mode names. Room: ~28 characters.
option-intv-firmware = Firmware de arranque
    .help = Los juegos homebrew que no usan las ROM originales pueden arrancar con el firmware de arranque abierto de TopEmu. De forma predeterminada solo se usa cuando faltan. Los juegos de la época las necesitan. Con el firmware abierto, Hardcore, Ranked y Verify no están disponibles. Cambia la próxima vez que se inicie el juego.
# Context: Intellivision boot firmware choice, the default: the original ROMs, and the open firmware only if they are missing and the game can run without them. Room: ~28 characters.
option-intv-firmware-auto = ROM originales, si están
# Context: Intellivision boot firmware choice: use the open firmware even if the original ROMs are there. Room: ~28 characters.
option-intv-firmware-open = Siempre abierto
# Context: Board status when the console runs on the open boot firmware that comes with TopEmu. Room: a line or two.
intv-open-firmware = Funciona con el firmware de arranque abierto de TopEmu en lugar de las ROM originales. Hardcore, Ranked y Verify no están disponibles.
# Context: Controls page: horizontal axis of the Intellivision hand controller's 16-direction disc. Room: ~28 characters.
control-intv-hand-disc-x = Disco, izquierda y derecha
# Context: Controls page: vertical axis of the Intellivision hand controller's 16-direction disc. Room: ~28 characters.
control-intv-hand-disc-y = Disco, arriba y abajo
# Context: Intellivision status chip. $keys names bound keys and $panel the keypad panel. Some games also start with the controller disc. Room: ~55 characters.
shell-chip-start-keys-intv-hand = Inicia con { $keys } o con el disco · { $panel }
# Context: Controls page: the two upper side action buttons on the Intellivision hand controller (wired as one contact). Room: ~28 characters.
control-intv-hand-top = Botones superiores
# Context: Controls page: the lower left side action button on the Intellivision hand controller. Room: ~28 characters.
control-intv-hand-bottom-left = Botón inferior izquierdo
# Context: Controls page: the lower right side action button on the Intellivision hand controller. Room: ~28 characters.
control-intv-hand-bottom-right = Botón inferior derecho

## The debugger.

# Context: Intellivision debugger, video chip pages, shown when there is no data yet. Room: a line.
debug-intv-none = El chip de vídeo no está disponible en este punto.
# Context: Intellivision debugger, tab with the picture made of cards behind the objects; also the name of that picture in a list of what an object touched. Room: ~16 characters.
debug-intv-background = Fondo
# Context: Intellivision debugger, tab with every card. A card is a picture of 8 by 8 pixels, the console's word for a tile. Room: ~16 characters.
debug-intv-cards = Tarjetas
# Context: Intellivision debugger, tab with the eight moving objects (sprites). Room: ~16 characters.
debug-intv-objects = Objetos
# Context: Intellivision debugger, tab that shows how far the video chip is in the present frame. Room: ~16 characters.
debug-intv-frame = Tiempos del cuadro
# Context: Intellivision debugger, video chip pages, value of a state. Room: ~8 characters.
debug-intv-yes = Sí
# Context: Intellivision debugger, video chip pages, value of a state. Room: ~8 characters.
debug-intv-no = No
# Context: Intellivision debugger, background page: the mode in which the background colours come from a stack of four colours. Room: a line.
debug-intv-colour-stack = Modo de pila de colores
# Context: Intellivision debugger, background page: the mode in which each card has its own foreground and background colour. Room: a line.
debug-intv-two-colours = Modo de primer plano y fondo
# Context: Intellivision debugger, background page, name before the four colours of the stack. Room: ~16 characters.
debug-intv-stack = Pila de colores
# Context: Intellivision debugger, name before the border's colour; also the border in a list of what an object touched. Room: ~16 characters.
debug-intv-border = Borde
# Context: Intellivision debugger, background page: how many pixels the picture moves, and whether the border hides the first column and row of cards. $column and $row are Yes or No. Room: a line.
debug-intv-scroll = Movida a la derecha: { $right } · Movida hacia abajo: { $down } · Primera columna oculta: { $column } · Primera fila oculta: { $row }
# Context: Intellivision debugger, background and card pages: hint under the picture. Room: a line.
debug-intv-point = Apunta a una tarjeta para ver los detalles.
# Context: Intellivision debugger, background page, the place under the pointer: its column and row, the address of its word and the word, both hexadecimal. Room: a line.
debug-intv-cell = Columna { $column }, fila { $row } · Dirección { $address } · Palabra { $word }
# Context: Intellivision debugger, background page, the card under the pointer with the numbers of its two colours. Room: a line.
debug-intv-cell-card = Tarjeta { $card } · Color de primer plano { $foreground } · Color de fondo { $background }
# Context: Intellivision debugger, background page, note on the card under the pointer: from here on the next colour of the stack is the background colour. Room: a line.
debug-intv-cell-advances = La pila de colores pasa aquí al color siguiente.
# Context: Intellivision debugger, background page, a place with four coloured squares instead of a card; $colours are four colour numbers. Room: a line.
debug-intv-cell-squares = Cuadrados con los colores { $colours } · Color de fondo { $background }
# Context: Intellivision debugger, card page, heading over the cards of the graphics ROM. Room: ~24 characters.
debug-intv-graphics-rom = ROM gráfica
# Context: Intellivision debugger, card page, heading over the cards of the graphics RAM. Room: ~24 characters.
debug-intv-graphics-ram = RAM gráfica
# Context: Intellivision debugger, card page, the card under the pointer and its hexadecimal address. Room: a line.
debug-intv-card = Tarjeta { $card } · Dirección { $address }
# Context: Intellivision debugger, object page, one of the eight objects in a list of what an object touched. Room: ~12 characters.
debug-intv-object = Objeto { $number }
# Context: Intellivision debugger, object page, number of the object's card and of its colour. Room: ~24 characters.
debug-intv-object-card = Tarjeta { $card } · Color { $colour }
# Context: Intellivision debugger, object page, what the object has touched since the program cleared the list. Room: a line.
debug-intv-touched = Ha tocado: { $objects }
# Context: Intellivision debugger, object page, note on an object that is switched off. Room: ~24 characters.
debug-intv-object-off = Apagado
# Context: Intellivision debugger, object page, note on an object that is on but not drawn. Room: ~24 characters.
debug-intv-object-hidden = No se dibuja
# Context: Intellivision debugger, object page, note on an object that takes no part in collisions. Room: ~24 characters.
debug-intv-object-passes = Sin colisiones
# Context: Intellivision debugger, object page, note on an object that the background covers. Room: ~24 characters.
debug-intv-object-behind = Detrás del fondo
# Context: Intellivision debugger, object page, note on an object drawn with left and right swapped. Room: ~24 characters.
debug-intv-mirror-x = Reflejado en horizontal
# Context: Intellivision debugger, object page, note on an object drawn upside down. Room: ~24 characters.
debug-intv-mirror-y = Reflejado en vertical
# Context: Intellivision debugger, frame page: machine cycles and scan lines since the video chip asked for its interrupt. Room: a line.
debug-intv-position = Ciclo { $cycle } de { $cycles } · Línea { $line } tras la petición de interrupción
# Context: Intellivision debugger, frame page: what the processor can use now; $parts is a dash or a list of debug-intv-registers and debug-intv-graphics. Room: a line.
debug-intv-reach = El procesador puede acceder a: { $parts }
# Context: Intellivision debugger, frame page: the registers of the video chip, in a list and in the legend of the frame bar. Room: ~24 characters.
debug-intv-registers = Registros
# Context: Intellivision debugger, frame page: the graphics ROM and RAM, in a list and in the legend of the frame bar. Room: ~24 characters.
debug-intv-graphics = Memoria gráfica
# Context: Intellivision debugger, frame page, legend of the frame bar: the times when the video chip stops the processor to read a row of cards. Room: ~32 characters.
debug-intv-row-requests = Peticiones de bus de las filas
# Context: Intellivision debugger, frame page: whether the program asked for a picture, whether the frame has one, and whether the interrupt request is on. Each value is Yes or No. Room: a line.
debug-intv-picture = Imagen pedida: { $requested } · Imagen mostrada: { $picture } · Petición de interrupción: { $interrupt }
# Context: Intellivision debugger, frame page: the video chip is not asking for the bus now. Room: a line.
debug-intv-bus-none = Sin petición de bus
# Context: Intellivision debugger, frame page: the video chip asks the processor for the bus; $cycles is what is left of the request and $granted is Yes or No. Room: a line.
debug-intv-bus = Petición de bus, ciclos restantes: { $cycles } · Concedida a tiempo: { $granted }
# Context: Intellivision debugger, frame page: the row of cards drawn last, the row of the background table that is read next and the present entry of the colour stack, all counted from 0. Room: a line.
debug-intv-rows = Última fila dibujada: { $row } · Siguiente fila de la tabla: { $table } · Posición en la pila de colores: { $entry }
# Context: Intellivision debugger, frame page: how many rows of cards the picture moved down in this frame because the processor gave the bus too late. Room: a line.
debug-intv-late = Filas que bajó la imagen porque el bus llegó tarde: { $rows }
# Context: Intellivision debugger, frame page, heading over the background words of the row of cards drawn last. Room: ~32 characters.
debug-intv-words = Palabras de la última fila
# Context: Intellivision debugger, tab with the AY-3-8914 sound chip. Room: ~16 characters.
debug-intv-sound = Sonido
# Context: Intellivision debugger, sound page, shown when there is no data yet. Room: a line.
debug-intv-sound-none = El chip de sonido no está disponible en este punto.
# Context: Intellivision debugger, sound page, heading for the main console sound chip. Room: ~28 characters.
debug-intv-sound-main = AY-3-8914 de la consola
# Context: Intellivision debugger, sound page, input clock in Hz and combined channel sum. Room: a line.
debug-intv-sound-clock = Reloj: { $clock } Hz · Suma de mezcla: { $mix }
# Context: Intellivision debugger, sound page, table column header for channels A, B, C. Room: ~12 characters.
debug-intv-sound-channel = Canal
# Context: Intellivision debugger, sound page, table column header for raw and effective tone period. Room: ~16 characters.
debug-intv-sound-period = Periodo
# Context: Intellivision debugger, sound page, table column header for frequency and note name. Room: ~16 characters.
debug-intv-sound-pitch = Tono
# Context: Intellivision debugger, sound page, table column header for tone and noise mixer gates. Room: ~16 characters.
debug-intv-sound-gates = Puertas
# Context: Intellivision debugger, sound page, table column header for volume or envelope mode. Room: ~16 characters.
debug-intv-sound-level = Nivel
# Context: Intellivision debugger, sound page, table column header for current DAC output. Room: ~12 characters.
debug-intv-sound-output = Salida
# Context: Intellivision debugger, sound page, tone mixer gate enabled with square wave high. Room: ~12 characters.
debug-intv-sound-tone-high = Tono (alto)
# Context: Intellivision debugger, sound page, tone mixer gate enabled with square wave low. Room: ~12 characters.
debug-intv-sound-tone-low = Tono (bajo)
# Context: Intellivision debugger, sound page, noise mixer gate enabled. Room: ~12 characters.
debug-intv-sound-noise-gate = Ruido
# Context: Intellivision debugger, sound page, channel using a fixed volume level (0 to 15) and its raw hex register. Room: ~20 characters.
debug-intv-sound-level-fixed = Fijo { $level } ({ $raw })
# Context: Intellivision debugger, sound page, channel driven by the envelope at full scale and its raw hex register. Room: ~20 characters.
debug-intv-sound-level-env = Env ({ $raw })
# Context: Intellivision debugger, sound page, channel driven by an attenuated envelope (divided by 2 or 4) and its raw hex register. Room: ~20 characters.
debug-intv-sound-level-env-shift = Env ÷{ $divisor } ({ $raw })
# Context: Intellivision debugger, sound page, section heading for the noise generator. Room: ~20 characters.
debug-intv-sound-noise = Generador de ruido
# Context: Intellivision debugger, sound page, noise generator raw period, effective period and LFSR hex value. Room: a line.
debug-intv-sound-noise-state = Periodo: { $raw } (efectivo { $period }) · LFSR: { $lfsr }
# Context: Intellivision debugger, sound page, section heading for the envelope generator. Room: ~20 characters.
debug-intv-sound-envelope = Generador de envolvente
# Context: Intellivision debugger, sound page, envelope period, shape flags, current level and state. Room: a line.
debug-intv-sound-envelope-state = Periodo: { $period } · Forma: { $shape } · Nivel: { $level } · { $state }
# Context: Intellivision debugger, sound page, envelope generator is ascending. Room: ~12 characters.
debug-intv-sound-env-rising = Subiendo
# Context: Intellivision debugger, sound page, envelope generator is descending. Room: ~12 characters.
debug-intv-sound-env-falling = Bajando
# Context: Intellivision debugger, sound page, envelope generator is held. Room: ~12 characters.
debug-intv-sound-env-held = Mantenido
# Context: Intellivision debugger, sound page, section heading for the two controller I/O ports. Room: ~20 characters.
debug-intv-sound-ports = Puertos de E/S
# Context: Intellivision debugger, sound page, I/O port configured as input. Room: ~10 characters.
debug-intv-sound-port-in = Entrada
# Context: Intellivision debugger, sound page, I/O port configured as output. Room: ~10 characters.
debug-intv-sound-port-out = Salida
# Context: Intellivision debugger, sound page, one I/O port line with port letter, bus address, direction and hex byte. Room: a line.
debug-intv-sound-port-row = Puerto { $port } ({ $address }): { $direction } · { $value }
# Context: Intellivision debugger, sound page, section heading for raw registers in machine bus address order. Room: ~32 characters.
debug-intv-sound-registers = Registros (orden del bus)
