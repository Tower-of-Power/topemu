# SPDX-License-Identifier: MPL-2.0
### Spanish (es) translation of locales/en-US/settings.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

## Footer row, under every page.

# Context: Settings footer and first-run screen, label beside the language picker. Room: ~12 characters.
settings-language-label = Idioma
    .tooltip = El idioma de los menús y mensajes. Automático sigue el idioma del sistema.
# Context: Language picker entry that follows the system; $language is the name of the language it resolved to, in that language (for example "English"). Room: ~24 characters.
settings-language-auto = Automático ({ $language })
# Context: Language picker, badge after a language whose translation is a preview (machine-assisted or incomplete). Room: ~10 characters.
settings-language-preview = Vista previa
# Context: Language picker tooltip line, added while a preview translation is chosen: what a preview translation is. Room: ~90 characters.
settings-language-preview-note = Las traducciones en vista previa son borradores asistidos por máquina que aún no ha revisado un hablante nativo.
# Context: Settings footer, primary button that closes the window. Changes are already applied. Room: ~10 characters.
settings-done = Hecho

## Window title and scope chip. Migrated in UX-B1.

# Context: Settings window heading and accessible dialog name. Room: ~16 characters.
settings-title = Ajustes
# Context: Chip beside the Settings heading when the window edits emulator-wide settings. Room: ~10 characters.
settings-scope-global = Global

## Controls tab: player cards (UX-A10). One card per console port.

# Context: Controls tab, heading of a player's card; $number is the console port, from 1. Room: ~12 characters.
controls-player-title = Jugador { $number }
# Context: Controls tab, player card: a physical controller by the host's number, from 1. Room: ~16 characters.
controls-pad-controller = Mando { $number }
# Context: Controls tab, player card: $controller is "Controller 2", $name the name the device reports. Room: ~48 characters.
controls-pad-named = { $controller } · { $name }
# Context: Controls tab, player card's controller line; $controller names the controller, $status is Connected or Disconnected. Room: ~64 characters.
controls-pad-line = { $controller } · { $status }
# Context: Controls tab, player card: the assigned controller is plugged in. Room: ~14 characters.
controls-pad-connected = Conectado
# Context: Controls tab, player card: the assigned controller is unplugged; also a warning chip. Room: ~14 characters.
controls-pad-disconnected = Desconectado
# Context: Controls tab, player card when no binding row names a controller. Room: ~28 characters.
controls-pad-none = Ningún mando asignado
# Context: Controls tab, player card chip: the pad wears A B X Y letters with A at the bottom. Brand-neutral wording. Room: ~20 characters.
controls-pad-family-xbox = Etiquetas estilo Xbox
# Context: Controls tab, player card chip: the pad wears cross, circle, square and triangle. Room: ~20 characters.
controls-pad-family-playstation = Etiquetas de formas
# Context: Controls tab, player card chip: the pad wears letters with A on the right and B at the bottom. Room: ~20 characters.
controls-pad-family-switch = Etiquetas estilo Switch
# Context: Controls tab, player card chip: unknown labels, so buttons are named by position. Room: ~20 characters.
controls-pad-family-generic = Nombres por posición
# Context: Controls tab, player card button: the next controller button pressed plays for this player. Room: ~18 characters.
controls-assign = Asignar pulsando
# Context: Controls tab, accessible name of the Assign by press button; $player is "Player 1". Not shown.
controls-assign-for = Asigna un mando a { $player } pulsando uno de sus botones
# Context: Controls tab, live note while waiting for a controller press; $player is "Player 1". Room: one line.
controls-assign-listening = Pulsa cualquier botón del mando para { $player }. Escape cancela.
# Context: Controls tab, note after Assign by press; $controller is "Controller 2", $player is "Player 1". Room: one line.
controls-assign-done = { $controller } juega ahora como { $player }.
# Context: Controls tab, note after Escape during Assign by press; $player is "Player 1". Room: one line.
controls-assign-cancelled = Cancelado. { $player } conserva su mando.
# Context: Controls tab, note when the port has no controller rows to move; $player is "Player 1". Room: one line.
controls-assign-no-rows = { $player } aún no tiene botones del mando. Usa antes Configurar todos los botones.
# Context: Controls tab, player card button; $other is "Player 2". Room: ~22 characters.
controls-swap = Intercambiar con { $other }
# Context: Controls tab, accessible name of the Swap button; $player and $other are "Player 1" and "Player 2". Not shown.
controls-swap-for = Intercambia los mandos de { $player } y { $other }
# Context: Controls tab, note after a swap; $first and $second are "Player 1" and "Player 2". Room: one line.
controls-swap-done = { $first } y { $second } intercambiaron sus mandos.
# Context: Controls tab, note when one of the two players has no controller rows, so a swap changes nothing. Room: one line.
controls-swap-nothing = Nada que intercambiar: ambos jugadores necesitan un mando.
# Context: Controls tab, player card button that starts a step-by-step capture of every button. Room: ~22 characters.
controls-guided-start = Configurar todos los botones
# Context: Controls tab, accessible name of Set up all buttons; $player is "Player 1". Not shown.
controls-guided-start-for = Configurar todos los botones de { $player }
# Context: Controls tab, guided setup prompt; $step and $total count the steps, $action is the pad button ("Start"). Room: one line.
controls-guided-step = Paso { $step } de { $total }: pulsa la tecla o el botón del mando para { $action }.
# Context: Controls tab, guided setup button: return to the previous button. Room: ~10 characters.
controls-guided-back = Atrás
# Context: Controls tab, guided setup button: leave this button as it is. Room: ~10 characters.
controls-guided-skip = Omitir
# Context: Controls tab, guided setup button: stop the setup, keeping what was set. Room: ~10 characters.
controls-guided-cancel = Cancelar
# Context: Controls tab, note when the guided setup ends; $set and $skipped count buttons. Room: one line.
controls-guided-done = Configuración terminada: { $set } asignados, { $skipped } omitidos.
# Context: Controls tab, note when the guided setup is cancelled. Room: one line.
controls-guided-cancelled = Configuración cancelada. Se conservan los botones ya asignados.
# Context: Controls tab, toggle button that lights the row of each key or button pressed. Room: ~16 characters.
controls-test-mode = Modo de prueba
# Context: Controls tab, the same toggle while test mode is on. Room: ~16 characters.
controls-test-mode-stop = Dejar de probar
# Context: Controls tab, live note while test mode is on. Room: one line.
controls-test-mode-hint = Pulsa cualquier tecla o botón del mando: su fila se ilumina. Escape termina.
# Context: Controls tab, live note when test mode ends. Room: one line.
controls-test-mode-off = El modo de prueba está desactivado.
# Context: Controls tab, player card chip while test mode sees a control of this player pressed. Room: ~10 characters.
controls-test-pressed = Pulsado
# Context: Controls tab, appended to a binding row's accessible description in test mode. Not shown.
controls-row-pressed = Pulsado ahora.
# Context: Controls tab, label before the player card's peripheral picker. Room: ~12 characters.
controls-peripheral = Periférico
# Context: Controls tab, peripheral picker entry for the device chosen for the console port above. Room: ~24 characters.
controls-peripheral-port-device = El dispositivo propio del puerto
# Context: Controls tab, accessible name of the peripheral picker; $player is "Player 1". Not shown.
controls-peripheral-for = Periférico de { $player }
# Context: Controls tab, heading of the How to use card; $device is the peripheral's name. Room: ~40 characters.
controls-howto-title = Cómo usar { $device }
# Context: Controls tab, How to use card: two ways to press an action; $first is a key, $second a controller button. Room: ~40 characters.
controls-howto-or = { $first } o { $second }
# Context: Controls tab, How to use card: nothing presses this action. Room: ~12 characters.
controls-howto-unbound = Sin asignar
# Context: Controls tab, conflict card button: the other row takes the captured row's previous control. Room: ~10 characters.
controls-conflict-swap = Intercambiar
# Context: Controls tab, conflict card button: the control presses both rows. Room: ~12 characters.
controls-conflict-keep-both = Mantener ambos
# Context: Controls tab, conflict card: $control was moved from $other to $row (row names such as "B on port 1"). Room: two lines.
controls-conflict-moved = { $control } ahora pulsa { $row } y ya no pulsa { $other }. ¿Intercambiar los controles de ambas filas o mantener { $control } en las dos?
# Context: Controls tab, note after choosing Swap; $row and $other are row names such as "B on port 1". Room: one line.
controls-conflict-swapped = { $row } y { $other } intercambiaron sus controles.
# Context: Controls tab, note after choosing Keep both; $control is a key or button, $row and $other row names. Room: one line.
controls-conflict-kept = { $control } ahora pulsa { $row } y { $other } a la vez.

## Global Audio page: output rows (UX-A9). A row with one possible choice is shown as plain text.

# Context: Audio settings page, small heading above the driver, device and latency rows. Room: ~16 characters.
settings-audio-output-heading = Salida
# Context: Audio settings page, caption of the audio driver choice (for example PulseAudio or WASAPI). Room: ~16 characters.
settings-audio-driver = Controlador de audio
# Context: Audio settings page, driver choice that lets SDL pick; $driver is the driver SDL runs now, such as "pipewire". Room: ~28 characters.
settings-audio-driver-automatic = Automático ({ $driver })
# Context: Audio settings page, caption of the output device choice (speakers, headphones). Room: ~16 characters.
settings-audio-device = Dispositivo de salida
# Context: Audio settings page, device choice that follows the operating system's default output. Room: ~24 characters.
settings-audio-device-default = Predeterminado del sistema
# Context: Audio settings page, the chosen device when it is not connected; $device is the device's name as the system reports it. Room: ~40 characters.
settings-audio-device-missing = { $device } (no conectado)
# Context: Audio settings page, caption of the output buffer length choice. Room: ~16 characters.
settings-audio-latency = Latencia
# Context: Audio settings page, latency choice that keeps the driver's own buffer size. Room: ~16 characters.
settings-audio-latency-automatic = Automática
# Context: Audio settings page, one latency choice; $ms is a number of milliseconds. Room: ~10 characters.
settings-audio-latency-ms = { $ms } ms
# Context: Audio settings page, help line under the rows; $frames is the open device's buffer in sample frames. Room: one short line.
settings-audio-buffer = El búfer del dispositivo guarda { $frames } tramas de muestras.
# Context: Audio settings page, help line under the output rows. Room: one line.
settings-audio-output-help = Los cambios se aplican al instante. Un juego en marcha sigue sonando. Una latencia menor responde antes, pero puede crepitar.

## Global Video page (UX-A9).

