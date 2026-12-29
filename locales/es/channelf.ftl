# SPDX-License-Identifier: MPL-2.0
### Spanish (es) translation of locales/en-US/channelf.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: BIOS page and launch-failure text: name of the first of the two system ROM chips of the Channel F. Room: ~40 characters.
settings-bios-slot-channelf-1 = Primera ROM de firmware de Channel F
# Context: BIOS page and launch-failure text: name of the second of the two system ROM chips of the Channel F. Room: ~40 characters.
settings-bios-slot-channelf-2 = Segunda ROM de firmware de Channel F
# Context: One ROM chip in error-channelf-firmware-missing and error-channelf-firmware-unusable; $slot is the slot's name, $size is a plain number, $images holds chip names with their SHA-1, separated by slashes: any one of them will do. Room: a line.
error-channelf-firmware-image = { $slot }, { $size } bytes: { $images }
# Context: Launch-failure reason: one or both of the Channel F's ROM images were not found; $images lists them, each as error-channelf-firmware-image. Room: a paragraph.
error-channelf-firmware-missing = Los juegos de Channel F necesitan las dos imágenes de ROM de la consola. No encontradas: { $images }. Añádelas en Ajustes → BIOS.
# Context: Launch-failure reason: the file chosen for a Channel F ROM slot cannot be used; $image is error-channelf-firmware-image and $detail a technical sentence. Room: a paragraph.
error-channelf-firmware-unusable = El archivo elegido para esta imagen de ROM de Channel F no se puede usar: { $image }. Elige el correcto en Ajustes → BIOS. { $detail }
# Context: Launch-failure reason: the cartridge file holds no program. Room: a paragraph.
error-channelf-cart-empty = Este archivo no contiene ningún programa de cartucho.
# Context: Launch-failure reason: the cartridge file is longer than any Channel F cartridge can be. Room: a paragraph.
error-channelf-cart-size = Este archivo es demasiado grande para un cartucho de Channel F.
# Context: Launch-failure reason: a cartridge file in the .chf container ends too early or contradicts itself. Room: a paragraph.
error-channelf-cart-damaged = Este archivo de cartucho está dañado o incompleto.
# Context: Launch-failure reason: the .chf file asks for a cartridge board, a chip or a format version that TopEmu does not know. Room: a paragraph.
error-channelf-cart-board = Este archivo de cartucho pide una placa de cartucho que no se emula.
# Context: Library, title of the Fairchild Channel F with no cartridge in it: the two games in its firmware. The names are those of the games: keep them. Room: ~60 characters, cut at the end if longer.
game-channelf-empty = Juegos de la consola: Tennis, Hockey

