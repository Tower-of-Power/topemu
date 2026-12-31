# SPDX-License-Identifier: MPL-2.0
### Spanish (es) translation of locales/en-US/errors.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: Dialog line when a game file cannot be opened; $detail is the system's error text. Room: a paragraph.
error-open-game = No se pudo abrir el juego. { $detail }
# Context: Dialog line when the settings file cannot be saved; $detail is the system's error text. Room: a paragraph.
error-save-settings = No se pudo guardar la configuración. { $detail }

## Launch-failure dialog (UX-B3): its title, buttons and notes. The lines
## below come from typed failures and are worded again on every frame, so
## a language switch reaches an open dialog.

# Context: Launch-failure dialog title; $game is the game's title. Room: one line.
error-launch-title = “{ $game }” no se inició
# Context: Launch-failure dialog title when the library entry no longer names a game. Room: one line.
error-launch-title-unknown = El juego no se inició
# Context: Launch-failure dialog, note under the reason when the disc can be started as Mega CD instead. Room: one line.
error-mega-cd-retry-note = Iniciar como Mega CD también lo guarda como sistema de este disco o lista.
# Context: Launch-failure dialog button: start the refused disc as a Mega CD disc. Room: ~20 characters.
error-action-start-mega-cd = Iniciar como Mega CD
# Context: Launch-failure dialog button: open the game's settings at its cartridge board menu. Room: ~28 characters.
error-action-choose-board = Elegir placa de cartucho…
# Context: Launch-failure dialog button: open the game's settings at its cartridge system menu. Room: ~28 characters.
error-action-choose-system = Elegir sistema de cartucho…
# Context: Launch-failure dialog button: open the BIOS settings page. Room: ~24 characters.
error-action-open-bios = Abrir ajustes de BIOS
# Context: Launch-failure line for one Game Gear of a linked pair; $seat is "Game Gear A" or "Game Gear B", $message the reason (already translated). Room: a paragraph.
error-seat-could-not-start = { $seat } no pudo iniciarse. { $message }

## Why a game did not start: the library, the loader's preparation and the
## desktop's bookkeeping.

# Context: Launch-failure reason: the library entry has no file any more. Room: a paragraph.
error-not-in-library = Este juego ya no está en la biblioteca. Elige Actualizar biblioteca y vuelve a abrirlo.
# Context: Launch-failure reason: the background loader could not be started. Room: a paragraph.
error-queue-failed = { -product-name } no pudo empezar a cargar este juego. Ábrelo de nuevo; si sigue ocurriendo, reinicia { -product-name }.
# Context: Launch-failure reason: the background loader crashed. Room: a paragraph.
error-worker-stopped = No se pudo cargar este archivo: { -product-name } sufrió un error interno al leerlo. Infórmalo junto con el registro de diagnóstico.
# Context: Launch-failure reason: a step before the start failed. $step selects it; $path is the disc description file for attach-disc. Room: a paragraph.
error-launch-setup = { -product-name } no pudo { $step ->
        [mega-cd-system] guardar Mega CD como sistema de este disco
        [mega-cd-pairing] guardar la asociación de Mega CD
        [attach-disc] adjuntar { $path }
        [megasd-firmware] usar el ajuste de firmware MegaSD de este juego
       *[mdplus-pack] guardar la elección del paquete MD+
    }, así que el juego no se inició. Comprueba que los archivos del juego se puedan leer y que se pueda escribir en la carpeta de configuración de { -product-name }, y vuelve a intentarlo.
# Context: Launch-failure reason: settings changed during loading. Room: a paragraph.
error-settings-changed = La configuración cambió mientras se cargaba este juego, así que no se inició. Ábrelo de nuevo para iniciarlo con la nueva configuración.
# Context: Launch-failure reason: a data folder moved during loading. Room: a paragraph.
error-data-folders-changed = Una carpeta de datos cambió mientras se cargaba este juego, así que no se inició. Ábrelo de nuevo.
# Context: Launch-failure reason when nothing more specific is known. Room: a paragraph.
error-could-not-start = { -product-name } no pudo iniciar este juego.
# Context: Launch-failure reason: the running game's save could not be written, so the new file was not opened; $folder is the save folder. Room: a paragraph.
error-save-kept = No se pudo guardar el progreso del juego en curso, así que ese juego sigue en marcha y este archivo no se abrió. Comprueba que se pueda escribir en esta carpeta y vuelve a abrir el archivo: { $folder }

## The file itself.

# Context: Launch-failure reason: the file is gone (the dialog offers Locate file… and Remove from library). Room: a paragraph.
error-file-missing = El archivo ya no está ahí. Puede que se haya movido o cambiado de nombre.
# Context: Launch-failure reason: the system refuses to let the app read the file. Room: a paragraph.
error-permission-denied = { -product-name } no tiene permiso para leer este archivo. Revisa sus permisos.
# Context: Launch-failure reason: a folder was opened as a game. Room: a paragraph.
error-folder = Esto es una carpeta. Añádela a la biblioteca en Ajustes → Lista de juegos.
# Context: Launch-failure reason: any other read failure. Room: a paragraph.
error-unreadable = No se pudo leer el archivo.
# Context: Launch-failure reason: the file has no bytes. Room: a paragraph.
error-empty-file = El archivo está vacío. Puede que no se terminara de copiar: cópialo de nuevo.
# Context: Launch-failure reason: the file is not a Mega Drive cartridge. Room: a paragraph.
error-not-cartridge = Este archivo no es un cartucho de Mega Drive.
# Context: Launch-failure reason: the file is a console's firmware (BIOS), not a game. Room: a paragraph.
error-firmware-file = Este archivo es firmware de consola.
# Context: Launch-failure reason: an archive; $format is its format's name, such as ZIP or 7z. Room: a paragraph.
error-archive = Esto es un archivo comprimido { $format }. { -product-name } no puede abrir este formato: extrae el cartucho y abre ese archivo.
# Context: Launch-failure reason: a Mega CD disc opened alone. Room: a paragraph.
error-mega-cd-disc = Esto es un disco de Mega CD. No se admite arrancar Mega CD por sí solo. Abre el cartucho complementario para usar una banda sonora.
# Context: Launch-failure reason: a disc description file; $format is its type, such as cue or CHD. Room: a paragraph.
error-disc-file = Esto es un archivo de disco ({ $format }). No se admite arrancar Mega CD por sí solo. Abre el cartucho complementario para usar una banda sonora.
# Context: Launch-failure reason: a 32X cartridge opened as a Mega Drive one. Room: a paragraph.
error-needs-32x = Este cartucho necesita el adaptador 32X. Selecciona la detección automática del sistema de cartucho.
# Context: Launch-failure reason: another console's image; $system is that console's name. Room: a paragraph.
error-other-system = Esto es una imagen de { $system }. Esta versión ejecuta cartuchos de Mega Drive, 32X, Master System, Game Gear, SG-1000 y SC-3000.
# Context: Launch-failure reason: the cartridge fits two systems; $first and $second are their names. Room: a paragraph.
error-ambiguous-family = El cartucho podría ser de { $first } o de { $second }. Elige su sistema de cartucho y vuelve a abrirlo.
# Context: Launch-failure reason: no system recognises the cartridge. Room: a paragraph.
error-unidentified = { -product-name } no pudo identificar este cartucho. Si sabes a qué sistema pertenece, elige su sistema de cartucho y vuelve a abrirlo.
# Context: Launch-failure reason: the battery save file is the wrong size; $path is that file. Room: a paragraph.
error-battery-size = La partida guardada en batería no encaja con este cartucho. Aparta { $path } para iniciar sin ella.
# Context: Launch-failure reason: the game's save file is the wrong size; $path is that file. Button: error-action-start-without. Room: a paragraph.
error-unfit-save = El archivo de guardado { $path } no tiene el tamaño de este juego, así que el juego no se inició. Sin él, el juego empieza sin partidas guardadas y el archivo queda como está.
# Context: Launch-failure reason: the SVP internal ROM file chosen cannot be used; $path is that file. Room: a paragraph.
error-svp-irom-file = No se pudo usar la ROM interna SVP de 2.048 bytes en { $path }. Elige su archivo en Ajustes → BIOS.