# Context: Video settings page, caption above the read-only renderer description. Room: ~16 characters.
settings-video-renderer-label = Renderizador
# Context: Video settings page, renderer description while a shader preset draws the picture. Room: ~40 characters.
settings-video-renderer-gl = OpenGL (hay un preajuste de shader activo)
# Context: Video settings page, renderer description without a shader preset; $renderer is SDL's renderer name, such as "metal" or "opengl". Room: ~56 characters.
settings-video-renderer-sdl = SDL ({ $renderer }); OpenGL mientras haya un preajuste de shader activo
# Context: Video settings page, renderer description after a shader preset was turned off because OpenGL failed; $renderer is SDL's renderer name; $preset is the preset's name. Room: ~64 characters.
settings-video-renderer-fallback = SDL ({ $renderer }); OpenGL no está disponible, así que { $preset } está desactivado
# Context: Video settings page, help line under the renderer. Room: one line.
settings-video-renderer-help = TopEmu elige el renderizador: OpenGL mientras haya un preajuste de shader activo y SDL en los demás casos.
# Context: Video settings page, toggle that locks the picture to the display's refresh. Room: ~16 characters.
settings-video-vsync = VSync
# Context: Video settings page, help line under the VSync toggle. Room: one line.
settings-video-vsync-help = Sincroniza la imagen con el refresco de la pantalla para evitar el tearing. Se aplica al instante.
# Context: Video settings page, note under VSync while compare mode paces the picture with a timer instead. Room: one line.
settings-video-vsync-timer = Un temporizador marca el ritmo de la imagen mientras hay una comparación activa.
# Context: Video settings page, note under VSync when the display driver refused it. Room: one line.
settings-video-vsync-unsupported = Este controlador de pantalla no aceptó VSync, así que un temporizador marca el ritmo de la imagen.
# Context: Video settings page, heading of the custom shader preset section. Room: ~32 characters.
settings-video-shader-file = Preajuste de shader personalizado
# Context: Video settings page, shown in place of the path when the custom shader preset has no file. Room: ~32 characters.
settings-video-shader-file-none = Ningún archivo
# Context: Video settings page, button that opens the file dialog for the custom shader preset. Room: ~20 characters.
settings-video-shader-file-choose = Elegir archivo…
# Context: Video settings page, button that forgets the custom shader preset's file. Room: ~12 characters.
settings-video-shader-file-clear = Quitar
# Context: Video settings page, help line under the custom shader preset. Room: two lines.
settings-video-shader-file-help = Un archivo .slangp. Para usarlo, elige Preajuste personalizado como Shader en la página Vídeo de un sistema. Vuelve a elegir el archivo para recargarlo.
# Context: Notice and status bar text when a game's shader is Custom preset and no file was chosen. Room: two sentences.
settings-video-shader-file-missing = El preajuste de shader personalizado no tiene archivo. Elige uno en la página Vídeo de los ajustes. La imagen se dibuja sin efectos.

## Library page: the living room's preferences (UX-D5, ADR-0024 §10).

# Context: Heading of the Library page section about the living room, the full-screen interface for a TV and a controller. Room: ~24 characters.
settings-living-room-title = Sala de estar
# Context: Library page toggle: open the living room instead of the desktop when TopEmu starts. Room: ~32 characters.
settings-living-room-start = Iniciar en la sala de estar
# Context: Help under "Start in living room". Room: ~160 characters.
settings-living-room-start-help = TopEmu se abre a pantalla completa en la sala de estar. Su menú Inicio (botón Start) cambia al escritorio.
# Context: Library page toggle: play short generated sounds when moving, selecting and going back in the living room. Room: ~32 characters.
settings-living-room-sounds = Sonidos de navegación
# Context: Help under "Navigation sounds". Room: ~160 characters.
settings-living-room-sounds-help = Tonos breves al moverse, seleccionar, volver y llegar a un extremo, al volumen principal.

## Per-system tabs (General, Video, Audio). Added in UX-A5.

# Context: Settings, per-system tab: fold header over purist and developer options (console board, firmware, DAC profile, per-channel mutes). Closed by default in both Player and Developer views. Room: ~28 characters.
settings-show-advanced = Mostrar opciones avanzadas

## Option rows (UX-B3). Labels and choices live in options.ftl.

# Context: Settings, quiet line under an option without help of its own: when a change takes effect. $timing is next-start, video-output or immediately. Room: one line.
settings-option-timing = { $timing ->
        [next-start] Se aplica en el próximo inicio.
        [video-output] Actualiza la salida de vídeo.
       *[immediately] Se aplica al instante.
    }
# Context: Settings, quiet line under an option: $description says what it does (already translated, ends with a full stop), then when a change takes effect. $timing is next-start, video-output or immediately. Room: two lines.
settings-option-help = { $timing ->
        [next-start] { $description } Se aplica en el próximo inicio.
        [video-output] { $description } Actualiza la salida de vídeo.
       *[immediately] { $description } Se aplica al instante.
    }
# Context: Settings, a game's option line when the game overrides it: $help is the line above, $value the global choice it replaces. Room: two lines.
settings-option-help-global = { $help } Global: { $value }.
# Context: Settings, note under an option whose saved value this build does not offer; $saved is the saved key as stored, $used the choice used instead. Room: one line.
settings-saved-value-unavailable-used = El valor guardado «{ $saved }» no está disponible, así que se usa { $used }.
# Context: Settings, note under an option whose saved value this build does not offer and nothing replaces; $saved is the saved key as stored. Room: one line.
settings-saved-value-unavailable = El valor guardado «{ $saved }» no está disponible.
# Context: Settings, an option's menu or switch when none of its choices is current. Room: ~16 characters.
settings-value-unavailable = No disponible
# Context: Settings, controller menu: heading over devices that need an adapter or are for homebrew. Room: ~24 characters.
settings-value-adapters = Homebrew / adaptadores

## A game's Cartridge section and the Audio tab's Enhancements (UX-B3).

# Context: Game settings, Cartridge section: label of the board menu. $kind is neogeo (an arcade board variant), a2600 (a bank-switching scheme) or cartridge. Room: ~20 characters.
settings-cartridge-board-heading = { $kind ->
        [neogeo] Placa
        [a2600] Esquema del cartucho
        [a5200] Tipo de cartucho
       *[cartridge] Placa del cartucho
    }
# Context: Game settings, Cartridge section: label of the menu that chooses which console a cartridge is for. Room: ~20 characters.
settings-cartridge-system = Sistema del cartucho
# Context: Audio tab, heading over enhancement options such as Enhanced PSG. Room: ~20 characters.
settings-enhancements-heading = Mejoras
# Context: Audio tab, a game's Enhanced PSG check box: the global choice overrides it; $state is on or off. Room: ~28 characters.
settings-enhanced-psg-global-override = { $state ->
        [on] Forzado global: activado
       *[off] Forzado global: desactivado
    }
# Context: Audio tab, what the running game uses for Enhanced PSG; $state is on or off. Room: ~28 characters.
settings-enhanced-psg-running = { $state ->
        [on] Juego en marcha: activado
       *[off] Juego en marcha: desactivado
    }
# Context: Audio tab, global Enhanced PSG menu: each game keeps its own choice. Room: ~24 characters.
settings-enhanced-psg-choice-game = Usar el ajuste del juego
# Context: Audio tab, global Enhanced PSG menu: on for every game, whatever each one saved. Room: ~24 characters.
settings-enhanced-psg-choice-on = Activado en todos los juegos
# Context: Audio tab, global Enhanced PSG menu: off for every game, whatever each one saved. Room: ~24 characters.
settings-enhanced-psg-choice-off = Desactivado en todos los juegos
# Context: Audio tab, help under Enhanced PSG. "Enhanced PSG" is a feature name. Room: two lines.
settings-enhanced-psg-help = Da voces de sintetizador y un eco corto a dos canales de tono. Este sonido no es fiel al hardware. Se aplica en el próximo inicio de un juego.

## BIOS rows (UX-B3). Rows not listed here keep their English names.

# Context: BIOS settings, quiet line under the heading. Room: one line.
settings-bios-applies = Los cambios se aplican en el próximo inicio.
# Context: BIOS settings row and launch-failure text: the Mega Drive TMSS boot ROM file. Room: ~32 characters.
settings-bios-slot-tmss = ROM de arranque TMSS de Mega Drive
# Context: BIOS settings row and launch-failure text: the 32X 68000 BIOS file. Room: ~32 characters.
settings-bios-slot-32x-68000 = BIOS 68000 de 32X
# Context: BIOS settings row and launch-failure text: the 32X master SH-2 BIOS file. Room: ~32 characters.
settings-bios-slot-32x-master = SH-2 maestro de 32X
# Context: BIOS settings row and launch-failure text: the 32X slave SH-2 BIOS file. Room: ~32 characters.
settings-bios-slot-32x-slave = SH-2 esclavo de 32X
# Context: BIOS settings row and launch-failure text: the Mega CD BIOS for USA consoles. Room: ~32 characters.
settings-bios-slot-mega-cd-usa = BIOS de Mega CD · EE. UU.
# Context: BIOS settings row and launch-failure text: the Mega CD BIOS for European consoles. Room: ~32 characters.
settings-bios-slot-mega-cd-europe = BIOS de Mega CD · Europa
# Context: BIOS settings row and launch-failure text: the Mega CD BIOS for Japanese consoles. Room: ~32 characters.
settings-bios-slot-mega-cd-japan = BIOS de Mega CD · Japón
# Context: BIOS settings row and launch-failure text: Virtua Racing's SVP internal ROM file. Room: ~32 characters.
settings-bios-slot-svp = ROM interna SVP

## Window, page list and footer. Migrated in UX-B2.

