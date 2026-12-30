# SPDX-License-Identifier: MPL-2.0

# Context: Launch-failure reason: a .jag, .abs or .cof file whose contents are not a Jaguar program. ABS, COFF and JagServer are file formats. Room: a paragraph.
error-not-jaguar = Este archivo no es de Jaguar. { -product-name } esperaba una imagen de cartucho (.j64, .jag o .rom) o un ejecutable ABS, COFF o JagServer. Si sabes que es un cartucho de Jaguar, elige su sistema de cartucho y vuelve a abrirlo.
# Context: Game details and settings, cartridge line, for an image without its first 8 KiB; $size is in megabytes. Room: ~40 characters.
jaguar-headerless-size = Cartucho de { $size } MB sin cabecera
# Context: Library table, list, grid and details badge: a cartridge image without its first 8 KiB, beside a whole image with the same title. Room: ~16 characters.
library-badge-no-boot-header = Sin cabecera
# Context: Library row, a sentence for screen readers only.
library-row-no-boot-header = Sin cabecera de arranque.
# Context: Game details and settings, cartridge line, for a program file; $format is ABS, COFF or JagServer. Room: ~32 characters.
jaguar-executable = Ejecutable { $format }
# Context: Notice when a game starts, shown for a few seconds. Room: ~100 characters.
shell-notice-jag-open-boot = Este archivo de cartucho no tiene cabecera de arranque, así que lo inició la ROM de arranque de TopEmu.
# Context: Notice when a game starts, shown for a few seconds. Room: ~100 characters.
shell-notice-jag-no-boot-rom = No se encontró ninguna ROM de arranque de Jaguar, así que la de TopEmu inició este cartucho.
# Context: Launch-failure reason: a program file (ABS, COFF or JagServer) without a development boot ROM. $newer and $older each name a boot ROM and the start of its SHA-1, $folder is a path. Room: a paragraph.
jaguar-need-development-boot = Este archivo es un programa de Jaguar, no un cartucho. Solo arranca con la ROM de arranque de una consola de desarrollo y no se encontró ninguna. Pon { $newer } o { $older } en la carpeta de BIOS: { $folder }. La ROM de arranque de una consola normal no puede iniciarlo.
# Context: Launch-failure reason: the game's Boot ROM setting holds a name that this build does not have. $value is that name, not translated. Room: a paragraph.
jaguar-unknown-boot-rom = Esta versión de { -product-name } no reconoce el valor “{ $value }” de la opción ROM de arranque. Elige otra ROM de arranque en los ajustes de este juego.

# Context: Jaguar General tab (advanced), the execution profile. Room: ~24 characters.
option-jag-execution-profile = Perfil de ejecución
    .help = El perfil Más rápido requiere menos tiempo de procesamiento. Preciso sigue paso a paso la temporización del hardware, es mucho más lento y se requiere para la depuración temporal y las acreditaciones de integridad. Se aplica al abrir el juego.
# Context: Execution profile choice, also shown in the board's status detail.
option-jag-execution-profile-exact = Preciso
# Context: The native play schedule uses approximate timing. Use the Fastest label. Room: ~32 characters.
option-jag-execution-profile-play = Más rápido

# Context: An integrity claim was attempted while running the Fastest profile.
jaguar-claim-play = Las acreditaciones de integridad requieren el perfil Preciso de Jaguar.
# Context: A savestate needs a different execution profile. The slot is a number.
jaguar-state-requires-exact = La ranura { $slot } requiere el perfil Preciso de Jaguar. Selecciona Preciso y vuelve a abrir el juego.
# Context: A savestate needs the Fastest schedule. The slot is a number.
jaguar-state-requires-play = La ranura { $slot } requiere el perfil Más rápido de Jaguar. Vuelve a abrir el juego con ese perfil en una versión compatible.