## The cartridge loader's refusals. $feature names what the header leaves
## open: serial-eeprom, extended-mapper, known-unresolved or another board.

# Context: Launch-failure reason: a ROM too large for the widest supported mapper. Room: a paragraph.
error-board-wide-ssf-capacity = Esta ROM supera la capacidad de 128 MiB del mapeador de compatibilidad Wide SSF.
# Context: Launch-failure reason: a ROM larger than any board this build has. Room: a paragraph.
error-board-large-image = Este cartucho usa más de 32 MiB de ROM, más allá de los mapeadores predeterminados. Esta versión no tiene una placa de cartucho adecuada, así que no puede iniciar este juego. Las imágenes tan grandes suelen hacerse para el mapeador propio de un cartucho flash. Informa del archivo para que se pueda añadir ese mapeador.
# Context: Launch-failure reason: the cartridge needs a board this build lacks; $feature selects what it uses. Room: a paragraph.
error-board-unsupported = Este cartucho usa { $feature ->
        [serial-eeprom] un chip de guardado EEPROM serie (una placa T-5740)
        [extended-mapper] un mapeador de bancos extendido (SSF)
        [large-image] más de 32 MiB de ROM, más allá de los mapeadores predeterminados
        [wide-ssf] más de 128 MiB de ROM
       *[known-unresolved] una placa conocida sin resolver
    }. Esta versión no tiene una placa de cartucho adecuada, así que no puede iniciar este juego.
# Context: Launch-failure reason: the player must choose a board in the game's settings (a button opens them); $feature selects what the cartridge uses. Room: a paragraph.
error-board-needs-profile = Este cartucho usa { $feature ->
        [serial-eeprom] un chip de guardado EEPROM serie (una placa T-5740)
        [large-image] más de 32 MiB de ROM, más allá de los mapeadores predeterminados
        [wide-ssf] más de 128 MiB de ROM
        [known-unresolved] una placa conocida sin resolver
       *[extended-mapper] un mapeador de bancos extendido (SSF)
    }, que su cabecera no describe por completo, y el cargador necesita un perfil de placa. Elige una placa de cartucho en los ajustes de este juego.
# Context: Launch-failure reason: Virtua Racing's SVP internal ROM is needed. Room: a paragraph.
error-svp-irom = Con la configuración actual, este cartucho necesita su ROM interna SVP de 2.048 bytes. Elige el archivo en Ajustes → BIOS.
# Context: Launch-failure reason: a damaged SMD or MDX copier image. Room: a paragraph.
error-image-container = El archivo parece una imagen de copiadora (SMD o MDX), pero su contenido está dañado. Prueba con otra copia del juego.
# Context: Launch-failure reason: one part of a split copier image. Room: a paragraph.
error-image-part-chain = Esto es una parte de una imagen de copiadora dividida. Esta versión solo abre un juego desde un único archivo, así que no puede iniciar imágenes divididas: usa una copia del juego en un solo archivo.
# Context: Launch-failure reason: out of memory. Room: a paragraph.
error-image-allocation = No había memoria suficiente para cargar este archivo.
# Context: Launch-failure reason: the saved game does not fit the cartridge's save memory; $path is the save file. Room: a paragraph.
error-save-length = La partida guardada de este cartucho no cabe en su memoria de guardado, así que el juego no se inició. Para iniciar sin ella, mueve este archivo a otro lugar: { $path }
# Context: Message when the game's own saves stop reaching their file, because the player loaded a state with other save data. Room: a paragraph.
save-detached-loaded = El estado cargado tiene otros datos de guardado, así que las partidas que guarda el propio juego ya no se escriben en su archivo. El archivo conserva lo guardado antes de la carga. Para escribir en el archivo las partidas de ahora, elige «Conservar estas partidas» en el menú Juego. Para volver al archivo, inicia el juego de nuevo.
# Context: Message when the game's own saves stop reaching their file, because another running game has the save file open. Room: a paragraph.
save-detached-locked = Otro juego en marcha usa este archivo de guardado, así que las partidas que guarda el propio juego ya no se escriben en él. Guarda un estado para conservar el progreso nuevo. Para usar el archivo, cierra el otro juego e inicia este de nuevo.
# Context: Message when the game's own saves stop reaching their file, because another program changed the save file during the game. Room: a paragraph.
save-detached-replaced = Otro programa cambió el archivo de guardado, así que las partidas que guarda el propio juego ya no se escriben en él. Para escribir en el archivo las partidas de ahora, elige «Conservar estas partidas» en el menú Juego. Para usar el archivo cambiado, inicia el juego de nuevo.
# Context: Message when the game's own saves stop reaching their file, because the game started without a save file of the wrong size or format. Room: a paragraph.
save-detached-unfit = El archivo de guardado no tiene el tamaño o el formato de este juego, así que queda como estaba y las partidas que guarda el propio juego no se escriben en él. Para escribir en el archivo las partidas de ahora, elige «Conservar estas partidas» en el menú Juego. Se guarda una copia del archivo anterior.
# Context: Message after the player chose “Keep these saves” (shell-menu-keep-saves). Room: one line.
save-keep-done = Las partidas del juego vuelven a escribirse en su archivo
# Context: Message: “Keep these saves” (shell-menu-keep-saves) was not possible, for example while a movie plays. Room: a paragraph.
save-keep-refused = No se pudieron conservar estas partidas en su archivo. Guarda un estado para conservar el progreso nuevo.
# Context: Launch-failure reason: the chosen board is too small; $bytes and $capacity are byte counts written as plain digits. Room: a paragraph.
error-image-too-large = Este cartucho tiene { $bytes } bytes, pero la placa seleccionada solo puede direccionar { $capacity } bytes. Elige una placa más grande en los ajustes de este juego.
# Context: Launch-failure reason: the chosen board needs a header that declares SRAM. The quoted text is the board's name in the board menu. Room: a paragraph.
error-board-mismatch = La placa de cartucho no encaja con este cartucho: "SRAM at the header's range" necesita una cabecera que declare SRAM. Elige otra placa en los ajustes de este juego.
# Context: Launch-failure reason: the console profile has no cartridge slot. Room: a paragraph.
error-no-native-interface = Este perfil de consola no tiene una interfaz nativa de cartuchos de Mega Drive.
# Context: Launch-failure reason: the XBAND modem image is not the USA one. Room: a paragraph.
error-xband-modem-image = La imagen del módem debe ser XBAND (EE. UU.).
# Context: Launch-failure reason: the game paired with XBAND uses an unsupported board. Room: a paragraph.
error-xband-game-board = El juego conectado al XBAND debe usar una placa lineal de Mega Drive admitida.
# Context: Launch-failure reason: the emulated console could not be built from the settings. Room: a paragraph.
error-machine-setup = No se pudo preparar la consola con la configuración actual. Revisa Ajustes → Máquina y Entrada, o devuélvelos a sus valores predeterminados.

