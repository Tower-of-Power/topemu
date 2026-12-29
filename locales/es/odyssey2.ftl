# SPDX-License-Identifier: MPL-2.0
### Magnavox Odyssey² / Philips Videopac family.

## The family's settings.

# Context: Odyssey² General tab, which console to emulate. Room: ~24 characters.
option-odyssey2-model = Consola
    .help = La biblioteca da preferencia a los títulos de la región de la consola. La Odyssey de Brasil usa la frecuencia y el firmware de la Odyssey². La C52 tiene su propio firmware.
# Context: Odyssey² console choice: the North American console. A product name, never translated. Room: ~32 characters.
option-odyssey2-model-odyssey2 = Magnavox Odyssey² (NTSC)
# Context: Odyssey² console choice: the European console. A product name, never translated. Room: ~32 characters.
option-odyssey2-model-g7000 = Philips Videopac G7000 (PAL)
# Context: Odyssey² console choice: the French console. A product name, never translated. Room: ~32 characters.
option-odyssey2-model-c52 = Philips C52 (PAL)
# Context: Odyssey² console choice: the Brazilian console, sold as Philips Odyssey. Only the country is translated. Room: ~32 characters.
option-odyssey2-model-brazil = Philips Odyssey (PAL-M, Brasil)
# Context: Odyssey² General tab, switch: whether the speech module is plugged in. "The Voice" is a product name, never translated. Room: ~24 characters.
option-odyssey2-voice = The Voice
    .help = The Voice se conecta entre la consola y el cartucho. Selecciona las dos ROM del módulo en la página BIOS. Si el cartucho tiene su propia ROM de voz, adjúntala al juego.
# Context: Odyssey² Joystick group, switch. Room: ~24 characters.
option-odyssey2-swap-joysticks = Cruzar joysticks
    .help = Intercambia el joystick izquierdo y el derecho.

## Cartridge boards in the library and game settings.

# Context: Odyssey² cartridge board, followed by the dump size. Room: one line.
odyssey2-board-standard = Cartucho estándar
# Context: Odyssey² cartridge with 3 KiB program banks. Room: one line.
odyssey2-board-a10 = Cartucho con bancos de 3 KiB
# Context: Odyssey² cartridge also readable over the external data bus. Room: one line.
odyssey2-board-data = Cartucho con lectura de datos
# Context: Odyssey² cartridge with a bank select latch. Room: one line.
odyssey2-board-latched = Cartucho con registro de banco

## The family's console ROMs on the BIOS page.

# Context: BIOS page: name of the Odyssey² and Videopac G7000 firmware slot. Room: ~40 characters.
settings-bios-slot-odyssey2-firmware = Firmware de Odyssey² / Videopac G7000
# Context: BIOS page: name of the Philips C52 firmware slot. Room: ~40 characters.
settings-bios-slot-odyssey2-c52-firmware = Firmware de Videopac C52
# Context: BIOS page: name of the Philips Videopac+ G7400 firmware slot. Room: ~40 characters.
settings-bios-slot-odyssey2-g7400-firmware = Firmware de Videopac+ G7400
# Context: BIOS page: name of the Brandt Jopac JO7400 firmware slot. Room: ~40 characters.
settings-bios-slot-odyssey2-jopac-firmware = Firmware de Jopac JO7400
# Context: BIOS page: name of the slot for the character shapes inside the Odyssey² video chip. Room: ~40 characters.
settings-bios-slot-odyssey2-characters = ROM de caracteres Odyssey² / Videopac
# Context: BIOS page: name of the extra character ROM slot on Videopac+ and Jopac boards. Room: ~40 characters.
settings-bios-slot-odyssey2-ef9341-characters = ROM de caracteres EF9341 de Videopac+
# Context: BIOS page: name of the slot for the ROM inside the speech processor of the Odyssey² module "The Voice", a product name. Room: ~40 characters.
settings-bios-slot-odyssey2-voice-processor = ROM del procesador de voz de The Voice
# Context: BIOS page: name of the slot for the speech data of the Odyssey² module "The Voice", a product name. Room: ~40 characters.
settings-bios-slot-odyssey2-voice-speech = ROM de voz de The Voice

## Launch failures.