# Context: Settings window, game scope: button at the heading's right that opens the system's emulator-wide settings. $system is a system name (not translated). Room: ~32 characters.
settings-edit-system-defaults = Editar valores predeterminados de { $system }…
# Context: Settings window, shown when there is nothing to configure. Room: one line.
settings-none = No hay ajustes disponibles.
# Context: Settings window, help under "No settings available." The core is the emulation engine. Room: one line.
settings-none-help = Los ajustes aparecen cuando el núcleo ofrece opciones.
# Context: Settings page list (left rail, ~196 pt wide, may truncate) and page heading: the library page. Room: ~18 characters.
settings-page-library = Biblioteca
# Context: Settings page list and page heading: where TopEmu keeps its files. Room: ~18 characters.
settings-page-folders = Carpetas
# Context: Settings page list and page heading: keyboard shortcuts. Room: ~18 characters.
settings-page-hotkeys = Atajos
# Context: Settings page list and page heading: sound for every system. Room: ~18 characters.
settings-page-audio = Audio
# Context: Settings page list and page heading: picture for every system. Room: ~18 characters.
settings-page-video = Vídeo
# Context: Settings page list: the RetroAchievements service's page. A service name: keep it unless the service uses another name in this language. Room: ~18 characters.
settings-page-achievements = RetroAchievements
# Context: Settings, per-system page: accessible name of the General, Controls, Video and Audio tab row. $system is a system name (not translated). Read by screen readers only.
settings-system-tabs = Ajustes de { $system }
# Context: Settings, a page or tab with no option to show. Room: one line.
settings-page-empty = No hay ajustes en esta página.
# Context: Settings, game scope: the game has no setting of its own yet. Room: one line.
settings-game-uses-global = Este juego usa los ajustes globales.
# Context: Settings, General tab: heading over the console options (board, region, firmware). Room: ~20 characters.
settings-console-heading = Consola
# Context: Settings, note above options that integrity mode locks (a mode for verified play, such as speedruns). Room: two lines.
settings-integrity-note = El modo de integridad está activado, así que los ajustes que cambian cómo se emula la máquina están bloqueados.
# Context: Settings, under a locked option. Room: one line.
settings-locked = Bloqueado por el modo de integridad.
# Context: Settings, accessible description of a locked option. Read by screen readers only.
settings-locked-why = Bloqueado por el modo de integridad, que no permite cambios en cómo se emula la máquina.
# Context: Settings, under an option whose menu has no choice. Room: one line.
settings-no-choices = No hay opciones disponibles.
# Context: Settings, under an option whose menu has a single choice. Room: one line.
settings-one-choice = Solo hay una opción disponible.
# Context: Settings, game scope: check box beside an option that follows the global setting. Room: ~12 characters.
settings-use-global = Usar global
# Context: Settings, accessible name of "Use global"; $option is the option's (translated) name. Read by screen readers only.
settings-use-global-for = Usar el valor global para { $option }
# Context: Settings footer, label before the View picker (Player or Developer). Room: ~10 characters.
settings-view-label = Vista
# Context: Settings footer, View picker: the Player view, for playing games. Room: ~14 characters.
settings-view-player = Jugador
# Context: Settings footer, View picker: the Developer view, with debugging tools. Room: ~14 characters.
settings-view-developer = Desarrollador
# Context: Settings footer, accessible description of the View picker. Read by screen readers only.
settings-view-help = Desarrollador añade el depurador, el avance por fotogramas y las herramientas de desarrollo.

## Folders page.

# Context: Folders page, the top folder that holds TopEmu's files. Room: ~24 characters.
settings-folder-root = Carpeta de usuario
# Context: Folders page, the folder of configuration files. Room: ~24 characters.
settings-folder-config = Configuración
# Context: Folders page, the folder of battery saves. Room: ~24 characters.
settings-folder-saves = Partidas guardadas
# Context: Folders page, the folder of save states. Room: ~24 characters.
settings-folder-states = Estados guardados
# Context: Folders page, the folder of screenshots. Room: ~24 characters.
settings-folder-screenshots = Capturas de pantalla
# Context: Folders page, the folder of diagnostic logs. Room: ~24 characters.
settings-folder-logs = Registros
# Context: Folders page, the folder of performance captures. Room: ~24 characters.
settings-folder-performance = Rendimiento
# Context: Folders page, the folder of BIOS files. BIOS is a hardware term. Room: ~24 characters.
settings-folder-bios = BIOS
# Context: Folders page, the folder of packs: replacement graphics and changes to a game. Room: ~24 characters.
settings-folder-packs = Paquetes
# Context: Folders page, the folder the file picker opens for games. Room: ~24 characters.
settings-folder-roms = Carpeta de ROM predeterminada
# Context: Folders page, button under a folder's path: pick another folder. Room: ~18 characters.
settings-folder-choose = Elegir carpeta…
# Context: Folders page, accessible name of "Choose folder…". $folder is the folder's name above. Read by screen readers only.
settings-folder-choose-for = Elegir { $folder }
# Context: Folders page, button under a folder's path: go back to the default folder. Room: ~18 characters.
settings-folder-reset = Restablecer predeterminado
# Context: Folders page, accessible name of "Reset to default". $folder is the folder's name above. Read by screen readers only.
settings-folder-reset-for = Restablecer { $folder } al predeterminado
# Context: Folders page, heading of the diagnostics section. Room: ~20 characters.
settings-diagnostics = Diagnóstico
# Context: Folders page, Diagnostics: check box that keeps a log file of each game run. Room: ~28 characters.
settings-diagnostic-logs = Guardar registros de diagnóstico
# Context: Folders page, help under "Save diagnostic logs". ~ stands for the home folder. Room: two lines.
settings-diagnostic-logs-help = Guarda un registro por partida en la carpeta Registros. Las rutas de tu carpeta personal se muestran como ~. Adjunta un registro al informar de un problema.
# Context: Folders page, Diagnostics: check box that opens a second window, like a terminal, which lists what the program does. Room: ~28 characters.
settings-console-window = Abrir la ventana de la consola
# Context: Folders page, help under "Open the console window". Room: two lines.
settings-console-window-help = Una ventana aparte muestra todo lo que hace { -product-name }, y durante cuánto tiempo, desde el momento en que se abre. Úsala para encontrar qué va lento o qué falló.

## Hotkeys page.

# Context: Hotkeys page, heading of the rewind and fast-forward controls. Room: ~28 characters.
settings-playback-heading = Rebobinar y avance rápido
# Context: Hotkeys page, switch that keeps a rewind history. Room: ~20 characters.
settings-rewind-enable = Activar rebobinado
# Context: Hotkeys page, slider of the rewind history length in seconds. Room: ~16 characters.
settings-rewind-length = Duración del rebobinado
# Context: Hotkeys page, choice of the most memory that the rewind history may take. Also named inside the messages below. Room: ~16 characters.
settings-rewind-memory = Memoria de rebobinado
# Context: Hotkeys page, a value of "Rewind memory". $size is a number of MiB. Room: ~8 characters.
settings-rewind-memory-mib = { $size } MiB
# Context: Hotkeys page, a value of "Rewind memory". $size is a number of GiB. Room: ~8 characters.
settings-rewind-memory-gib = { $size } GiB
# Context: Hotkeys page, help under "Rewind memory". Room: two lines.
settings-rewind-memory-help = La memoria máxima que puede usar el rebobinado. Los juegos con mucha memoria necesitan más para conservar la duración completa.
# Context: Hotkeys page, about the running game. $seconds is the history length, $used and $limit are memory sizes in MiB. Room: one line.
settings-rewind-full = El rebobinado conserva { $seconds ->
        [one] el último segundo
       *[other] los últimos { $seconds } segundos
    } de este juego ({ $used } de { $limit } MiB).
# Context: Hotkeys page, warning about the running game: the memory holds $kept of the $seconds that were asked for. Room: two lines.
settings-rewind-short = El rebobinado conserva solo los últimos { $kept } de { $seconds } segundos de este juego. Aumenta «{ settings-rewind-memory }» para conservar más.
# Context: Hotkeys page, the same warning when "Rewind memory" already has its largest value. Room: two lines.
settings-rewind-short-largest = El rebobinado conserva solo los últimos { $kept } de { $seconds } segundos de este juego: se alcanzó el límite de memoria.
# Context: Hotkeys page, about the running game, when its console starts without rewind. Room: two lines.
settings-rewind-off-by-default = El rebobinado está desactivado en esta consola hasta que lo actives: puede ralentizar el juego.
# Context: Hotkeys page, warning about the running game: the memory does not hold one second. Room: two lines.
settings-rewind-stopped-memory = El rebobinado se detuvo: este juego necesita más memoria de la que permite «{ settings-rewind-memory }». Auméntala para volver a intentarlo.
# Context: Hotkeys page, the same warning when "Rewind memory" already has its largest value. Room: two lines.
settings-rewind-stopped-memory-largest = El rebobinado se detuvo: este juego necesita más memoria de la que puede usar el rebobinado.
# Context: Hotkeys page, warning about the running game: keeping the history took too much time. Room: two lines.
settings-rewind-stopped-time = El rebobinado se detuvo: estaba ralentizando este juego. Cambia un ajuste del rebobinado para volver a intentarlo.
# Context: Hotkeys page, under the rewind slider while integrity mode is on. Room: one line.
settings-rewind-locked = El rebobinado está bloqueado por el modo de integridad.
# Context: Hotkeys page, menu of the fast-forward speed cap. Room: ~20 characters.
settings-fast-forward-speed = Velocidad de avance rápido
# Context: Hotkeys page, fast-forward speed choice with no cap. Room: ~12 characters.
settings-fast-forward-unlimited = Ilimitada
# Context: Hotkeys page, help above the shortcut rows. Room: two lines.
settings-hotkeys-help = Los atajos actúan sobre el juego en marcha y son iguales para todos los juegos. Elige una fila y pulsa el nuevo atajo.
# Context: Hotkeys page, the action name used in the notes below when a row has none. Room: ~16 characters.
settings-hotkey-fallback = El atajo
# Context: Hotkeys page, note after Escape during a shortcut capture. $action is the hotkey's name. Room: one line.
settings-hotkey-cancelled = Cancelado. { $action } no cambia.
# Context: Hotkeys page, note when Tab is pressed during a shortcut capture. $action is the hotkey's name. Room: one line.
settings-hotkey-tab-refused = Tab mueve entre controles, así que no puede ser un atajo. { $action } no cambia.

## Audio page: master volume.

# Context: Audio page, heading of the volume for every system. Room: ~20 characters.
settings-master-volume = Volumen general
# Context: Audio page, accessible name of the master volume slider. Room: ~12 characters.
settings-master-volume-slider = Volumen
# Context: Audio page, switch that silences every game. Room: ~10 characters.
settings-master-mute = Silenciar
# Context: Audio page, help under the master volume. Room: two lines.
settings-master-volume-help = 100 % usa el nivel predeterminado de cada sistema. Los picos fuertes se suavizan para reducir la distorsión.
# Context: Controls page, label of the solar sensor slider of a game. Room: ~20 characters.
settings-solar-light-slider = Luz solar
# Context: Controls page, help under the solar sensor slider. Room: two lines.
settings-solar-light-help = Luz que llega al sensor solar del juego en marcha, de la oscuridad a pleno sol.

## Controls tab: help, reset and the How to use card's notes.