## 32X CD firmware. $slot is a BIOS slot's name as the BIOS page shows it.

# Context: Launch-failure reason: a 32X CD firmware file is missing; $slot names it. Room: a paragraph.
error-x32cd-firmware-missing = Elige { $slot } en Ajustes → BIOS.
# Context: Launch-failure reason: the chosen 32X CD firmware file is unusable; $slot names it. Room: a paragraph.
error-x32cd-firmware-invalid = 32X CD no pudo usar el { $slot } seleccionado. Revisa el archivo en Ajustes → BIOS.
# Context: Launch-failure reason: a Japanese console board at 50 Hz has no Mega CD. Names the options Region and Console board and its choice Match the region. Room: a paragraph.
error-x32cd-unsupported-board = La placa japonesa a 50 Hz no tiene Mega CD, así que 32X CD no puede iniciarse. En Ajustes → General, elige otra región o ajusta Placa de la consola a Según la región.
# Context: Launch-failure reason: the Mega CD BIOS is for another region. $actual is the BIOS's region and $expected the console's: japan, usa or europe. Room: a paragraph.
error-x32cd-region-mismatch = La BIOS de Mega CD es de { $actual ->
        [japan] Japón
        [usa] EE. UU.
       *[europe] Europa
    }. Elige una BIOS de { $expected ->
        [japan] Japón
        [usa] EE. UU.
       *[europe] Europa
    } en Ajustes → BIOS.

## Game Boy / Game Boy Color firmware.

# Context: Launch-failure reason: Official boot ROM mode is selected, and the official boot ROM for $role was not found. $fallback is open or handover. Room: a paragraph.
error-gb-firmware-missing = { $fallback ->
        [open] No se encontró { $role }. Añade la imagen oficial en Ajustes → BIOS, o cambia ROM de arranque a Automático para jugar con la ROM abierta.
       *[handover] No se encontró { $role }. Añade la imagen oficial en Ajustes → BIOS, o cambia ROM de arranque a Automático para jugar sin volcado.
    }
# Context: Launch-failure reason: chosen Game Boy boot ROM has the wrong byte count; $role names it, $expected and $found are plain numbers. Room: a paragraph.
error-gb-firmware-wrong-length = El archivo seleccionado para { $role } mide { $found } bytes, pero se necesitan { $expected } bytes. Elige la imagen correcta en Ajustes → BIOS.
# Context: Launch-failure reason: chosen Game Boy boot ROM SHA-1 is not in the catalogue; $role names it. Room: a paragraph.
error-gb-firmware-unknown = El archivo seleccionado para { $role } no coincide con un SHA-1 conocido. Elige una imagen verificada en Ajustes → BIOS.
# Context: Launch-failure reason: chosen file belongs to another Game Boy boot ROM role; $role is expected, $found is actual. Room: a paragraph.
error-gb-firmware-wrong-role = Este archivo es { $found }, no { $role }. Elige la imagen correspondiente en Ajustes → BIOS.
# Context: Launch-failure reason: user chose Official boot ROM mode, but the selected file is the project open boot ROM; $role names it. Room: a paragraph.
error-gb-firmware-open-not-official = El archivo seleccionado para { $role } es la ROM de arranque abierta, pero el modo oficial está activo. Elige un volcado oficial en Ajustes → BIOS o cambia a Automático.
# Context: Launch-failure reason: chosen Game Boy boot ROM file could not be read; $role names it, $detail is the OS error. Room: a paragraph.
error-gb-firmware-unreadable = { -product-name } no pudo leer { $role }. Revisa el archivo en Ajustes → BIOS. { $detail }

## Atari Lynx boot ROM firmware.

# Context: Launch-failure reason: stock Atari Lynx cartridge opened without a verified 512-byte boot ROM; $slot names it. Room: a paragraph.
error-lynx-firmware-missing = No se encontró { $slot }. Elige la imagen verificada de 512 bytes en Ajustes → BIOS.
# Context: Launch-failure reason: chosen Atari Lynx boot ROM has the wrong byte count; $slot names it, $expected and $found are plain numbers. Room: a paragraph.
error-lynx-firmware-wrong-length = El archivo elegido para { $slot } mide { $found } bytes, pero se requieren { $expected } bytes. Elige la imagen correspondiente en Ajustes → BIOS.
# Context: Launch-failure reason: chosen Atari Lynx boot ROM SHA-1 is not in the catalogue; $slot names it. Room: a paragraph.
error-lynx-firmware-unknown = El archivo elegido para { $slot } no coincide con un resumen SHA-1 conocido. Elige una imagen verificada en Ajustes → BIOS.
# Context: Launch-failure reason: chosen Atari Lynx boot ROM file could not be read; $slot names it, $detail is the OS error. Room: a paragraph.
error-lynx-firmware-unreadable = { -product-name } no pudo leer { $slot }. Comprueba el archivo en Ajustes → BIOS. { $detail }

## Famicom Disk System BIOS firmware. $slot is the BIOS slot's name as the BIOS page shows it.