# Context: Launch-failure reason: a console ROM of the Odyssey² was not found. $slot names it, $bytes is its length, $sha1 its digest. Room: a paragraph.
error-odyssey2-firmware-missing = No se encontró { $slot }. Tiene { $bytes } bytes y SHA-1 { $sha1 }. Elígelo en Ajustes → BIOS.
# Context: Launch-failure reason: the file chosen for a console ROM of the Odyssey² is another file. $slot names the ROM, $bytes and $sha1 are the length and digest it needs, $found and $found_sha1 those of the chosen file. Room: a paragraph.
error-odyssey2-firmware-wrong = El archivo elegido para { $slot } tiene { $found } bytes y SHA-1 { $found_sha1 }. Se necesitan { $bytes } bytes con SHA-1 { $sha1 }. Elige la imagen correcta en Ajustes → BIOS.
# Context: Launch-failure reason: the file chosen for a console ROM of the Odyssey² could not be read. $slot names the ROM, $detail is the OS error. Room: a paragraph.
error-odyssey2-firmware-unreadable = { -product-name } no pudo leer { $slot }. Comprueba el archivo en Ajustes → BIOS. { $detail }

## The on-screen keyboard.

# Context: Title of the window with the keys of the Odyssey² keyboard. Room: ~20 characters.
odyssey2-keyboard-title = Teclado de consola

## The debugger.