# Context: Controls tab, game scope: help above the rows. Room: two lines.
settings-controls-help-game = Este juego usa los controles globales salvo donde una fila indique otra cosa. Elige una fila y pulsa su tecla o botón del mando.
# Context: Controls tab: help above the rows. Room: two lines.
settings-controls-help = Elige una fila y pulsa su tecla o botón del mando. Los cambios se aplican al instante.
# Context: Controls tab, game scope: button that drops the game's own controls. Room: ~28 characters.
settings-controls-reset-game = Restablecer este juego a global
# Context: How to use card for the Sega Mouse. Ctrl+Shift+M is a shortcut. Room: two lines.
settings-howto-sega-mouse = Ctrl+Shift+M captura o libera el ratón. Usa los botones izquierdo y derecho para jugar.
# Context: How to use card for the Mega Mouse. Ctrl+Shift+M is a shortcut; Start is a pad button. Room: two lines.
settings-howto-mega-mouse = Ctrl+Shift+M captura o libera el ratón. Usa los botones izquierdo, derecho y central; Intro pulsa Start cuando ningún mando usa esa tecla.
# Context: How to use card for keyboards. "Keyboard → Type in the game" is a menu path; Ctrl+Alt+Esc a shortcut. Room: two lines.
settings-howto-keyboard = Teclado → Escribir en el juego envía las teclas asignadas al juego. Ctrl+Alt+Esc lo libera. Los atajos libres siguen activos.
# Context: How to use card for light guns. Room: one line.
settings-howto-gun-aim = Apunta con el ratón.
# Context: How to use card for the Menacer light gun. A, B, C and Start are gun buttons. Room: two lines.
settings-howto-menacer = Clic izquierdo = gatillo/A; clic derecho = A; clic central = B; Intro = Start; C = C.
# Context: How to use card for the Justifier light gun. Start is a gun button. Room: one line.
settings-howto-justifier = Clic izquierdo = gatillo; Intro o clic derecho = Start.
# Context: How to use card, the reload shortcut when no key is bound to it. Room: ~10 characters.
settings-howto-unbound = Sin asignar
# Context: How to use card for the Justifier. $key is the reload shortcut or "Unbound"; "Justifier reload" is a Hotkeys row. Room: two lines.
settings-howto-justifier-reload = Recargar: { $key } (gatillo + fuera de pantalla). Reasigna Recarga del Justifier en Atajos.
# Context: How to use card for light guns. Start and C are gun buttons; Menacer is a product name. Room: one line.
settings-howto-gun-fixed = Los botones del ratón son fijos. Start del teclado y C del Menacer ceden ante los atajos.
# Context: How to use card for two Justifiers. Room: two lines.
settings-howto-justifiers = El ratón maneja la pistola 1. La pistola 2 queda fuera de pantalla hasta que se admita una segunda entrada.
# Context: How to use card for the Light Phaser. Room: one line.
settings-howto-phaser = Apunta con el ratón o la pantalla táctil. Haz clic o toca para apretar el gatillo.
# Context: How to use card for the Sports Pad. Room: one line.
settings-howto-sports-pad = Mueve el ratón sobre el juego. Usa los botones izquierdo y derecho para jugar.
# Context: How to use card for the paddle controller. Room: one line.
settings-howto-paddle = Muévete por la imagen para girar el paddle. Haz clic o toca para disparar.

## A game's Cartridge section.

# Context: Game settings, heading of the Cartridge section. Room: ~20 characters.
settings-cartridge-heading = Cartucho
# Context: Cartridge section, Neo Geo games: help above the board menu. MVS MV-1 and AES are hardware names. Room: two lines.
settings-cartridge-help-neogeo = Automático usa la BIOS mundial MVS MV-1 (o AES para los juegos solo de AES). Las variantes de placa no disponibles explican por qué aún no pueden arrancar.
# Context: Cartridge section, Atari 2600 games: help above the bank-switching scheme menu. Room: two lines.
settings-cartridge-help-a2600 = Automático lee el esquema del catálogo de cartuchos, luego del nombre del archivo y de la propia imagen. Elige un esquema cuando el juego no arranque o su imagen se rompa.
# Context: Cartridge section: the board menu choice that detects the board. Room: ~36 characters.
settings-cartridge-auto = Automático
# Context: Cartridge section, Atari 7800 games: help above the board and sound chip menus. POKEY is a chip name. Room: two lines.
settings-cartridge-help-a7800 = Automático lee la placa de la cabecera del archivo o de la base de datos de cartuchos. Elige una placa cuando ninguna la describa. Chip de sonido indica qué POKEY lleva el cartucho.
# Context: Cartridge section, Master System family games: help above the board menu. Room: one line.
settings-cartridge-help-sms = Elige una placa de cartucho si sabes cuál usa el juego.
# Context: Cartridge section: help above the board menu. Room: two lines.
settings-cartridge-help = Automático lee la placa de la cabecera del cartucho. Elige una placa cuando la cabecera no la describa: el juego se rechaza o sus partidas no se guardan.
# Context: Cartridge section, MD+ music packs. $device is a flash cartridge's product name (not translated). Room: ~40 characters.
settings-mdplus-title = Música MD+ ({ $device })
# Context: Cartridge section, MD+ music: button that picks a music pack. Room: ~18 characters.
settings-mdplus-choose = Elegir paquete…
# Context: Cartridge section, MD+ music: button that turns MD+ music off. Room: ~22 characters.
settings-mdplus-off = Desactivar música MD+
# Context: Cartridge section, MD+ music: ask again at the next start. Room: ~18 characters.
settings-mdplus-ask = Preguntar la próxima vez
# Context: Cartridge section, MD+ music: label before the MegaSD firmware versions. MegaSD is a product name. Room: ~20 characters.
settings-mdplus-firmware = Firmware de MegaSD
# Context: Cartridge section, accessible name of one firmware version button. $version is such as 1.04. Read by screen readers only.
settings-mdplus-firmware-version = Firmware de MegaSD { $version }
# Context: Cartridge section, XBAND: the modem cartridge's name. $modem is data. Room: one line.
settings-xband-modem = Módem: { $modem }
# Context: Cartridge section, XBAND: the game in the modem's pass-through slot. $game is a game title. Room: one line.
settings-xband-inserted = Juego insertado: { $game }
# Context: Cartridge section, XBAND: button that picks another game for the modem. Room: ~18 characters.
settings-xband-change-game = Cambiar juego…
# Context: Cartridge section, 32X CD games: button that goes back to the plain cartridge slot. Room: ~32 characters.
settings-cartridge-standard-slot = Usar la ranura de cartucho estándar
# Context: Cartridge section, 32X CD games: button that uses a Mega EverDrive PRO. A product name. Room: ~32 characters.
settings-cartridge-everdrive-pro = Usar Mega EverDrive PRO
# Context: Cartridge section, the paged RAM cartridge's name. 16MB-PCB-CD32X is a board name. Room: ~32 characters.
settings-pcb-title = 16MB-PCB-CD32X (solo en el emulador)
# Context: Cartridge section, help under the paged RAM cartridge. Room: one line.
settings-pcb-help = Cartucho de RAM de 16 MiB no arrancable para pilas de arranque homebrew.
# Context: Cartridge section, paged RAM cartridge menu: none inserted. Room: ~16 characters.
settings-pcb-none = Sin cartucho
# Context: Cartridge section, paged RAM cartridge menu: one of nine battery files. $number is 1 to 9. Room: ~12 characters.
settings-pcb-battery = Batería { $number }
# Context: Cartridge section, check box that keeps the battery file read-only. Room: ~16 characters.
settings-pcb-write-protect = Protección contra escritura
# Context: Cartridge section, the chosen battery file exists. Room: ~20 characters.
settings-pcb-ready = Batería lista
# Context: Cartridge section, the chosen battery file does not exist yet. Room: ~24 characters.
settings-pcb-empty = Vacía: empieza borrada
# Context: Cartridge section, menu that erases the battery file. Room: ~20 characters.
settings-pcb-clear = Borrar archivo de batería…
# Context: Cartridge section, warning inside "Clear battery file…". $number is 1 to 9. Room: one line.
settings-pcb-clear-shared = La batería { $number } la comparten todos los juegos que la usan.
# Context: Cartridge section, confirm button inside "Clear battery file…". $number is 1 to 9. Room: ~28 characters.
settings-pcb-clear-confirm = Borrar todos los datos de la batería { $number }
# Context: Cartridge section, button that creates the battery file. Room: ~20 characters.
settings-pcb-create = Crear archivo de batería
# Context: Cartridge section, note at its bottom. Room: one line.
settings-pcb-applies = El cartucho y la protección contra escritura se aplican en el próximo inicio.
# Context: Cartridge section, accessible name of the board menu itself (its visible label is the heading beside it). Read by screen readers only.
settings-cartridge-board = Placa del cartucho

## RetroAchievements page. RetroAchievements, Hardcore, Softcore and Rich Presence are the service's names.

# Context: RetroAchievements page, intro under the heading. Room: one line.
settings-ra-intro = Sigue logros, clasificaciones y Rich Presence en los juegos compatibles.
# Context: RetroAchievements page, main switch. Room: ~28 characters.
settings-ra-enable = Activar RetroAchievements
# Context: RetroAchievements page, heading of the sign-in card. Room: ~16 characters.
settings-ra-sign-in-heading = Iniciar sesión
# Context: RetroAchievements sign-in card, label of the user name field. Room: ~16 characters.
settings-ra-username = Usuario
# Context: RetroAchievements sign-in card, placeholder in the empty user name field. Room: ~28 characters.
settings-ra-username-hint = Usuario de RetroAchievements
# Context: RetroAchievements sign-in card, label of the password field. Room: ~16 characters.
settings-ra-password = Contraseña
# Context: RetroAchievements sign-in card, placeholder in the empty password field. Room: ~28 characters.
settings-ra-password-hint = Contraseña (nunca se guarda)
# Context: RetroAchievements sign-in card, primary button. Room: ~14 characters.
settings-ra-sign-in = Iniciar sesión
# Context: RetroAchievements sign-in card, the button while signing in. Room: ~14 characters.
settings-ra-connecting = Conectando…
# Context: RetroAchievements sign-in card, help under the button. Room: one line.
settings-ra-password-help = Tu contraseña se borra en cuanto inicias sesión y nunca se guarda.
# Context: RetroAchievements page, chip beside the user name once signed in. Room: ~12 characters.
settings-ra-signed-in = Conectado
# Context: RetroAchievements page, the Hardcore score. $points is a number with thousands separators. Room: ~24 characters.
settings-ra-hardcore-points = Hardcore: { $points } pts
# Context: RetroAchievements page, the Softcore score. $points is a number with thousands separators. Room: ~24 characters.
settings-ra-softcore-points = Softcore: { $points } pts
# Context: RetroAchievements page, button that signs out. Room: ~14 characters.
settings-ra-sign-out = Cerrar sesión
# Context: RetroAchievements page, heading of the mode switches. Room: ~16 characters.
settings-ra-mode = Modo
# Context: RetroAchievements page, switch. Room: ~24 characters.
settings-ra-hardcore = Modo Hardcore
# Context: RetroAchievements page, help under "Hardcore mode". Room: one line.
settings-ra-hardcore-help = Desactiva la carga de estados, el rebobinado, los trucos y las funciones del depurador.
# Context: RetroAchievements page, warning while a game runs and Hardcore is off. Room: two lines.
settings-ra-hardcore-running = Activar el modo Hardcore con un juego en marcha requiere un reinicio en frío.
# Context: RetroAchievements page, note while a game runs and Hardcore is on. Room: two lines.
settings-ra-hardcore-reenable = Reactivar el modo Hardcore tras desactivarlo a mitad de partida requiere un reinicio en frío.
# Context: RetroAchievements page, switch. Room: ~28 characters.
settings-ra-unofficial = Logros no oficiales
# Context: RetroAchievements page, help under "Unofficial achievements". Room: one line.
settings-ra-unofficial-help = Incluye conjuntos no oficiales para pruebas y desarrollo.
# Context: RetroAchievements page, switch. Room: ~24 characters.
settings-ra-encore = Modo Encore
# Context: RetroAchievements page, help under "Encore mode". Room: one line.
settings-ra-encore-help = Permite que los logros ya desbloqueados vuelvan a activarse localmente.
# Context: RetroAchievements page, switch. Room: ~24 characters.
settings-ra-spectator = Modo espectador
# Context: RetroAchievements page, help under "Spectator mode". Room: one line.
settings-ra-spectator-help = Evalúa los logros sin enviar desbloqueos ni puntuaciones.
# Context: RetroAchievements page, heading of the on-screen overlay switches. HUD is the heads-up display. Room: ~20 characters.
settings-ra-hud = Superposiciones del HUD
# Context: RetroAchievements page, help under "HUD overlays". Room: one line.
settings-ra-hud-help = Las superposiciones se ocultan solas mientras la interfaz está oculta para una captura.
# Context: RetroAchievements page, overlay switch. Room: ~28 characters.
settings-ra-notifications = Avisos de desbloqueo
# Context: RetroAchievements page, overlay switch. Room: ~28 characters.
settings-ra-challenge-indicators = Indicadores de desafío
# Context: RetroAchievements page, overlay switch. Room: ~28 characters.
settings-ra-progress-indicators = Indicadores de progreso
# Context: RetroAchievements page, overlay switch. Room: ~28 characters.
settings-ra-leaderboard-trackers = Seguimiento de clasificaciones
# Context: RetroAchievements page, overlay switch: shows what the player is doing on their profile. The service's name. Room: ~28 characters.
settings-ra-rich-presence = Rich Presence