# Context: Launch-failure reason: Famicom Disk System disk opened without a verified 8,192-byte BIOS ROM; $slot names it. Room: a paragraph.
error-fds-firmware-missing = No se encontró { $slot }. Elige la imagen verificada de 8192 bytes en Ajustes → BIOS.
# Context: Launch-failure reason: chosen Famicom Disk System BIOS ROM has the wrong byte count; $slot names it, $expected and $found are plain numbers. Room: a paragraph.
error-fds-firmware-wrong-size = El archivo elegido para { $slot } mide { $found } bytes, pero se requieren { $expected } bytes. Elige la imagen correspondiente en Ajustes → BIOS.
# Context: Launch-failure reason: chosen Famicom Disk System BIOS ROM SHA-256 is not verified; $slot names it. Room: a paragraph.
error-fds-firmware-unverified = El archivo elegido para { $slot } no coincide con un resumen SHA-256 verificado. Elige una imagen verificada en Ajustes → BIOS.
# Context: Launch-failure reason: chosen Famicom Disk System BIOS ROM file could not be read; $slot names it, $detail is the OS error. Room: a paragraph.
error-fds-firmware-unreadable = { -product-name } no pudo leer { $slot }. Comprueba el archivo en Ajustes → BIOS. { $detail }

## Hosted libretro cores (E3.8-2).

# Context: Error dialog when a hosted libretro core binary could not be loaded; $detail is the technical error text. Room: a paragraph.
error-libretro-load-core = { -product-name } no pudo cargar el núcleo libretro. { $detail }
# Context: Error dialog when a hosted libretro core rejected a ROM file; $detail is the technical error text. Room: a paragraph.
error-libretro-load-game = El núcleo libretro no pudo cargar este archivo. { $detail }
# Context: Error dialog when no installed libretro core supports a file's extension; $extension is without leading dot. Room: a paragraph.
error-libretro-no-core = Ningún núcleo libretro instalado admite archivos .{ $extension }. Añade un núcleo en Ajustes → Núcleos Libretro.
# Context: Error dialog when a hosted libretro core fails ABI or capability checks; $detail is the technical error text. Room: a paragraph.
error-libretro-core-incompatible = Este núcleo libretro no es compatible con { -product-name }. { $detail }

## Atari 7800 launch and run failures.

# Context: Launch-failure reason: an Atari 7800 game opened without the console BIOS of its TV standard; $slot names it. Room: a paragraph.
error-a7800-bios-missing = No se encontró { $slot }. Elígela en Ajustes → BIOS.
# Context: Launch-failure reason: the file chosen for an Atari 7800 firmware slot is not that image; $slot names it. Room: a paragraph.
error-a7800-bios-wrong = El archivo elegido para { $slot } no es la imagen esperada. Elige una verificada en Ajustes → BIOS.
# Context: Launch-failure reason: several files could be an Atari 7800 BIOS; $slot names the slot. Room: a paragraph.
error-a7800-bios-ambiguous = Más de un archivo de la carpeta de BIOS podría ser { $slot }. Elige uno en Ajustes → BIOS.
# Context: Launch-failure reason: the High Score Cartridge is plugged in and its ROM is missing; $slot names the ROM. Room: a paragraph.
error-a7800-hsc-missing = No se encontró { $slot }. Elígela en Ajustes → BIOS, o desactiva High Score Cartridge en los ajustes.
# Context: Launch-failure reason: the file opened as an Atari 7800 game is a BIOS or High Score Cartridge ROM. Room: a paragraph.
error-a7800-firmware-image = Este archivo es una BIOS de consola o la ROM del High Score Cartridge, no un juego.
# Context: Launch-failure reason: an Atari 7800 cartridge header is damaged or names unknown hardware. Room: a paragraph.
error-a7800-header = La cabecera del cartucho está dañada o menciona hardware que { -product-name } no conoce.
# Context: Launch-failure reason: an Atari 7800 cartridge uses hardware that is not emulated yet. Room: a paragraph.
error-a7800-unsupported = Este cartucho usa hardware que { -product-name } todavía no admite.
# Context: Launch-failure reason: an Atari 7800 file has a size no supported cartridge board can hold. Room: a paragraph.
error-a7800-no-layout = Ninguna placa de cartucho admitida por { -product-name } encaja con un archivo de este tamaño.
# Context: Launch-failure reason: an Atari 7800 file's header and the cartridge database name different boards. Room: a paragraph.
error-a7800-conflict = La cabecera del archivo y la base de datos de cartuchos no coinciden sobre la placa. Elige una en la sección Cartucho de los ajustes del juego.
# Context: Error shown when the Atari 7800's own BIOS rejects the cartridge and locks Atari 2600 mode. Room: a paragraph.
error-a7800-signature-refused = La BIOS de la consola rechazó este cartucho y pasó al modo Atari 2600, así que el juego no puede funcionar. El archivo puede estar dañado o sin firma; solo la BIOS NTSC comprueba una firma.
# Context: Error shown when a running Atari 7800 game switches the console to Atari 2600 video. Room: a paragraph.
error-a7800-2600-video = El juego cambió la consola al vídeo de Atari 2600, así que no puede continuar como juego de Atari 7800.
# Context: Message when foreign code changed the floating-point mode and the session refused to go on. Room: a paragraph.
error-float-mode = Otro programa o controlador cambió la forma en que esta aplicación hace los cálculos, así que el juego se detuvo antes de que fallara. Rebobina o carga un estado guardado. Si vuelve a ocurrir, reinicia { -product-name }.

## PC Engine CD.

# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-japan-only = Este equipo de CD solo existe para la PC Engine japonesa. Pon la consola en PC Engine o en Automático.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-super-japan-only = La unidad Super CD-ROM² solo se fabricó para la PC Engine japonesa. Para una TurboGrafx-16, elige el lector Duo o TurboGrafx-CD.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-lt-japan-only = La PC Engine LT es una consola japonesa. Pon la consola en PC Engine o en Automático.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-duo-supergrafx = No existe una Duo con hardware SuperGrafx. Elige otro lector de CD u otra consola.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-arcade-duo-needs-super-cd = La Arcade Card Duo necesita una unidad Super CD-ROM² o una Duo. Cambia el lector de CD o usa la Arcade Card Pro.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-gex-turbografx = Las tarjetas de Games Express no funcionan con la unidad TurboGrafx-CD. Usa Super CD-ROM² o una Duo.
# Context: Launch-failure reason: the needed PC Engine CD boot card has no file; $card names it. Room: a paragraph.
pce-cd-card-missing = { $card } no está entre tus archivos de BIOS. Añádela en Ajustes → BIOS.
# Context: Launch-failure reason: the chosen boot card file cannot be used; $card names the card, $reason says what is wrong. Room: a paragraph.
pce-cd-card-invalid = El archivo elegido para { $card } no se puede usar. { $reason }
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-arcade-slot-occupied = La Arcade Card usa la ranura de tarjetas, que ya está ocupada.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-start-failed = No se pudo iniciar el CD de PC Engine con este equipo.
# Context: Launch-failure reason: a Games Express card was chosen for a disc of another publisher. Room: a paragraph.
pce-cd-gex-other-disc = Este disco no es de Games Express. Pon la System Card de CD en Automática.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-gex-conflicting-disc = Este disco contiene datos de arranque de Games Express y con licencia, así que no se puede elegir una tarjeta de Games Express.
# Context: Note in the hardware summary of a started PC Engine CD when the Tennokoe 2 setting is ignored. Room: one line.
pce-cd-tennokoe-unplugged = Tennokoe 2 está desconectada: la unidad de CD usa su puerto.
# Context: Short notice after a PC Engine save memory was written to a file.
pce-save-exported = Guardado exportado
# Context: Short notice after a PC Engine save memory was replaced by a file.
pce-save-imported = Guardado importado
# Context: Error when a PC Engine save memory cannot take an imported file. Room: a paragraph.
pce-save-import-refused = La memoria no se sustituyó. Si cargaste un estado o si otro programa cambió el archivo de guardado, vuelve a iniciar el juego primero.
# Context: Error when a save memory import is refused because Hardcore or integrity mode is on.
pce-save-import-integrity = No se puede importar la memoria de guardado en modo Hardcore.
# Context: Error when a save memory is exported over the file the running game writes.
pce-save-export-live = Ese es el archivo en el que guarda el juego en marcha. Elige otro nombre o carpeta.
# Context: Error when an imported save file has the wrong length; $expected and $actual are byte counts.
pce-save-wrong-size = El archivo tiene { $actual } bytes; esta memoria tiene { $expected } bytes.
# Context: Short notice after card strips were sent to the e-Reader; $count is the number of strips.
ereader-card-queued = { $count ->
    [one] Banda de la tarjeta lista. Escanéala en el e-Reader.
   *[other] { $count } bandas listas. Escanéalas en orden en el e-Reader.
    }