# Context: Processor panel with The Voice installed. $reset is On or Off, $t0 is the pin level (0 or 1), $position is the next speech ROM address and bit. Room: one line.
debug-odyssey2-voice = The Voice · Reinicio { $reset } · T0 { $t0 } · ROM de voz { $position }
# Context: Odyssey² debugger, tab for the video and sound chip. Room: ~16 characters.
debug-odyssey2-video = Chip de vídeo
# Context: Odyssey² debugger, video chip page, shown when there is no data yet. Room: a line.
debug-odyssey2-video-none = El chip de vídeo no está disponible en este punto.
# Context: Odyssey² debugger, video chip page, one line of switches. Each value is On or Off. Objects are sprites and characters; dots are drawn at the crossings of the grid; fill widens the vertical bars of the grid. Room: a line.
debug-odyssey2-switches = Objetos: { $objects } · Rejilla: { $grid } · Puntos: { $dots } · Relleno: { $fill }
# Context: Odyssey² debugger, video chip page, state of a switch. Room: ~8 characters.
debug-odyssey2-on = Sí
# Context: Odyssey² debugger, video chip page, state of a switch. Room: ~8 characters.
debug-odyssey2-off = No
# Context: Odyssey² debugger, video chip page, name beside the background colour. Room: ~16 characters.
debug-odyssey2-background = Fondo
# Context: Odyssey² debugger, video chip page, name of the grid of bars behind the objects, beside its colour and over its picture. Room: ~16 characters.
debug-odyssey2-grid = Rejilla
# Context: Odyssey² debugger, video chip page, heading over the table of the four sprites. Room: ~16 characters.
debug-odyssey2-sprites = Sprites
# Context: Odyssey² debugger, video chip page, one sprite in a list of collisions, $number is 0 to 3. Room: ~16 characters.
debug-odyssey2-sprite = Sprite { $number }
# Context: Odyssey² debugger, video chip page, heading over the table of the twelve characters from the character ROM, and their name in a list of collisions. Room: ~16 characters.
debug-odyssey2-characters = Caracteres
# Context: Odyssey² debugger, video chip page, heading over the table of the quads: four characters that move together. Room: ~24 characters.
debug-odyssey2-quads = Grupos de cuatro
# Context: Odyssey² debugger, video chip page, the vertical bars of the grid in a list of collisions. Room: ~20 characters.
debug-odyssey2-vertical = Rejilla vertical
# Context: Odyssey² debugger, video chip page, the horizontal bars of the grid in a list of collisions. Room: ~20 characters.
debug-odyssey2-horizontal = Rejilla horizontal
# Context: Odyssey² debugger, video chip page, a signal from outside the chip in a list of collisions. Room: ~20 characters.
debug-odyssey2-external = Señal externa
# Context: Odyssey² debugger, video chip page, $objects lists the objects whose collisions the program asked for. Room: a line.
debug-odyssey2-tested = Colisiones comprobadas con: { $objects }
# Context: Odyssey² debugger, video chip page, $objects lists the objects that touched a tested object since the program last read the register. Room: a line.
debug-odyssey2-met = Tocados desde la última lectura: { $objects }
# Context: Odyssey² debugger, video chip page, the sound generator. $state and $noise are On or Off, $volume is 0 to 15, $lines is 4 or 16: the picture lines between two steps of the sound. Room: a line.
debug-odyssey2-sound = Sonido: { $state } · Volumen { $volume } · Ruido: { $noise } · Un paso cada { $lines } líneas
# Context: Odyssey² debugger, video chip page, the sprite is drawn half a pixel to the right. Room: ~24 characters.
debug-odyssey2-shift-all = Medio píxel derecha
# Context: Odyssey² debugger, video chip page, rows 0, 2, 4 and 6 of the sprite are drawn half a pixel to the right. Room: ~24 characters.
debug-odyssey2-shift-even = Filas pares, medio píxel
# Context: Odyssey² debugger, video chip page, rows 1, 3, 5 and 7 of the sprite are drawn half a pixel to the right. Room: ~24 characters.
debug-odyssey2-shift-odd = Filas impares, medio píxel
# Context: Odyssey² debugger, tab for the processor. Room: ~16 characters.
debug-odyssey2-processor = Procesador
# Context: Odyssey² debugger, processor page, shown when there is no data yet. Room: a line.
debug-odyssey2-processor-none = El procesador no está disponible en este punto.
# Context: Odyssey² debugger, processor page, shown when the console has no cartridge. Room: a line.
debug-odyssey2-no-cartridge = Sin cartucho
# Context: Odyssey² debugger, processor page, the part of the cartridge ROM that the program sees. $bank is its number, counted from 0, $last the number of the last one. Room: a line.
debug-odyssey2-bank = Banco del cartucho: { $bank } (0 a { $last })
# Context: Odyssey² debugger, processor page, where the next instruction is. $offset is a place in the cartridge ROM, in hexadecimal. Room: a line.
debug-odyssey2-next = Próxima instrucción en { $offset } de la ROM del cartucho
# Context: Odyssey² debugger, processor page, the next instruction is in the ROM of the console, not of the cartridge. Room: a line.
debug-odyssey2-next-firmware = Próxima instrucción en la ROM de la consola
# Context: Odyssey² debugger, processor page, button that sets a breakpoint at the next instruction, in its cartridge bank. Room: ~32 characters.
debug-odyssey2-stop-in-bank = Parar aquí en este banco
# Context: Odyssey² debugger, processor page, tooltip of the button “Stop here in this bank”. Room: a line.
debug-odyssey2-stop-in-bank-hint = La misma dirección en otro banco no se detiene.
# Context: Odyssey² debugger, processor page, after the row of the register bank that the program uses. Room: ~12 characters.
debug-odyssey2-selected = Seleccionado
# Context: Odyssey² debugger, processor page, $bank is MB0 or MB1, the half of program memory for the next jump or call. Room: a line.
debug-odyssey2-memory-bank = Los saltos y las llamadas van a { $bank }
# Context: Odyssey² debugger, processor page, heading over the list of return addresses, newest first. Room: ~32 characters.
debug-odyssey2-stack = Direcciones de retorno
# Context: Odyssey² debugger, processor page, the stack has no return address. Room: a line.
debug-odyssey2-stack-empty = La pila está vacía.
# Context: Odyssey² debugger, processor page, after a return address. $ram is where it is in the internal RAM, $status the flags saved with it, both hexadecimal. Room: ~40 characters.
debug-odyssey2-stack-level = RAM { $ram } · indicadores guardados { $status }
# Context: Odyssey² debugger, processor page, $value is the timer in hexadecimal, $mode says what it counts, $flag is On or Off: the timer ran over. Room: a line.
debug-odyssey2-timer = Temporizador: { $value } · { $mode } · Indicador de desborde: { $flag }
# Context: Odyssey² debugger, processor page, the timer does not count. Room: ~32 characters.
debug-odyssey2-timer-stopped = Detenido
# Context: Odyssey² debugger, processor page, the timer steps every 32 machine cycles. $count is how many of them have passed. Room: ~40 characters.
debug-odyssey2-timer-cycles = Ciclos de máquina, { $count } de 32
# Context: Odyssey² debugger, processor page, the timer counts the blanking signals of the picture. Room: ~40 characters.
debug-odyssey2-timer-blanks = Cuenta señales de borrado
# Context: Odyssey² debugger, processor page, interrupt of the timer. $enabled and $request are On or Off. Room: a line.
debug-odyssey2-timer-interrupt = Interrupción del temporizador: { $enabled } · Petición: { $request }
# Context: Odyssey² debugger, processor page, interrupt of the video chip. $enabled and $request are On or Off. Room: a line.
debug-odyssey2-video-interrupt = Interrupción de vídeo: { $enabled } · Petición: { $request }
# Context: Odyssey² debugger, processor page, the program is inside an interrupt handler. Room: a line.
debug-odyssey2-in-service = Una interrupción está en curso.
# Context: Odyssey² debugger, processor page, the two output ports in hexadecimal. $pins has the levels on the pins of port 2, where the keyboard answers. Room: a line.
debug-odyssey2-ports = Puerto 1: { $port1 } · Puerto 2: { $port2 } · Pines del puerto 2: { $pins }
# Context: Odyssey² debugger, tab for the objects in the picture and the writes to the video chip. Room: ~16 characters.
debug-odyssey2-picture = Imagen
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, button that starts keeping the writes. Room: ~24 characters.
debug-odyssey2-log-start = Iniciar registro
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, button that stops keeping the writes and discards them. Room: ~24 characters.
debug-odyssey2-log-stop = Detener registro
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, shown while no writes are kept. Room: a line.
debug-odyssey2-log-off = Inicie el registro y ejecute un fotograma para ver los objetos y las escrituras en los registros.
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, legend: the colour of places where two or more objects lie on each other. Room: ~24 characters.
debug-odyssey2-overlap = Superposición
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, the place under the mouse pointer. $line counts lines from the top, $dot is the pixel from the left, $objects lists the objects there or is a dash. Room: a line.
debug-odyssey2-place = Línea { $line }, punto { $dot }: { $objects }
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, heading over the list of register writes in one frame. $count is their number. Room: ~32 characters.
debug-odyssey2-writes = Escrituras en registros: { $count }
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, column heading: the line of the picture. Room: ~10 characters.
debug-odyssey2-write-line = Línea
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, column heading: the pixel on the line. Room: ~10 characters.
debug-odyssey2-write-dot = Punto
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, column heading: the address of the register. Room: ~12 characters.
debug-odyssey2-write-register = Registro
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, column heading: the value written. Room: ~10 characters.
debug-odyssey2-write-value = Valor
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, column heading: the address of the instruction that wrote. Room: ~12 characters.
debug-odyssey2-write-from = Instrucción
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, after a write that had no effect, because the chip locks the registers of what it is showing. Room: ~32 characters.
debug-odyssey2-write-ignored = Ignorada: lo mostrado se bloquea