## BIOS folder and rows (UX-B2).

# Context: Folders page and per-system General tab: heading of the BIOS section. BIOS is a hardware term. Room: ~16 characters.
settings-bios-heading = BIOS
# Context: BIOS section, button that picks the BIOS folder. Room: ~14 characters.
settings-bios-browse = Examinar…
# Context: BIOS section, accessible name of "Browse…". Read by screen readers only.
settings-bios-browse-name = Elegir carpeta de BIOS
# Context: BIOS section, accessible name of "Reset to default". Read by screen readers only.
settings-bios-reset-name = Restablecer la carpeta de BIOS al valor predeterminado
# Context: BIOS section, button that looks for BIOS files again. Room: ~12 characters.
settings-bios-rescan = Volver a buscar
# Context: BIOS section, accessible name of "Rescan". Read by screen readers only.
settings-bios-rescan-name = Volver a buscar archivos de BIOS
# Context: BIOS section, shown while the files of the BIOS folder are looked up, before their number is known. Room: one line.
settings-bios-checking = Comprobando los archivos de BIOS…
# Context: BIOS section, shown while the files of the BIOS folder are read. $done of $total files are read. Room: one line.
settings-bios-checking-count = Comprobando los archivos de BIOS: { $done } de { $total }
# Context: BIOS section, while the files are read. $count files are in a cloud folder (such as iCloud Drive) and not on this computer, so they must be downloaded. $names lists up to three of them. Room: two lines.
settings-bios-cloud =
    { $count ->
        [one] { $count } archivo está solo en la nube y se lee al final: { $names }
       *[other] { $count } archivos están solo en la nube y se leen al final: { $names }
    }
# Context: BIOS row, in place of the status of a chosen file that is in a cloud folder and not on this computer yet. $file is its name. Room: ~60 characters.
settings-bios-row-cloud = { $file } · Solo en la nube. Se lee al final.
# Context: BIOS row, in place of the status until the files of the folder are read. Room: ~30 characters.
settings-bios-row-checking = Comprobando…
# Context: BIOS row, in place of the status when the check stopped before the file was read. Room: ~30 characters.
settings-bios-row-unchecked = Sin comprobar
# Context: BIOS section, in place of the progress when the check of the BIOS files stopped. "Rescan" is settings-bios-rescan. Room: two lines.
settings-bios-check-failed = La comprobación de los archivos de BIOS no terminó. Elige «{ settings-bios-rescan }» para intentarlo otra vez.
# Context: BIOS row button: take the file from the BIOS folder again. Room: ~14 characters; two buttons share 180 pt.
settings-bios-use-folder = Usar carpeta
# Context: BIOS row, accessible name of "Use folder". $slot is the row's name, such as Mega Drive TMSS boot ROM. Read by screen readers only.
settings-bios-use-folder-for = Usar la carpeta de BIOS para { $slot }
# Context: BIOS row button: pick the file by hand. Room: ~14 characters; two buttons share 180 pt.
settings-bios-choose-file = Elegir archivo…
# Context: BIOS row, accessible name of "Choose file…". $slot is the row's name. Read by screen readers only.
settings-bios-choose-file-for = Elegir archivo para { $slot }
# Context: BIOS row, menu of files that match the slot's size. Room: ~24 characters.
settings-bios-candidate = Elegir candidato…
# Context: BIOS row, accessible name of the candidate menu. $slot is the row's name. Read by screen readers only.
settings-bios-candidate-for = Elegir candidato de BIOS para { $slot }
# Context: TMSS BIOS row button: boot with the emulator's own open boot ROM. Room: ~16 characters.
settings-bios-builtin = Usar integrada
# Context: Accessible name of "Use built-in". Read by screen readers only.
settings-bios-builtin-name = Usar la ROM de arranque abierta integrada
# Context: BIOS row button: start the game without a BIOS. Room: ~18 characters.
settings-bios-direct = Arranque directo
# Context: Accessible name of "Use direct boot". $slot is the row's name. Read by screen readers only.
settings-bios-direct-for = Usar arranque directo para { $slot }

## Library page: folders, game database and pictures (UX-B2).

# Context: Library page, help under the heading. Room: one line.
settings-library-help = La biblioteca muestra los cartuchos de estas carpetas y de sus subcarpetas.
# Context: Library page, when no library folder is set. Room: one line.
settings-library-no-folders = Aún no hay carpetas.
# Context: Library page, button beside a folder that removes it from the library (files stay). Room: ~10 characters; the button is 80 pt wide.
settings-library-remove = Quitar
# Context: Library page, accessible name of "Remove". $path is the folder's path. Read by screen readers only.
settings-library-remove-for = Quitar { $path }
# Context: Library page, button that opens the folder picker. Room: ~16 characters.
settings-library-add-folder = Añadir carpeta…
# Context: Library page, button that scans the folders again. Room: ~12 characters.
settings-library-rescan = Volver a buscar
# Context: Library page, the Rescan button while a scan runs. Room: ~12 characters.
settings-library-scanning = Buscando…
# Context: Library page, accessible name of the Rescan button while a scan runs. Read by screen readers only.
settings-library-rescan-scanning = Volver a buscar, buscando ahora
# Context: Library page, check box: look games up in the online games repository. Room: ~28 characters.
settings-library-online-database = Base de datos de juegos en línea
# Context: Library page, check box: show the name from the game database for the console's region instead of the file name. Room: ~28 characters.
settings-library-database-names = Usar nombres de la base de datos
# Context: Library page, tooltip of Use database names.
settings-library-database-names-help = Muestra el nombre que tuvo el juego en la región de la consola elegida. Desactivado: el nombre del archivo.
# Context: Library page, label of the field where a folder path can be typed. Room: ~28 characters.
settings-library-typed = O escribe la ruta de una carpeta
# Context: Library page, placeholder of the path field: an example path. Room: ~20 characters.
settings-library-typed-hint = /ruta/a/juegos
# Context: Library page, button that adds the typed path. Room: ~8 characters.
settings-library-typed-add = Añadir
# Context: Library page, accessible name of "Add". Read by screen readers only.
settings-library-typed-add-name = Añadir la carpeta escrita
# Context: Library page, check box: download box art and screenshots for the library. Room: ~36 characters.
settings-library-download-pictures = Descargar portadas y capturas
# Context: Library page, label of the picture cache size menu. Room: ~24 characters.
settings-library-cache-limit = Límite de la caché de imágenes
# Context: Library page, button that empties the picture cache. Room: ~10 characters.
settings-library-cache-clear = Vaciar
# Context: Library page, accessible name of "Clear". Read by screen readers only.
settings-library-cache-clear-name = Vaciar la caché de imágenes
# Context: Library page, picture cache use. $size is such as 12.50 MiB. Room: one line.
settings-library-cache-used = { $size } guardados
# Context: Library page, picture cache use when the cache is full. $size is such as 512.00 MiB. Room: one line.
settings-library-cache-full = Caché llena · { $size } guardados

## Controls tab: binding rows, captures and the Hotkeys rows (UX-B2).