# Context: Channel F debugger. Tab for the F8 CPU and address registers.
debug-channelf-processor = Registros F8
# Context: Channel F debugger. Tab for the bus log. ROMC is a signal name.
debug-channelf-romc = Traza ROMC
# Context: Channel F debugger. Tab for the stored picture and write circuit.
debug-channelf-video = Búfer de imagen
# Context: Channel F debugger. Tab for the four ports, controllers and tone circuit.
debug-channelf-ports = Puertos y sonido
# Context: Channel F debugger. Bus driver column when no device drives the data lines.
debug-channelf-undriven = Bus libre
# Context: Channel F debugger. Bus driver column when several devices drive the data lines.
debug-channelf-conflict = Conflicto
# Context: Channel F debugger. Column for a chip that owns registers or drives the bus.
debug-channelf-device = Dispositivo
# Context: Channel F debugger. No unique opcode address can be recovered at this cut.
debug-channelf-no-fetch = Dirección de lectura no disponible
# Context: Channel F debugger. Warning above the per-device counters when the copies differ.
debug-channelf-divergent = Los valores de PC0 difieren.
# Context: Channel F debugger. Heading above the 64 scratchpad bytes. ISAR points to one byte.
debug-channelf-scratch = Memoria interna · ISAR resaltado
# Context: Channel F debugger. Precedes a hexadecimal byte index in the scratchpad.
debug-channelf-watch-scratch = Parar al escribir en el byte
# Context: Channel F debugger. Precedes a five-bit bus state code in hex.
debug-channelf-watch-romc = Parar en el estado ROMC
# Context: Channel F debugger. Precedes the port number in hex.
debug-channelf-watch-port = Parar al escribir en puerto
# Context: Channel F debugger. Button to create a debugger rule at the selected address.
debug-channelf-add-stop = Añadir parada
# Context: Channel F debugger. Checkbox that enables ROMC cycle capture.
debug-channelf-record = Registrar ciclos
# Context: Channel F debugger. Button to discard recorded cycles.
debug-channelf-clear = Borrar traza
# Context: Channel F debugger. Caption for the cycle log. Phi counts CPU clocks.
debug-channelf-recent = Más recientes primero · Φ fin · ΔΦ duración
# Context: Channel F debugger. Port output latch column.
debug-channelf-latch = Latch
# Context: Channel F debugger. Port input column, as a program would read it.
debug-channelf-read = Lectura
# Context: Channel F debugger. Port 0 bit 6 disables only part of the controller inputs.
debug-channelf-gated = P0.6 bloquea P4 y los bits 6–7 de P1.
# Context: Channel F debugger. Port 0 bit 6 is clear.
debug-channelf-enabled = Búferes de los mandos activos
# Context: Channel F debugger. Five console switches in hardware order. One means pressed.
debug-channelf-buttons = Botones de la consola · 1 pulsado
# Context: Channel F debugger. Hand controller bits from 7 to 0. P1 is the right controller and P4 the left.
debug-channelf-switches = P1 derecho · P4 izquierdo · pulsar, tirar, giro derecho, giro izquierdo, adelante, atrás, izquierda, derecha
# Context: Channel F debugger. Vertical counter tap selected by port 5 and digital level.
debug-channelf-tone = Señal y nivel del tono
# Context: Channel F debugger. RC envelope. $charge is a 16.16 hex value and $output is a sample level.
debug-channelf-decay = Carga RC { $charge } · Salida { $output }
# Context: Channel F debugger. Show the video circuit’s resolved colors.
debug-channelf-colour = Colores de pantalla
# Context: Channel F debugger. Show the 2-bit cell values as shades of grey.
debug-channelf-raw = Datos brutos
# Context: Channel F debugger. Yellow outline. $x through $x_end and $y through $y_end are inclusive cell coordinates.
debug-channelf-window = Área visible en amarillo · X { $x }–{ $x_end } · Y { $y }–{ $y_end }
# Context: Channel F debugger. Current scanline $line and cell row $row.
debug-channelf-counters = Línea de barrido { $line } · Fila { $row }
# Context: Channel F debugger. The port 0 write strobe is high.
debug-channelf-strobe = Pulso alto · secuenciador en reinicio
# Context: Channel F debugger. The next retrace will sample the cell latches.
debug-channelf-pending = Escritura en el próximo retorno
# Context: Channel F debugger. No write was requested.
debug-channelf-idle = Escritura en espera

# Context: Channel F General tab, board and television standard. Room: ~24 characters.
option-channelf-model = Consola
    .help = System II requiere SL90025.
# Context: Original console, product name. Room: ~32 characters.
option-channelf-model-ntsc = Channel F (NTSC)
# Context: Second console, product name. Room: ~32 characters.
option-channelf-model-system2 = Channel F System II (NTSC)
# Context: First PAL model. Room: ~32 characters.
option-channelf-model-pal = Primera generación (PAL)
# Context: Second PAL model. Room: ~32 characters.
option-channelf-model-pal2 = Segunda generación (PAL)
# Context: BIOS page, accepted first firmware chip. Room: a line.
settings-bios-detail-channelf-1 = Usa SL31253 o SL90025. System II requiere SL90025.
# Context: BIOS page, shared second firmware chip. Room: a line.
settings-bios-detail-channelf-2 = Todos los modelos requieren SL31254.
# Context: BIOS page, incompatible first chip selected. Room: a line.
settings-bios-channelf-system2 = System II requiere SL90025.
# Context: Reason a RAM cheat cannot be enabled on this Channel F cartridge. Room: two lines.
cheats-channelf-unmounted = Este cartucho no tiene RAM escribible en esa dirección.

# Context: Console firmware machine in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-machine-channelf = Channel F
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-channelf-original = de primera generación
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-channelf-system2 = System II
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-channelf-ntsc = NTSC
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-channelf-pal = PAL
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-channelf-channelf-1 = ROM 1
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-channelf-channelf-2 = ROM 2
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-channelf-sl31253 = SL31253 + SL31254
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-channelf-sl90025 = SL90025 + SL31254