## Cartridge speech ROM.

# Context: Name of the slot for a cartridge's own serial speech ROM on the game's page (group library-attached) and inside launch-failure text. Room: ~24 characters.
library-slot-odyssey2-speech = ROM de voz
# Context: Launch-failure reason: a cartridge with The Voice enabled needs its own speech ROM, which is not attached. $slot names the slot, $role is its technical role id, $bytes is the expected length, $sha1 the expected digest. Room: a paragraph.
error-odyssey2-speech-missing = Este cartucho necesita una { $slot } ({ $role }) de { $bytes } bytes con SHA-1 { $sha1 } cuando The Voice está activado. Elígela en la página del juego o desactiva The Voice.
# Context: Launch-failure reason: the speech ROM attached to an Odyssey² cartridge does not match the expected image. $slot names the slot, $role is its technical role id, $bytes and $sha1 are the expected length and digest, $found and $found_sha1 those of the attached file. Room: a paragraph.
error-odyssey2-speech-wrong = El archivo adjunto para { $slot } ({ $role }) tiene { $found } bytes y SHA-1 { $found_sha1 }. Se requieren { $bytes } bytes con SHA-1 { $sha1 }. Elige la imagen correcta en la página del juego.
# Context: Launch-failure reason: the chosen speech ROM file is empty or larger than the 32 KiB serial speech window; $size is the size in bytes as plain digits. Room: a paragraph.
error-odyssey2-speech-size = Este archivo tiene { $size } bytes y no es un tamaño válido para una ROM de voz de cartucho de Odyssey².

# Context: Console firmware machine in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-machine-odyssey2 = Odyssey²
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-odyssey2-magnavox = Magnavox
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-odyssey2-magnavox-voice = Magnavox con The Voice
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-odyssey2-g7000 = Videopac G7000
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-odyssey2-g7000-voice = Videopac G7000 con The Voice
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-odyssey2-c52 = Philips C52
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-odyssey2-c52-voice = Philips C52 con The Voice
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-odyssey2-brazil = Philips Odyssey
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-odyssey2-brazil-voice = Philips Odyssey con The Voice
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-odyssey2-north-america = Norteamérica
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-odyssey2-europe = Europa
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-odyssey2-france = Francia
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-odyssey2-brazil = Brasil
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-odyssey2-stock = el firmware original
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-odyssey2-odyssey2-firmware = la ROM de programa interna del 8048
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-odyssey2-odyssey2-c52-firmware = la ROM de programa interna del 8048
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-odyssey2-odyssey2-characters = la ROM de caracteres
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-odyssey2-odyssey2-voice-processor = la ROM interna de The Voice
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-odyssey2-odyssey2-voice-speech = la ROM de voz de The Voice