# Context: Error when the chosen file is not an e-Reader card image.
ereader-card-invalid = Este archivo de tarjeta del e-Reader no se puede usar.
# Context: Error when the running session does not accept a card.
ereader-card-refused = No se escaneó la tarjeta. No se pueden escanear tarjetas en modo Hardcore ni durante una película.
# Context: Error when the e-Reader has no room for more card strips.
ereader-card-queue-full = El e-Reader ya tiene el máximo de bandas en cola. Escanea algunas primero.

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Launch-failure reason: an Atari 5200 game needs the console's BIOS and none was found; $slot names it. Room: a paragraph.
error-a5200-bios-missing = No se ha encontrado { $slot }. Elige tu copia en Ajustes → BIOS.
# Context: Launch-failure reason: the chosen Atari 5200 BIOS file cannot be used; $slot names it, $detail is the program's error. Room: a paragraph.
error-a5200-bios-unusable = { -product-name } no ha podido usar { $slot }. Revisa el archivo en Ajustes → BIOS. { $detail }
# Context: Launch-failure reason: an incomplete Atari 5200 .car file. Room: a paragraph.
error-a5200-cart-truncated = Este archivo está incompleto. Consigue una copia completa del juego.
# Context: Launch-failure reason: the cartridge type saved for this game does not match the file. Auto is the menu choice. Room: a paragraph.
error-a5200-cart-wrong-choice = El tipo de cartucho elegido para este juego no encaja con el archivo. En los ajustes del juego, pon Tipo de cartucho en Auto.
# Context: Launch-failure reason: the file is not the size of any Atari 5200 cartridge; $bytes is the size in bytes as plain digits. Room: a paragraph.
error-a5200-cart-size = Este archivo ocupa { $bytes } bytes, que no es el tamaño de un cartucho de Atari 5200.
# Context: Cartridge page status: the file fits two kinds of cartridge and none is chosen yet. Room: a paragraph.
error-a5200-cart-ambiguous = Este archivo encaja en dos tipos de cartucho. Elige el tipo en los ajustes del juego.

## Game Boy Advance BIOS failures.

# Context: Launch failure: the Game Boy Advance BIOS dump was asked for but not found; $slot is the BIOS slot name. Room: two lines.
error-gba-bios-missing = No se encontró { $slot }. Elige tu volcado de 16 KiB en Ajustes → BIOS, o cambia BIOS a Automático o BIOS abierta.
# Context: Launch failure: the BIOS file has the wrong size; $slot is the slot name, $found and $expected are byte counts. Room: two lines.
error-gba-bios-wrong-length = El archivo elegido para { $slot } mide { $found } bytes, pero se requieren { $expected } bytes. Elige la imagen correspondiente en Ajustes → BIOS.
# Context: Launch failure: the BIOS file is not a known dump; $slot is the slot name. Room: two lines.
error-gba-bios-unknown = El archivo elegido para { $slot } no coincide con un resumen SHA-1 conocido. Elige una imagen verificada en Ajustes → BIOS.
# Context: Launch failure: the BIOS file could not be read; $slot is the slot name, $detail the system's error text. Room: two lines.
error-gba-bios-unreadable = { -product-name } no pudo leer { $slot }. Comprueba el archivo en Ajustes → BIOS. { $detail }
# Context: Under a GBA cheat in the cheats panel: how many code lines it has.
cheats-gba-lines = { $count ->
    [one] { $count } línea
   *[other] { $count } líneas
    }
# Context: Under a GBA cheat: a line of its code list that does nothing; $note is English text from the decoder.
cheats-gba-note = Línea { $line }: { $note }
# Context: Error when a GBA cheat list cannot be installed; $reason completes the sentence.
cheats-gba-refused = Los códigos no se aplicaron: { $reason }
# Context: Reason completing cheats-gba-refused.
cheats-gba-too-many = hay demasiados códigos activados.
# Context: Reason completing cheats-gba-refused.
cheats-gba-session = la sesión actual no acepta trucos (modo Hardcore o una película).

## Atari Jaguar and Jaguar CD (issue #718).