# Context: Controls tab, column title painted over the binding rows: the pad button. Room: ~10 characters; the column is 60 to 100 pt wide.
controls-column-button = Botón
# Context: Controls tab, column title over the keys. Room: ~14 characters.
controls-column-keyboard = Teclado
# Context: Controls tab, column title over the controller buttons. Room: ~14 characters.
controls-column-controller = Mando
# Context: Controls tab, game scope: column title over where a row comes from (Global or the game). Room: ~10 characters; the column is 110 pt wide.
controls-column-from = Origen
# Context: Controls tab, a binding row's accessible name. $action is the pad button (host data), $port the port's name in lower case, such as "port 1". Read by screen readers only.
controls-row-name = { $action } en { $port }
# Context: Controls tab, accessible name of a cap on a device's clickable key panel. $key is the key legend, $port the port's name in lower case. Read by screen readers only.
controls-key-cap = Tecla { $key } en { $port }
# Context: Checkbox on the Controls page for a declared keyboard (ADR-0067 H11). Room: ~32 characters.
controls-type-on-start = Escribir al iniciar el juego
# Context: Label for the keyboard layout selector on the Controls page (ADR-0067 H12–H13). Room: ~20 characters.
controls-key-layout = Distribución
# Context: Choice in the keyboard layout selector: physical key position (ADR-0067 H12). Room: ~18 characters.
controls-key-layout-position = Por posición
# Context: Choice in the keyboard layout selector: character produced by host layout (ADR-0067 H13). Room: ~18 characters.
controls-key-layout-character = Por carácter
# Context: Controls tab, binding row name for holding a button to open the in-play key picker (ADR-0067 §5.3). Room: ~16 characters.
controls-key-picker = Selector de teclas
# Context: Controls tab and Hotkeys page: no key or button is bound. Room: ~10 characters.
controls-binding-none = Ninguno
# Context: Controls tab, a binding row's accessible description. $keyboard and $controller are bindings or "None". Read by screen readers only.
controls-row-description = Teclado: { $keyboard }. Mando: { $controller }.
# Context: Controls tab, added to the description of a button only the 6-button pad has. Read by screen readers only.
controls-row-six-button = Solo el mando de 6 botones.
# Context: Controls tab, game scope: added to the description of a row the game overrides. $global is the global binding. Read by screen readers only.
controls-row-game-own = Propio de este juego. Global: { $global }.
# Context: Controls tab, game scope: added to the description of a row that follows the global settings. Read by screen readers only.
controls-row-from-global = De los ajustes globales.
# Context: Controls tab, painted across a row while it waits for its control. Room: ~40 characters, truncated.
controls-row-waiting = Pulsa una tecla o un botón del mando…
# Context: Controls tab, game scope: source column of a row that follows the global settings. Room: ~10 characters.
controls-source-global = Global
# Context: Controls tab, game scope: accessible description of "Use global". $value is the global binding. Read by screen readers only.
controls-global-value = Global: { $value }.
# Context: Controls tab, note while a row waits for its control. Room: one line.
controls-capture-prompt = Pulsa una tecla o un botón del mando. Escape cancela, Supr borra.
# Context: Controls tab, note while the SC-3000 keyboard's Reset row waits. SC Reset is a key's name. Room: one line.
controls-capture-prompt-sc3000 = Pulsa una tecla o un botón del mando. Supr asigna SC Reset, Retroceso borra, Escape cancela.
# Context: Controls tab, after the capture prompt: which row waits. $action is the pad button, $port the port's name in lower case. Room: one line.
controls-capture-binding = Asignando { $action } en { $port }.
# Context: Controls tab, note while a row that also takes a stick or a trigger waits. Room: one line.
controls-capture-prompt-analog = Pulsa una tecla o un botón del mando, o mueve un stick o un gatillo. Escape cancela, Supr borra.
# Context: Controls tab, painted across a row that also takes a stick or a trigger while it waits. Room: ~48 characters, truncated.
controls-row-waiting-analog = Pulsa una tecla o un botón, o mueve un stick…
# Context: Controls tab, name of a row for one direction of a stick, a knob or a pedal. $control is its name, $way the direction. Room: ~24 characters.
controls-way-row = { $control }: { $way }
# Context: Controls tab, direction of a stick or the mouse, after its name. Room: ~10 characters.
controls-way-left = izquierda
# Context: Controls tab, direction of a stick or the mouse, after its name. Room: ~10 characters.
controls-way-right = derecha
# Context: Controls tab, direction of a stick or the mouse, after its name. Room: ~10 characters.
controls-way-up = arriba
# Context: Controls tab, direction of a stick or the mouse, after its name. Room: ~10 characters.
controls-way-down = abajo
# Context: Controls tab, a lever or slider moved towards its low end, after its name. Room: ~10 characters.
controls-way-lower = más bajo
# Context: Controls tab, a lever or slider moved towards its high end, after its name. Room: ~10 characters.
controls-way-higher = más alto
# Context: Controls tab, a knob or wheel turned to the right, after its name. Room: ~16 characters.
controls-way-clockwise = sentido horario
# Context: Controls tab, a knob or wheel turned to the left, after its name. Room: ~18 characters.
controls-way-counterclockwise = sentido antihorario
# Context: Controls tab, a controller's left stick in one direction. $number is the controller, from 1, $way the direction. Room: ~36 characters.
controls-source-left-stick = Mando { $number }, stick izquierdo: { $way }
# Context: Controls tab, a controller's right stick in one direction. $number is the controller, from 1, $way the direction. Room: ~36 characters.
controls-source-right-stick = Mando { $number }, stick derecho: { $way }
# Context: Controls tab, a controller's left analog trigger. $number is the controller, from 1. Room: ~28 characters.
controls-source-left-trigger = Mando { $number }, gatillo izquierdo
# Context: Controls tab, a controller's right analog trigger. $number is the controller, from 1. Room: ~28 characters.
controls-source-right-trigger = Mando { $number }, gatillo derecho
# Context: Controls tab, the mouse moved in one direction. $way is the direction. Room: ~20 characters.
controls-source-mouse = Ratón: { $way }
# Context: Controls tab, what drives a control: how bright the game's picture is where the mouse pointer aims. Room: ~28 characters.
controls-source-pointer-light = Luz bajo el puntero
# Context: Controls tab, what drives a control: a click with the main mouse button on the game. Room: ~28 characters.
controls-source-pointer-press = Botón principal del ratón
# Context: Controls tab, warning under a row: its key is a hotkey too. $control is the key, $hotkey the action. Room: one line.
controls-also-hotkey = { $control } también es el atajo de { $hotkey }.
# Context: Controls tab, warning under a row: its key or button is on another row too. $control is the key or button, $row the other row. Room: one line.
controls-also-row = { $control } también está en { $row }.
# Context: Controls tab, note when the waiting row is no longer on the page. Room: one line.
controls-row-gone = No ha cambiado nada.
# Context: Controls tab, note after Escape while a row waited. $row is the row's name. Room: one line.
controls-row-cancelled = Cancelado. { $row } no cambia.
# Context: Controls tab, note after Tab while a row waited. $row is the row's name. Room: one line.
controls-row-tab = Tab se mueve entre controles y no se puede asignar. { $row } no cambia.
# Context: Controls tab, note after Delete cleared a row. $row is the row's name. Room: one line.
controls-row-unbound = { $row } ya no tiene asignación.
# Context: Controls tab, note after a row got its control. $control is the key, button or stick, $row the row's name. Room: one line.
controls-row-bound = { $control } ahora está en { $row }.
# Context: Controls tab, button on the row of a stick, trigger or knob: opens its sensitivity, dead zone and direction. Room: ~10 characters.
controls-adjust = Ajustar
# Context: Controls tab, accessible name of "Adjust". $row is the row's name. Read by screen readers only.
controls-adjust-for = Ajustar { $row }
# Context: Controls tab, slider in percent: how strongly a controller vibrates for the device in the port. Room: ~20 characters.
controls-vibration = Vibración
# Context: Controls tab, slider in percent: how strongly a controller vibrates for a unit plugged into the device. $unit is the unit's name. Room: ~32 characters.
controls-vibration-unit = Vibración, { $unit }
# Context: Controls tab, button beside the vibration slider: the player's controller vibrates for a moment. Room: ~12 characters.
controls-vibration-test = Probar
# Context: Controls tab, accessible name of "Test". $row is the name of the slider and its port. Read by screen readers only.
controls-vibration-test-for = Probar { $row }
# Context: Controls tab, button that restores a port's default bindings. Room: ~20 characters.
controls-reset = Restablecer predeterminados
# Context: Controls tab, accessible name of "Reset to defaults". $port is the port's name. Read by screen readers only.
controls-reset-for = Restablecer { $port } a los predeterminados
# Context: Controls tab, note after "Reset to defaults". $port is the port's name. Room: one line.
controls-reset-done = { $port } usa sus asignaciones predeterminadas.
# Context: Hotkeys page, the rewind button's row: name and accessible name. Room: ~24 characters.
controls-rewind-controller = Rebobinar (mando)
# Context: Hotkeys page, the rewind button's row while it waits. Room: ~28 characters.
controls-rewind-waiting = Pulsa un botón del mando…
# Context: Hotkeys page, accessible description of the rewind button's row. $binding is the button or "None". Read by screen readers only.
controls-binding-is = La asignación es { $binding }.
# Context: Hotkeys page, note while the rewind button's row waits. Room: one line.
controls-rewind-prompt = Pulsa un botón del mando. Escape cancela, Supr borra.
# Context: Hotkeys page, a shortcut row while it waits. Room: ~24 characters.
controls-hotkey-waiting = Pulsa el nuevo atajo…
# Context: Hotkeys page, a shortcut row's accessible description. $key is the shortcut. Read by screen readers only.
controls-hotkey-description = Atajo: { $key }.
# Context: Hotkeys page, a shortcut row's accessible description when it has no shortcut. Read by screen readers only.
controls-hotkey-description-none = Atajo: ninguno.
# Context: Hotkeys page, note while a shortcut row waits. $action is the hotkey's name. Room: one line.
controls-hotkey-prompt = Pulsa el nuevo atajo para { $action }. Escape cancela, Supr borra.

## Game Boy / Game Boy Color boot ROM roles.

# Context: BIOS settings button on a Game Boy boot ROM row to switch back to the open boot ROM. Room: ~24 characters.
settings-bios-open-gb = Usar ROM de arranque abierta
# Context: Accessible name of "Use open boot ROM"; $slot is the BIOS row's name. Read by screen readers only.
settings-bios-open-gb-for = Usar ROM de arranque abierta para { $slot }
# Context: BIOS settings row and launch-failure text: early DMG-CPU 0 boot ROM. Room: ~32 characters.
settings-bios-slot-gb-dmg0 = ROM de arranque Game Boy (DMG-0)
# Context: BIOS settings row and launch-failure text: mainline DMG boot ROM. Room: ~32 characters.
settings-bios-slot-gb-dmg = ROM de arranque Game Boy (DMG)
# Context: BIOS settings row and launch-failure text: Game Boy Pocket boot ROM. Room: ~32 characters.
settings-bios-slot-gb-mgb = ROM de arranque Game Boy Pocket (MGB)
# Context: BIOS settings row and launch-failure text: Super Game Boy boot ROM. Room: ~32 characters.
settings-bios-slot-gb-sgb = ROM de arranque Super Game Boy (SGB)
# Context: BIOS settings row and launch-failure text: Super Game Boy 2 boot ROM. Room: ~32 characters.
settings-bios-slot-gb-sgb2 = ROM de arranque Super Game Boy 2 (SGB2)
# Context: BIOS settings row and launch-failure text: Super Game Boy SNES program BIOS. Room: ~40 characters.
settings-bios-slot-snes-sgb-bios = BIOS de programa SNES de Super Game Boy (SGB)
# Context: BIOS settings row and launch-failure text: Super Game Boy 2 SNES program BIOS. Room: ~40 characters.
settings-bios-slot-snes-sgb2-bios = BIOS de programa SNES de Super Game Boy 2 (SGB2)
# Context: BIOS settings row and launch-failure text: early CGB-0 boot ROM. Room: ~32 characters.
settings-bios-slot-gb-cgb0 = ROM de arranque Game Boy Color (CGB-0)
# Context: BIOS settings row and launch-failure text: mainline Game Boy Color boot ROM. Room: ~32 characters.
settings-bios-slot-gb-cgb = ROM de arranque Game Boy Color (CGB)
# Context: BIOS settings row and launch-failure text: Game Boy Advance compatibility boot ROM. Room: ~32 characters.
settings-bios-slot-gb-agb = ROM de arranque Game Boy Advance (AGB)

## Audio buffer target (M-NGCD / #1018).