# Context: A timing debugger command requires the reference model.
jaguar-debugger-requires-exact = Elige Preciso y vuelve a abrir el juego para usar el depurador de temporización de Jaguar.

# Context: A savestate requires the older build that created it. The slot is a number.
jaguar-state-requires-older-play = La ranura { $slot } requiere la versión anterior de Jaguar que la creó.

## CD BIOS call trace

# Context: CD BIOS debugger heading for the current hardware used by the CD player and Virtual Light Machine.
debug-jag-player-live = Reproductor de CD y VLM · hardware en vivo
# Context: CD BIOS debugger heading for a snapshot taken when the named function began. $call is its name.
debug-jag-player-entry = Hardware al entrar en { $call }
# Context: The CD mechanism reset line is asserted while the console continues to run.
debug-jag-player-reset = Unidad en reinicio
# Context: The CD drive is starting the disc motor.
debug-jag-player-spin-up = Acelerando
# Context: The CD drive is moving to a requested position.
debug-jag-player-seeking = Buscando posición
# Context: CD drive volume. $volume is the raw level, from 0 to 255.
debug-jag-player-volume = Volumen { $volume }/255
# Context: Position from CD subchannel Q. $track and $index are numbers, $kind is audio or data, $relative and $absolute are times in minutes, seconds and frames.
debug-jag-player-position = Q · Pista { $track } ({ $kind }) · Índice { $index } · Tiempo de pista { $relative } · Tiempo de disco { $absolute }
# Context: No trustworthy position frame in the staged Q subchannel during playback or pause.
debug-jag-player-no-position = Sin posición Q válida

# Context: Title and menu item of the debugger panel that lists CD BIOS calls.
debug-jag-bios = Llamadas al BIOS del CD
# Context: CD BIOS calls panel, explanation above the list. $3000 is a memory address.
debug-jag-bios-note = Llamadas que entran en la tabla de saltos en $3000. Los nombres siguen la documentación de desarrollo; un programa que pone ahí su propio código también aparece.
# Context: CD BIOS calls panel when nothing was recorded.
debug-jag-bios-empty = Aún no hay llamadas registradas. Ejecuta el juego con esta página abierta.
# Context: CD BIOS calls panel: names of the six list columns, in order. Ticks are time units.
debug-jag-bios-columns = Tick inicial · Vuelve a · Llamada · Argumentos · Resultado · Duración en ticks
# Context: CD BIOS calls panel, duration column: the call has not returned.
debug-jag-bios-running = en curso
# Context: CD BIOS calls panel, duration column: a console reset ended the call.
debug-jag-bios-reset = reinicio
# Context: CD BIOS calls panel, duration column: the program left the call without returning from it.
debug-jag-bios-abandoned = no volvió
# Context: CD BIOS calls panel: heading above the drive commands and sectors seen during the selected call. $call is a function name.
debug-jag-bios-traffic = Tráfico de la unidad durante { $call }
# Context: CD BIOS calls panel, selected call: the raw version value found in memory at $3004. $word is a hexadecimal number.
debug-jag-bios-version = Palabra de versión en $3004: { $word }
# Context: CD BIOS calls panel, selected call: the drive did nothing in that time.
debug-jag-bios-no-traffic = No se registró ningún comando, respuesta ni sector de la unidad.
# Context: CD BIOS call argument: the drive speed.
debug-jag-bios-single = velocidad simple
# Context: CD BIOS call argument: the drive speed.
debug-jag-bios-double = velocidad doble
# Context: CD BIOS call argument: the drive reads audio, not data.
debug-jag-bios-audio = audio
# Context: CD BIOS call argument: the drive reads data, not audio.
debug-jag-bios-data = datos
# Context: CD BIOS call argument: CD data is sent to Jerry, a chip.
debug-jag-bios-jerry-on = a Jerry
# Context: CD BIOS call argument: CD data is not sent to Jerry, a chip.
debug-jag-bios-jerry-off = sin envío a Jerry
# Context: CD BIOS call argument: the call returns before the drive finishes.
debug-jag-bios-at-once = vuelve enseguida
# Context: CD BIOS call argument: the call waits for the drive.
debug-jag-bios-wait = espera
# Context: CD BIOS call argument: move to the position without storing data.
debug-jag-bios-seek = solo búsqueda