# Context: Launch-failure reason: no Jaguar boot ROM. Room: a paragraph.
jaguar-need-boot = No se encontró la ROM de arranque de Jaguar. Elígela en Ajustes → BIOS.
# Context: Launch-failure reason: the chosen boot ROM file does not match the Boot ROM setting. Room: a paragraph.
jaguar-wrong-boot = El archivo elegido para la ROM de arranque de Jaguar en Ajustes → BIOS no coincide con la opción ROM de arranque. Elige allí una imagen verificada que coincida o pulsa Usar carpeta para que se busque automáticamente.
# Context: Launch-failure reason: no Jaguar DSP wave table ROM. Room: a paragraph.
jaguar-need-wave = No se encontró la ROM de ondas del DSP de Jaguar. Elígela en Ajustes → BIOS.
# Context: Launch-failure reason: the chosen DSP wave ROM file is another image. Room: a paragraph.
jaguar-wrong-wave = El archivo elegido para la ROM de ondas del DSP de Jaguar no es la imagen esperada. Elige una verificada en Ajustes → BIOS.
# Context: Launch-failure reason: no Jaguar CD BIOS. Room: a paragraph.
jaguar-need-cd-bios = No se encontró la BIOS de Jaguar CD. Elígela en Ajustes → BIOS.
# Context: Launch-failure reason: the chosen Jaguar CD BIOS file does not match the CD BIOS setting. Room: a paragraph.
jaguar-wrong-cd-bios = El archivo elegido para la BIOS de Jaguar CD no coincide con la opción BIOS del CD. Elige una imagen verificada en Ajustes → BIOS.
# Context: Launch-failure reason: a developer boot ROM was combined with the retail CD BIOS. Room: a paragraph.
jaguar-need-developer-bios = La ROM de arranque elegida necesita la BIOS de CD de desarrollo. En los ajustes de este juego, pon BIOS del CD en Desarrollo o elige otra ROM de arranque.
# Context: Status line naming the running console: console name, TV standard, boot ROM. Room: one line.
jaguar-board-full = { $console } · { $region } · { $boot }
# Context: Launch-failure reason and settings line: the file is not a Jaguar cartridge image. Room: a paragraph.
jaguar-cartridge-invalid = Este archivo no es una imagen de cartucho de Jaguar utilizable.
# Context: Game settings, cartridge line; $size is a whole number of megabytes. Room: ~32 characters.
jaguar-cartridge-size = Cartucho de { $size } MB
# Context: Error when a file is chosen for a Jaguar BIOS slot it does not fit; $role is the slot name. Room: a paragraph.
jaguar-bios-invalid = Este archivo no sirve como { $role }.
# Context: Launch-failure reason: a firmware file could not be read; $role is the slot name. Room: a paragraph.
jaguar-bios-unreadable = { -product-name } no pudo leer: { $role }. Comprueba el archivo en Ajustes → BIOS.
# Context: Error: the chosen path is a folder or a device, not a file. Room: a paragraph.
jaguar-bios-not-a-file = La ruta elegida no es un archivo.
# Context: BIOS settings row, description of the console boot ROM. Room: one line.
jaguar-bios-boot-detail = ROM de arranque de la consola, 128 KiB: Series K, Model M o un Stubulator. Con ROM de arranque en Automática y sin ningún archivo elegido ni encontrado, los cartuchos se inician con la de TopEmu, salvo en modo Hardcore.
# Context: BIOS settings row, description of the DSP wave table ROM. Room: one line.
jaguar-bios-wave-detail = ROM de tablas de onda del DSP, 4 KiB, necesaria para iniciar cualquier juego de Jaguar.
# Context: BIOS settings row, description of the retail Jaguar CD BIOS. Room: one line.
jaguar-bios-cd-detail = BIOS de la unidad de CD comercial, 256 KiB, necesaria para los juegos de Jaguar CD.
# Context: BIOS settings row, description of the developer Jaguar CD BIOS. Room: one line.
jaguar-bios-cd-developer-detail = BIOS de la unidad de CD de desarrollo, 256 KiB; se usa cuando BIOS del CD está en Desarrollo.
# Context: BIOS settings row, description of the Memory Track cartridge image. Room: one line.
jaguar-bios-memory-track-detail = Programa del cartucho de guardado Memory Track. Opcional; lo usa Jaguar CD.
# Context: BIOS settings row status: an optional file that was not chosen. Room: ~28 characters.
jaguar-bios-optional = Opcional · ninguno elegido
# Context: BIOS settings row status: a required file that was not found. Room: ~28 characters.
jaguar-bios-not-found = No encontrado
# Context: Launch-failure reason: the disc image lost its session layout. Room: a paragraph.
jaguar-disc-flattened = Esta imagen no conserva las dos sesiones de un Jaguar CD, así que la consola no puede arrancarla. Es lo que ocurre con un CHD aplanado; usa el volcado CUE/BIN del que salió.
# Context: Launch-failure reason: the session layout of the disc image is ambiguous. Room: a paragraph.
jaguar-disc-ambiguous = La disposición de sesiones de esta imagen admite más de una lectura. Usa un volcado CUE/BIN que marque sus sesiones.
# Context: Launch-failure reason: the session layout of the disc image contradicts its tracks. Room: a paragraph.
jaguar-disc-contradictory = La disposición de sesiones de esta imagen contradice sus pistas. Usa un volcado verificado del disco.
# Context: Appended to the launch failure of a disc that looks like a plain audio CD. Room: a paragraph.
jaguar-disc-flattened-hint = Si es un juego de Jaguar CD, la imagen ha perdido su disposición de sesiones (CHD aplanado); usa el volcado CUE/BIN.
# Context: System name in launch messages, saved games and the library. A product name.
jaguar-console = Jaguar
# Context: System name for a Jaguar with the CD unit. A product name.
jaguar-cd-console = Jaguar CD
# Context: Name of the console's own controller in the controller settings.
jaguar-standard-pad = Mando de Jaguar
# Context: Jaguar controller port device list: nothing is plugged in. Room: one line.
jaguar-port-empty = Nada conectado
# Context: Jaguar controller port device list: four-player adapter. Room: one line.
jaguar-team-tap = Team Tap
# Context: Jaguar controller port device list: spinner controller. Room: one line.
jaguar-rotary = Mando giratorio
# Context: Jaguar controller port device list: spinner controller that games can detect. Room: one line.
jaguar-rotary-identified = Mando giratorio (detectable)
# Context: Jaguar controller port device list: Atari ST computer mouse with its adapter. Room: one line.
jaguar-mouse-st = Ratón de Atari ST
# Context: Jaguar controller port device list: Amiga computer mouse with its adapter. Room: one line.
jaguar-mouse-amiga = Ratón de Amiga
# Context: Jaguar controller port device list: Amiga computer mouse plugged into an Atari ST mouse adapter. Room: one line.
jaguar-mouse-amiga-st-adapter = Ratón de Amiga en adaptador ST
# Context: Command-line usage printed when the Jaguar options are wrong. Keep every option name as it is.
-jaguar-launch-options = topemu --jaguar --console ARCHIVO --wave ARCHIVO [--cart ARCHIVO] [--boot k|m|stub93|stub94|open|topemu] [--cd ARCHIVO] [--cd-eeprom ARCHIVO] [--memory-track atmel|amd] [--cd-boot retail|developer] [--region ntsc|pal] [--cd-speed native|1x|2x] [--clock-scale 1/1|5/4] [--idle-loop-skip off|on] [--sideload ARCHIVO --sideload-ready 0xPC]
# Context: Jaguar cartridge and CD command-line help. Keep the profile keys literal. The exact-only form is for builds without Fastest.
jaguar-launch-usage = { -jaguar-launch-options } [--execution-profile exact|fast]
    .exact-only = { -jaguar-launch-options } [--execution-profile exact]