# Context: Audio settings page, caption of the ring buffer target selector. Room: ~20 characters.
settings-audio-buffer-target = Objetivo del búfer
# Context: Audio settings page, default ring buffer target choice; $ms is a number of milliseconds. Room: ~22 characters.
settings-audio-buffer-target-default = { $ms } ms (predet.)
# Context: Audio settings page, status line showing the active target; $ms is a number of milliseconds. Room: ~28 characters.
settings-audio-buffer-target-active = Objetivo activo: { $ms } ms
# Context: Audio settings page, warning when the audio device buffer forces a larger target. Room: one line.
settings-audio-buffer-target-fallback-device = El dispositivo de audio requiere un búfer mayor.
# Context: Audio settings page, warning after repeated underruns raise the active target. Room: one line.
settings-audio-buffer-target-fallback-underruns = El objetivo subió tras cortes repetidos.
# Context: Audio settings page, help text under the buffer target selector. Room: two lines.
settings-audio-buffer-target-help = Objetivos menores reducen la latencia en cola. El sistema y el dispositivo añaden su propio búfer. El objetivo sube automáticamente si hacen falta más fotogramas o hay cortes.

## Neo Geo CD Universe BIOS card preparation (#272).

# Context: Neo Geo CD settings page, button label for the opt-in card setup action. Room: ~44 characters.
settings-ngcd-prepare-card = Preparar tarjeta para Universe BIOS en CDZ
# Context: Neo Geo CD settings page, help text while card preparation is running. Room: one line.
settings-ngcd-prepare-card-busy = Preparando tarjeta de memoria…
# Context: Neo Geo CD settings page, help text when disabled because a Neo Geo CD game is running. Room: one line.
settings-ngcd-prepare-card-blocked = Cierra el juego de Neo Geo CD antes de preparar esta tarjeta.
# Context: Neo Geo CD settings page, help text under the opt-in card setup button. Room: two lines.
settings-ngcd-prepare-card-help = Inicia Universe BIOS en segundo plano para elegir CDZ y guardar la tarjeta vacía. Nunca sobrescribe datos existentes.

## Atari Lynx boot ROM (Settings → BIOS).

# Context: BIOS settings row and launch-failure text: 512-byte stock Atari Lynx boot ROM. Room: ~28 characters.
settings-bios-slot-lynx-boot = ROM de arranque de Atari Lynx
# Context: BIOS page: name of the Atari 7800 NTSC BIOS slot. Room: ~40 characters.
settings-bios-slot-a7800-ntsc-bios = BIOS NTSC de Atari 7800
# Context: BIOS page: name of the Atari 7800 PAL BIOS slot. Room: ~40 characters.
settings-bios-slot-a7800-pal-bios = BIOS PAL de Atari 7800
# Context: BIOS page: name of the ROM slot of the Atari 7800 High Score Cartridge, a product name. Room: ~40 characters.
settings-bios-slot-a7800-hsc-rom = ROM del High Score Cartridge de Atari 7800

## Famicom Disk System BIOS (Settings → BIOS).

# Context: BIOS settings row and launch-failure text: 8,192-byte Famicom Disk System BIOS ROM. Room: ~28 characters.
settings-bios-slot-fds-bios = BIOS de Famicom Disk System

## Libretro cores page and hosted core options (E3.8-2).

# Context: Settings page list and page heading: external libretro cores. Room: ~18 characters.
settings-page-libretro = Núcleos Libretro
# Context: Libretro cores page, intro under the heading. Room: one line.
settings-libretro-intro = Gestiona núcleos libretro externos, carpetas de núcleos y asociaciones de extensiones.
# Context: Libretro cores page, heading of the core folders section. Room: ~20 characters.
settings-libretro-folders-heading = Carpetas de núcleos
# Context: Libretro cores page, quiet note showing the built-in default core folder; $path is a filesystem path. Room: one line.
settings-libretro-default-dir = Carpeta predeterminada: { $path }
# Context: Libretro cores page, shown when no extra core folders have been added. Room: one line.
settings-libretro-no-folders = No hay carpetas adicionales.
# Context: Libretro cores page, button beside a core folder that removes it from the search list. Room: ~10 characters.
settings-libretro-remove-folder = Quitar
# Context: Libretro cores page, accessible name of Remove beside a core folder; $path is the folder path. Read by screen readers only.
settings-libretro-remove-folder-for = Quitar { $path }
# Context: Libretro cores page, button that opens the folder picker to add a cores folder. Room: ~16 characters.
settings-libretro-add-folder = Añadir carpeta…
# Context: Libretro cores page, button that rescans core folders for libretro cores. Room: ~12 characters.
settings-libretro-rescan = Reanalizar
# Context: Libretro cores page, Rescan button label and live status note while a scan runs. Room: ~12 characters.
settings-libretro-scanning = Analizando…
# Context: Libretro cores page, accessible name of Rescan while scanning. Read by screen readers only.
settings-libretro-rescan-scanning = Reanalizar, analizando ahora
# Context: Libretro cores page, heading of the discovered cores list. Room: ~20 characters.
settings-libretro-cores-heading = Núcleos instalados
# Context: Libretro cores page, empty state when no cores were found. Room: two lines.
settings-libretro-no-cores = No se encontraron núcleos libretro. Añade una carpeta o coloca núcleos en la carpeta predeterminada y elige Reanalizar.
# Context: Libretro cores page, small chip on a core card when a matching .info file was loaded. Room: ~8 characters.
settings-libretro-info-badge = Info
# Context: Libretro cores page, small warning chip on a core card when no .info file was found. Room: ~12 characters.
settings-libretro-no-info-badge = Sin .info
# Context: Libretro cores page, line listing supported ROM file extensions; $extensions is a comma-separated list like ".nes, .unf". Room: one line.
settings-libretro-extensions = Extensiones: { $extensions }
# Context: Libretro cores page, line summarizing required firmware for a core; $summary is host-provided text. Room: one line.
settings-libretro-firmware = Firmware: { $summary }
# Context: Libretro cores page, button that starts a core without a ROM (when the core supports contentless launch). Room: ~10 characters.
settings-libretro-launch = Iniciar
# Context: Libretro cores page, accessible name of Launch; $core is the core's display name. Read by screen readers only.
settings-libretro-launch-for = Iniciar { $core } sin juego
# Context: Libretro cores page, button that picks a ROM file to open with this core. Room: ~14 characters.
settings-libretro-open-rom = Abrir ROM…
# Context: Libretro cores page, accessible name of Open ROM…; $core is the core's display name. Read by screen readers only.
settings-libretro-open-rom-for = Abrir ROM con { $core }
# Context: Libretro cores page, heading of the file extension associations table. Room: ~28 characters.
settings-libretro-assoc-heading = Asociaciones de extensión
# Context: Libretro cores page, help line under Extension associations. Room: one line.
settings-libretro-assoc-help = Elige el núcleo libretro predeterminado para cada extensión o déjalo en Auto / Preguntar.
# Context: Libretro cores page, empty state when no extension associations exist. Room: one line.
settings-libretro-no-assoc = No hay asociaciones de extensión configuradas.
# Context: Libretro cores page, dropdown choice meaning no fixed core is pinned for an extension. Room: ~14 characters.
settings-libretro-assoc-auto = Auto / Preguntar
# Context: Libretro cores page, accessible name of an extension's core dropdown; $extension is such as ".nes". Read by screen readers only.
settings-libretro-assoc-for = Núcleo libretro predeterminado para archivos { $extension }
# Context: Game settings window for a hosted libretro core: page heading. Room: ~20 characters.
settings-libretro-options-heading = Opciones del núcleo
# Context: Game settings window for a hosted libretro core: heading for uncategorized options. Room: ~16 characters.
settings-libretro-options-general = General
# Context: Game settings window for a hosted libretro core: quiet line showing an option's default choice; $value is the choice label. Room: one line.
settings-libretro-option-default = Predeterminado: { $value }
# Context: Game settings window for a hosted libretro core: button that clears a per-game override back to the default. Room: ~10 characters.
settings-libretro-option-reset = Restablecer
# Context: Game settings window for a hosted libretro core: accessible name of Reset; $option is the option's label. Read by screen readers only.
settings-libretro-option-reset-for = Restablecer { $option } al predeterminado

# 3DO desktop settings and profile saves.
# Context: 3DO system settings section heading.
tdo-console = Consola 3DO
# Context: 3DO system settings help text under the console heading.
tdo-console-help = El modelo determina la región y la norma de vídeo. La unidad funciona a velocidad nativa (hasta 2×).
# Context: 3DO system settings label for the console model selector.
tdo-model = Modelo de consola
# Context: 3DO system settings help text for the console model selector.
tdo-model-help = Elige un modelo o deja que la ROM de sistema 1 lo identifique. El modelo predeterminado es Panasonic FZ-1 de EE. UU.
# Context: 3DO system settings choice that detects the console model automatically.
tdo-auto = Automático
# Context: 3DO system settings label for the ARM CPU clock multiplier selector.
tdo-clock = Multiplicador del reloj ARM
# Context: 3DO system settings warning under the ARM clock multiplier selector.
tdo-clock-help = Los multiplicadores superiores a 1× cambian la temporización emulada y desactivan Hardcore, Clasificación y Verificación.
# Context: 3DO system settings label for choosing where BIOS firmware is loaded from.
tdo-firmware-source = Origen del firmware
# Context: 3DO system settings help text for the firmware source selector.
tdo-firmware-source-help = Usa el firmware configurado en los ajustes de BIOS o busca los archivos originales del modelo en la carpeta de BIOS. Los archivos se identifican por su contenido.
# Context: 3DO firmware source option that uses the files chosen in BIOS settings.
tdo-firmware-configured = Ajustes de BIOS
# Context: 3DO firmware source option that scans the BIOS folder and identifies files by content.
tdo-firmware-folder = Carpeta de BIOS
# Context: 3DO BIOS settings validation error when an unsupported file is chosen; $role is the firmware slot name.
tdo-firmware-invalid = Elige un archivo original compatible para { $role }.
# Context: 3DO BIOS settings status label when a required firmware file has not been provided.
tdo-firmware-missing = Falta el archivo
# Context: 3DO BIOS settings note for firmware only needed by Japanese models.
tdo-firmware-optional = Se usa en los modelos japoneses
# Context: 3DO refusal message pointing the user to Settings → BIOS.
tdo-firmware-setup = Revisa el firmware de 3DO en Ajustes → BIOS.
# Context: 3DO refusal detail for missing firmware; $role is the firmware slot and $model is the console model.
tdo-firmware-required = Elige { $role } para { $model } en Ajustes → BIOS o coloca el archivo en la carpeta de BIOS. El archivo puede tener cualquier nombre.
# Context: 3DO refusal detail when no compatible stock firmware is known; $model is the selected console model.
tdo-firmware-unqualified = Elige otro modelo de consola. No hay firmware original compatible catalogado para { $model }.
# Context: 3DO controls page heading for a physical daisy-chained control port; $number is the port number.
tdo-port = Puerto de control { $number }
# Context: 3DO controls page help text explaining mouse, light gun, Flightstick, and Arcade Pod mappings.
tdo-port-help = Cambia las asignaciones en Controles. El ratón y la pistola siguen el puntero. En el Flightstick, X dispara. Select + X cambia de los ejes a la seta y el acelerador. En el módulo arcade, X inserta una moneda y Select pasa moneda e inicio al jugador 2.
# Context: 3DO control port device choice for an empty port.
tdo-device-none = Desconectado
# Context: 3DO control port device choice for the standard controller.
tdo-device-pad = Mando estándar
# Context: 3DO control port device choice for the 3DO mouse.
tdo-device-mouse = Ratón
# Context: 3DO control port device choice for the light gun.
tdo-device-gun = Pistola de luz
# Context: 3DO control port device choice for the Flightstick.
tdo-device-flightstick = Mando de vuelo
# Context: 3DO control port device choice for the Arcade Stick.
tdo-device-arcade-stick = Palanca arcade
# Context: 3DO control port device choice for the Extended Arcade Pod.
tdo-device-arcade-pod = Módulo arcade ampliado
# Context: Game menu item that boots a 3DO console without a disc inserted.
tdo-start-console = 3DO (sin disco)
# Context: Dialog and button title for managing saved files inside a 3DO NVRAM volume.
tdo-nvram = Gestionar partidas de 3DO
# Context: Button in the 3DO save manager that reloads the NVRAM directory.
tdo-nvram-reload = Actualizar partidas
# Context: Notice in the 3DO save manager when the console profile is running and cannot delete saves.
tdo-nvram-in-use = Cierra el juego que usa este perfil de consola antes de eliminar partidas.
# Context: Empty-state text in the 3DO save manager when no NVRAM volume exists yet.
tdo-nvram-empty = Este perfil de consola aún no tiene un volumen guardado.
# Context: Error text in the 3DO save manager when the NVRAM volume cannot be parsed.
tdo-nvram-invalid = El volumen guardado está sin formatear o dañado.
# Context: Free-space readout in the 3DO save manager; $bytes is the free byte count.
tdo-nvram-free = { $bytes } bytes libres
# Context: Row label for one file inside 3DO NVRAM; $name is the save name and $bytes is its size in bytes.
tdo-nvram-file = { $name } · { $bytes } bytes
# Context: Button in the 3DO save manager to export one save file.
tdo-nvram-export = Exportar partida
# Context: Button in the 3DO save manager to delete one save file.
tdo-nvram-delete = Eliminar partida
# Context: Confirmation button in the 3DO save manager before permanently deleting a save.
tdo-nvram-confirm = Confirmar eliminación
# Context: Button that exports the running session's working 3DO NVRAM image.
tdo-nvram-working-export = Exportar NVRAM de trabajo de 3DO
# Context: Confirmation message after exporting 3DO NVRAM.
tdo-nvram-exported = NVRAM de 3DO exportada.
# Context: Validation error when the chosen NVRAM export path overwrites the console profile file.
tdo-nvram-export-profile = Elige otro destino para la copia de trabajo. Esta ruta pertenece al perfil de consola.
# Context: Control binding label for the 3DO Fire action (light gun / Flightstick).
tdo-control-fire = Disparar
# Context: Control binding label for the 3DO Arcade Pod coin action.
tdo-control-coin = Moneda