# Context: Jaguar General tab, the circuit board the cartridge image is put on. Room: ~24 characters.
option-jag-cartridge-board = Placa del cartucho
    .help = Skunkboard necesita firmware en Ajustes → BIOS. En la pantalla verde, pulsa Arriba, o A y Arriba si el juego supera los 4 MB. GameDrive admite imágenes de hasta 16 MB. Ambas placas pueden mostrar texto en la consola del depurador. Las opciones con archivos o tarjeta cargan un .jag.zip opcional con el nombre de la partida en la carpeta de partidas guardadas. Usa la consola para exportar cambios o enviar texto a Skunkboard. No disponible en el modo Hardcore.
# Context: Cartridge board choice: the board games were sold on.
option-jag-cartridge-board-standard = Estándar
# Context: Cartridge board choice: Skunkboard is a product name.
option-jag-cartridge-board-skunkboard = Skunkboard
# Context: Cartridge board choice: the Skunkboard, connected to a computer that shows the program's text. Room: ~32 characters.
option-jag-cartridge-board-skunkboard-console = Skunkboard con consola de texto
# Context: Cartridge board choice: GameDrive is a product name.
option-jag-cartridge-board-gamedrive = GameDrive
# Context: Cartridge board choice with file and keyboard services enabled.
option-jag-cartridge-board-skunkboard-files = Skunkboard con archivos y entrada
# Context: Cartridge board choice with a virtual memory card inserted.
option-jag-cartridge-board-gamedrive-card = GameDrive con tarjeta de memoria
# Context: Text console button that saves a snapshot of all virtual files.
debug-jag-export = Exportar archivos en ZIP…
# Context: Skunkboard text field label with maximum line length.
debug-jag-input = Entrada (255 bytes)
# Context: Button to queue one line for the next Skunkboard input request.
debug-jag-send = Enviar línea
# Context: Launch error for an invalid development cartridge ZIP at $path.
jaguar-host-invalid = No se pudo cargar { $path }. Usa un ZIP con hasta 32 archivos y 512 KiB de datos. Los nombres deben ser rutas relativas de hasta 64 bytes.
# Context: Debugger button and window title: text a program sends through its development cartridge. Room: ~24 characters.
debug-jag-console = Consola de texto
# Context: Debugger text console, checkbox that turns the console on.
debug-jag-console-capture = Capturar el texto del programa
# Context: Debugger text console with no text yet.
debug-jag-console-waiting = Esperando texto del programa.
# Context: Launch-failure reason: a development board is chosen and Hardcore is on. $board is Skunkboard or GameDrive. Room: a paragraph.
jaguar-board-hardcore = Un cartucho { $board } no puede ejecutarse en el modo Hardcore de RetroAchievements. Desactiva Hardcore o elige la placa de cartucho Estándar.
# Context: BIOS settings row and launch-failure text: the Skunkboard development cartridge's own program. Room: ~32 characters.
settings-bios-slot-jag-skunkboard = Firmware de Skunkboard
# Context: BIOS settings row, description of the Skunkboard firmware. Room: one line.
jaguar-bios-skunkboard-detail = Programa de la flash del Skunkboard. Opcional; lo usan los juegos configurados con esa placa.
# Context: Launch-failure reason: the Skunkboard is chosen without its firmware. $folder is a path. Room: a paragraph.
jaguar-need-skunkboard = Este juego está configurado para el Skunkboard y no se encontró su firmware. Elígelo en Ajustes → BIOS o ponlo en la carpeta de BIOS: { $folder }. También puedes elegir la placa de cartucho Estándar.