# Context: Launch error. $role is the file's purpose, $path its location and $error the system's reason.
jaguar-launch-read = No se pudo leer { $role } desde { $path }. { $error }
# Context: Launch error when the chosen console and expansion ROMs do not belong together. All three values are names.
jaguar-firmware-pairing = { $profile } no puede usar el firmware de consola { $console } con la expansión { $expansion }.
# Context: First sentence of the two firmware errors below. $role is the ROM's purpose, $image its name, $length its size.
jaguar-firmware-expected = { $profile } necesita { $role } ({ $image }, { $length } bytes)
# Context: Launch error when a required ROM was not chosen. $expected is the sentence above.
jaguar-firmware-missing = { $expected }. No se proporcionó la imagen.
# Context: Launch error when a ROM file is not the expected one. $expected is the sentence above, $hash a SHA-1.
jaguar-firmware-mismatch = { $expected }. La imagen proporcionada tiene { $length } bytes y SHA-1 { $hash }.
# Context: Launch error for every other reason. $error is a technical text in English.
jaguar-start-failed = No se pudo iniciar Jaguar. { $error }
# Context: Launch error when the CD unit's EEPROM file has the wrong size.
jaguar-cd-eeprom-size = La imagen de la EEPROM de Jaguar CD debe tener exactamente 128 bytes.
# Context: Launch error for a fixed CD speed. Names the option CD data speed and its value Guest-controlled.
jaguar-cd-speed-unqualified = Una velocidad fija de CD requiere un firmware de Jaguar CD verificado para ello. Pon Velocidad de datos del CD en Controlada por el juego para continuar.
# Context: Message when a saved state does not fit the running game, on any system without its own message. $slot is the slot number. Room: a sentence.
state-machine-mismatch = La ranura { $slot } no sirve para este juego tal como se ejecuta ahora. Se guardó con otra versión del juego, otros ajustes de la máquina o una versión anterior de TopEmu.
# Context: Message when a saved state belongs to another machine setup. $slot is the slot number.
jaguar-state-machine-mismatch = El slot { $slot } requiere la placa, el firmware, el soporte y los ajustes de máquina originales de Jaguar.
# Context: Message when a saved state needs other save files. EEPROM and Memory Track are save devices.
jaguar-state-save-mismatch = El slot { $slot } requiere las imágenes de EEPROM y Memory Track del inicio de la sesión original.
# Context: Message when a saved state cannot be read. $slot is the slot number.
jaguar-state-invalid = No se pudo cargar el slot { $slot }: el estado de Jaguar no es válido o está dañado.
# Context: Reason why a verified run cannot start: the CD data speed option is changed.
jaguar-claim-cd-speed = Las declaraciones de integridad requieren que el juego controle la velocidad de datos del CD.
# Context: Reason why a verified run cannot start: the console clock option is changed.
jaguar-claim-clock-scale = Las declaraciones de integridad requieren el reloj original de Jaguar.
# Context: Reason why a verified run cannot start: the idle-loop skip option is on.
jaguar-claim-idle-loop = Las declaraciones de integridad requieren que la omisión de bucles inactivos de Jaguar esté desactivada.
# Context: Reason why a verified run cannot start with this firmware and game.
jaguar-claim-unqualified = Esta combinación de firmware y disco o cartucho de Jaguar aún no se ha verificado para declaraciones de integridad.

## Atari Jaguar, strings from earlier issues of the epic.

# Context: Window and library label of a session running an uploaded homebrew program; $console is the console name. Room: one line.
jaguar-sideload-session = { $console } · programa de desarrollo
# Context: Launch-failure reason: RetroAchievements Hardcore mode is on. "Hardcore" is that service's mode name. Room: a paragraph.
jaguar-sideload-integrity = Un programa de desarrollo no puede ejecutarse en el modo Hardcore de RetroAchievements. Desactiva Hardcore para usarlo.
# Context: Launch-failure reason for an uploaded Jaguar program file. Room: a paragraph.
jaguar-sideload-too-large = El archivo ejecutable es demasiado grande.
# Context: Launch-failure reason. ABS, COFF and JagServer are file format names. Room: a paragraph.
jaguar-sideload-unrecognized = El archivo no es un ejecutable ABS, COFF ni JagServer.
# Context: Launch-failure reason for an uploaded Jaguar program file. Room: a paragraph.
jaguar-sideload-truncated = El archivo ejecutable es más corto de lo que indica su cabecera.
# Context: Launch-failure reason for an uploaded Jaguar program file. Room: a paragraph.
jaguar-sideload-layout = El ejecutable usa una disposición que no es compatible.
# Context: Launch-failure reason. DRAM is the console's main memory. Room: a paragraph.
jaguar-sideload-range = El programa no cabe en los 2 MiB de DRAM de la consola ni en el espacio del cartucho que sigue a la cabecera de arranque.
# Context: Launch-failure reason for an uploaded Jaguar program file. Room: a paragraph.
jaguar-sideload-entry = La dirección de inicio del programa es impar o está fuera del programa cargado.
# Context: Launch-failure reason. stub93, stub94 and open are command-line values, never translated. Room: a paragraph.
jaguar-sideload-firmware = Un programa de desarrollo necesita una ROM de arranque de desarrollo: --boot stub93, stub94 u open.
# Context: Launch-failure reason. --sideload-ready is a command-line flag, never translated. Room: a paragraph.
jaguar-sideload-ready-pc = La dirección de --sideload-ready debe ser una dirección par de 24 bits.

## Patches and ROM overlays (ADR-0043). A ROM overlay is a pack that changes
## a cartridge image. Names between ` marks are keys of the pack's manifest.

# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the file is not a patch of a known format. Room: one line.
error-patch-format = El formato del parche no es compatible.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the file is not of the format it was listed as. Room: one line.
error-patch-other-format = El parche no coincide con el formato indicado.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the patch file is cut short. Room: one line.
error-patch-incomplete = El parche está incompleto.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: damaged data; $reason is a technical detail in English. Room: two lines.
error-patch-invalid = El parche contiene datos no válidos ({ $reason }).
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: $feature is a technical feature name in English. Room: two lines.
error-patch-unsupported = El parche usa una función no compatible: { $feature }.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the patch points outside the ROM. Room: one line.
error-patch-offset = El parche se refiere a una posición no válida.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the result is over the size limit. Room: one line.
error-patch-too-large = La ROM parcheada es demasiado grande.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: out of memory. Room: one line.
error-patch-memory = No hay memoria suficiente para aplicar este parche.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the ROM has another size than the patch expects. Room: one line.
error-patch-size = El tamaño de la ROM no coincide con el parche.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the patch file is damaged; $algorithm is CRC32 or SHA-1, for example. Room: one line.
error-patch-check-patch = El parche no superó la comprobación { $algorithm }.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the player's ROM is not the one the patch was made for; $algorithm is CRC32 or SHA-1, for example. Room: one line.
error-patch-check-base = Tu ROM no es la que necesita este parche (comprobación { $algorithm }).
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the result is wrong; $algorithm is CRC32 or SHA-1, for example. Room: one line.
error-patch-check-result = La ROM parcheada no superó la comprobación { $algorithm }.
# Context: ROM overlay failure, after the pack's name and a colon: it is a graphics pack. Room: one line.
error-overlay-graphics = Este es un paquete de gráficos. No cambia la ROM.
# Context: ROM overlay failure, after the pack's name and a colon: it changes a disc. Room: one line.
error-overlay-needs-disc = Este overlay es para un disco, no para una ROM.
# Context: ROM overlay failure, after the pack's name and a colon: $found is the SHA-1 of the player's ROM, $listed the SHA-1s and titles it accepts, separated by commas. Room: a paragraph.
error-overlay-other-rom = Este overlay es para otra ROM. La tuya es { $found }. Indica: { $listed }.
# Context: ROM overlay failure, after the pack's name and a colon: a change is past the end of the ROM. $path is a file, $line a line of pack.toml, $end and $length hexadecimal positions. Room: a paragraph.
error-overlay-past-end = { $path } (línea { $line }) termina en { $end }, después del final de la ROM ({ $length }). Pon `grow = true` en `[overlay]` para alargar la ROM.
# Context: ROM overlay failure, after the pack's name and a colon: one patch file of the pack failed. $path is the file, $reason one of the patch failures above. Room: a paragraph.
error-overlay-patch = No se puede aplicar { $path }. { $reason }
# Context: ROM overlay failure, after the pack's name and a colon: $system is a console's name. Room: two lines.
error-overlay-not-mega-drive = `md-checksum` es para cartuchos de Mega Drive. Esta ROM se inicia como { $system }.
# Context: ROM overlay failure, after the pack's name and a colon: the ROM file is in a format of a copier. Room: two lines.
error-overlay-not-plain = `md-checksum` necesita una imagen de ROM simple. Esta está intercalada, tiene los bytes intercambiados o una cabecera de copiador.
# Context: ROM overlay failure, after the pack's name and a colon: $length is the size of the result in bytes. Room: two lines.
error-overlay-no-checksum = `md-checksum` necesita un tamaño par y espacio para la cabecera del cartucho. El resultado tiene { $length } bytes.
# Context: ROM overlay failure, after the pack's name and a colon: $expected and $found are SHA-1 checksums. Room: a paragraph.
error-overlay-other-result = El resultado no es el que espera este overlay. La ROM o los archivos del paquete han cambiado. Se esperaba { $expected } y se obtuvo { $found }.

## Media attached to a game (ADR-0066).

# Context: Launch-failure reason: media attached to this game were not found; $media lists them, each on its own line as error-attached-medium. Buttons: error-action-choose-attached and error-action-start-without. Room: a paragraph and the list.
error-attached-missing =
    Este juego se configuró con medios que no están en la biblioteca:
    { $media }
    Elige el archivo o inicia sin él. Al iniciar sin él, la ranura queda vacía.
# Context: One medium in error-attached-missing; $slot is the slot's name, $size a plain number, $digest hexadecimal, $scheme tells a SHA-256 of the whole file from a fingerprint of a disc. Room: two lines.
error-attached-medium = { $slot }, { $size } bytes, { $scheme ->
        [fingerprint] huella
       *[sha256] SHA-256
    } { $digest }
# Context: Launch-failure reason: the stored setting that says what is in this slot cannot be read; $slot is the slot's name. Room: a paragraph.
error-attached-unreadable = No se puede leer el ajuste de «{ $slot }». Vuelve a elegir su contenido en la página del juego.
# Context: Launch-failure dialog button: open a file dialog for the missing medium. Room: ~20 characters.
error-action-choose-attached = Elegir el archivo…
# Context: Launch-failure dialog button: empty the slot and start the game. Room: ~20 characters.
error-action-start-without = Iniciar sin él

## Firmware catalogue (ADR-0091). A family's machine, model, role and revision names are in its own file.

# Context: A console in the firmware messages below: $machine is a brand such as “Pippin”, $model a model such as “Atmark”, $region a place such as “Japan”. Room: ~40 characters.
error-firmware-catalogue-board = { $machine } { $model } ({ $region })
# Context: Takes the place of $revision in the firmware messages below when no revision was chosen. Room: ~30 characters.
error-firmware-catalogue-any-revision = cualquier revisión conocida
# Context: Launch-failure reason: a firmware file is missing; $board is error-firmware-catalogue-board, $role a part of the firmware such as “lane 4”, $revision a revision such as “ROM 1.0”. Room: a paragraph.
error-firmware-catalogue-missing = { $board } necesita { $role } para { $revision }. Añade el archivo que falta en Ajustes → BIOS.
# Context: Launch-failure reason: the firmware files belong to different revisions; $board is error-firmware-catalogue-board, $role a part of the firmware such as “lane 4”, $revision a revision such as “ROM 1.0”, $other the revision of the file that was found. Room: a paragraph.
error-firmware-catalogue-conflict = { $board } necesita { $role } para { $revision }, pero el archivo encontrado es de { $other }. No se pueden mezclar archivos de revisiones distintas. Añade el archivo correcto en Ajustes → BIOS.
# Context: Launch-failure reason: the file chosen for a part of the firmware is another one; $board is error-firmware-catalogue-board, $role a part of the firmware such as “lane 4”, $revision a revision such as “ROM 1.0”. Room: a paragraph.
error-firmware-catalogue-mismatch = { $board } no puede usar el archivo elegido para { $role }: no es el de { $revision }. Elige el archivo correcto en Ajustes → BIOS.
# Context: Launch-failure reason: a file was chosen for a part that this revision does not have; $board is error-firmware-catalogue-board, $role a part of the firmware such as “lane 4”, $revision a revision such as “ROM 1.0”. Room: a paragraph.
error-firmware-catalogue-unknown-role = { $board } no tiene lugar para { $role } con { $revision }. Quita ese archivo en Ajustes → BIOS.
# Context: Launch-failure reason: the console cannot use the chosen firmware; $board is error-firmware-catalogue-board, $revision a revision such as “ROM 1.0”. Room: a paragraph.
error-firmware-catalogue-unsupported = { $board } no puede iniciarse con { $revision }. Elige otra revisión y revisa sus archivos en Ajustes → BIOS.
# Context: Launch-failure reason: the program's own firmware list is wrong, not the player's files; $board is error-firmware-catalogue-board, $revision a revision such as “ROM 1.0”. Room: a paragraph.
error-firmware-catalogue-invalid = { -product-name } tiene una entrada de firmware incorrecta para { $board }, { $revision }. Tus archivos de Ajustes → BIOS no son la causa. Copia los detalles e informa del problema.
# Context: Region of a console, $region in error-firmware-catalogue-board. Room: ~20 characters.
firmware-region-japan = Japón
# Context: Region of a console, $region in error-firmware-catalogue-board. Room: ~20 characters.
firmware-region-usa = EE. UU.
# Context: Region of a console, $region in error-firmware-catalogue-board. Room: ~20 characters.
firmware-region-europe-canada = Europa y Canadá