## PC Engine CD.

# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-syscard1 = CD-ROM² System Card 1.0
# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-syscard2 = CD-ROM² System Card 2.x
# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-syscard2-us = TurboGrafx CD System Card 2.0
# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-syscard3 = Super CD-ROM² System Card 3.0
# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-syscard3-us = Super System Card 3.0
# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-gecard-blue = Tarjeta azul de Games Express
# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-gecard-green = Tarjeta verde de Games Express
# Context: BIOS list status of a PC Engine CD boot card with no file. Room: ~16 characters.
pce-bios-missing = No encontrado
# Context: BIOS list status: the file has the wrong size; $expected is in KiB, $actual in bytes. Room: one line.
pce-bios-size = Tamaño incorrecto: { $actual } bytes en lugar de { $expected } KiB
# Context: BIOS list status: the file is no known boot card. Room: one line.
pce-bios-unknown = Volcado desconocido
# Context: BIOS list status: the file is another card; $found is that card's name. Room: one line.
pce-bios-mismatch = Esto es { $found }

# Context: BIOS settings row: firmware of the NEC module for the Pioneer LaserActive. Product name. Room: ~44 characters.
settings-bios-slot-pce-nec-pac = NEC PAC de LaserActive
# Context: BIOS settings row and launch-failure text: LaserActive NEC PAC firmware. Room: one line.
pce-ld-bios-missing = No se encontró el firmware del NEC PAC.
# Context: BIOS settings row and launch-failure text: LaserActive NEC PAC firmware. Room: one line.
pce-ld-bios-invalid = Elige una imagen verificada de 512 KiB del firmware del NEC PAC.
# Context: BIOS settings row and launch-failure text: LaserActive NEC PAC firmware. Room: one line.
pce-ld-bios-region = El firmware seleccionado ({ $found }) pertenece a otra región.
# Context: BIOS settings row and launch-failure text: LaserActive NEC PAC firmware. Room: one line.
pce-ld-bios-required = LD-ROM² requiere el firmware del NEC PAC de esta región.
# Context: Launch failure: the LaserDisc image cannot be used. Room: one line.
pce-ld-media-invalid = No se pudo abrir la imagen de LD-ROM².

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Cartridge section, Atari 5200 games: help above the cartridge type menu. Auto is the menu choice. Room: two lines.
settings-cartridge-help-a5200 = Auto usa lo que se sabe del archivo. Elige un tipo si el juego no arranca o se ve mal.
# Context: BIOS settings row and launch-failure text: the Atari 5200 BIOS file. Room: ~32 characters.
settings-bios-slot-a5200-stock-bios = BIOS original de Atari 5200
# Context: BIOS settings, detail text of the Atari 5200 stock BIOS row. "Stock BIOS" is the choice of the Boot BIOS option. Room: one or two lines.
settings-bios-detail-a5200-stock-bios = Necesaria para el modo BIOS original y las modalidades de integridad.

## Game Boy Advance BIOS (Settings → BIOS).

# Context: BIOS settings row and launch-failure text: the Game Boy Advance BIOS. Room: ~32 characters.
settings-bios-slot-gba-bios = BIOS de Game Boy Advance

## Atari Jaguar and Jaguar CD (issue #718).

# Context: BIOS settings row and launch-failure text: the Jaguar console boot ROM. Room: ~32 characters.
settings-bios-slot-jag-boot = ROM de arranque de Jaguar
# Context: BIOS settings row and launch-failure text: the Jaguar DSP wave table ROM. Room: ~32 characters.
settings-bios-slot-jag-wave = ROM de ondas del DSP de Jaguar
# Context: BIOS settings row and launch-failure text: the retail Jaguar CD BIOS. Room: ~32 characters.
settings-bios-slot-jag-cd-bios = BIOS de Jaguar CD · Comercial
# Context: BIOS settings row and launch-failure text: the developer Jaguar CD BIOS. Room: ~32 characters.
settings-bios-slot-jag-cd-bios-developer = BIOS de Jaguar CD · Desarrollo
# Context: BIOS settings row and launch-failure text: the Memory Track save cartridge image. Room: ~32 characters.
settings-bios-slot-jag-memory-track = Cartucho Memory Track
# Context: Title of the Jaguar save manager window. Room: ~28 characters.
jag-saves-title = Partidas de Jaguar
# Context: Settings button that opens the Jaguar save manager. Room: ~32 characters.
jag-saves-open = Gestionar partidas de Jaguar
# Context: Button in the Jaguar save manager that reads the files again. Room: ~24 characters.
jag-saves-reload = Actualizar partidas
# Context: Help line under the Jaguar save images. Room: two lines.
jag-saves-backup-note = Al importar o eliminar, el archivo anterior se conserva al lado, con .bak añadido al nombre.
# Context: Jaguar save manager: this save has no file yet. Room: ~40 characters.
jag-saves-empty = Aún no hay nada guardado.
# Context: Jaguar save manager: file size; $bytes is a byte count. Room: ~24 characters.
jag-saves-size = { $bytes } bytes
# Context: Jaguar save manager: a running game holds this save. Room: two lines.
jag-saves-in-use = Cierra el juego en marcha antes de importar o eliminar esta partida.
# Context: Button: copy one Jaguar save to a chosen file. Room: ~20 characters.
jag-saves-export = Exportar partida
# Context: Button: replace one Jaguar save with a chosen file. Room: ~20 characters.
jag-saves-import = Importar partida
# Context: Button: delete one Jaguar save. Room: ~20 characters.
jag-saves-delete = Eliminar partida
# Context: Second press that confirms deleting a Jaguar save. Room: ~24 characters.
jag-saves-confirm-delete = Confirmar eliminación
# Context: Name of the save memory inside the Jaguar CD unit. Room: one line.
jag-saves-cd-eeprom = EEPROM de la unidad de CD (compartida)
# Context: Name of the Memory Track save cartridge memory. Room: one line.
jag-saves-memory-track = Memory Track (todos los discos)
# Context: Name of the save memory on a Jaguar cartridge. Room: one line.
jag-saves-cartridge = EEPROM del cartucho
# Context: Jaguar save manager: the cartridge has no save memory. Room: one line.
jag-saves-none = Este cartucho no tiene memoria de guardado.
# Context: Jaguar save manager for a disc game without the Memory Track save cartridge. Room: two lines.
jag-saves-no-memory-track = No hay ningún Memory Track instalado. Elige la imagen de su cartucho en Ajustes → BIOS y revisa la opción Memory Track.
# Context: Jaguar save manager opened without a game. Room: two lines.
jag-saves-choose-game = Abre los ajustes de un juego para gestionar la partida de su cartucho.
# Context: Import error: the chosen file has the wrong size; $expected and $found are byte counts. Room: two lines.
jag-saves-wrong-size = El archivo tiene { $found } bytes, pero esta partida necesita { $expected }.
# Context: Confirmation after exporting a Jaguar save. Room: one line.
jag-saves-exported = Partida exportada.
# Context: Confirmation after importing a Jaguar save. Room: one line.
jag-saves-imported = Partida importada.
# Context: Confirmation after deleting a Jaguar save. Room: one line.
jag-saves-deleted = Partida eliminada.

# Context: Global General settings toggle for loading game media into host memory.
settings-preload-game = Precargar el juego en la RAM

# Context: Help below the game preload toggle. The budget is shared across discs.
settings-preload-game-help = A partir del próximo inicio, carga el juego completo en la RAM para evitar pausas en redes o discos duros lentos. La carga puede tardar más. Los datos que superen los 2 GiB se leerán durante la partida.

# Context: Game data notice when the preload budget runs out.
settings-preload-limit = Este juego supera el límite de precarga de 2 GiB. Parte de los datos se leerá durante la partida.

# Context: Game data notice after a preload read or allocation failure.
settings-preload-unavailable = TopEmu no ha podido leer el juego completo o reservar memoria para él. Parte de los datos se leerá durante la partida.
