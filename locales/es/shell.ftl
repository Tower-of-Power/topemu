# SPDX-License-Identifier: MPL-2.0
### Spanish (es) translation of locales/en-US/shell.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# The product name. A term: never translated, referenced as { -product-name }.
-product-name = TopEmu

## Game menu (UX-A2): opening, the session, states and Quit.

# Context: Menu bar title of the Game menu. Room: ~10 characters.
shell-menu-game = Juego
# Context: Game menu item that opens the game file picker. The toolbar button says the same without the ellipsis. Room: ~24 characters.
shell-menu-open-game = Abrir juego…
# Context: Game menu submenu that lists the consoles that start on their BIOS alone, without a game. Also heads the library systems list's context menu. Room: ~32 characters.
shell-menu-start-console = Iniciar consola sin juego
# Context: Item of Start console without a game: a Mega LD (LaserActive) set to the USA, with an empty tray. Room: ~24 characters.
shell-menu-console-mega-ld-usa = Mega LD (EE. UU.)
# Context: Item of Start console without a game: a Mega LD (LaserActive) set to Japan, with an empty tray. Room: ~24 characters.
shell-menu-console-mega-ld-japan = Mega LD (Japón)
# Context: Item of Start console without a game: a Neo Geo CD with no disc. Room: ~24 characters.
shell-menu-console-neo-geo-cd = Neo Geo CD
# Context: Game menu submenu, shown only with a disc drive: the tray and the discs. Room: ~16 characters.
shell-menu-disc = Disco
# Context: Game menu item that steps the game back, as the toolbar's Rewind button does. Same text as that button. Room: ~16 characters.
shell-menu-rewind = Rebobinar
# Context: Game menu item that turns fast-forward on or off. Same text as the toolbar button. Room: ~16 characters.
shell-menu-fast-forward = Avance rápido
# Context: Game menu item that saves the state to the selected slot. Same text as the toolbar button. Room: ~16 characters.
shell-menu-save-state = Guardar estado
# Context: Game menu item that loads the state of the selected slot. Same text as the toolbar button. Room: ~16 characters.
shell-menu-load-state = Cargar estado
# Context: Accessible description of Save state and Load state: the slot they act on. Read by screen readers only.
shell-menu-state-slot = Ranura { $slot }
# Context: Game menu item that opens the state slots dialog. Room: ~24 characters.
shell-menu-state-slots = Ranuras de estado…
# Context: Title of the dialog that lists the state slots, with their pictures. Room: ~24 characters.
shell-slots-title = Ranuras de estado
# Context: Game menu item that saves a screenshot. Same text as the toolbar button. Room: ~16 characters.
shell-menu-screenshot = Captura
# Context: Game menu item that quits the application. Room: ~24 characters.
shell-menu-quit = Salir

## Settings menu. Migrated in UX-B1.

# Context: Settings menu item that opens the global Settings window. Room: ~24 characters.
shell-menu-open-settings = Abrir ajustes…
# Context: Settings menu item that opens Settings on the Controls page. Same name as the page. Room: ~24 characters.
shell-menu-controls = Controles

## View menu (UX-A2).

# Context: View menu item that hides every part of the interface but the game, for screen capture (OBS and the like). Escape brings it back. Room: ~32 characters.
shell-menu-hide-interface = Ocultar interfaz (para capturar)
# Context: View menu item and command palette entry that switches to the living room, the full-screen interface for a TV and a controller (UX-D5). Room: ~24 characters.
shell-menu-living-room = Sala de estar

## Tools menu (UX-A2).

# Context: Tools menu item that looks up fan-made ROM hacks of the running game. Never the emulator's Accuracy workarounds. Room: ~24 characters.
shell-menu-rom-hacks = Hacks de ROM…
# Context: Tools menu item and item of a library game's context menu. Asks for an IPS, BPS, UPS or xdelta file and starts the game with it applied. Room: ~28 characters.
shell-menu-apply-patch-file = Aplicar archivo de parche…
# Context: Tools menu item, shown while a patched game runs. Asks where to write a copy of the patched ROM. Room: ~28 characters.
shell-menu-export-patched-rom = Exportar ROM parcheada…
# Context: Tools menu item. Starts recording the player's input, with the present state of the game, to a movie file. Room: ~28 characters.
shell-menu-record-movie = Grabar película desde aquí
# Context: Tooltip of the menu item shell-menu-record-movie. "Saved state" is the same thing as a save state slot. Room: two lines.
shell-menu-record-movie-help = El archivo de la película contiene un estado guardado del juego. Una grabación desde el encendido no lo contiene.
# Context: Tools menu item. Starts the running game again and records the player's input from that power-on to a movie file. Room: ~28 characters.
shell-menu-record-movie-start = Grabar película desde el encendido
# Context: Tooltip of the menu item shell-menu-record-movie-start. "From here" is the other command, shell-menu-record-movie. Room: two lines.
shell-menu-record-movie-start-help = El archivo de la película no contiene ningún estado guardado del juego. Una grabación desde aquí sí lo contiene.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list: this machine has no recording. Room: two lines.
shell-movie-no-system = Aún no se pueden grabar películas de este juego.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list. $part is the name of an accessory or a chip, such as "XBAND" or "Super Game Boy", and is not translated. Room: two lines.
shell-movie-no-part = Aún no se pueden grabar películas con { $part }.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list. "Accurate" is the execution profile (execution-exact). Room: two lines.
shell-movie-no-lighter = Las películas requieren el perfil Preciso. Elige Preciso en los ajustes del juego y vuelve a abrirlo.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list: the game uses a modem. Room: two lines.
shell-movie-no-line = Una película no puede guardar lo que llega por la línea del módem.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list: several consoles run together over a link cable. Room: two lines.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list: cheats are on. Room: two lines.
shell-movie-no-cheats = Los trucos modificaron este juego. Graba desde el encendido.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list: the user changed the game's memory in the debugger, or used a cheat that is off now. Room: two lines.
shell-movie-no-modified = El depurador o un truco modificó este juego. Graba desde el encendido.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list, for "Record movie from power-on": the game runs from a patch or another source that is not a file alone. Room: two lines.
shell-movie-no-restart = Este juego no se puede iniciar de nuevo desde su archivo. Graba desde aquí.
# Context: Tools menu item while a movie records. Ends the recording and writes the file. Room: ~28 characters.
shell-menu-stop-movie = Parar y guardar película
# Context: Tools menu item while a movie plays. Ends the playback; the game goes on live. Room: ~28 characters.
shell-menu-stop-playback = Detener la película
# Context: Tools menu item. Asks for a movie file and plays it on the running game. Room: ~28 characters.
shell-menu-play-movie = Reproducir película…

## Input roll

# Context: Tools menu and title of the movie input editor.
shell-roll-title = Entradas
# Context: Short label in the movie input editor.
shell-roll-current = Turno actual { $turn }
# Context: The edit invalidated the displayed machine state.
shell-roll-stale = Ve a un turno para actualizar
# Context: Movie end turn and number of timeline edits.
shell-roll-counts = Fin { $end } · Regrabaciones { $count }
# Context: Writes the entire edited movie and ends the paused preview.
shell-roll-finish = Guardar película y cerrar
# Context: Short label in the movie input editor.
shell-roll-turn = Turno
# Context: Short label in the movie input editor.
shell-roll-show = Ver fila
# Context: Short label in the movie input editor.
shell-roll-seek = Ir al turno
# Context: Short label in the movie input editor.
shell-roll-markers = Marcadores
# Context: Short label in the movie input editor.
shell-roll-hold = Mantener pulsados
# Context: Short label in the movie input editor.
shell-roll-insert = Insertar filas
# Context: Short label in the movie input editor.
shell-roll-delete = Eliminar filas
# Context: Short label in the movie input editor.
shell-roll-marker = Marcador
# Context: Short label in the movie input editor.
shell-roll-set = Marcar
# Context: Short label in the movie input editor.
shell-roll-remove = Quitar marcador
# Context: The input roll is waiting for a movie command to finish.
shell-roll-busy = Actualizando película…
# Context: Help above the editable grid. Keep the two symbols.
shell-roll-hint = Elige un turno. Haz clic o arrastra un botón para cambiarlo. → Turno actual   ◆ Fotograma clave
# Context: Column counting records other than gamepad samples.
shell-roll-others = Otros eventos
# Context: Heading above one group of gamepad buttons. Both numbers start at one.
shell-roll-pad = Puesto { $seat } · Puerto { $port }
# Context: Short label in the movie input editor.
shell-roll-end = Fin
# Context: Short label in the movie input editor.
shell-roll-apply = Aplicar muestra
# Context: Short label in the movie input editor.
shell-roll-mouse = Ratón
# Context: Short label in the movie input editor.
shell-roll-gun = Pistola
# Context: Short label in the movie input editor.
shell-roll-paddle = Mando giratorio
# Context: Short label in the movie input editor.
shell-roll-device = Mando
# Context: Short label in the movie input editor.
shell-roll-keyboard = Teclado
# Context: Short label in the movie input editor.
shell-roll-buttons = Botones
# Context: Short label in the movie input editor.
shell-roll-offscreen = Fuera de área
# Context: Short label in the movie input editor.
shell-roll-fire = Disparo
# Context: Short label in the movie input editor.
shell-roll-held = Pulsada
# Context: Short label in the movie input editor.
shell-roll-reset = Reiniciar
# Context: Short label in the movie input editor.
shell-roll-seat = Puesto { $seat }
# Context: Short label in the movie input editor.
shell-roll-field = Campo
# Context: Help in the read-only field view of linked machines.
shell-roll-live = Entradas por campo, las más recientes primero. Ejecuta las máquinas o avanza un paso para ver las entradas.

## Status line chips (UX-A2).

# Context: Status line chip shown when one emulator approximation (HACK-00xx) was used. Not fan ROM hacks. Room: ~24 characters.
shell-chip-accuracy-workaround = Aproximación
# Context: Compact status line label for one emulator approximation when the bar is narrow. Room: ~14 characters.
shell-chip-accuracy-workaround-short = Aprox.
# Context: Status line chip shown when several emulator approximations (HACK-00xx) were used. Not fan ROM hacks. Room: ~24 characters.
shell-chip-accuracy-workarounds = Aproximaciones
# Context: Compact status line label for several emulator approximations when the bar is narrow. Room: ~14 characters.
shell-chip-accuracy-workarounds-short = Aproxs.

## Quiet play (UX-A3).

# Context: Status line chip of the Player view with no game running, in place of "Ready": how many games the library lists. Room: ~16 characters.
shell-chip-game-count = { $count ->
        [0] Sin juegos
        [one] { $count } juego
       *[other] { $count } juegos
    }
# Context: Notice over the paused game after the player asked to save the state while no completed picture exists (just after loading a state). The save is written by itself as soon as the game runs again. Room: ~60 characters.
shell-notice-save-queued = La ranura { $slot } se guarda al reanudar el juego.
# Context: Short-lived notice after the player locked time in the compare view. Room: one or two lines.
shell-notice-lock-on = Tiempo bloqueado. Ambos juegos corren, se pausan, rebobinan y guardan juntos.
# Context: Short-lived notice after time was unlocked in the compare view. Room: one line.
shell-notice-lock-off = Tiempo desbloqueado. Cada juego va por su cuenta.
# Context: Short-lived notice; $slot is the slot's number. Room: one line.
shell-notice-both-saved = Ambas pantallas: ranura { $slot } guardada
# Context: Short-lived notice; $slot is the slot's number. Room: one line.
shell-notice-both-loaded = Ambas pantallas: ranura { $slot } cargada
# Context: Notice when Apply patch file failed; $error is one sentence saying why, sometimes technical and in English. Room: one or two lines.
shell-notice-patch-failed = No se aplicó el parche. { $error }
# Context: The reason in shell-notice-patch-failed when the game is a disc, a PC-FX program or a Neo Geo set. Room: one or two lines.
shell-notice-patch-not-one-rom = Esto funciona con juegos de un solo archivo ROM, no con discos ni conjuntos de Neo Geo.
# Context: The reason in shell-notice-patch-failed when the patched ROM equals the original. "It" is the patch. Room: one line.
shell-notice-patch-no-change = No cambia este juego.
# Context: Notice after a game started with a patch that holds no checksum, such as IPS. Room: two lines.
shell-notice-patch-unchecked = Este parche no sabe si esta es la ROM correcta. Si el juego falla, prueba otra versión.
# Context: Short-lived notice after Export patched ROM wrote the file; $file is its name. Room: one line.
shell-notice-patched-rom-exported = { $file } exportado
# Context: Notice when the file chosen for Export patched ROM is the unpatched game itself, which is never overwritten. Room: one or two lines.
shell-notice-patched-rom-original = Elige otro archivo. Este es el juego original.
# Context: Notice when Export patched ROM ended without a result. Room: one or two lines.
shell-notice-patched-rom-stopped = No se escribió la ROM parcheada. La exportación se detuvo.
# Context: Notice after a movie recording ended; $file is the file name. Room: one or two lines.
shell-notice-movie-saved = Película guardada: { $file }
# Context: Error when a movie recording could not be written; $error is the reason. Room: one or two lines.
shell-notice-movie-not-saved = No se guardó la película: { $error }
# Context: Error when the game refuses to record or play a movie, or refuses a command during one; $reason is an English phrase. Room: one or two lines.
shell-notice-movie-refused = Película: { $reason }
# Context: Title of the dialog when a movie stops before its end. Room: ~40 characters.
shell-notice-movie-stopped = La película se detuvo
# Context: Notice at the end of a movie that matched everywhere. Room: one line.
shell-notice-movie-reproduced = La película terminó. El juego la reprodujo.
# Context: Notice at the end of a movie; $turn is the field of the first difference. Room: one line.
shell-notice-movie-ended-diverged = La película terminó. La primera diferencia fue en el campo { $turn }.
# Context: Notice at the end of a movie that could not be confirmed. Room: one line.
shell-notice-movie-ended-unchecked = La película terminó. El resultado no está confirmado.
# Context: Follows the notice at the end of a movie. The game runs without the save file. Room: two lines.
shell-notice-movie-go-on = Reanuda para seguir jugando. Tu archivo de guardado no se usa hasta que inicies el juego de nuevo.
# Context: Dialog line when the game went another way than the movie, seen at field $turn. Room: one line.
shell-notice-movie-diverged = En el campo { $turn } el juego no está donde estaba la película.
# Context: Dialog line; $turn is the last field where game and movie agreed. Room: one line.
shell-notice-movie-last-match = Coincidieron por última vez en el campo { $turn }.
# Context: Dialog line when game and movie never agreed. Room: one line.
shell-notice-movie-never-matched = Nunca coincidieron.
# Context: Dialog line after the one that says when game and movie last matched. $profile is the name of an execution profile, such as execution-exact. Room: one line.
shell-notice-movie-profile = La película se grabó con el perfil { $profile }.
# Context: Last dialog line: what resuming does. Room: one line.
shell-notice-movie-diverged-go-on = Reanuda para ver el resto sin comparar.
# Context: Dialog line when the game refused an input of the movie at field $turn; $error is technical. Room: two lines.
shell-notice-movie-event-refused = El juego rechazó una entrada de la película en el campo { $turn }: { $error }
# Context: Reason why a movie cannot play on the running game. Room: one line.
shell-notice-movie-not-here = este juego no puede reproducir películas
# Context: Reason why a movie does not play on the running Magnavox Odyssey game: another game card was in the console. Room: one line.
shell-notice-movie-other-card = la película se grabó con otra tarjeta
# Context: Reason why a file does not open as a movie; $error is technical. Room: one line.
shell-notice-movie-unreadable = el archivo no es una película legible ({ $error })
# Context: Notice after something failed while time was locked; $error is the technical reason in English. Room: one or two lines.
shell-notice-both-failed = Ambas pantallas: no funcionó. { $error }
# Context: Title of a dialog: locking or unlocking time was not possible. Room: one line.
shell-notice-lock-refused-title = El bloqueo del tiempo no cambió
# Context: Dialog text: why time cannot be locked. Hardcore is the achievements mode without save states. Room: one or two lines.
shell-notice-lock-hardcore = Desactiva Hardcore primero. Dos juegos en una línea de tiempo no cuentan para logros.
# Context: Dialog text: why time cannot be locked; $title is a game's name. Room: one or two lines.
shell-notice-lock-media = “{ $title }” usa un medio o un núcleo que este modo no puede reiniciar.
# Context: Dialog text: why time cannot be locked or unlocked now; $title is a game's name. Room: one or two lines.
shell-notice-lock-no-state = No se pudo conservar el punto en “{ $title }”. Deja que corra un momento e inténtalo otra vez.
# Context: Short-lived notice when an Atari 5200 game starts on the built-in open BIOS because the original one is not available. Room: one or two lines.
shell-notice-a5200-open-bios = La BIOS original no está disponible. Se usará la BIOS abierta de Atari 5200 integrada.
# Context: Short-lived notice when the player opens an archive that holds several games and the first one starts; $title is that game's name. Room: two lines.
shell-notice-archive-first = Se inició “{ $title }”, el primero de varios juegos de este archivo. Añade su carpeta a la biblioteca para elegir otro.

## Quick menu and background session (UX-A4).

# Context: Game menu item that keeps the running game alive and paused and shows the library in front of it. Also the quick menu's last item. Room: ~24 characters.
shell-menu-back-to-library = Volver a la biblioteca
# Context: Game menu item, in place of Back to library while a game waits behind the library: brings it back in front. Room: ~24 characters.
shell-menu-return-to-game = Volver al juego
# Context: Title of the quick menu that Escape or the controller's Guide button opens over the paused game. Room: ~24 characters.
shell-quick-menu-title = Menú rápido
# Context: Quick menu item that closes the menu and lets the game run again. Room: ~24 characters.
shell-quick-menu-resume = Reanudar
# Context: Quick menu item that restarts the game, as the console's reset button does. Room: ~24 characters.
shell-quick-menu-reset = Reiniciar
# Context: Quick menu item that opens the Settings window over the game. Room: ~24 characters.
shell-quick-menu-settings = Ajustes
# Context: Line in the quick menu while the game finishes its picture and pauses, before the items appear (a fraction of a second). Room: ~32 characters.
shell-quick-menu-pausing = Pausando el juego…
# Context: Line in the quick menu after Save state was chosen when no completed picture existed: the save is written as soon as the game runs again. Room: ~40 characters.
shell-quick-menu-save-queued = Se guardará al reanudar
# Context: Controller hint at the foot of the quick menu, after the D-pad's name or glyph: moving between items. Room: ~10 characters.
shell-quick-menu-hint-move = Mover
# Context: Controller hint at the foot of the quick menu, after the South button's glyph: choosing the selected item. Room: ~10 characters.
shell-quick-menu-hint-select = Elegir
# Context: Controller hint at the foot of the quick menu, after the East button's glyph: closing the menu and playing on. Room: ~10 characters.
shell-quick-menu-hint-resume = Reanudar
# Context: What a screen reader says for one controller hint of the quick menu; $control is the control named by its position ("South button"), $action one of the hint words above. Read by screen readers only.
shell-quick-menu-hint = { $control }: { $action }
# Context: Label at the start of the strip on top of the library while a game waits behind it, before the game's title. Room: ~16 characters.
shell-now-playing = Jugando ahora
# Context: Button of the Now playing strip that brings the waiting game back in front. Room: ~12 characters.
shell-now-playing-resume = Reanudar
# Context: Button of the Now playing strip that ends the waiting game, as Game > Stop does. Room: ~12 characters.
shell-now-playing-stop = Detener
# Context: What a screen reader says for the Now playing strip; $title is the waiting game's title. Read by screen readers only.
shell-now-playing-region = Jugando ahora: { $title }

## Help menu. Migrated in UX-B1.

# Context: Help menu item that opens the About dialog. Room: ~24 characters.
shell-menu-about = Acerca de { -product-name }

## Audio output notices (UX-A9).

# Context: Notice when the chosen audio output device cannot be opened; $device is its name; $error is the system's reason. Room: one line.
shell-audio-device-fallback = { $device } no está disponible ({ $error }). El sonido se reproduce en el dispositivo predeterminado del sistema.
# Context: Notice when the chosen audio output device is unplugged while playing; $device is its name. Room: one line.
shell-audio-device-unplugged = Se desconectó { $device }. El sonido pasó al dispositivo predeterminado del sistema.
# Context: Notice when the chosen audio driver does not start; $driver is its name; $error is SDL's reason. Room: one line.
shell-audio-driver-failed = El controlador de audio { $driver } no se inició ({ $error }). Se usa el controlador automático.
# Context: Notice when an audio output change is made while the Music editor owns the output. Room: one line.
shell-audio-change-after-music = La salida de audio cambiará cuando cierres Música.
# Context: Notice when the audio output cannot be reopened after a change; $error is the system's reason. Room: one line.
shell-audio-reopen-failed = No se pudo volver a abrir la salida de audio: { $error }

## Command palette (UX-A6).

# Context: Title of the command palette, the searchable list of commands that Ctrl+K (⌘K on macOS) opens over the window. Room: ~24 characters.
shell-palette-title = Paleta de comandos
# Context: Accessible name of the command palette's search box. Read by screen readers only.
shell-palette-search = Buscar comandos
# Context: Placeholder text in the empty search box of the command palette. Room: ~40 characters.
shell-palette-search-hint = Escribe para filtrar comandos
# Context: Line in the command palette when no command matches the search text. Room: ~32 characters.
shell-palette-empty = Ningún comando coincide
# Context: Keyboard hint at the foot of the command palette. Room: one line.
shell-palette-hint = Arriba y Abajo mueven, Intro ejecuta, Escape cierra
# Context: Section name at the right of a command palette row, and searched with it: the Game menu's commands. Same as the menu title. Room: ~10 characters.
shell-palette-section-game = Juego
# Context: Section name at the right of a command palette row: the Settings menu's commands. Same as the menu title. Room: ~10 characters.
shell-palette-section-settings = Ajustes
# Context: Section name at the right of a command palette row: the View menu's commands. Same as the menu title. Room: ~10 characters.
shell-palette-section-view = Ver
# Context: Section name at the right of a command palette row: the Tools menu's commands. Same as the menu title. Room: ~10 characters.
shell-palette-section-tools = Herramientas
# Context: Section name at the right of a command palette row: the Debug menu's commands (Developer view only). Same as the menu title. Room: ~10 characters.
shell-palette-section-debug = Depurar
# Context: Section name at the right of a command palette row: the Help menu's commands. Same as the menu title. Room: ~10 characters.
shell-palette-section-help = Ayuda
# Context: Command palette row that chooses a cassette recording for the Atari 2600 Supercharger. Same as the Game menu item. Room: ~32 characters.
shell-palette-open-tape = Abrir cinta…
# Context: Command palette row that opens the Neo Geo memory card and cabinet manager. Same as the Game menu item. Room: ~32 characters.
shell-palette-neo-geo-manager = Tarjeta de memoria y mueble…
# Context: Command palette row that opens the RetroAchievements drawer. Same as the Game menu item. Room: ~32 characters.
shell-palette-achievements = Logros
# Context: Command palette row that ends the running game, as Game > Stop does. Room: ~32 characters.
shell-palette-stop = Detener
# Context: Command palette row that opens Settings on the BIOS page. Same as the Settings menu item. Room: ~32 characters.
shell-palette-bios = BIOS…
# Context: Command palette row that opens the settings of the running or selected game. Same as the Settings menu item. Room: ~32 characters.
shell-palette-game-settings = Ajustes del juego…
# Context: Command palette row that scans the library folders again. Same as the View menu item. Room: ~32 characters.
shell-palette-refresh-library = Actualizar biblioteca
# Context: Command palette row that shows or hides the toolbar, as the View menu's Toolbar check box does. Room: ~32 characters.
shell-palette-toolbar = Mostrar u ocultar la barra de herramientas
# Context: Command palette row that shows or hides the cheats panel, as the View menu's Cheats check box does. Room: ~32 characters.
shell-palette-cheats = Mostrar u ocultar trucos
# Context: Command palette row, Developer view only, that shows or hides the performance panel, as the View menu's Performance check box does. Room: ~40 characters.
shell-palette-performance-panel = Mostrar u ocultar el panel de rendimiento
# Context: Command palette row that enters or leaves fullscreen. Same as the View menu item. Room: ~32 characters.
shell-palette-fullscreen = Pantalla completa
# Context: Command palette row that turns integer scaling of the picture on or off. Same as the View menu item. Room: ~32 characters.
shell-palette-integer-scaling = Escala entera
# Context: View menu item and command palette row: opens the window for the player's own image over the picture of the game, like the plastic sheets once put on a television. Room: ~32 characters.
shell-menu-screen-overlay = Lámina de pantalla…
# Context: Command palette row, shown only while the shader is off after a failure, that tries the chosen shader again. Room: ~32 characters.
shell-palette-retry-shader = Volver a activar el shader
# Context: Command palette row, Developer view only, that opens the Music editor. Same as the Tools menu item. Room: ~32 characters.
shell-palette-music = Música
# Context: Command palette row, Developer view only, that chooses a second game to run beside the current one. Same as the Tools menu item. Room: ~40 characters.
shell-palette-compare = Comparar con otro juego…
# Context: Command palette row, shown while two games are compared, that ends the comparison. Same as the Tools menu item. Room: ~32 characters.
shell-palette-leave-compare = Salir de la comparación
# Context: Command palette row, Developer view only, that records 120 seconds of performance data. Same as the Debug menu item. Room: ~40 characters.
shell-palette-record-performance = Grabar rendimiento (120 s)
# Context: Command palette row, Developer view only, shown while a performance recording runs: it stops the recording. Room: ~40 characters.
shell-palette-stop-recording = Detener grabación de rendimiento
# Context: Command palette row, Developer view only, that opens the debugger workspace beside the game. Same as the Debug menu item. Room: ~32 characters.
shell-palette-open-debugger = Abrir depurador
# Context: Command palette row, Developer view only, shown while the debugger workspace is open: it closes it. Room: ~32 characters.
shell-palette-close-debugger = Cerrar depurador
# Context: Command palette row, Developer view only, that opens the debugger with one layout preset; $preset is the preset's name (Debug, Graphics or Audio, below). Room: ~40 characters.
shell-palette-debugger-preset = Diseño del depurador: { $preset }
# Context: Command palette row, Developer view only, that opens a memory window. Same as the Debug menu item. Room: ~32 characters.
shell-palette-memory = Memoria
# Context: Command palette row, Developer view only, that opens the event viewer. Same as the Debug menu item. Room: ~32 characters.
shell-palette-event-viewer = Visor de eventos
# Context: Command palette row, Developer view only, shown while the event viewer is open: it closes it. Room: ~32 characters.
shell-palette-close-event-viewer = Cerrar visor de eventos
# Context: Command palette row, Developer view only, that turns integrity mode on (no debugger, no state edits). Same as the Debug menu item. Room: ~32 characters.
shell-palette-integrity-on = Activar modo de integridad
# Context: Command palette row, Developer view only, shown while integrity mode is on: it turns it off. Room: ~32 characters.
shell-palette-integrity-off = Desactivar modo de integridad
# Context: Command palette row in the Player view that switches to the Developer view, as Help > Developer tools does. Room: ~32 characters.
shell-palette-developer-tools-on = Mostrar herramientas de desarrollo
# Context: Command palette row in the Developer view that switches back to the Player view, as Help > Developer tools does. Room: ~32 characters.
shell-palette-developer-tools-off = Ocultar herramientas de desarrollo

## Debugger layout presets (UX-A6).

# Context: Label before the three layout preset buttons at the top of the debugger workspace, and the accessible name of the group. Room: ~12 characters.
shell-debugger-layout = Diseño
# Context: Debugger button that steps a Jaguar GPU branch and its delay slot.
shell-debugger-step-delay-slot = Ejecutar el salto y su ranura de retardo
# Context: Debugger layout preset button: the CPU workspace (registers, memory, listing, breakpoints). Also the $preset of "Debugger layout: { $preset }". Room: ~10 characters.
shell-debugger-preset-debug = Depurar
# Context: Debugger layout preset button: the graphics viewers (raster, sprite chip, video hardware). Also the $preset of "Debugger layout: { $preset }". Room: ~10 characters.
shell-debugger-preset-graphics = Gráficos
# Context: Debugger layout preset button: the sound chip viewers. Also the $preset of "Debugger layout: { $preset }". Room: ~10 characters.
shell-debugger-preset-audio = Audio
# Context: Tooltip of the Debug layout preset button, also read by screen readers. Room: one line.
shell-debugger-preset-debug-description = Registros, memoria, el listado y los puntos de interrupción, siguiendo el contador de programa
# Context: Tooltip of the Graphics layout preset button, also read by screen readers. Room: one line.
shell-debugger-preset-graphics-description = El visor del chip de vídeo de este sistema: trama, sprites o tiles
# Context: Tooltip of the Audio layout preset button, also read by screen readers. Room: one line.
shell-debugger-preset-audio-description = El visor del chip de sonido de este sistema

## Menu bar titles and the remaining menu items (UX-B1).

# Context: Menu bar title of the Settings menu. Room: ~10 characters.
shell-menu-settings = Ajustes
# Context: Menu bar title of the View menu. Room: ~10 characters.
shell-menu-view = Ver
# Context: Menu bar title of the Tools menu. Room: ~10 characters.
shell-menu-tools = Herramientas
# Context: Menu bar title of the Debug menu, Developer view only. Room: ~10 characters.
shell-menu-debug = Depurar
# Context: Menu bar title of the Help menu. Room: ~10 characters.
shell-menu-help = Ayuda
# Context: Menu bar title of the Console menu, shown while an Atari 2600 or 7800 runs: its console switches. Room: ~10 characters.
shell-menu-console = Consola
# Context: Game menu item and toolbar button that pauses the running game. Same text in both. Room: ~12 characters.
shell-menu-pause = Pausa
# Context: Game menu item and toolbar button that lets the paused game run again. Same text in both. Room: ~12 characters.
shell-menu-resume = Reanudar
# Context: Game menu item and toolbar button, in place of Reset while an Atari 2600 or 7800 runs: turns the console off and on. Also the first button of the console switches bar. Room: ~12 characters.
shell-menu-power = Encender
# Context: Game menu submenu, shown for a 32X cartridge or a game paired with a Mega CD disc: the disc that plays with it. Room: ~24 characters.
shell-menu-mega-cd-pairing = Asociación con Mega CD
# Context: Game menu submenu for a cartridge that can play with a companion disc. Room: ~24 characters.
shell-menu-companion-disc = Disco complementario
# Context: Game menu item, Mega CD and PC Engine: reads the console's backup RAM from a file. Room: ~24 characters.
shell-menu-import-backup-ram = Importar RAM de respaldo…
# Context: Game menu item, Mega CD and PC Engine: writes the console's backup RAM to a file. Room: ~24 characters.
shell-menu-export-backup-ram = Exportar RAM de respaldo…
# Context: Game menu item, PC Engine: reads the Tennokoe Bank save card from a file. Room: ~32 characters.
shell-menu-import-tennokoe-bank = Importar Tennokoe Bank…
# Context: Game menu item, PC Engine: writes the Tennokoe Bank save card to a file. Room: ~32 characters.
shell-menu-export-tennokoe-bank = Exportar Tennokoe Bank…
# Context: Game menu item, PC Engine: reads the Memory Base 128 from a file. Room: ~32 characters.
shell-menu-import-memory-base = Importar Memory Base 128…
# Context: Game menu item, PC Engine: writes the Memory Base 128 to a file. Room: ~32 characters.
shell-menu-export-memory-base = Exportar Memory Base 128…
# Context: Game menu item, GBA e-Reader only: reads a card file and swipes it; e-Reader is the product name. Room: ~24 characters.
shell-menu-scan-ereader-card = Escanear tarjeta del e-Reader…
# Context: Game menu and command palette item: shows which memory card is in each slot of the console. Room: ~24 characters.
shell-menu-memory-cards = Tarjetas de memoria…
# Context: Heading of the memory cards of a game, in the Saves tab and as a window title. Room: ~24 characters.
memory-cards-title = Tarjetas de memoria
# Context: Memory cards of a game (Saves tab and the window over the game): choice, the card that all games of the console share in this slot. Room: ~28 characters.
memory-cards-shared = Tarjeta compartida
# Context: Memory cards of a game (Saves tab and the window over the game): choice, the shared card of another slot; $slot is its name, such as "Memory card slot 2". Room: ~40 characters.
memory-cards-shared-of = Tarjeta compartida · { $slot }
# Context: Memory cards of a game (Saves tab and the window over the game): choice, nothing in the slot. Room: ~28 characters.
memory-cards-none = Sin tarjeta
# Context: Memory cards of a game (Saves tab and the window over the game): choice, makes an empty card and puts it in. Room: ~28 characters.
memory-cards-new = Nueva tarjeta para este juego
# Context: Memory cards of a game (Saves tab and the window over the game): shown in place of a title when the chosen card is not known. Room: ~28 characters.
memory-cards-missing = Tarjeta desconocida
# Context: Memory cards of a game (Saves tab and the window over the game): a card without a title; $number is an 8-digit hexadecimal identifier. Room: ~28 characters.
memory-cards-numbered = Tarjeta { $number }
# Context: Memory cards of a game (Saves tab and the window over the game): button, reads a card from a file and puts it in. Room: ~14 characters.
memory-cards-import = Importar…
# Context: Memory cards of a game (Saves tab and the window over the game): button, writes a copy of the card to a file. Room: ~14 characters.
memory-cards-export = Exportar…
# Context: Memory cards of a game (Saves tab and the window over the game): below a new card, which the game or the console formats. Room: one line.
memory-cards-unformatted = Tarjeta nueva. Aún no tiene nada guardado.
# Context: Memory cards of a game (Saves tab and the window over the game): how full the card is; $used and $free are counts of blocks, the unit of the console. Room: one line.
memory-cards-blocks = Bloques: { $used } usados, { $free } libres
# Context: Memory cards of a game (Saves tab and the window over the game): one save on the card; $title is the name that its game gave it, $blocks its size in blocks. Room: one line, cut at the end.
memory-cards-file = { $title } · { $blocks }
# Context: Memory cards of a game (Saves tab): button, deletes the chosen save from the card after a question. Room: ~14 characters.
memory-cards-delete = Eliminar…
# Context: Memory cards of a game (Saves tab): button, copies the chosen save to the card named above it. Room: ~14 characters.
memory-cards-copy = Copiar
# Context: Memory cards of a game (Saves tab): button, moves the chosen save to the card named above it after a question. Room: ~14 characters.
memory-cards-move = Mover…
# Context: Memory cards of a game (Saves tab): label of the list of cards that the chosen save can be copied or moved to. Room: ~28 characters.
memory-cards-other-card = Copiar o mover a
# Context: Memory cards of a game (Saves tab): asked before a save is deleted; $title is the name of the save. Room: a paragraph.
memory-cards-delete-question = ¿Eliminar «{ $title }» de esta tarjeta? Antes se guarda una copia de toda la tarjeta en las copias de seguridad.
# Context: Memory cards of a game (Saves tab): button that deletes the save, below memory-cards-delete-question. Room: ~14 characters.
memory-cards-delete-confirm = Eliminar
# Context: Memory cards of a game (Saves tab): asked before a save is moved; $title is the name of the save, $card the title of the other card. Room: a paragraph.
memory-cards-move-question = ¿Mover «{ $title }» a «{ $card }»? Ya no estará en esta tarjeta. Antes se guardan copias de las dos tarjetas en las copias de seguridad.
# Context: Memory cards of a game (Saves tab): button that moves the save, below memory-cards-move-question. Room: ~14 characters.
memory-cards-move-confirm = Mover
# Context: Memory cards of a game (Saves tab): message after a save was deleted. Room: one line.
memory-cards-file-deleted = Partida eliminada
# Context: Memory cards of a game (Saves tab): message after a save was copied. Room: one line.
memory-cards-file-copied = Partida copiada
# Context: Memory cards of a game (Saves tab): message after a save was moved. Room: one line.
memory-cards-file-moved = Partida movida
# Context: Memory cards of a game (Saves tab): message, the card is in the console of a game that runs, so it does not change. Room: a paragraph.
memory-cards-busy = Un juego en marcha usa esta tarjeta. Cierra el juego e inténtalo de nuevo.
# Context: Memory cards of a game (Saves tab): message, the card changed since its saves were listed. Room: a paragraph.
memory-cards-file-gone = Esta partida ya no está en la tarjeta. Mira la lista otra vez.
# Context: Memory cards of a game (Saves tab): message, the other card has a save with the same name. Room: a paragraph.
memory-cards-file-there = La otra tarjeta ya tiene esta partida. Elimínala allí primero.
# Context: Memory cards of a game (Saves tab): message, a card is new, and a game or the console formats it at the first save. Room: a paragraph.
memory-cards-file-new-card = La otra tarjeta es nueva. Guarda antes en ella desde un juego para que se formatee.
# Context: Memory cards of a game (Saves tab): message, the save does not fit; $needed and $free are counts of blocks, the unit of the console. Room: a paragraph.
memory-cards-file-full = La otra tarjeta está demasiado llena. La partida necesita { $needed } bloques y hay { $free } libres.
# Context: Memory cards of a game (Saves tab): message, the card or the save on it is damaged, so nothing was changed. Room: a paragraph.
memory-cards-file-damaged = La tarjeta o esta partida está dañada, así que no se cambió nada.
# Context: Memory cards of a game (Saves tab and the window over the game): the card's own file does not have the size of a card. Room: a paragraph.
memory-cards-damaged = Esta tarjeta no se puede usar. Su archivo tiene un tamaño incorrecto.
# Context: Memory cards of a game (Saves tab and the window over the game): the stored choice for the slot cannot be read. Room: a paragraph.
memory-cards-setting = La tarjeta elegida para esta ranura no se reconoce. Elige otra.
# Context: Memory cards of a game (Saves tab and the window over the game): message, the chosen card is already in another slot; $slot is that slot's name. Room: a paragraph.
memory-cards-in-use = Esta tarjeta ya está en: { $slot }. Una tarjeta solo puede estar en una ranura.
# Context: Memory cards of a game (Saves tab and the window over the game): message, the running console did not take the card; $slot is the slot's name. Room: a paragraph.
memory-cards-refused = No se pudo cambiar la tarjeta en: { $slot }.
# Context: Memory cards of a game (Saves tab and the window over the game): message, the file to import has another size than a card; $found and $expected are counts of bytes. Room: a paragraph.
memory-cards-import-size = Este archivo no es una tarjeta de memoria para esta consola. Tiene { $found } bytes y una tarjeta tiene { $expected }.
# Context: Memory cards of a game (Saves tab and the window over the game): message, the file to import has the size of a card and other contents. Room: a paragraph.
memory-cards-import-other = Este archivo no es una tarjeta de memoria para esta consola. El tamaño es correcto, pero el contenido no es una tarjeta.
# Context: Memory cards of a game (Saves tab and the window over the game): message after a copy of the card was written. Room: one line.
memory-cards-exported = Tarjeta de memoria exportada
# Context: Memory cards of a game (Saves tab and the window over the game): message, the copy cannot go into the folder of the program's own saves. Room: a paragraph.
memory-cards-export-live = Elige una carpeta que no sea la de guardados. TopEmu tiene ahí las tarjetas en uso.
# Context: Memory cards of a game (Saves tab and the window over the game): message, a copy was asked for a slot without a card, or with a card that has no file yet. Room: a paragraph.
memory-cards-export-empty = En esta ranura no hay ninguna tarjeta que exportar, o aún no tiene nada guardado.
# Context: Message: a state was saved with other memory cards in the console; $number is the state's slot. Room: a paragraph.
memory-cards-state = La ranura { $number } se guardó con otras tarjetas de memoria en la consola.
# Context: Message: a state was saved while a memory card slot was empty; $number is the state's slot, $slot the name of the card slot. Room: a paragraph.
memory-cards-state-empty = La ranura { $number } se guardó sin tarjeta en: { $slot }. Saca la tarjeta y vuelve a cargarla.
# Context: Message: a state was saved with another memory card; $number is the state's slot, $card the title of the card, $slot the name of the card slot. Room: a paragraph.
memory-cards-state-other = La ranura { $number } se guardó con la tarjeta «{ $card }» en: { $slot }. Pon esa tarjeta y vuelve a cargarla.
# Context: Message: a state was saved with a memory card that is no longer there; $number is the state's slot, $slot the name of the card slot. Room: a paragraph.
memory-cards-state-missing = La ranura { $number } se guardó con una tarjeta que ya no está aquí, en: { $slot }.
# Context: Button below memory-cards-state-other: puts that memory card in and loads the state. Room: ~24 characters.
memory-cards-state-put-in = Ponerla y cargar
# Context: Button below memory-cards-state-empty: takes the memory card out and loads the state. Room: ~24 characters.
memory-cards-state-take-out = Sacarla y cargar
# Context: Game menu and command palette item: shows the clock that the console or the cartridge keeps. Room: ~24 characters.
shell-menu-clock = Reloj…
# Context: Title of the Clock window over a game: the clock that the console or the cartridge keeps. Room: ~24 characters.
clock-title = Reloj
# Context: Clock window over a game: in place of the date, when the clock holds no real date. Room: ~32 characters.
clock-no-date = Sin fecha válida
# Context: Clock window over a game: a length of time, or a clock that counts days instead of a date. $days is a count, $time hours, minutes and seconds such as 04:05:06. Room: ~32 characters.
clock-span =
    { $days ->
        [one] { $days } día, { $time }
       *[other] { $days } días, { $time }
    }
# Context: Clock window over a game: where the date came from when the game started. $source is host (the time of this computer), fixed (the fixed date of the settings) or entered (a date typed by the player). Room: one line.
clock-source =
    { $source ->
        [host] Al inicio: hora del equipo
        [fixed] Al inicio: fecha fija
       *[entered] Al inicio: fecha introducida
    }
# Context: Clock window over a game: how long the game was closed, which its saved clock caught up at the start; $span is clock-span. Room: one line.
clock-away = Adelantado al inicio: { $span }
# Context: Clock window over a game: button, sets the clock to the time of this computer. Room: ~32 characters.
clock-set-now = Poner la hora actual
# Context: Clock window over a game: label of the field where the player types a date and a time. Room: ~32 characters.
clock-set-label = Fecha y hora
# Context: Clock window over a game: button beside that field, sets the clock to the typed date. Room: ~14 characters.
clock-set = Ajustar
# Context: Clock window over a game: below the field when it does not hold a date; $example is a date in the form that the field takes. Room: one line.
clock-set-form = Escribe una fecha como { $example }
# Context: Clock window over a game: label of the number and the unit of time to advance the clock by. Room: ~32 characters.
clock-advance-label = Adelantar en
# Context: Clock window over a game: button, moves the clock ahead by that time. Room: ~14 characters.
clock-advance = Adelantar
# Context: Clock window over a game: choice of the unit beside the number to advance by. $unit is minutes, hours or days. Room: ~12 characters.
clock-unit =
    { $unit ->
        [minutes] minutos
        [hours] horas
       *[days] días
    }
# Context: Clock window over a game: message, the running game did not take the change: a movie plays, or the session allows no changes. Room: a paragraph.
clock-refused = No se pudo cambiar el reloj. Una película o las reglas de esta sesión no lo permiten.
# Context: Message after a start: the clock of this computer is earlier than at the last save, so the clock of the game did not move. Room: a paragraph.
clock-notice-went-back = El reloj de este equipo marca una hora anterior a la del último guardado. El reloj del juego sigue desde donde estaba.
# Context: Message after a start: the save has a clock but does not say when it was written. "Clock" is the title of the window. Room: a paragraph.
clock-notice-no-stamp = Esta partida no indica cuándo se guardó, así que el reloj del juego sigue desde su propia fecha. En Juego → Reloj puedes poner la hora actual.
# Context: Game menu and command palette item, only while the saves of the game no longer reach their file: writes the present ones to it. save-detached-loaded and save-detached-replaced quote it. Room: ~28 characters.
shell-menu-keep-saves = Conservar estas partidas
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: nothing is in it yet. Room: one line.
console-memory-new = Como nueva. Aún no hay nada guardado en ella.
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: what it is. Room: two lines.
console-memory-shared = La consola conserva esta memoria. Todos sus juegos la comparten.
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: button, asks before it erases. Room: ~20 characters.
console-memory-reset = Restablecer…
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: the question before the reset, above console-memory-confirm and console-memory-cancel. Room: a paragraph.
console-memory-question = ¿Borrar lo que esta consola conserva para todos sus juegos? Se guarda una copia en las copias de seguridad. Lo guardado en cartuchos, tarjetas y estados se queda.
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: button, erases it. Room: ~14 characters.
console-memory-confirm = Borrar
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: button, leaves it as it is. Room: ~14 characters.
console-memory-cancel = Cancelar
# Context: Message after the memory of a console was erased. Room: one line.
console-memory-done = La memoria de la consola está como nueva
# Context: Message: the memory of a console cannot be erased while a game runs on it. Room: a paragraph.
console-memory-in-use = Un juego en marcha usa esta memoria. Cierra el juego e inténtalo de nuevo.
# Context: Help menu check item that switches between the Player and the Developer view. Room: ~24 characters.
shell-menu-developer-tools = Herramientas de desarrollo
# Context: What a screen reader says about the Developer tools check item. Read by screen readers only.
shell-menu-developer-tools-description = Muestra el depurador, el avance por fotogramas, los visores y las herramientas de desarrollo.
# Context: Shortcut column of the View menu's Hide interface item: Escape brings the interface back. Room: ~12 characters.
shell-menu-hide-interface-shortcut = Esc para salir
# Context: What a screen reader says about the Hide interface item. Read by screen readers only.
shell-menu-hide-interface-description = Oculta la interfaz para capturar. Pulsa Escape para restaurarla.
# Context: View menu check item that shows or hides the toolbar. Room: ~16 characters.
shell-menu-toolbar = Barra de herramientas
# Context: View menu, why the Toolbar check item is ticked and cannot be changed in fullscreen: tooltip and accessible description. Room: one line.
shell-menu-toolbar-fullscreen = En pantalla completa aparece siempre junto a la barra de menús.
# Context: View menu check item that shows or hides the cheats panel. Room: ~16 characters.
shell-menu-cheats = Trucos
# Context: View menu check item, Developer view only, that shows or hides the performance panel. Room: ~16 characters.
shell-menu-performance = Rendimiento
# Context: Game menu submenu for local link cable sessions.
shell-menu-link-consoles = Conectar consolas
# Context: Command palette action. $console is the console name. Room: ~30 characters.
shell-palette-link-console = Conectar { $console }
# Context: Game menu item that links two Game Gears by their link cable, each with a cartridge. Room: ~24 characters.
shell-menu-link-game-gears = Conectar dos Game Gear
# Context: Game menu submenu while two Game Gears are linked: which one's sound plays. Room: ~16 characters.
shell-menu-audio-focus = Foco de audio
# Context: Radio item of Audio focus: the sound of the left Game Gear. Room: ~24 characters.
shell-menu-game-gear-a-left = Game Gear A (izquierda)
# Context: Radio item of Audio focus: the sound of the right Game Gear. Room: ~24 characters.
shell-menu-game-gear-b-right = Game Gear B (derecha)
# Context: View menu submenu while two Game Gears are linked: which screens are shown. Room: ~24 characters.
shell-menu-game-gear-screens = Pantallas de Game Gear
# Context: Radio item of Game Gear screens: both screens next to each other. Room: ~24 characters.
shell-menu-side-by-side = Lado a lado
# Context: Radio item of Game Gear screens: the left Game Gear's screen alone. Room: ~24 characters.
shell-menu-game-gear-a-only = Solo Game Gear A
# Context: Radio item of Game Gear screens: the right Game Gear's screen alone. Room: ~24 characters.
shell-menu-game-gear-b-only = Solo Game Gear B
# Context: View menu submenu, enabled while a 32X game runs: which pictures the window shows. Room: ~24 characters.
shell-menu-mars-view = Vista de vídeo de 32X
# Context: Radio item of 32X video view: the mixed picture, as a TV shows it. Room: ~24 characters.
shell-mars-view-composite = Compuesta
# Context: Radio item of 32X video view: the Mega Drive's own layer alone. Room: ~24 characters.
shell-mars-view-mega-drive = Solo Mega Drive
# Context: Radio item of 32X video view: the 32X's own layer alone. Room: ~24 characters.
shell-mars-view-mars = Solo 32X
# Context: Radio item of 32X video view: the Mega Drive and 32X layers next to each other. Room: ~24 characters.
shell-mars-view-side-by-side = Lado a lado
# Context: Check item of 32X video view, shown with the side-by-side view: adds the mixed picture as a third pane. Room: ~32 characters.
shell-mars-view-composite-pane = Lado a lado + compuesta
# Context: Caption painted over the third pane of the 32X side-by-side view: the mixed picture. The other panes say Mega Drive and 32X, never translated. Room: ~12 characters.
shell-mars-pane-composite = Compuesta
# Context: Line in the middle of the game area until the game draws its first picture. Room: one line.
shell-waiting-first-frame = Esperando el primer fotograma…
# Context: Line under Record performance in the Debug menu and in the performance panel while recording; $seconds is the time recorded so far, of 120. Room: ~16 characters.
shell-recording-progress = ● { $seconds } s / 120 s

## Mouse and keyboard capture (UX-B1).

# Context: Menu bar title while the emulated mouse holds the pointer. Room: ~16 characters.
shell-menu-mouse-captured = Ratón capturado
# Context: Menu bar title of the mouse menu while a game with a mouse runs and the pointer is free. Room: ~16 characters.
shell-menu-mouse-input = Entrada de ratón
# Context: Help line in the mouse menu while the pointer is captured. Ctrl+Shift+M is a key name and stays as it is. Room: one line.
shell-mouse-release-help = Ctrl+Shift+M libera el ratón.
# Context: Help line in the mouse menu while the pointer is free. Ctrl+Shift+M is a key name and stays as it is. Room: one line.
shell-mouse-capture-help = Ctrl+Shift+M captura el ratón en esta ventana.
# Context: Help line in the mouse menu: how the emulated mouse's buttons map. Mega Mouse is a product name. Room: a short paragraph.
shell-mouse-buttons-help = Los clics izquierdo y derecho son los botones del ratón. Mega Mouse también usa el clic central. Intro pulsa Start cuando ningún mando usa esa tecla.
# Context: Mouse menu item that gives the pointer back to the desktop. Room: ~24 characters.
shell-menu-release-mouse = Liberar ratón
# Context: Mouse menu item that gives the pointer to the emulated mouse. Room: ~24 characters.
shell-menu-capture-mouse = Capturar ratón
# Context: Menu bar title while the emulated Mega Drive keyboard holds the keyboard. Room: ~20 characters.
shell-menu-keyboard-captured = Teclado capturado
# Context: Menu bar title of the keyboard menu while a game with an emulated keyboard runs and the keyboard is free. Room: ~20 characters.
shell-menu-keyboard-input = Entrada de teclado
# Context: Menu bar title of the SC-3000 keyboard menu. SC-3000 is a computer's name, never translated. Room: ~20 characters.
shell-menu-sc3000-input = Entrada de SC-3000
# Context: Keyboard menu item that gives the keyboard back to the interface, Mega Drive keyboard; the key names stay as they are. Room: ~32 characters.
shell-menu-release-keyboard-md = Liberar teclado (Ctrl+Alt+Esc)
# Context: Keyboard menu item that gives the keyboard back to the interface, SC-3000; the key name stays as it is. Room: ~32 characters.
shell-menu-release-keyboard = Liberar teclado (Esc)
# Context: Keyboard menu item that gives the keyboard to the emulated computer. Room: ~24 characters.
shell-menu-capture-keyboard = Capturar teclado
# Context: Chip over the bottom of the picture while the emulated mouse holds the pointer. Room: ~16 characters.
shell-capture-mouse-captured = Ratón capturado
# Context: Chip over the bottom of the picture for a few seconds after a game with a mouse starts. Room: ~16 characters.
shell-capture-mouse-available = Ratón disponible
# Context: Hint above the Mouse captured chip. Ctrl+Shift+M is a key name and stays as it is. Room: one line.
shell-capture-mouse-release-hint = Ctrl+Shift+M libera el ratón
# Context: Hint above the Mouse available chip. Ctrl+Shift+M is a key name and stays as it is. Room: one line.
shell-capture-mouse-capture-hint = Ctrl+Shift+M captura el ratón
# Context: Chip over the bottom of the picture while the emulated keyboard holds the keyboard. Room: ~20 characters.
shell-capture-keyboard-captured = Teclado capturado
# Context: Hint above the Keyboard captured chip. Ctrl+Alt+Esc is a key name and stays as it is. Room: one line.
shell-capture-keyboard-release-hint = Ctrl+Alt+Esc libera el teclado
# Context: Hotkey name on the Hotkeys page and command palette for toggling typing mode. Room: ~24 characters.
shell-hotkey-type-in-game = Escribir en el juego
# Context: Menu bar, quick menu, palette and panel button to start typing on a guest keyboard. Room: ~24 characters.
shell-menu-type-in-game = Escribir en el juego
# Context: Menu, quick menu and palette item to start typing on one of two guest keyboards. Room: ~40 characters.
shell-menu-type-in-game-device = Escribir en el juego — { $device }
# Context: Menu bar item to leave typing mode; $keys is the release shortcut. Room: ~40 characters.
shell-menu-stop-typing = Dejar de escribir ({ $keys })
# Context: Palette, quick menu and panel button to leave typing mode. Room: ~28 characters.
shell-menu-stop-typing-plain = Dejar de escribir en el juego
# Context: Palette and quick menu item to stop typing on one of two keyboards. Room: ~40 characters.
shell-menu-stop-typing-device = Dejar de escribir — { $device }
# Context: Menu bar item to stop typing on one of two keyboards; $keys is the release shortcut. Room: ~48 characters.
shell-menu-stop-typing-device-keys = Dejar de escribir — { $device } ({ $keys })
# Context: Status chip over the game while typing mode is active; $device names the guest keyboard. Room: ~32 characters.
shell-typing-active = Escribiendo: { $device }
# Context: Help line under the typing-mode chip; $keys names the release chord or Esc. Room: ~56 characters.
shell-typing-release-hint = { $keys } o menú Teclado sale del modo escritura
# Context: Combined release keys when plain Esc also leaves typing mode; $chord is Ctrl+Alt+Esc or Control+Option+Esc. Room: ~32 characters.
shell-typing-keys-escape = Esc o { $chord }

## Disc menu and Achievements item (UX-B1).

# Context: Disc submenu item that opens the console's disc tray. Room: ~16 characters.
shell-menu-open-tray = Abrir bandeja
# Context: Disc submenu item that closes the console's disc tray. Room: ~16 characters.
shell-menu-close-tray = Cerrar bandeja
# Context: Game menu submenu for Famicom Disk System disk-side controls. Room: ~12 characters.
shell-menu-disk = Disco
# Context: FDS Disk submenu item that ejects the disk. Room: ~16 characters.
shell-menu-eject-disk = Expulsar disco
# Context: FDS Disk submenu item that inserts the selected disk side. Room: ~16 characters.
shell-menu-insert-disk = Insertar disco
# Context: FDS Disk submenu item fallback for a disk side without a custom label; $number counts from 1. Room: ~16 characters.
shell-menu-disk-side = Cara { $number }
# Context: Tooltip of a disabled FDS disk side while a disk is still inserted. Room: one line.
shell-menu-fds-side-closed = Expulsa el disco para cambiar de cara.
# Context: Disc submenu, Mega LD only: the LaserDisc sides to turn to. Room: ~16 characters.
shell-menu-flip-side = Dar la vuelta
# Context: Tooltip of the disabled Flip side submenu while the tray is closed. Room: one line.
shell-menu-flip-side-closed = Abre la bandeja para cambiar de cara.
# Context: Disc submenu item for the disc or side now in the tray; $title is its name from the disc set. Room: ~32 characters.
shell-menu-disc-selected = { $title } ✓
# Context: Disc submenu item, and status line chip, for an empty tray. Room: ~16 characters.
shell-menu-no-disc = Sin disco
# Context: Disabled Disc submenu item while no disc set is open. Room: ~16 characters.
shell-menu-disc-placeholder = Disco…
# Context: Tooltip of the disabled Disc… item on a Mega LD. MMI is a file type, never translated. Room: one line.
shell-menu-disc-mega-ld-hint = Abre un archivo MMI para reproducir un LaserDisc.
# Context: Tooltip of the disabled Disc… item on a Mega CD. M3U is a file type, never translated. Room: one line.
shell-menu-disc-mega-cd-hint = Abre una imagen de disco o una lista M3U para iniciar una nueva sesión de Mega CD con ese juego de discos.
# Context: Disc submenu item and status line chip for a disc of a set without its own name; $number counts from 1. Room: ~16 characters.
shell-menu-disc-number = Disco { $number }
# Context: Disabled Game menu item when RetroAchievements cannot run in this session. Room: ~32 characters.
shell-menu-achievements-unavailable = Logros (no disponibles)
# Context: Tooltip and screen reader description of Achievements (Unavailable). Room: one line.
shell-menu-achievements-unavailable-reason = RetroAchievements no está disponible en esta sesión.
# Context: Game menu item while signed out of RetroAchievements. Room: ~32 characters.
shell-menu-achievements-signed-out = Logros (sesión cerrada)
# Context: Tooltip and screen reader description of Achievements (Signed out). Room: one line.
shell-menu-achievements-signed-out-reason = Inicia sesión en Ajustes → RetroAchievements.

## Debug menu (UX-B1).

# Context: Quiet line in the Debug menu while a Mega CD game runs: what that session cannot do. Room: one line.
shell-debugger-notice-mega-cd = Rebobinar, run-ahead y depurador no disponibles.
# Context: Quiet line in the Debug menu while a 32X CD game runs with the Accurate profile. Room: one line.
shell-debugger-notice-32x-cd = Rebobinar y run-ahead no disponibles.
# Context: Quiet line in the Debug menu while a 32X CD game runs without the Accurate profile. Accurate is the name of an accuracy setting. Room: one line.
shell-debugger-notice-32x-cd-exact = El depurador de 32X CD requiere Preciso.
# Context: Quiet line in the Debug menu while a Mega LD game runs. Room: one line.
shell-debugger-notice-mega-ld = Depurador de Mega LD no disponible.
# Context: Debug menu item and command palette row that opens the video chip's colour palette viewer. VDP is a chip name, never translated. Room: ~32 characters.
shell-viewer-palette = Paleta del VDP
# Context: Debug menu item and command palette row: the Mega Drive VDP's tile viewer. VDP and VRAM are chip names. Room: ~32 characters.
shell-viewer-tiles = Tiles de VRAM del VDP
# Context: Debug menu item and command palette row: the Mega Drive VDP's background plane viewer. Room: ~32 characters.
shell-viewer-planes = Planos del VDP
# Context: Debug menu item and command palette row: the VDP's sprite viewer. Room: ~32 characters.
shell-viewer-sprites = Sprites del VDP
# Context: Debug menu item and command palette row: the Mega Drive VDP's register viewer. VSRAM is a memory's name. Room: ~32 characters.
shell-viewer-registers = Registros del VDP y VSRAM
# Context: Debug menu item and command palette row: the Master System VDP's pattern viewer. Room: ~32 characters.
shell-viewer-sms-tiles = Patrones de VRAM del VDP
# Context: Debug menu item and command palette row: the Master System VDP's name table viewer. Room: ~32 characters.
shell-viewer-sms-planes = Tabla de nombres del VDP
# Context: Debug menu item and command palette row: the Master System VDP's register viewer. Room: ~32 characters.
shell-viewer-sms-registers = Registros del VDP

## Hotkey actions: menu items, the command palette and the Hotkeys page (UX-B1).

# Context: Hotkey action and menu item that restarts the game, as the console's reset button does. Room: ~32 characters.
shell-hotkey-reset = Reiniciar
# Context: Hotkey action that pauses or resumes the game. Room: ~32 characters.
shell-hotkey-toggle-pause = Pausa / Reanudar
# Context: Hotkey action and Debug menu item that runs the paused game for one frame. Room: ~32 characters.
shell-hotkey-advance-frame = Avanzar fotograma
# Context: Hotkey action and Debug menu item that steps the game back by one field (half a frame). Room: ~32 characters.
shell-hotkey-rewind-field = Rebobinar un campo
# Context: Hotkey action that loads the selected state slot. Room: ~32 characters.
shell-hotkey-load-slot = Cargar ranura elegida
# Context: Hotkey action that saves to the selected state slot. Room: ~32 characters.
shell-hotkey-save-slot = Guardar en ranura elegida
# Context: Hotkey action that selects the previous state slot. Room: ~32 characters.
shell-hotkey-previous-slot = Ranura anterior
# Context: Hotkey action that selects the next state slot. Room: ~32 characters.
shell-hotkey-next-slot = Ranura siguiente
# Context: Hotkey action and Debug menu item that lets the game run on from a debugger stop. Room: ~32 characters.
shell-hotkey-continue = Continuar
# Context: Hotkey action and Debug menu item that runs one CPU instruction. Room: ~32 characters.
shell-hotkey-step-instruction = Ejecutar una instrucción
# Context: Hotkey action that saves a screenshot. Room: ~32 characters.
shell-hotkey-screenshot = Hacer captura
# Context: Hotkey action: rewinds while the key is held. Room: ~32 characters.
shell-hotkey-rewind-hold = Rebobinar (mantener)
# Context: Hotkey action: fast-forwards while the key is held. Room: ~32 characters.
shell-hotkey-fast-forward-hold = Avance rápido (mantener)
# Context: Hotkey action: turns fast-forward on or off. Room: ~32 characters.
shell-hotkey-fast-forward-toggle = Avance rápido (alternar)
# Context: Hotkey action: reloads the Justifier light gun. Justifier is a product name. Room: ~32 characters.
shell-hotkey-justifier-reload = Recargar Justifier
# Context: Hotkey action that raises the volume. Room: ~32 characters.
shell-hotkey-volume-up = Subir volumen
# Context: Hotkey action that lowers the volume. Room: ~32 characters.
shell-hotkey-volume-down = Bajar volumen
# Context: Hotkey action that steps through the 32X video views. Room: ~32 characters.
shell-hotkey-cycle-32x-view = Cambiar vista de vídeo de 32X
# Context: Hotkey action and Console menu item: the Atari 2600's Game Reset switch, the 7800's Reset switch. Room: ~40 characters.
shell-hotkey-console-game-reset = Atari Game Reset
# Context: Hotkey action and Console menu item: the Select switch of the Atari 2600 and 7800. Room: ~40 characters.
shell-hotkey-console-select = Atari Select
# Context: Hotkey action: flips the Atari 2600's TV type switch between Color and black and white. Room: ~40 characters.
shell-hotkey-console-tv-type = Atari 2600 tipo de TV (Color / B/N)
# Context: Hotkey action: flips the left difficulty switch of the Atari 2600 or 7800. Room: ~40 characters.
shell-hotkey-console-left-difficulty = Atari dificultad izquierda (A / B)
# Context: Hotkey action: flips the right difficulty switch of the Atari 2600 or 7800. Room: ~40 characters.
shell-hotkey-console-right-difficulty = Atari dificultad derecha (A / B)
# Context: Hotkey action and Console menu item: the Atari 7800's Pause button, which the game reads. It does not pause the emulator. Room: ~40 characters.
shell-hotkey-console-pause = Atari 7800 Pause
# Context: Hotkey action and Game menu item: the Neo Geo Pocket's Power switch, which ends the game. Room: ~32 characters.
shell-hotkey-pocket-power = Encendido de Neo Geo Pocket
# Context: Hotkey action and Game menu item: the Neo Geo arcade cabinet's first coin slot. Room: ~32 characters.
shell-hotkey-neogeo-coin1 = Neo Geo moneda 1
# Context: Hotkey action and Game menu item: the Neo Geo arcade cabinet's second coin slot. Room: ~32 characters.
shell-hotkey-neogeo-coin2 = Neo Geo moneda 2
# Context: Hotkey action and Game menu item: the Neo Geo arcade board's Test switch. Room: ~32 characters.
shell-hotkey-neogeo-test = Interruptor Test de Neo Geo
# Context: Hotkey action and Game menu item: the Neo Geo arcade cabinet's Service button. Room: ~32 characters.
shell-hotkey-neogeo-service = Botón Service de Neo Geo
# Context: Hotkey action: makes screen 1 of the compare view wait while the other plays, or lets it play again. Room: ~32 characters.
shell-hotkey-compare-hold-one = Comparación: pantalla 1 espera
# Context: Hotkey action: the same for screen 2. Room: ~32 characters.
shell-hotkey-compare-hold-two = Comparación: pantalla 2 espera
# Context: Hotkey action: runs one frame of screen 1 of the compare view while paused. Room: ~32 characters.
shell-hotkey-compare-advance-one = Comparación: avanzar pantalla 1
# Context: Hotkey action: the same for screen 2. Room: ~32 characters.
shell-hotkey-compare-advance-two = Comparación: avanzar pantalla 2
# Context: Hotkey action: enters or leaves fullscreen. Room: ~32 characters.
shell-hotkey-fullscreen = Pantalla completa

## Toolbar (UX-B1).

# Context: What a screen reader says for the toolbar. Read by screen readers only.
shell-toolbar-region = Comandos del emulador
# Context: Toolbar button that opens the game file picker. The Game menu item says the same with an ellipsis. Room: ~12 characters under the icon.
shell-toolbar-open-game = Abrir juego
# Context: Toolbar button that opens the settings of the running or selected game. Room: ~14 characters under the icon.
shell-toolbar-game-settings = Ajustes juego
# Context: Toolbar button that opens the global Settings window. Room: ~12 characters under the icon.
shell-toolbar-settings = Ajustes
# Context: What a screen reader says for the toolbar's Settings button. Read by screen readers only.
shell-toolbar-open-settings-name = Abrir ajustes
# Context: What a screen reader says for the toolbar's Game settings button. Read by screen readers only.
shell-toolbar-open-game-settings-name = Abrir ajustes del juego
# Context: Tooltip of the disabled Game settings button with no game running and none selected. Room: one line.
shell-toolbar-game-settings-needs-game = Inicia un juego o elige uno en la biblioteca para cambiar sus ajustes.
# Context: Tooltip of the disabled Game settings button while a disc player runs with no disc. Room: one line.
shell-toolbar-game-settings-no-disc = Un reproductor sin disco no tiene ajustes de juego.
# Context: Tooltip of the disabled Rewind button while a companion disc plays. Room: one line.
shell-toolbar-rewind-unavailable = Rebobinar no está disponible con un disco complementario.
# Context: Tooltip of a toolbar button held down to act; $title is the button's name, $key the key that does the same, never translated. Room: one line.
shell-toolbar-hint-hold = { $title } (mantén { $key })
# Context: Tooltip of a toolbar button; $title is the button's name, $key the key that does the same, never translated. Room: one line.
shell-toolbar-hint-key = { $title } ({ $key })
# Context: What a screen reader says about the Rewind buttons of the toolbar and the compare view. Read by screen readers only.
shell-rewind-hold-description = Mantén pulsado para rebobinar. Actívalo con Intro para retroceder un campo.
# Context: Tooltip and screen reader description of the disabled Save state command while the game is stopped inside a frame in the debugger. Advance frame names the Debug menu item. Room: one line.
shell-save-needs-picture = Guardar necesita una imagen completa. Elige primero Avanzar fotograma.
# Context: The same reason inside the State slots dialog, under its buttons. Room: two lines.
shell-save-needs-picture-in-picker = Guardar necesita una imagen completa. Cierra este diálogo y elige Avanzar fotograma.

## Status line chips (UX-B1). A chip is a few words; its description is the tooltip and what a screen reader says.

# Context: Status line chip while a game loads; $title is the game's title. Room: ~40 characters with the title.
shell-chip-loading = Cargando { $title }…
# Context: Status line chip while a game takes more than a second to load; $title is the game's title, $seconds whole seconds. Room: ~40 characters with the title.
shell-chip-loading-seconds = Cargando { $title }… { $seconds } s
# Context: Description of the Loading chip; $title is the game's title. Room: a sentence or two.
shell-chip-loading-description = { -product-name } está preparando { $title }. Empezará en cuanto esté listo, o un diálogo explicará por qué no pudo.
# Context: Status line chip while a game waits for a file that a cloud service (iCloud, OneDrive) downloads; $title is the game's title, $seconds whole seconds, $file the file's name, never translated. Room: ~60 characters with the names.
shell-chip-loading-cloud = Cargando { $title }… { $seconds } s, descargando { $file } de la nube
# Context: Description of the same chip; $file is the file's name, $title the game's title. Room: a sentence or two.
shell-chip-loading-cloud-description = { $file } solo está en la nube, no en este equipo. { $title } empezará cuando termine la descarga.
# Context: Description of the Cancel launch button beside the Loading chip; $title is the game's title. Room: a sentence or two.
shell-chip-cancel-launch-description = Dejar de esperar a { $title }. El juego en marcha continúa.
# Context: Status line chip after writes of the game's save memory failed; $count is how many. Room: ~32 characters.
shell-chip-save-failures = { $count ->
        [one] RAM de guardado: 1 escritura fallida
       *[other] RAM de guardado: { $count } escrituras fallidas
    }
# Context: Description of the Save RAM chip; $count is how many writes failed. Room: a sentence or two.
shell-chip-save-failures-description = { $count ->
        [one] Falló la última escritura de la RAM de guardado. Se reintentará.
       *[other] Fallaron las últimas { $count } escrituras de la RAM de guardado. Se reintentarán.
    }
# Context: Status line chip when the chosen shader was turned off after a failure. Room: ~16 characters.
shell-chip-shader-off = Shader apagado
# Context: Description of the Shader off chip; $reason is a sentence saying why, View and Turn the shader back on name the menu and its item. Room: a sentence or two.
shell-chip-shader-off-description = { $reason } Ver, Volver a activar el shader, lo intenta de nuevo.
# Context: Status line chip while a different sound mix or a muted sound source is chosen. Room: ~16 characters.
shell-chip-audio-mix = Mezcla de audio
# Context: Description of the Audio mix chip. Room: one sentence.
shell-chip-audio-mix-description = Hay activa una mezcla alternativa o una fuente silenciada.
# Context: Status line chip while integrity mode is on (no debugger, no state edits). Room: ~16 characters.
shell-chip-integrity = Modo de integridad
# Context: Description of the Integrity mode chip. Room: one sentence.
shell-chip-integrity-description = Se rechazan las cargas, el rebobinado y los cambios de hacks.
# Context: Status line chip, Developer view: the selected state slot; $slot is its number. Also the notice when the slot changes. Room: ~10 characters.
shell-chip-slot = Ranura { $slot }
# Context: Description of the Slot chip. Room: one sentence.
shell-chip-slot-description = La ranura de guardado elegida.
# Context: Status line chip when the preferred video backend failed and another draws; $backend is its name (Vulkan, Metal…), never translated. Room: ~24 characters.
shell-chip-video-fallback = Vídeo { $backend } (alternativo)
# Context: Description of the video fallback chip; $backend is the backend's name. Room: a sentence or two.
shell-chip-video-fallback-description = Falló el backend de vídeo preferido. Se dibuja con { $backend }.
# Context: Status line chip, Developer view: the video backend; $backend is its name, never translated. Room: ~20 characters.
shell-chip-video = Vídeo { $backend }
# Context: Description of the video chip; $backend is the backend's name. Room: one sentence.
shell-chip-video-description = Se dibuja con { $backend }.
# Context: Status line chip for a cartridge's bank-switching scheme (Atari 2600); $short is the scheme's name, never translated, $source where it came from (below). Room: ~32 characters.
shell-chip-scheme = Esquema { $short } · { $source }
# Context: Status line chip for a cartridge's board; $short names its chips (SRAM, EEPROM), never translated, $source where the reading came from (below). Room: ~32 characters.
shell-chip-board = Placa { $short } · { $source }
# Context: Description of the board chip; $board names the whole board, $source says how it was identified (below, lowercase). Room: a sentence.
shell-chip-board-description = Placa del cartucho: { $board }, { $source }.
# Context: Status line chip after external debug edits changed the running session. Room: ~16 characters.
shell-chip-debug-modified = Modificado
# Context: Description of the Debug-modified chip. Room: one sentence.
shell-chip-debug-modified-description = Ediciones de depuración externas han cambiado esta sesión.
# Context: Status line chip, a short abbreviation for "debugger", while the debugger can stop the game. Room: ~4 characters.
shell-chip-debugger-armed = DBG
# Context: Description of the DBG chip. Room: one sentence.
shell-chip-debugger-armed-description = El depurador está armado: un punto de interrupción o un paso pueden detener el juego.
# Context: Status line chip while a movie records; $turn counts the recorded fields. Room: ~12 characters.
shell-chip-movie = REC { $turn }
# Context: Description of the movie chip; $turn is the number of recorded fields and $rerecords how often the player went back and recorded again. Room: two lines.
shell-chip-movie-description = Grabando una película: { $turn } campos, { $rerecords } regrabaciones. Selecciona para parar y guardarla.
# Context: Added to the description of the movie chip after a debugger write. Room: one sentence.
shell-chip-movie-tainted = El depurador cambió el juego durante esta grabación.
# Context: Status line chip while a movie plays; $turn counts the fields played. Room: ~12 characters.
shell-chip-movie-playing = PLAY { $turn }
# Context: Description of the chip while a movie plays; $turn of $end fields, $rerecords how often it was recorded again. Room: two lines.
shell-chip-movie-playing-description = Reproduciendo una película: campo { $turn } de { $end }, { $rerecords } regrabaciones. Selecciona para detenerla.
# Context: Status line chip while the game is paused at the end of a movie. Room: ~12 characters.
shell-chip-movie-ended = FIN
# Context: Description of that chip; $end is the number of fields. Room: one sentence.
shell-chip-movie-ended-description = La película terminó tras { $end } campos. Reanuda para seguir jugando.
# Context: Added to the description of the movie chip after the game went another way than the movie. Room: one sentence.
shell-chip-movie-diverged = El juego siguió otro camino que la película.
# Context: Added to the description of the movie chip when the game is not compared with the movie. Room: one sentence.
shell-chip-movie-unchecked = El juego no se compara con la película.
# Context: Status line chip: how much rewind history is kept; $seconds has one decimal. Room: ~20 characters.
shell-chip-rewind = Rebobinado { $seconds } s
# Context: Status line chip while rewinding: the history left; $seconds has one decimal. Room: ~20 characters.
shell-chip-rewinding = Rebobinando { $seconds } s
# Context: Status line chip when the rewind memory budget shortened the history; $seconds has one decimal. Room: ~28 characters.
shell-chip-rewind-limited = Rebobinado { $seconds } s · límite RAM
# Context: Status line chip while rewinding a history the memory budget shortened; $seconds has one decimal. Room: ~28 characters.
shell-chip-rewinding-limited = Rebobinando { $seconds } s · límite RAM
# Context: Description of the rewind chip. Room: one sentence.
shell-chip-rewind-description = Tiempo de rebobinado restante.
# Context: Description of the rewind chip when the memory budget shortened the history. Room: one sentence.
shell-chip-rewind-limited-description = El presupuesto de RAM del rebobinado ha acortado el historial disponible.
# Context: Status line chip while fast-forward runs with no speed cap and no measurement yet. FF abbreviates fast-forward. Room: ~16 characters.
shell-chip-fast-forward-unlimited = FF ilimitado
# Context: Status line chip while fast-forward runs; $speed is the speed multiple (2.5). FF abbreviates fast-forward. Room: ~10 characters.
shell-chip-fast-forward = FF ×{ $speed }
# Context: Description of the fast-forward chip. Room: one sentence.
shell-chip-fast-forward-description = El avance rápido está activado.
# Context: Description of the Accuracy workaround chips; $names lists the workarounds by id and title, never translated. Room: a paragraph.
shell-chip-accuracy-workarounds-description = El emulador usó aproximaciones para comportamientos que aún deben medirse en hardware real. { $names }.
# Context: Description of the idle chips (Ready, the game count). Room: one sentence.
shell-chip-idle-description = No hay ningún juego en marcha.
# Context: Status line chip, Developer view, with no game running. Room: ~10 characters.
shell-chip-ready = Listo
# Context: Status line chip on a console whose games start with buttons on its own case. It must be true at any moment, so it does not say that the console waits. $buttons lists them with the key that presses each, as in "Time (1): A · Start (4): Enter". Choosing the chip opens the Console controls window. Room: ~50 characters besides the list.
shell-chip-start-buttons = Botones de la consola: { $buttons }
# Context: The same chip in a narrow window. Room: ~24 characters.
shell-chip-start-buttons-short = Botones de la consola
# Context: Description of that chip. "Console controls" is the window of console-panel-title. Room: two sentences.
shell-chip-start-buttons-description = La consola inicia sus juegos con los botones de su carcasa. Selecciona para abrir Controles de la consola, que muestra las teclas de cada uno y los pulsa con el ratón.
# Context: Status chip for a keyboard or keypad. $keys names the bound host keys, $panel the panel that opens on click. Room: ~50 characters.
shell-chip-start-keys = Teclas de inicio · { $keys } · { $panel }
# Context: Same chip in a narrow window or with no host binding. $panel is the clickable panel's name. Room: ~30 characters.
shell-chip-start-keys-short = Teclas de inicio · { $panel }
# Context: Tooltip and screen reader description of the start keys chip. Room: two sentences.
shell-chip-start-keys-description = Selecciona para pulsar una tecla con el ratón. Consulta todas las asignaciones en Ajustes → Controles.
# Context: Status line chip while the game is paused. Room: ~10 characters.
shell-chip-paused = En pausa
# Context: Description of the Paused chip. Room: one sentence.
shell-chip-paused-description = El juego está en pausa.
# Context: Description of the status line chip Waiting (shell-compare-waiting) under one of two machines that run side by side. Room: one sentence.
shell-chip-waiting-description = Esta pantalla espera mientras la otra sigue.
# Context: Last status line chip of a narrow bar; $count is how many more chips had no room. Its tooltip lists them. Room: ~4 characters.
shell-chip-more = +{ $count }
# Context: Status line chip: the emulation speed; $percent is a whole percentage with its sign ("98 %"). Room: ~12 characters.
shell-chip-speed = Velocidad { $percent }
# Context: Description of the speed chip at full speed; $percent as in the chip. Room: one sentence.
shell-chip-speed-full-description = Funciona al { $percent }, a velocidad completa.
# Context: Description of the speed chip below full speed; $percent as in the chip. Room: one sentence.
shell-chip-speed-slow-description = Funciona al { $percent }, por debajo de la velocidad completa.
# Context: Status line chip, Developer view, while the speed is not measured yet. Room: ~10 characters.
shell-chip-speed-measuring = Velocidad …
# Context: Description of the Speed … chip. Room: one sentence.
shell-chip-speed-measuring-description = Midiendo la velocidad.
# Context: Status line chip while no sound plays. Room: ~16 characters.
shell-chip-audio-muted = Audio silenciado
# Context: Description of Audio muted when sound playback is off. Room: one sentence.
shell-chip-audio-off-description = La reproducción de audio está desactivada.
# Context: Description of Audio muted under one of two machines that run side by side, while only the other one is heard. Room: one sentence.
shell-chip-audio-other-screen-description = Sin sonido: el audio está en la otra pantalla.
# Context: Description of Audio muted while rewinding. Room: one sentence.
shell-chip-audio-rewind-description = El audio se silencia durante el rebobinado.
# Context: Description of Audio muted while paused or starting. Room: one sentence.
shell-chip-audio-paused-description = El audio se silencia en pausa o al iniciar.
# Context: Status line chip while the sound is slowed to follow a slow game. Room: ~16 characters.
shell-chip-audio-slowed = Audio ralentizado
# Context: Description of Audio slowed. Room: one sentence.
shell-chip-audio-slowed-description = El audio se ralentiza para acompasarse, por lo que suena más grave.
# Context: Status line chip while the sound settles after the game is back to speed. Room: ~16 characters.
shell-chip-audio-recovering = Audio estabilizándose
# Context: Description of Audio recovering. Room: one sentence.
shell-chip-audio-recovering-description = La velocidad del juego vuelve a estar en rango. El audio se está estabilizando.
# Context: Status line chip while the sound runs faster with a fast game. Room: ~16 characters.
shell-chip-audio-sped-up = Audio acelerado
# Context: Description of Audio sped up. Room: one sentence.
shell-chip-audio-sped-up-description = El audio va más rápido con el juego, por lo que suena más agudo.
# Context: Status line chip, Developer view, while sound plays normally. Room: ~16 characters.
shell-chip-audio-on = Audio activo
# Context: Description of Audio on. Room: one sentence.
shell-chip-audio-on-description = Se está reproduciendo audio.
# Context: Status line chip while the disc tray is open. Room: ~12 characters.
shell-chip-tray-open = Bandeja abierta
# Context: Status line chip while the Famicom Disk System disk is ejected. Room: ~16 characters.
shell-chip-disk-ejected = Disco expulsado
# Context: Status line chip when the LaserDisc picture cannot be decoded. Room: ~32 characters.
shell-chip-laserdisc-video = Vídeo de LaserDisc no disponible
# Context: Description of the LaserDisc video chip. Room: one sentence.
shell-chip-laserdisc-video-description = No se pudo decodificar la imagen de LaserDisc solicitada.

## Where a cartridge board reading came from: the board chip's $source (UX-B1).

# Context: $source of the board chip: read from the cartridge's configuration files. Room: ~20 characters.
shell-board-source-cartridge-files = Archivos del cartucho
# Context: $source of the board chip: a board with no mapper. Room: ~20 characters.
shell-board-source-linear = Lineal simple
# Context: $source of the board chip: guessed from the cartridge's header. Room: ~20 characters.
shell-board-source-header = Deducida de la cabecera
# Context: $source of the board chip: an unverified board. Room: ~20 characters.
shell-board-source-unverified = Sin verificar
# Context: $source of the board chip: the save hardware is unknown, so saves are off. Room: ~20 characters.
shell-board-source-save-disabled = Guardado desactivado
# Context: $source of the board chip: a known exception in the catalogue. Room: ~20 characters.
shell-board-source-exception = Excepción conocida
# Context: $source of the board chip: a verified board revision. Room: ~20 characters.
shell-board-source-revision = Revisión verificada
# Context: $source of the board chip: chosen by the player in the game's settings. Room: ~20 characters.
shell-board-source-explicit = Explícita
# Context: $source of the scheme chip: named by the cartridge catalogue. Room: ~20 characters.
shell-board-source-catalogue = Catálogo
# Context: $source of the scheme chip: named by the file's name. Room: ~20 characters.
shell-board-source-file-name = Nombre de archivo
# Context: $source of the scheme chip: read from the cartridge image. Room: ~20 characters.
shell-board-source-detected = Detectada
# Context: $source of the board chip's description, lowercase, after "Cartridge board: <board>,". Room: one clause.
shell-board-source-cartridge-files-description = identificada por los archivos de configuración del cartucho
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-linear-description = placa lineal simple
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-header-description = deducida de la cabecera del cartucho
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-unverified-description = placa sin verificar, con las reglas normales de cabecera
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-save-disabled-description = hardware de guardado desconocido — guardado desactivado
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-exception-description = coincide con una excepción de placa conocida
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-revision-description = coincide con una revisión de placa verificada
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-explicit-description = elegida en los ajustes de este juego
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-catalogue-description = indicada por el catálogo de cartuchos
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-file-name-description = indicada por el nombre del archivo
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-detected-description = leída de la imagen del juego

## RetroAchievements status line pill (UX-B1). RA abbreviates RetroAchievements, a service's name.

# Context: Status line pill while signed out of RetroAchievements. Room: ~20 characters.
shell-ra-pill-signed-out = RA: sin sesión
# Context: Status line pill while connecting to RetroAchievements. Room: ~20 characters.
shell-ra-pill-connecting = RA: conectando
# Context: Status line pill in Softcore mode (achievements with save states allowed). Room: ~20 characters.
shell-ra-pill-softcore = RA: Softcore
# Context: Status line pill in Hardcore mode (no save states or rewind). Room: ~20 characters.
shell-ra-pill-hardcore = RA: Hardcore
# Context: Status line pill when this session cannot earn Hardcore achievements. Room: ~20 characters.
shell-ra-pill-ineligible = RA: no apto
# Context: Status line pill while RetroAchievements cannot be reached. Room: ~20 characters.
shell-ra-pill-offline = RA: sin conexión
# Context: Status line pill with the game's Rich Presence line; $pill is one of the pills above, $presence the game's own text, never translated. Room: ~60 characters.
shell-ra-pill-presence = { $pill } · { $presence }
# Context: Tooltip of the RA: Signed out pill. Room: one line.
shell-ra-signed-out-description = Sesión de RetroAchievements cerrada. Haz clic para abrir Logros.
# Context: Tooltip of the RA: Connecting pill. Room: one line.
shell-ra-connecting-description = Conectando con RetroAchievements. Haz clic para abrir Logros.
# Context: Tooltip of the RA: Softcore pill. Room: one line.
shell-ra-softcore-description = El modo Softcore de RetroAchievements está activo. Haz clic para abrir Logros.
# Context: Tooltip of the RA: Hardcore pill. Room: one line.
shell-ra-hardcore-description = El modo Hardcore de RetroAchievements está activo. Haz clic para abrir Logros.
# Context: Tooltip of the RA: Ineligible pill. Room: one line.
shell-ra-ineligible-description = Esta sesión no es apta para el modo Hardcore de RetroAchievements. Haz clic para abrir Logros.
# Context: Tooltip of the RA: Offline pill. Room: one line.
shell-ra-offline-description = RetroAchievements no tiene conexión. Haz clic para abrir Logros.
# Context: Line of the RetroAchievements pill's tooltip; $presence is the game's own Rich Presence text, never translated. Room: one line.
shell-ra-rich-presence = Rich Presence: { $presence }

## Notices over the picture and the guest diagnostic toast (UX-B1).

# Context: Button of the notice after a screenshot: opens its folder. Room: ~16 characters.
shell-notice-show-in-folder = Mostrar en carpeta
# Context: Button of the notice after a movie was saved: puts the path of the file on the clipboard. Room: ~16 characters.
shell-notice-copy-path = Copiar ruta
# Context: Line of the Developer view's guest diagnostic toast, before Copy prompt. The prompt itself stays in English on purpose. Room: one line.
shell-guest-prompt-offer = { -product-name } puede escribir un prompt que pida a tu asistente de IA que lo arregle.
# Context: Button of the guest diagnostic toast: copies an English prompt for an AI assistant. Room: ~16 characters.
shell-guest-copy-prompt = Copiar prompt
# Context: Button of the guest diagnostic toast that hides it; the note stays in the game's Details. Room: ~10 characters.
shell-guest-close = Cerrar
# Context: Chip of the guest diagnostic toast for two seconds after Copy prompt. Room: ~10 characters.
shell-guest-copied = Copiado

## State slots dialog (UX-B1).

# Context: State slots dialog line when no slot holds a save. Room: one line.
shell-slots-empty = Aún no hay estados guardados.
# Context: State slots dialog, quiet line under "No saved states yet.". Room: one line.
shell-slots-empty-help = Elige una ranura y guarda el estado actual.
# Context: Row of the state slot list for a slot with a save; $slot is its number. Room: ~18 characters.
shell-slots-row-saved = Ranura { $slot } · Usada
# Context: Row of the state slot list for an empty slot; $slot is its number. Room: ~18 characters.
shell-slots-row-empty = Ranura { $slot } · Vacía
# Context: State slots dialog button that loads the selected slot. Room: ~10 characters.
shell-slots-load = Cargar
# Context: State slots dialog button that saves to the selected slot. Room: ~10 characters.
shell-slots-save = Guardar
# Context: State slots dialog button that closes it. Room: ~10 characters.
shell-slots-close = Cerrar
# Context: State slots dialog question before replacing a save; $slot is the slot's number. Room: one line.
shell-slots-replace-question = La ranura { $slot } ya tiene un guardado. ¿Reemplazarlo?
# Context: State slots dialog button that replaces the save after the question. Room: ~10 characters.
shell-slots-replace = Reemplazar
# Context: What a screen reader says for the picture of a saved state. Read by screen readers only.
shell-slots-thumbnail = Miniatura de la partida guardada
# Context: Placeholder in the picture frame of the State slots dialog for a slot without a picture. Room: ~16 characters.
shell-slots-no-preview = Sin vista previa
# Context: State slots dialog: when the selected slot was saved; $saved is a date or "2 hours ago", already formatted. Room: one line.
shell-slots-saved-at = Guardado { $saved }
# Context: State slots dialog, quiet line: the frame the save was made at; $field is a count of fields (half frames). Room: one line.
shell-slots-field = Campo { $field }

## Compare view (UX-B1). Screen 1 is the running game, screen 2 the second game beside it.

# Context: What a screen reader says for the status bar under one of the two pictures; $screen is 1 or 2. Read by screen readers only.
shell-compare-status = Estado de la pantalla { $screen }
# Context: What a screen reader says for the compare view's middle column. Read by screen readers only.
shell-compare-region = Comandos de comparación
# Context: Name and tooltip of the screen button of the screen that has the controllers and audio; $screen is 1 or 2. Room: one line.
shell-compare-activate-active = Pantalla { $screen }: tiene los mandos y el audio
# Context: Name and tooltip of the screen button that gives that screen the controllers and audio; $screen is 1 or 2. Room: one line.
shell-compare-activate = Pantalla { $screen }: darle los mandos y el audio
# Context: Name and tooltip of a compare button; $screen is 1 or 2, $slot the selected slot's number. Room: one line.
shell-compare-load = Pantalla { $screen }: cargar estado de la ranura { $slot }
# Context: Name and tooltip of a compare button; $screen is 1 or 2, $slot the selected slot's number. Room: one line.
shell-compare-save = Pantalla { $screen }: guardar estado en la ranura { $slot }
# Context: Name and tooltip of a compare button held to rewind; $screen is 1 or 2. Room: one line.
shell-compare-rewind = Pantalla { $screen }: rebobinar (mantener)
# Context: Name and tooltip of a compare button that runs one frame; $screen is 1 or 2. Room: one line.
shell-compare-step = Pantalla { $screen }: avanzar un fotograma
# Context: Name and tooltip of a compare button that lets a paused screen run; $screen is 1 or 2. Room: one line.
shell-compare-resume = Pantalla { $screen }: reanudar
# Context: Name and tooltip of a compare button that pauses a screen; $screen is 1 or 2. Room: one line.
shell-compare-pause = Pantalla { $screen }: pausa
# Context: Name and tooltip of the Sync controllers button while it is on. Room: one line.
shell-compare-sync-on = Sincronizar mandos: ambas pantallas reciben los mandos
# Context: Name and tooltip of the Sync controllers button while it is off. Room: one line.
shell-compare-sync-off = Sincronizar mandos: solo la pantalla elegida recibe los mandos
# Context: Name and tooltip of the compare button that chooses another second game. Room: one line.
shell-compare-change-game = Elegir otro juego para la pantalla 2…
# Context: Name and tooltip of the compare button that ends the comparison. Room: one line.
shell-compare-leave = Salir de la comparación: cerrar la pantalla 2
# Context: Tooltip of a disabled compare Rewind button. Room: one line.
shell-compare-no-rewind = Esta sesión aún no tiene historial de rebobinado.
# Context: Name and tooltip of the Lock time button while it is on. While locked, both games run on one shared timeline and pause, rewind and save together. Room: one line.
shell-compare-lock-on = Bloquear el tiempo: ambos juegos comparten una línea de tiempo
# Context: Name and tooltip of the Lock time button while it is off. Room: one line.
shell-compare-lock-off = Bloquear el tiempo: cada juego va por su cuenta
# Context: Name and tooltip of the screen button of the screen that has the controllers, while time is locked; $screen is 1 or 2. Room: one line.
shell-compare-takes-pads = Pantalla { $screen }: tiene los mandos
# Context: Name and tooltip of the screen button that gives that screen the controllers, while time is locked; $screen is 1 or 2. Room: one line.
shell-compare-give-pads = Pantalla { $screen }: darle los mandos
# Context: Name and tooltip of the button that gives each screen a player of its own, while it is on. Room: one line.
shell-compare-each-on = Un mando para cada una: jugador 1 en la pantalla 1, jugador 2 en la pantalla 2
# Context: Name and tooltip of the button that gives each screen a player of its own, while it is off. Room: one line.
shell-compare-each-off = Un mando para cada una: dar la pantalla 2 al jugador 2
# Context: Name and tooltip of the button that makes one screen wait while the other plays, to line both games up; $screen is 1 or 2. Room: one line.
shell-compare-hold = Pantalla { $screen }: esperar mientras la otra juega
# Context: Name and tooltip of the same button while that screen waits; $screen is 1 or 2. Room: one line.
shell-compare-release = Pantalla { $screen }: en espera, dejar que siga
# Context: Name and tooltip of the button that runs one frame of one screen while the other stands still; $screen is 1 or 2. Room: one line.
shell-compare-advance = Pantalla { $screen }: avanzar solo esta un fotograma
# Context: Tooltip of a disabled button that only works while both games are paused. Room: one line.
shell-compare-needs-pause = Primero pon la pausa.
# Context: Tooltip of a disabled button, and a short notice, in the moment after time is locked while both games return to where they were. Room: one line.
shell-compare-rejoining = Ambos juegos aún están volviendo a donde estaban.
# Context: Name and tooltip of the Same clock button while it is on. Both games have a clock of their own, as in a cartridge. Room: one line.
shell-compare-clock-on = Mismo reloj: un cambio en el reloj de un juego vale para ambos
# Context: Name and tooltip of the Same clock button while it is off. Turning it on sets both clocks. Room: one line.
shell-compare-clock-off = Mismo reloj: poner los relojes de ambos juegos a la hora de este equipo
# Context: Tooltip of the disabled Same clock button, and a short notice when a clock could not be changed, while one screen waits. Room: one line.
shell-compare-clock-waits = Una pantalla está en espera. Primero deja que siga, para que puedan cambiar los dos relojes.
# Context: Message while two games run beside each other with the Same clock button on: one game took a change of the clock and the other did not, so the button went off; $screen is 1 or 2. Room: a paragraph.
shell-compare-clock-apart = El reloj de la pantalla { $screen } no aceptó el cambio, así que los dos juegos ya no comparten el mismo reloj.
# Context: Name and tooltip of the pause button for both games while time is locked. Room: one line.
shell-compare-both-pause = Ambas pantallas: pausa
# Context: Name and tooltip of the pause button for both games while they are paused. Room: one line.
shell-compare-both-resume = Ambas pantallas: reanudar
# Context: Name and tooltip of a button held to rewind both games together. Room: one line.
shell-compare-both-rewind = Ambas pantallas: rebobinar (mantener)
# Context: Name and tooltip of the button that loads both games from one slot; $slot is its number. Room: one line.
shell-compare-both-load = Ambas pantallas: cargar estado de la ranura { $slot }
# Context: Name and tooltip of the button that saves both games to one slot; $slot is its number. Room: one line.
shell-compare-both-save = Ambas pantallas: guardar estado en la ranura { $slot }
# Context: Tooltip of the disabled load button: the two games have no save together in that slot. Room: one line.
shell-compare-slot-empty = Estos dos juegos no tienen una partida conjunta en esta ranura.
# Context: Label over the picture of a screen that waits while the other one plays. Room: ~12 characters.
shell-compare-waiting = En espera
# Context: Label and accessible name of the slider that fades between the sound of the two screens. Room: ~20 characters.
shell-compare-balance = Balance de sonido
# Context: Label at the slider end where only screen 1 is heard. Room: ~12 characters.
shell-compare-balance-one = Pantalla 1
# Context: Label at the slider end where only screen 2 is heard. Room: ~12 characters.
shell-compare-balance-two = Pantalla 2
# Context: Button that puts the sound slider back in the middle: screen 1 in the left speaker, screen 2 in the right one. Room: ~12 characters.
shell-compare-balance-split = Dividir

## Performance panel, Developer view (UX-B1). Numbers arrive formatted.

# Context: Heading of the performance panel. Room: ~20 characters.
shell-performance-title = Rendimiento
# Context: Performance panel: the emulation speed; $percent is a whole number. Room: ~16 characters.
shell-performance-speed = { $percent }% de velocidad
# Context: Performance panel: the time one field may take; $ms has two decimals. Room: ~20 characters.
shell-performance-budget = { $ms } ms de presupuesto
# Context: Performance panel: audio buffer use; $queued and $capacity are sample counts, $underruns a count. Room: one line.
shell-performance-audio = Audio   { $queued } / { $capacity } muestras · { $underruns } vacíos
# Context: Performance panel, quiet line: CPU instructions per field from the Linux performance counters; $thousands is in thousands. Linux PMU is a technical name. Room: one line.
shell-performance-host-instructions = Linux PMU · { $thousands }k instr / campo simple
# Context: Performance panel, quiet line: timings are measured by the host's clock. Room: one line.
shell-performance-wall-time = Tiempo real del anfitrión
# Context: Performance panel, Mega LD: core time per field. Room: ~16 characters.
shell-performance-mld-core = Núcleo / campo
# Context: Performance panel, Mega LD: the 95th percentile of the compositor's time. Room: ~16 characters.
shell-performance-mld-compositor = Compositor p95
# Context: Performance panel, Mega LD: video frames not decoded in time; $count is a count. Room: one line.
shell-performance-mld-decode-misses = Fallos de decodificación   { $count }
# Context: Performance panel, Mega LD: video frames ready ahead of time; $count is a count. Room: one line.
shell-performance-mld-prefetch-hits = Aciertos de precarga   { $count }
# Context: Performance panel section heading: time per emulated chip. Room: one line.
shell-performance-components = Presupuesto por componente
# Context: Performance panel line before the first measured field. Room: one line.
shell-performance-waiting = Esperando un campo…
# Context: Performance panel, quiet line; $fields is how many fields were sampled. Room: one line.
shell-performance-mean = Media de { $fields } campos muestreados · hilo del núcleo
# Context: Performance panel, quiet line: what the percentages are of. Room: one line.
shell-performance-percent-note = Porcentaje del campo medido + espera del núcleo
# Context: Performance panel, one chip's time; $ms has two decimals, $percent is padded to three places. Room: ~16 characters, monospaced.
shell-performance-row = { $ms } ms  { $percent }%
# Context: Performance panel, collapsible section: work counts per field. Room: one line.
shell-performance-work = Trabajo por campo muestreado
# Context: Performance panel section heading: the presenter thread's timings. Room: one line.
shell-performance-presenter = Hilo de presentación (solapa la espera del núcleo)
# Context: Performance panel button that records 120 seconds of performance data. Room: ~16 characters.
shell-performance-record = Grabar
# Context: Performance panel button that stops the recording. Room: ~16 characters.
shell-performance-stop-recording = Detener grabación
# Context: Performance panel, quiet line: the latest frame interval; $ms has one decimal. Room: one line.
shell-performance-frame-interval = Intervalo de fotograma   { $ms } ms
# Context: Performance panel reading; $name is a measurement's name, $ms has two decimals. Room: one line.
shell-performance-reading = { $name }   { $ms } ms
# Context: Performance panel reading without a measurement; $name is the measurement's name. n/a means not available. Room: one line.
shell-performance-reading-na = { $name }   n/d

## Cheats panel (UX-B1).

# Context: Heading of the cheats panel. Room: ~20 characters.
shell-cheats-title = Trucos
# Context: Cheats panel line for a system without a cheat engine. Room: two lines.
shell-cheats-unsupported = Los trucos aún no están disponibles para este sistema.
# Context: Cheats panel line for a session without a cartridge. ROM and RAM codes are the two kinds of codes. Room: two lines.
shell-cheats-no-rom = Los códigos ROM no están disponibles en esta sesión (sin cartucho). Los códigos RAM siguen funcionando.
# Context: Cheats panel heading of the form that adds a code. Room: ~20 characters.
shell-cheats-add-title = Añadir código
# Context: Placeholder of the cheat name field. "Infinite rings" is an example cheat name. Room: ~36 characters.
shell-cheats-name-hint = Nombre, por ejemplo Anillos infinitos
# Context: Placeholder of the cheat code field. $code is an example code. Room: ~36 characters.
shell-cheats-code-hint = Código, por ejemplo { $code }
# Context: Cheat code format: Game Genie, a product name, normally kept. Room: ~20 characters.
shell-cheats-kind-game-genie = Game Genie
# Context: Cheat code format: Pro Action Replay, a product name, normally kept. Room: ~20 characters.
shell-cheats-kind-par = Pro Action Replay
# Context: Cheat code format: a code that writes the console's RAM. Room: ~20 characters.
shell-cheats-kind-ram = Código RAM
# Context: Cheats panel code format for Game Boy Advance: the device is detected from the code. Room: ~32 characters.
shell-cheats-kind-gba-auto = GameShark / CodeBreaker (auto)
# Context: Cheats panel code format; a product name. Room: ~32 characters.
shell-cheats-kind-code-breaker = CodeBreaker
# Context: Cheats panel code format; a product name. Room: ~32 characters.
shell-cheats-kind-action-replay-v1 = Action Replay v1/v2
# Context: Cheats panel code format; a product name. Room: ~32 characters.
shell-cheats-kind-action-replay-v3 = Action Replay v3
# Context: Cheats panel code format; a product name. Room: ~32 characters.
shell-cheats-kind-action-replay-v1-raw = Action Replay v1/v2 sin cifrar
# Context: Cheats panel code format; a product name. Room: ~32 characters.
shell-cheats-kind-action-replay-v3-raw = Action Replay v3 sin cifrar
# Context: Cheats panel code format: a raw cartridge patch. Room: ~24 characters.
shell-cheats-kind-rom = Parche de ROM
# Context: Placeholder of the multi-line code box for Game Boy Advance. Room: ~32 characters.
shell-cheats-list-hint = Un código por línea
# Context: Cheats panel button that adds the code typed above. Room: ~16 characters.
shell-cheats-add = Añadir código
# Context: Cheats panel, quiet line at the bottom. SHA-1 is a checksum's name. Room: two lines.
shell-cheats-footer = Los trucos activados se aplican desde el siguiente campo. Tus códigos se guardan con este juego, por el SHA-1 de su ROM.
# Context: Cheats panel line when no cheat is listed. Room: one line.
shell-cheats-empty = Aún no se conocen trucos para este juego.
# Context: Cheats panel, quiet line under "No cheats are known for this game yet.". Room: two lines.
shell-cheats-empty-help = Aquí aparecen los códigos de la base de datos de juegos. También puedes añadir los tuyos abajo.
# Context: Button beside a code the player added: deletes it. Room: ~10 characters.
shell-cheats-remove = Quitar
# Context: Tooltip of Remove. Room: one line.
shell-cheats-remove-hint = Borrar este código de este juego
# Context: Error under the add form when the name is empty. Room: one line.
shell-cheats-error-no-name = Ponle un nombre al código.
# Context: Error under the add form for a ROM code in a session without a cartridge. Room: one line.
shell-cheats-error-no-rom = Los códigos ROM no están disponibles en esta sesión.
# Context: Error under the add form for a RAM code in a session that cannot apply one. Room: one line.
shell-cheats-error-no-ram = Los códigos RAM no están disponibles en esta sesión.

## Supercharger cassette deck (Atari 2600) (UX-B1).

# Context: What a screen reader says for the tape deck bar under the picture. Read by screen readers only.
shell-tape-region = Pletina
# Context: Label at the start of the tape deck bar. Room: ~8 characters.
shell-tape-label = Cinta
# Context: Tape deck button and Tape menu item: starts reading the tape. Room: ~10 characters.
shell-tape-play = Reproducir
# Context: Tape deck button and Tape menu item: stops the tape. Room: ~10 characters.
shell-tape-stop = Detener
# Context: Tape deck button and Tape menu item: goes back to the tape's start. Room: ~10 characters.
shell-tape-rewind = Rebobinar
# Context: What a screen reader says for the tape deck's Play button, told apart from the toolbar's. Read by screen readers only.
shell-tape-play-name = Reproducir cinta
# Context: What a screen reader says for the tape deck's Stop button. Read by screen readers only.
shell-tape-stop-name = Detener cinta
# Context: What a screen reader says for the tape deck's Rewind button. Read by screen readers only.
shell-tape-rewind-name = Rebobinar cinta
# Context: Tooltip of the tape deck's Play button. Room: one line.
shell-tape-play-hint = Empieza a leer la cinta.
# Context: Tooltip of the tape deck's Stop button. Room: one line.
shell-tape-stop-hint = Detiene la cinta donde está.
# Context: Tooltip of the tape deck's Rewind button. Room: one line.
shell-tape-rewind-hint = Detiene la cinta y vuelve a su inicio.
# Context: Label before the numbered load buttons of a tape that holds several loads. Room: ~8 characters.
shell-tape-load-label = Carga
# Context: What a screen reader says for a numbered load button; $load is its number, $loads how many there are. Read by screen readers only.
shell-tape-load-name = Carga { $load } de { $loads }
# Context: Tooltip of a numbered load button; $load is its number, $loads how many there are. Room: one line.
shell-tape-load-hint = Carga { $load } de { $loads }. Ir al inicio de esta carga.
# Context: Tape deck: the head's position; $position and $length are minutes:seconds. Room: ~16 characters.
shell-tape-progress = { $position } de { $length }
# Context: Tape deck line while the game waits for any load. Room: one line.
shell-tape-waiting = El juego espera una carga. Elige una y pulsa Reproducir.
# Context: Tape deck line while the game waits for one load; $id is the load's number on the tape. Room: one line.
shell-tape-waiting-id = El juego pidió la carga con ID { $id }. Elígela y pulsa Reproducir.
# Context: Console menu submenu with the tape deck's controls. Room: ~10 characters.
shell-menu-tape = Cinta
# Context: Radio item of the Tape submenu; $load is the load's number. Room: ~10 characters.
shell-menu-tape-load = Carga { $load }

## Atari 2600 and 7800 console switches (UX-B1). Game Reset, Reset, Select and Pause are printed on the console; keep them as the console's own words where a translation exists.

# Context: What a screen reader says for the console switches bar under the picture. Read by screen readers only.
shell-console-region = Interruptores de la consola
# Context: Label at the start of the console switches bar. Room: ~10 characters.
shell-console-label = Consola
# Context: Tooltip of the console bar's Power button. Room: one line.
shell-console-power-hint = Apaga y vuelve a encender la consola.
# Context: Tooltip of the momentary Game Reset and Select buttons. Room: one line.
shell-console-press-hint = Pulsa y suelta.
# Context: Tooltip of a switch the SECAM console does not wire. Room: one line.
shell-console-secam = Una consola SECAM ignora este interruptor.
# Context: Console switch name: the momentary Game Reset switch. Room: ~12 characters.
shell-console-game-reset = Game Reset
# Context: Console switch name: the Atari 7800's momentary Reset button. Room: ~12 characters.
shell-console-reset = Reset
# Context: Console switch name: the Atari 7800's momentary Pause button, read by the game. Room: ~12 characters.
shell-console-pause = Pause
# Context: Tooltip of the Atari 7800's Pause button. Room: one line.
shell-console-pause-hint = Pulsa y suelta. El juego decide qué hace este botón.
# Context: Console switch name: the momentary Select switch. Room: ~12 characters.
shell-console-select = Select
# Context: Console switch name: TV type, Color or black and white. Room: ~16 characters.
shell-console-tv-type = Tipo de TV
# Context: Console switch name: the left player's difficulty. Room: ~16 characters.
shell-console-left-difficulty = Dificultad izq.
# Context: Console switch name: the right player's difficulty. Room: ~16 characters.
shell-console-right-difficulty = Dificultad der.
# Context: Position of the TV type switch: colour picture. Room: ~6 characters on a button.
shell-console-color = Color
# Context: Position of the TV type switch: black and white picture. Room: ~6 characters on a button.
shell-console-bw = B/N
# Context: Position A of a difficulty switch, as printed on the console. Room: ~3 characters on a button.
shell-console-a = A
# Context: Position B of a difficulty switch, as printed on the console. Room: ~3 characters on a button.
shell-console-b = B
# Context: Position A of a difficulty switch in a tooltip or menu: the harder setting. Room: ~16 characters.
shell-console-a-pro = A (Pro)
# Context: Position B of a difficulty switch in a tooltip or menu: the easier setting. Room: ~16 characters.
shell-console-b-amateur = B (Amateur)
# Context: What a screen reader says for one position button; $switch is the switch's name, $position the position. Read by screen readers only.
shell-console-switch-position = { $switch } { $position }
# Context: Tooltip of a position button; $switch is the switch's name, $position the position's name. Room: one line.
shell-console-flip-hint = { $switch } { $position }. Cambia el interruptor.
# Context: A console tooltip followed by its key; $what is the tooltip's sentence, $key the key, never translated. Room: one line.
shell-console-shortcut-hint = { $what } Atajo: { $key }.

## Who the interface is for (UX-B1).

# Context: Name of the Player view in the view selectors. Room: ~12 characters.
shell-audience-player = Jugador
# Context: Name of the Developer view in the view selectors. Room: ~12 characters.
shell-audience-developer = Desarrollador
# Context: First-run answer to "How will you use TopEmu?": the Player view. Room: ~24 characters.
shell-audience-play-games = Jugar
# Context: First-run answer to "How will you use TopEmu?": the Developer view. Room: ~24 characters.
shell-audience-make-games = Crear o depurar juegos

## Hosted libretro cores: menu, command palette and status bar (E3.8-2).

# Context: Game menu item and command palette row: pick a ROM and open it with a hosted libretro core. Room: ~32 characters.
shell-menu-open-with-libretro = Abrir con núcleo libretro…
# Context: Settings menu item and command palette row: open Settings on the Libretro cores page. Room: ~24 characters.
shell-menu-libretro-cores = Núcleos Libretro…
# Context: Status line chip while a hosted libretro core is running without a version string; $name is the core's name. Room: ~28 characters.
shell-chip-hosted-core = Núcleo: { $name }
# Context: Status line chip while a hosted libretro core is running; $name is the core's name, $version its version. Room: ~36 characters.
shell-chip-hosted-core-version = Núcleo: { $name } { $version }
# Context: Tooltip and screen reader description of the hosted core chip without a version; $name is the core's name. Room: one sentence.
shell-chip-hosted-core-description = Ejecutando con el núcleo libretro { $name }.
# Context: Tooltip and screen reader description of the hosted core chip; $name is the core's name, $version its version. Room: one sentence.
shell-chip-hosted-core-version-description = Ejecutando con el núcleo libretro { $name } { $version }.
# Context: Hosted core chip tooltip appending a serialization note; $base is the description sentence above, $note is the host note. Room: two sentences.
shell-chip-hosted-core-serialization = { $base } { $note }

## PC-FX audio and CD debugger
# Context: Debugger panel name, in the panel menu and on its tab: the PC-FX sound chip. A hardware name. Room: ~16 characters.
shell-pcfx-audio = SoundBox
# Context: Debugger panel name, in the panel menu and on its tab: the PC-FX disc drive and its KING controller. Room: ~16 characters.
shell-pcfx-cd = CD de KING
# Context: KING CD debugger panel, value of the phase row: the SCSI data-out phase, host to drive. Also used by the PC Engine CD panel. Room: ~20 characters.
shell-pcfx-data-out = Salida de datos
# Context: KING CD debugger panel, value of the phase row: the SCSI message-out phase, host to drive. Also used by the PC Engine CD panel. Room: ~20 characters.
shell-pcfx-message-out = Salida de mensajes
# Context: KING CD debugger panel, value of the CD-DA row: audio playback is in fast scan. Also used by the PC Engine CD panel. Room: ~16 characters.
shell-pcfx-scanning = En búsqueda
# Context: SoundBox debugger panel, row label for two numbers: clocks to the next ADPCM nibble and the next tick of the base rate, both in half clocks. Room: ~48 characters.
shell-pcfx-adpcm-timing = Cuenta atrás de nibble / siguiente pulso base (medios ciclos)
# Context: SoundBox debugger panel, row label for a running count of the ADPCM words read from memory. Room: ~28 characters.
shell-pcfx-adpcm-words = Palabras ADPCM leídas
# Context: SoundBox debugger panel, row label of one ADPCM channel: the word being decoded and which 4-bit part of it comes next. Room: ~32 characters.
shell-pcfx-adpcm-word-nibble = Palabra en búfer / siguiente nibble
# Context: SoundBox debugger panel, row label of one ADPCM channel: the change still to be applied to the output and the base ticks left to apply it. Room: ~36 characters.
shell-pcfx-adpcm-step = Incremento pendiente / pulsos base restantes
# Context: KING CD debugger panel, row label: the next audio sector to play, as a block number and as minutes, seconds and frames. Keep LBA and MSF. Room: ~36 characters.
shell-pcfx-next-audio = Siguiente sector de audio (LBA / MSF)
# Context: KING CD debugger panel, row label: the next data sector to read, as a block number, as a disc time, and the clocks until it arrives. Keep LBA and MSF. Room: ~48 characters.
shell-pcfx-next-read = Siguiente sector de datos (LBA / MSF / ciclos restantes)
# Context: KING CD debugger panel, row label: the position of the current sample inside its audio sector. Room: ~28 characters.
shell-pcfx-cd-sample = Índice de muestra de CD-DA
# Context: KING CD debugger panel, heading above the bytes and name of the last SCSI command. Room: ~32 characters.
shell-pcfx-cdb = Bytes del comando SCSI
# Context: KING CD debugger panel, title of a collapsible section listing the SCSI registers of the KING chip. Room: ~32 characters.
shell-pcfx-king-registers = Registros SCSI de KING
# Context: SoundBox debugger panel, row label for two running counts: stereo CD audio samples received, and those that were not silence. Also in the KING CD panel. Room: ~36 characters.
shell-pcfx-cdda-pairs = Pares CD-DA / pares distintos de cero
# Context: KING CD debugger panel, row label for the drive's status byte and its sense (error) bytes. Room: ~28 characters.
shell-pcfx-scsi-status = Estado / información de error SCSI

# Context: Debugger tab: PC Engine sound generator and ADPCM state. Chip names stay as they are. Room: ~20 characters.
shell-pce-audio = PSG / ADPCM
# Context: Debugger tab: PC Engine CD drive state. Product name. Room: ~20 characters.
shell-pce-cd = CD-ROM²
# Context: Note beside the channel mute boxes: muting changes what is heard, not the emulation. Room: one line.
shell-pce-listening = El silencio solo afecta a la reproducción.
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-channel = Canal { $n }
# Context: Checkbox: silence one sound channel. Room: ~12 characters.
shell-pce-mute = Silenciar
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-off = Desactivado
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-dda = DAC directo
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-noise = Ruido
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-wave = Onda
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-psg-counter = Contador { $counter } · Período { $period }
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-wave-position = RAM de ondas [{ $position }] · { $wave }
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-playing = En reproducción
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-stopped = Detenido
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-paused = En pausa
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-inactive = Inactivo
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-pointers = Dirección / lectura / escritura
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-length = Longitud
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-decoder = Predictor / índice de paso
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-nibble = Medio byte
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-low = Bajo
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-high = Alto
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-buffers = Búfer de lectura / escritura
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-adpcm-timing = Ciclo de lectura / escritura / DMA / fase
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-adpcm-phase = Fase del decodificador
# Context: Checkbox that starts recording CD bus phases and data sectors. Room: ~44 characters.
shell-pce-cd-trace = Registrar fases del CD y sectores de datos
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-toc = Tabla de contenidos
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-commands = Comandos recientes
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-unknown-command = Comando desconocido
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-phases = Historial de fases
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-sectors = Historial de sectores de datos
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-sector-columns = Ciclo de referencia · LBA · MSF · Resultado
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-sector-read = Leído
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-sector-unreadable = Ilegible
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-port = Puerto
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-base = Base
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-offset = Desplazamiento
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-increment = Incremento
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-address = Dirección
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-tick = Ciclo de referencia
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-phase = Fase del bus
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-position = Posición (LBA / MSF)
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-cd-sample = Muestra CD-DA / símbolo de subcódigo
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-disc = Disco
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-tray-open = Bandeja abierta
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-no-disc = Sin disco
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-bram = BRAM
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-locked = Bloqueada
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-unlocked = Desbloqueada
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-next-sector = Siguiente sector de datos (LBA / MSF / ciclo)
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-queue = Sectores restantes / bytes en FIFO
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-fader = Registro de atenuación / ciclos restantes
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-track = Pista
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-kind = Tipo
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-data = Datos
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-audio-track = Audio
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-lead-out = Fin de disco
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-bus-free = Bus libre
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-command = Comando
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-busy = Ocupado
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-data-in = Entrada de datos
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-status = Estado
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-message-in = Entrada de mensajes
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-arcade = Arcade Card
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-arcade-ram = RAM de Arcade Card
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-arcade-ports = Puertos de Arcade Card

## Atari chip debugger pages (GTIA and POKEY).

# Context: GTIA page when the registers cannot be read. Room: one line.
shell-gtia-unavailable = Los visores del GTIA no están disponibles en este corte.
# Context: GTIA page heading over the colour register swatches. Room: ~24 characters.
shell-gtia-colours = Registros de color
# Context: GTIA page heading over the player and missile table. Room: ~30 characters.
shell-gtia-objects = Jugadores y misiles
# Context: Column heading: the player or missile. Room: ~10 characters.
shell-gtia-object = Objeto
# Context: Column heading: horizontal position. Room: ~10 characters.
shell-gtia-position = Posición
# Context: Column heading: size multiplier. Room: ~10 characters.
shell-gtia-width = Ancho
# Context: Column heading: graphics bits. Room: ~10 characters.
shell-gtia-graphics = Gráficos
# Context: Shown when the four missiles act as a fifth player. Room: one line.
shell-gtia-fifth = Los misiles forman un quinto jugador.
# Context: Shown when overlapping players mix their colours. Room: one line.
shell-gtia-multicolour = Los jugadores superpuestos mezclan sus colores.
# Context: GTIA page heading over the collision matrix. Room: ~24 characters.
shell-gtia-collisions = Colisiones
# Context: GTIA page heading of the debug render. Room: ~24 characters.
shell-gtia-render = Renderizado de depuración
# Context: Checkbox that turns the debug render on. Room: ~40 characters.
shell-gtia-render-show = Mostrar el renderizado de depuración
# Context: Note under the debug render checkbox. Room: a paragraph.
shell-gtia-render-note = Una imagen paralela con colores fijos por objeto. Nunca cambia la imagen del juego ni la emulación.
# Context: Debug render view choice: visible area only. Room: ~20 characters.
shell-gtia-render-window = Área visible
# Context: Debug render view choice: whole raster. Room: ~24 characters.
shell-gtia-render-raw = Todos los ciclos de color
# Context: Shown before the first frame exists. Room: one line.
shell-gtia-render-waiting = Ejecuta un campo para ver el fotograma.
# Context: Debug render layer toggle. Room: ~20 characters.
shell-gtia-layer-background = Fondo
# Context: Debug render layer toggle for data of GTIA modes 9 and 11. Room: ~24 characters.
shell-gtia-layer-mode-data = Datos de modo GTIA
# Context: Legend of the debug render: blanked area. Room: ~20 characters.
shell-gtia-render-blank = Borrado
# Context: Legend of the debug render: priority conflict drawn black by the chip. Room: ~24 characters.
shell-gtia-render-conflict = Conflicto de prioridad
# Context: POKEY page when the chip cannot be read. Room: one line.
shell-pokey-unavailable = Los visores del POKEY no están disponibles en este corte.
# Context: Heading of one sound channel; $number is 1 to 4. Room: ~16 characters.
shell-pokey-channel = Canal { $number }
# Context: Checkbox that silences a channel. Room: ~10 characters.
shell-pokey-mute = Silenciar
# Context: Checkbox that plays only the chosen channels. Room: ~10 characters.
shell-pokey-solo = Solo
# Context: Note above the channels. Room: one line.
shell-pokey-mix-note = Silenciar y solo afectan solo a la reproducción. Solo tiene prioridad.
# Context: Button that clears mute and solo. Room: ~30 characters.
shell-pokey-reset = Restablecer silencio y solo
# Context: Channel waveform: a plain square wave. Room: ~24 characters.
shell-pokey-tone-pure = Tono puro
# Context: Channel waveform: a square wave with gaps. Room: ~24 characters.
shell-pokey-tone-gated = Tono con compuerta
# Context: Channel waveform: noise from the 9 or 17 bit generator. Room: ~30 characters.
shell-pokey-noise-long = Ruido de polinomio largo
# Context: Channel waveform: noise from the 4 bit generator. Room: ~24 characters.
shell-pokey-noise-poly4 = Ruido de 4 bits
# Context: Channel holds its level without a waveform. Room: ~24 characters.
shell-pokey-volume-only = Solo volumen
# Context: Channel volume and current output level, both 0 to 15. Room: one line.
shell-pokey-volume = Volumen { $volume } · Salida { $level }
# Context: Channel divider clock and current count. Room: one line.
shell-pokey-clock = Reloj { $clock } · Contador { $counter }
# Context: Value of the divider clock: the chip's own clock. Room: ~20 characters.
shell-pokey-clock-input = entrada del chip
# Context: Value of the divider clock: the paired channel. Room: ~20 characters.
shell-pokey-clock-linked = canal emparejado
# Context: Channel is the low byte of a 16-bit pair. Room: one line.
shell-pokey-low-of-pair = Mitad baja de un par enlazado
# Context: Input clocks between two pulses of a channel. Room: one line.
shell-pokey-period = Período { $clocks } ciclos
# Context: POKEY page heading over the interrupt table. Room: ~24 characters.
shell-pokey-irq = Interrupciones
# Context: Column heading: interrupt enabled. Room: ~12 characters.
shell-pokey-enabled = Habilitada
# Context: Column heading: interrupt waiting. Room: ~12 characters.
shell-pokey-pending = Pendiente
# Context: POKEY page heading over the paddle inputs. Room: ~24 characters.
shell-pokey-pots = Entradas de potenciómetro
# Context: A pot input is still being measured. Room: ~14 characters.
shell-pokey-pot-tracking = contando
# Context: A pot input has crossed its threshold. Room: ~20 characters.
shell-pokey-pot-above = sobre el umbral
# Context: POKEY page heading over keyboard and serial status. Room: ~40 characters.
shell-pokey-keyboard = Estado del teclado y del puerto serie
# Context: Status flag set. Room: one line.
shell-pokey-framing-error = Error de trama serie
# Context: Status flag set. Room: one line.
shell-pokey-key-overrun = Desbordamiento del teclado
# Context: Status flag set. Room: one line.
shell-pokey-serial-overrun = Desbordamiento serie
# Context: The serial input pin reads high. Room: one line.
shell-pokey-serial-high = Entrada serie en nivel alto
# Context: Status flag set. Room: one line.
shell-pokey-shift-down = Mayús pulsada
# Context: Status flag set. Room: one line.
shell-pokey-key-down = Hay una tecla pulsada
# Context: Status flag set. Room: one line.
shell-pokey-serial-busy = Entrada serie ocupada


## PC Engine debugger symbols and guest output

# Context: Button: run to the next source line. Room: ~20 characters.
shell-debugger-pce-step-source = Avanzar una línea
# Context: Tooltip of the button that runs to the next source line. Room: one line.
shell-debugger-pce-step-source-help = Ejecutar hasta la siguiente línea de código fuente, entrando en las llamadas
# Context: Window title: text printed by the running PC Engine program. Room: ~40 characters.
shell-debugger-pce-console = Consola de depuración de PC Engine
# Context: Placeholder of the breakpoint field; the words show the accepted forms. Room: ~40 characters.
shell-debugger-pce-break-hint = archivo:línea, etiqueta o banco:desplazamiento
# Context: Window title: names from the program's symbol file. Room: ~20 characters.
shell-debugger-pce-symbols = Símbolos
# Context: Placeholder of the symbol search field. Room: ~30 characters.
shell-debugger-pce-symbol-search = Nombre, dirección o archivo
# Context: Symbol list: the search found nothing. Room: one line.
shell-debugger-pce-symbol-empty = No hay símbolos coincidentes.
# Context: Button in the PC Engine symbol list. Room: ~24 characters.
shell-debugger-pce-symbol-listing = Ir al listado
# Context: Button in the PC Engine symbol list. Room: ~24 characters.
shell-debugger-pce-symbol-break = Poner punto de interrupción
# Context: Button in the PC Engine symbol list. Room: ~24 characters.
shell-debugger-pce-symbol-memory = Abrir en memoria
# Context: Button in the PC Engine debug console. Room: ~24 characters.
shell-debugger-pce-copy = Copiar todo
# Context: Button in the PC Engine debug console. Room: ~24 characters.
shell-debugger-pce-clear = Borrar
# Context: Debug console: how many old lines were removed. Room: ~40 characters.
shell-debugger-pce-dropped = { $count } líneas descartadas
# Context: Debug console: shown while nothing was printed. Room: one line.
shell-debugger-pce-waiting = Esperando la salida de depuración de PC Engine.
# Context: Debug console field: CPU address whose writes are printed. Room: ~24 characters.
shell-debugger-pce-print-address = Dirección de escritura
# Context: Button in the PC Engine debug console. Room: ~24 characters.
shell-debugger-pce-print-enable = Activar regla de salida
# Context: Button in the PC Engine debug console. Room: ~24 characters.
shell-debugger-pce-print-disable = Desactivar
# Context: Debug console: which address is printed; $address is hexadecimal. Room: one line.
shell-debugger-pce-print-active = Mostrando escrituras en { $address }
# Context: Debug console: the typed address was not understood. Room: one line.
shell-debugger-pce-print-invalid = Introduce una dirección de CPU hexadecimal o banco:desplazamiento.
# Context: One line of the debug console; $edge is a time and $text comes from the program. Room: one line.
shell-debugger-pce-console-line = [{ $edge } ciclos de PCE] { $text }
## PC Engine bus and IRQ timing.

# Context: PC Engine debugger timing panel label.
shell-pce-timing = Bus / IRQ
# Context: PC Engine debugger timing panel label.
shell-pce-timing-record = Registrar tiempos
# Context: PC Engine debugger timing panel label.
shell-pce-timing-clear = Borrar historial
# Context: PC Engine debugger timing panel label.
shell-pce-timing-counts = Interrupciones de captura { $gaps } · Filas descartadas: { $waits } esperas, { $instructions } instrucciones, { $irqs } IRQ
# Context: PC Engine debugger timing panel label.
shell-pce-timing-unit = Tiempos en ciclos del reloj maestro. Filas más recientes primero.
# Context: PC Engine debugger timing panel label.
shell-pce-timing-waits = Esperas de vídeo
# Context: PC Engine debugger timing panel label.
shell-pce-timing-instructions = Cambios de velocidad y transferencias en bloque
# Context: PC Engine debugger timing panel label.
shell-pce-timing-irqs = Latencia de IRQ
# Context: PC Engine debugger timing panel label.
shell-pce-timing-access = Acceso
# Context: PC Engine debugger timing panel label.
shell-pce-timing-request = Petición
# Context: PC Engine debugger timing panel label.
shell-pce-timing-strobe = Estrobo
# Context: PC Engine debugger timing panel label.
shell-pce-timing-end = Fin
# Context: PC Engine debugger timing panel label.
shell-pce-timing-fixed = Fija
# Context: PC Engine debugger timing panel label.
shell-pce-timing-contention = Contención
# Context: PC Engine debugger timing panel label.
shell-pce-timing-read = Lectura
# Context: PC Engine debugger timing panel label.
shell-pce-timing-write = Escritura
# Context: PC Engine debugger timing panel label.
shell-pce-timing-start = Inicio
# Context: PC Engine debugger timing panel label.
shell-pce-timing-duration = Duración
# Context: PC Engine debugger timing panel label.
shell-pce-timing-cycle = Ciclo inicial
# Context: PC Engine debugger timing panel label.
shell-pce-timing-block-bytes = Bytes leídos / escritos
# Context: PC Engine debugger timing panel label.
shell-pce-timing-source = Origen
# Context: PC Engine debugger timing panel label.
shell-pce-timing-asserted = Activada
# Context: PC Engine debugger timing panel label.
shell-pce-timing-eligible = Habilitada
# Context: PC Engine debugger timing panel label.
shell-pce-timing-accepted = Aceptada
# Context: PC Engine debugger timing panel label.
shell-pce-timing-handler = Rutina
# Context: PC Engine debugger timing panel label.
shell-pce-timing-timer = Temporizador

## PC Engine debugger diagnostics and coverage export.

# Context: PC Engine debugger panel that reports likely mistakes in the running program. Room: one line.
shell-pce-faults = Fallos del programa
# Context: PC Engine debugger panel that reports likely mistakes in the running program. Room: one line.
shell-pce-faults-record = Activar detectores
# Context: PC Engine debugger panel that reports likely mistakes in the running program. Room: one line.
shell-pce-faults-empty = Aún no hay hallazgos.
# Context: PC Engine debugger panel that reports likely mistakes in the running program. Room: one line.
shell-pce-faults-pad = Lectura del mando { $clocks } ciclos del reloj maestro después de la selección. La espera habitual es de unos 27 ciclos. Casos { $count }.
# Context: PC Engine debugger panel that reports likely mistakes in the running program. Room: one line.
shell-pce-faults-palette = Escritura en la paleta durante la imagen activa. Puede causar artefactos en el hardware. Casos { $count }.
# Context: PC Engine debugger panel that reports likely mistakes in the running program. Room: one line.
shell-pce-faults-block = Se detectó { $irq } y se retiró durante una transferencia en bloque. Se observó durante { $clocks } ciclos del reloj maestro. Casos { $count }.
# Context: PC Engine debugger diagnostic or coverage export control.
shell-pce-cdl-copy = Copiar código ca65
# Context: PC Engine debugger diagnostic or coverage export control.
shell-pce-cdl-copied = Cobertura por bancos copiada como código ca65.
# Context: PC Engine debugger diagnostic or coverage export control.
shell-pce-cdl-export-error = No se pudo exportar la cobertura.

## PC-FX debugger

# Context: Debugger panel name, in the panel menu and on its tab: the PC-FX video chips. Room: ~16 characters.
debug-fx-video = Vídeo
# Context: Debugger panel name, in the panel menu and on its tab: the PC-FX chip event history. Room: ~16 characters.
debug-fx-events = Eventos
# Context: PC-FX video debugger panel, VDC pages, page button that shows the background tiles in video memory. Room: ~10 characters.
debug-fx-tiles = Mosaicos
# Context: PC-FX video debugger panel, VDC pages, label of the number field that picks which group of 256 tiles to show. Room: ~14 characters.
debug-fx-tile-page = Página de mosaicos
# Context: PC-FX video debugger panel, VDC pages, label of the number field that picks the palette used to draw the tiles. Room: ~12 characters.
debug-fx-palette = Paleta
# Context: PC-FX video debugger panel, VDC pages, label of the number field that picks the sprite to show. Room: ~12 characters.
debug-fx-sprite = Sprite
# Context: PC-FX video debugger panel, position of the raster beam; $line is the raster line, $clock the clock inside that line. Room: ~28 characters.
debug-fx-beam = Línea { $line } · Ciclo { $clock }
# Context: PC-FX video debugger panel, title of the collapsible register list. Also a page button in the PC-FXGA Aurora panel. Room: ~14 characters.
debug-fx-registers = Registros
# Context: PC-FX video debugger panel, HuC6261 page, column heading above the register names. Room: ~12 characters.
debug-fx-register = Registro
# Context: PC-FX video debugger panel, button under a preview that saves it as a picture file; it opens a file picker. Room: ~16 characters.
debug-fx-save-png = Guardar PNG…
# Context: PC-FX video debugger panel, warning shown under a preview when its picture file could not be made. Room: one line.
debug-fx-png-error = No se pudo codificar el PNG.
# Context: PC-FX debugger panels, placeholder while the panel waits for its first data from the running console. Room: ~28 characters.
debug-fx-reading = Leyendo la sesión…
# Context: PC-FX video debugger panel, KING page, row label: the color mode number of the background layer. Room: ~16 characters.
debug-fx-mode = Modo
# Context: PC-FX video debugger panel, KING and HuC6261 pages, label of a layer's drawing priority number. Room: ~14 characters.
debug-fx-priority = Prioridad
# Context: PC-FX video debugger panel, KING page, row label for the horizontal and vertical scroll of the layer. Room: ~18 characters.
debug-fx-scroll = Desplazamiento X / Y
# Context: PC-FX video debugger panel, KING page, row label: size and memory bases of the layer's main tile map. Room: ~18 characters.
debug-fx-main = Mapa principal
# Context: PC-FX video debugger panel, KING page, row label: size and memory bases of the layer's second tile map. Room: ~18 characters.
debug-fx-sub = Mapa secundario
# Context: PC-FX video debugger panel, KING page, row label, answered On or Off: whether the layer repeats past its edges. Room: ~22 characters.
debug-fx-wrap = Repetir coordenadas
# Context: PC-FX video debugger panel, KING page, row label of the rotation and scaling matrix; 8.8 is the fixed-point format, keep it. Room: ~24 characters.
debug-fx-matrix = Matriz afín (8.8)
# Context: PC-FX video debugger panel, KING page, row label: the point the layer rotates and scales around. Room: ~20 characters.
debug-fx-center = Centro afín
# Context: PC-FX video debugger panel, KING page, title of the collapsible list of memory-fetch instructions. Also a filter checkbox in the PC-FX events panel. Room: ~22 characters.
debug-fx-program = Microprograma de KING
# Context: PC-FX video debugger panel, KING page, hint above the layer preview: the picture uses present memory and scroll values, not those of each past line. Room: one line.
debug-fx-king-preview = La vista previa usa la KRAM y los valores de línea actuales en todas las filas.
# Context: PC-FX video debugger panel, KRAM page, label of the address field; addresses count 16-bit words. Room: ~18 characters.
debug-fx-word-address = Dirección de palabra
# Context: PC-FX video debugger panel, KRAM page, tooltip of the left arrow button. Room: ~20 characters.
debug-fx-previous = Página anterior
# Context: PC-FX video debugger panel, KRAM page, tooltip of the right arrow button. Room: ~20 characters.
debug-fx-next = Página siguiente
# Context: PC-FX video debugger panel, KRAM page, line above the memory table; $page is a number, $bank is A or B. Room: ~28 characters.
debug-fx-kram-location = Página { $page } · Banco { $bank }
# Context: PC-FX debugger panels, value of a yes/no row: the feature is on. Room: ~8 characters.
debug-fx-on = Activado
# Context: PC-FX debugger panels, value of a yes/no row: the feature is off. Also the Rainbow decoder's state when it is disabled. Room: ~8 characters.
debug-fx-off = Desactivado
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder is waiting for work. Room: ~24 characters.
debug-fx-idle = En reposo
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder is looking for the byte that starts a block. Room: ~24 characters.
debug-fx-search-marker = Buscando marcador
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder is reading the byte that tells the block's type. Also the row label for that byte. Room: ~24 characters.
debug-fx-marker = Marcador de bloque
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder is reading the block's length. Room: ~24 characters.
debug-fx-block-size = Leyendo el tamaño del bloque
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder is reading the quantization tables. Room: ~24 characters.
debug-fx-tables = Leyendo las tablas
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder finished the block. Room: ~24 characters.
debug-fx-complete = Completo
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the block's data is invalid. Room: ~24 characters.
debug-fx-malformed = Bloque incorrecto
# Context: PC-FX video debugger panel, Rainbow page, decoder state: no valid block start was found. Also a row label answered On or Off. Room: ~24 characters.
debug-fx-no-header = Sin cabecera
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the data did not arrive in time. Room: ~24 characters.
debug-fx-underrun = Datos insuficientes
# Context: PC-FX video debugger panel, Rainbow page, row label: what the picture decoder is doing. Room: ~20 characters.
debug-fx-phase = Fase del decodificador
# Context: PC-FX video debugger panel, Rainbow page, row label for two numbers: lines left in the display window and the row being shown. Room: ~36 characters.
debug-fx-window-row = Ventana restante / Fila de salida
# Context: PC-FX video debugger panel, Rainbow page, row label for two numbers: bytes left in the block and bytes searched for its start. Room: ~32 characters.
debug-fx-bytes = Bytes restantes / Examinados
# Context: PC-FX video debugger panel, Rainbow page, row label: pixels decoded from run-length data. Keep RLE. Room: ~20 characters.
debug-fx-rle-pixels = Píxeles RLE
# Context: PC-FX video debugger panel, Rainbow page, row label for three numbers: the JPEG decoder's column, block and bit position. Room: ~32 characters.
debug-fx-jpeg-position = Columna JPEG / Bloque / Bits
# Context: PC-FX video debugger panel, Rainbow page, row label answered On or Off: the decoder started again at a marker. Room: ~22 characters.
debug-fx-marker-restart = Reinicio por marcador
# Context: PC-FX video debugger panel, Rainbow page, shown instead of the preview before any picture strip was decoded. Room: ~40 characters.
debug-fx-no-strips = Aún no hay franjas decodificadas.
# Context: PC-FX video debugger panel, HuC6261 page, hint above the layer table: the rows follow the order in use, from the back layer to the front one. Room: one line.
debug-fx-mixer-order = Orden de prioridad fijado, de atrás hacia delante.
# Context: PC-FX video debugger panel, HuC6261 page, column heading above the layer names. Room: ~12 characters.
debug-fx-plane = Plano
# Context: PC-FX video debugger panel, HuC6261 page, column heading answered On or Off: whether the layer is shown. Room: ~12 characters.
debug-fx-enabled = Activado
# Context: PC-FX video debugger panel, HuC6261 page, column heading: which pair of blending factors the layer uses. Room: ~14 characters.
debug-fx-blend-pair = Par de mezcla
# Context: PC-FX video debugger panel, HuC6261 page, column heading: the first palette entry of the layer. Room: ~18 characters.
debug-fx-palette-offset = Desplazamiento de paleta
# Context: PC-FX video debugger panel, HuC6261 page, layer name: the background of the two VDC chips. Room: ~20 characters.
debug-fx-vdc-bg = Fondo del VDC
# Context: PC-FX video debugger panel, HuC6261 page, layer name: the sprites of the two VDC chips. Room: ~20 characters.
debug-fx-vdc-sprites = Sprites del VDC
# Context: PC-FX video debugger panel, HuC6261 page, column heading: the register value as last written. Room: ~12 characters.
debug-fx-live = Actual
# Context: PC-FX video debugger panel, HuC6261 page, column heading: the register value the chip is using now. Room: ~12 characters.
debug-fx-latched = Fijado
# Context: PC-FX events debugger panel, button that starts recording events. Also in the PC-FXGA Aurora panel. Room: ~18 characters.
debug-fx-start = Iniciar captura
# Context: PC-FX events debugger panel, button that stops recording events. Also in the PC-FXGA Aurora panel. Room: ~18 characters.
debug-fx-stop = Detener captura
# Context: PC-FX events debugger panel, button that discards the recorded events. Also in the PC-FXGA Aurora panel. Room: ~18 characters.
debug-fx-clear = Borrar historial
# Context: PC-FX events debugger panel, hint shown while recording is off. "Start capture" is the button above it. Room: one line.
debug-fx-capture-hint = Inicia la captura y ejecuta o avanza paso a paso para recoger eventos.
# Context: PC-FX events debugger panel, shown while recording is on but nothing was recorded. Room: one line.
debug-fx-no-events = Aún no se han capturado eventos.
# Context: PC-FX events debugger panel, first choice of the Field list: always follow the newest field. Room: ~18 characters.
debug-fx-latest = Campo más reciente
# Context: PC-FX events debugger panel, label of the list that picks the recorded video field (half of a frame). Room: ~10 characters.
debug-fx-field-picker = Campo
# Context: PC-FX events debugger panel, entry of the Field list; $field is its number, $tick the machine time it started at. Room: ~36 characters.
debug-fx-field = Campo { $field } · Tick { $tick }
# Context: PC-FX events debugger panel, warning when a field had more events than fit; $count is how many were lost. Room: ~32 characters.
debug-fx-dropped = Eventos descartados: { $count }
# Context: PC-FX events debugger panel, filter checkbox: writes to chip registers. Room: ~16 characters.
debug-fx-writes = Escrituras en chips
# Context: PC-FX events debugger panel, filter checkbox: disc sectors read. Room: ~16 characters.
debug-fx-sectors = Sectores del CD
# Context: PC-FX events debugger panel, filter checkbox: picture blocks of the Rainbow chip. Room: ~18 characters.
debug-fx-rainbow-blocks = Bloques de Rainbow
# Context: PC-FX events debugger panel, filter checkbox and event text: the console was reset. A noun. Room: ~12 characters.
debug-fx-reset = Reinicio
# Context: PC-FX events debugger panel, name of the picture that places the events of a field by line and dot. Room: ~18 characters.
debug-fx-map = Mapa del campo
# Context: PC-FX events debugger panel, note under the field map telling what its axes are. Keep the arrows. Room: ~48 characters.
debug-fx-axes = Línea ↓ · Punto desde el flanco de barrido →
# Context: PC-FX events debugger panel, line above the event list; $count is the number of events left by the filters. Room: ~28 characters.
debug-fx-event-count = Eventos visibles: { $count }
# Context: PC-FX events debugger panel, event detail, who made the write when it was not the console's processor: the emulator or debugger. Fills $actor of the next message. Room: ~12 characters.
debug-fx-host = Anfitrión
# Context: PC-FX events debugger panel, event detail of a write; $address is the hexadecimal address, $actor is "Host" or a V810 program address. Room: one line.
debug-fx-writer = Dirección de bus { $address } · Iniciado por { $actor }
# Context: PC-FX events debugger panel, event detail of a KING memory fetch; $word is the memory word address or a dash, $accepted is On or Off. Room: one line.
debug-fx-fetch-detail = Palabra KRAM { $word } · Coincidencia de banco { $accepted }
# Context: PC-FX events debugger panel, event detail, button that shows the instruction in the disassembly. Room: ~22 characters.
debug-fx-listing = Mostrar en el listado
# Context: PC-FX events debugger panel, added after a field's name: recording started in the middle of it. Room: ~10 characters.
debug-fx-partial = Parcial
# Context: PC-FX events debugger panel, added after a field's name: the field has not ended yet. An adjective. Room: ~10 characters.
debug-fx-open = Abierto
# Context: PC-FX events debugger panel, event text: a register write; $chip is a chip name, $port and $value are hexadecimal. Room: ~48 characters.
debug-fx-write = Escritura en { $chip } { $port } ← { $value }
# Context: PC-FX events debugger panel, event text: the interrupt lines changed; $lines is hexadecimal, $level a number or a dash. Room: ~48 characters.
debug-fx-irq = Líneas IRQ { $lines } · Nivel del V810 { $level }
# Context: PC-FX events debugger panel, event text: the processor took an interrupt; $code is its hexadecimal exception code. Room: ~32 characters.
debug-fx-irq-accept = V810 aceptó IRQ { $code }
# Context: PC-FX events debugger panel, event text: a DMA byte was acknowledged; $initiator is a chip name, $lane the byte's number, $address and $value are hexadecimal. Room: ~48 characters.
debug-fx-ack = { $initiator } ACK byte { $lane } · { $address } ← { $value }
# Context: PC-FX events debugger panel, event text: added after a DMA event: no memory exists at the address written. Room: ~28 characters.
debug-fx-unmapped = Destino sin memoria
# Context: PC-FX events debugger panel, event text: sector kind, fills $kind of the CD sector event: a data sector. Room: ~10 characters.
debug-fx-data = Datos
# Context: PC-FX events debugger panel, event text: sector kind, fills $kind of the CD sector event: only the sector's header was read. Room: ~10 characters.
debug-fx-header = Cabecera
# Context: PC-FX events debugger panel, event text: sector kind, fills $kind of the CD sector event: an audio sector. Room: ~10 characters.
debug-fx-audio = Audio
# Context: PC-FX events debugger panel, event text: a disc sector was read; $lba is its block number, $kind is Data, Header or Audio. Room: ~32 characters.
debug-fx-sector = Sector del CD { $lba } · { $kind }
# Context: PC-FX events debugger panel, event text: the KING chip ran a fetch instruction; $slot is its number, $instruction is hexadecimal, $dot the position on the line. Room: ~52 characters.
debug-fx-slot = Ranura de KING { $slot } · { $instruction } · Punto de lectura { $dot }
# Context: PC-FX events debugger panel, event text: the Rainbow chip changed state on a picture block; $marker is hexadecimal, $state is a decoder state such as "Complete". Room: ~48 characters.
debug-fx-block = Bloque de Rainbow { $marker } · { $state }
# Context: PC-FX events debugger panel, event text: chip name, fills $chip of a write event: the gamepad ports. Room: ~20 characters.
debug-fx-input = Puertos de mando
# Context: PC-FX events debugger panel, event text: chip name, fills $chip of a write event: the system control registers. Room: ~20 characters.
debug-fx-system = Control del sistema
# Context: PC-FX events debugger panel, event text: chip name, fills $chip of a write event: the timer. Room: ~12 characters.
debug-fx-timer = Temporizador

## Atari 5200 video debugger

# Context: Atari 5200 debugger, Display list and ANTIC DMA panels before any video frame was captured. Room: one line.
debug-a5200-wait = Ejecuta o avanza paso a paso el Atari 5200 para registrar la actividad de vídeo.
# Context: Atari 5200 display list debugger: collapsible heading over the bytes the selected line reads. LMS is the ANTIC "load memory scan" instruction flag. Room: ~30 characters.
debug-a5200-screen-memory = Memoria de pantalla LMS
# Context: Atari 5200 display list debugger: collapsible heading over the pictures of the character sets. Room: ~24 characters.
debug-a5200-charset = Juego de caracteres
# Context: Atari 5200 debugger: heading over the player/missile graphics, and the ANTIC DMA map legend entry for their fetches. Room: ~24 characters.
debug-a5200-player-missile = Jugadores y misiles
# Context: Atari 5200 display list debugger: player/missile graphics use one byte per scanline. Room: ~30 characters.
debug-a5200-single-line = Resolución de una línea
# Context: Atari 5200 display list debugger: player/missile graphics use one byte per two scanlines. Room: ~30 characters.
debug-a5200-double-line = Resolución de dos líneas
# Context: Atari 5200 display list debugger: caption over the missile graphics column. Room: ~12 characters.
debug-a5200-missiles = Misiles
# Context: Atari 5200 display list debugger: caption over one player graphics column; $number is 0 to 3. Room: ~12 characters.
debug-a5200-player = Jugador { $number }
# Context: Row of the Atari 5200 display list: a blank-line instruction; $count is the number of blank scanlines, 1 to 8. Room: ~16 characters.
debug-a5200-blank = Líneas en blanco × { $count }
# Context: Row of the Atari 5200 display list: an ANTIC graphics or text mode; $mode is one hex digit. Room: ~12 characters.
debug-a5200-mode = Modo { $mode }
# Context: Atari 5200 ANTIC DMA map, legend and cell details: the CPU had this cycle. Also used by the Atari 7800 DMA budget. Room: ~28 characters.
debug-a5200-cpu = CPU
# Context: Atari 5200 ANTIC DMA map, legend and cell details: memory refresh had this cycle. Room: ~28 characters.
debug-a5200-refresh = Refresco de memoria
# Context: Atari 5200 ANTIC DMA map, legend and cell details: display list fetch. Also the name of the display list debugger tab. Room: ~28 characters.
debug-a5200-dl = Lista de visualización
# Context: Atari 5200 ANTIC DMA map, legend and cell details: fetch of the address operand of a display list instruction. Room: ~28 characters.
debug-a5200-lms = LMS
# Context: Atari 5200 ANTIC DMA map, legend and cell details: fetch of a character code (which character to draw). Room: ~28 characters.
debug-a5200-name = Código de carácter
# Context: Atari 5200 ANTIC DMA map, legend and cell details: fetch of the pixel data of a character. Room: ~28 characters.
debug-a5200-data = Datos de carácter
# Context: Atari 5200 ANTIC DMA map, legend and cell details: one fetch serving as both character code and character data. Room: ~28 characters.
debug-a5200-name-data = Código y datos de carácter
# Context: Atari 5200 ANTIC DMA map, legend and cell details: fetch of bitmap screen data. Room: ~28 characters.
debug-a5200-playfield = Campo de juego
# Context: Atari 5200 ANTIC DMA map, legend and cell details: the CPU was stopped by the WSYNC register. Also used by the Atari 7800 DMA budget. Room: ~28 characters.
debug-a5200-wsync = WSYNC
# Context: Atari 5200 ANTIC DMA map, legend and cell details: nobody used the cycle. Room: ~28 characters.
debug-a5200-idle = Inactivo
# Context: Atari 5200 ANTIC DMA map, legend and cell details: the capture has no information about this cycle. Room: ~28 characters.
debug-a5200-unobserved = Sin registrar
# Context: Atari 5200 ANTIC DMA debugger: legend and event list entry for a CPU write to a hardware register. Room: ~24 characters.
debug-a5200-register-write = Escritura en registro
# Context: Atari 5200 ANTIC DMA debugger: the non-maskable interrupt, in the legend and event list. A hardware signal name. Room: ~12 characters.
debug-a5200-nmi = NMI
# Context: Atari 5200 ANTIC DMA debugger: an interrupt request from the POKEY chip, in the legend and event list. Room: ~16 characters.
debug-a5200-irq = IRQ de POKEY
# Context: Atari 5200 ANTIC DMA debugger: selector for the page with the cycle-by-scanline map. Room: ~14 characters.
debug-a5200-grid = Mapa de DMA
# Context: Name of the Atari 5200 debugger tab about the cycles ANTIC takes from the CPU. Room: ~14 characters.
debug-a5200-dma = DMA de ANTIC
# Context: Atari 5200 ANTIC DMA debugger: selector for the page listing register writes and interrupts. Room: ~14 characters.
debug-a5200-events = Eventos
# Context: Atari 5200 ANTIC DMA debugger: selector for the page counting CPU cycles per scanline. Also used by the Atari 7800 DMA budget. Room: ~14 characters.
debug-a5200-budget = Presupuesto de ciclos
# Context: Button in the Atari 5200 and 7800 DMA debuggers: jump to the selected instruction in the disassembly. Room: ~24 characters.
debug-a5200-listing = Mostrar en el listado
# Context: Atari 5200 ANTIC DMA debugger: the display list interrupt, in events and before its cycle count. A hardware name. Room: ~10 characters.
debug-a5200-dli = DLI
# Context: Atari 5200 ANTIC DMA debugger: the vertical blank interrupt, in events and before its cycle count. A hardware name. Room: ~10 characters.
debug-a5200-vbi = VBI
# Context: Atari 5200 ANTIC DMA debugger, event list: the moment the NMI line signals, followed by the interrupt name. Room: ~16 characters.
debug-a5200-edge = Flanco de NMI
# Context: Atari 5200 ANTIC DMA debugger, event list: the CPU started an interrupt handler, followed by its name and address. Room: ~22 characters.
debug-a5200-entry = Entrada de interrupción
# Context: Atari 5200 ANTIC DMA cycle budget: label before the count for the whole screen. Room: ~12 characters.
debug-a5200-screen = Pantalla
# Context: Atari 5200 ANTIC DMA cycle budget: explains the "CPU/observed" number pairs below. Room: two lines.
debug-a5200-budget-description = Ciclos de CPU / ciclos registrados. Las líneas DLI también cuentan en el presupuesto de pantalla.
# Context: Atari 5200 ANTIC DMA debugger: empty state of the event list. Room: one line.
debug-a5200-no-events = No se registraron escrituras en registros ni interrupciones.

## PC-FXGA debugger

# Context: PC-FXGA Aurora debugger panel, page button for one of the two picture buffers; $buffer is 0 or 1. Room: ~20 characters.
debug-fxga-buffer = Búfer de vídeo { $buffer }
# Context: PC-FXGA Aurora debugger panel, page button for the depth buffer of the 3D chip. Room: ~12 characters.
debug-fxga-depth = Búfer Z
# Context: PC-FXGA Aurora debugger panel, page button for the texture memory. Room: ~14 characters.
debug-fxga-texture = RAM de texturas
# Context: PC-FXGA Aurora debugger panel, label of the number field that picks the part of texture memory to show. Room: ~16 characters.
debug-fxga-bank = Banco de texturas
# Context: PC-FXGA Aurora debugger panel, position of the Aurora chip's raster beam; $line is the line, $dot the dot. Room: ~28 characters.
debug-fxga-beam = Línea de Aurora { $line } · Punto { $dot }
# Context: PC-FXGA Aurora debugger panel, which picture buffer is on screen; $buffer is 0 or 1. Room: ~20 characters.
debug-fxga-front = Búfer en pantalla: { $buffer }
# Context: PC-FXGA Aurora debugger panel, hint above the depth buffer preview: brightness stands for the upper 8 bits of the depth. Room: one line.
debug-fxga-depth-preview = La escala de grises muestra el byte alto de cada valor Z.
# Context: PC-FXGA Aurora debugger panel, hint above the texture preview: brightness stands for the stored value; $bits is the size of one texel in bits. Room: one line.
debug-fxga-texture-preview = La escala de grises muestra los téxeles brutos de { $bits } bits.
# Context: PC-FXGA Aurora debugger panel, title of the collapsible list with the results of the last 3D vertex transform. Room: ~24 characters.
debug-fxga-results = Resultados de la transformación
# Context: PC-FXGA Aurora debugger panel, FIFO page, how full the command queue is; $used is a number of words out of 32. Keep FIFO. Room: ~24 characters.
debug-fxga-fifo = FIFO: { $used } de 32 palabras
# Context: PC-FXGA Aurora debugger panel, FIFO page, the command being received; $header is hexadecimal, $received and $target count its words. Room: ~48 characters.
debug-fxga-packet = Paquete { $header } · Palabras de datos { $received } / { $target }
# Context: PC-FXGA Aurora debugger panel, FIFO page, heading above the list of the last commands. Room: ~20 characters.
debug-fxga-recent = Comandos recientes
# Context: PC-FXGA Aurora debugger panel, FIFO page, shown while recording is on but no command has completed. Room: one line.
debug-fxga-no-commands = No se han completado comandos durante la captura.
# Context: PC-FXGA Aurora debugger panel, FIFO page, hint shown while recording is off. Room: one line.
debug-fxga-capture-commands = Inicia la captura de eventos para registrar los comandos completados.
# Context: PC-FX events debugger panel, event text: the PC-FXGA Aurora chip changed the buffer on screen or its interrupts; $buffer is 0 or 1, $causes is hexadecimal. Room: ~40 characters.
debug-fxga-state = Búfer de Aurora { $buffer } · Causas de IRQ { $causes }
# Context: PC-FX events debugger panel, event text: the PC-FXGA Aurora chip completed a command; $code is its hexadecimal number, $words the count of words after its header. Also in the Aurora panel. Room: ~36 characters.
debug-fxga-command = Comando de Aurora { $code } · { $words } palabras de datos

## Atari 5200 guest diagnostics

# Context: Debugger tab that opens the panel listing likely bugs in the running game (the guest), not faults of the emulator. Room: ~24 characters.
debug-guest-faults = Fallos del juego
# Context: Guest faults debugger panel: button that empties the list and lets every rule report again. Room: ~24 characters.
debug-guest-fault-again = Volver a informar
# Context: Guest faults debugger panel: note above the findings, on systems where the detectors have no start button. Room: one or two lines.
debug-guest-fault-open = Los detectores funcionan mientras esta página está abierta. Cada regla avisa una vez.
# Context: Guest faults debugger panel: note when reads of memory the game never wrote cannot be detected. Room: one or two lines.
debug-guest-fault-no-ram = Las comprobaciones de memoria sin inicializar están desactivadas. Necesitan los detectores activos desde el encendido.
# Context: Guest faults debugger panel: empty state while the detectors run. Room: one line.
debug-guest-fault-empty = Aún no se ha detectado nada.
# Context: Button in the Atari 5200 code and data coverage panel: copy the disassembly as source for the MADS assembler (a program name). Room: ~24 characters.
shell-a5200-cdl-copy-mads = Copiar código MADS
# Context: Note in the Atari 5200 code and data coverage panel after the assembler source was copied. Room: one line.
shell-a5200-cdl-copied = Se copió el código fuente del cartucho al portapapeles.

# Context: Atari 5200 Guest faults panel: button that turns the fault detectors on. Room: ~24 characters.
debug-a5200-fault-start = Activar detectores
# Context: Atari 5200 Guest faults panel: button that turns the fault detectors off. Room: ~24 characters.
debug-a5200-fault-stop = Parar detectores
# Context: Atari 5200 Guest faults panel: button that empties the list of findings. Room: ~24 characters.
debug-a5200-fault-clear = Borrar resultados
# Context: Atari 5200 Guest faults panel: hint shown when the detectors were started too late to check for reads of unwritten RAM. Room: one or two lines.
debug-a5200-fault-cold = Activa la detección al encender para ver lecturas de RAM antes de la primera escritura.
# Context: Atari 5200 Guest faults panel: empty state while the detectors run. Room: one line.
debug-a5200-fault-empty = Aún no hay resultados.
# Context: Atari 5200 Guest faults panel: title of a finding that may be intentional behaviour. Room: ~32 characters.
debug-a5200-observation = Observación
# Context: Atari 5200 Guest faults panel: title of a finding that is likely a bug in the game. Room: ~32 characters.
debug-a5200-fault = Posible fallo del programa
# Context: Atari 5200 Guest faults panel: button under a finding that copies a question for an AI assistant. Room: ~24 characters.
debug-a5200-copy-prompt = Copiar petición
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): the display list wrapped within its 1 KiB page. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-list = ANTIC llegó al final de una página de 1 KiB de la lista de visualización y leyó el siguiente byte al principio de la misma página. Puede ser intencional.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): screen data wrapped within its 4 KiB page. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-screen = ANTIC llegó al final de una página de 4 KiB de datos de pantalla y leyó el siguiente byte al principio de la misma página. Puede ser intencional.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): a graphics base address has bits the hardware ignores. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-base = El valor escrito en PMBASE o CHBASE tiene bits que ANTIC ignora con esta alineación.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): a display list interrupt nested inside another. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-dli = Llegó una interrupción de la lista de visualización mientras aún se ejecutaba la anterior. Comprueba que la rutina termine antes de la siguiente.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): the vertical blank handler overran. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-vbi = La rutina de borrado vertical seguía activa al comenzar el siguiente borrado. Comprueba cuánto trabajo hace antes de terminar.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): an interrupt vector was read before it was written. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-vector = La rutina de interrupción leyó un byte de su vector en RAM antes de que se escribiera. Escribe ambos bytes antes de habilitar la interrupción.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): a POKEY interrupt was never acknowledged. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-irq = La misma fuente de interrupción de POKEY siguió pendiente durante tres entradas. Comprueba en qué punto la rutina confirma esa interrupción.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): an analog controller position was read too early. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-pot = El juego leyó un registro POT mientras la medición seguía en curso. Si necesitas el valor final, espera a que se borre el bit de ese canal en ALLPOT.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): RAM was read before it was written. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-ram = La CPU leyó un byte de RAM antes de que se escribiera. Comprueba dónde lo inicializa el programa.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): the stack overflowed. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-stack = Había más de 256 bytes de pila en uso, por lo que se sobrescribió un byte que aún se necesitaba. Busca operaciones de pila sin pareja o llamadas que no regresan.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): the CPU stopped on a JAM instruction. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-jam = SALLY leyó una instrucción JAM y dejó de ejecutar código. Comprueba la instrucción y cómo se llegó a ella.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): a cartridge bank switch that looks accidental. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-hotspot = Una escritura alcanzó un selector de banco del cartucho desde fuera de su rango mediante una dirección indexada o una escritura auxiliar. Comprueba la dirección y si el cambio era intencional.
# Context: Atari 5200 Guest faults panel: where a finding happened. $address is a hex address, $frame and $line count the video frame and scanline, $slot is the machine cycle within the line. Room: one line.
debug-a5200-fault-facts = Dirección { $address } · Fotograma { $frame } · Línea { $line } · Ciclo { $slot }
# Context: Atari 5200 Guest faults panel: the byte involved in a finding; $value is hex. Added after the location line. Room: ~20 characters.
debug-a5200-fault-value = Valor { $value }
# Context: Line of the copied Atari 5200 finding prompt: $pc is the address of the CPU instruction, maybe with a symbol name. Room: one line.
debug-a5200-fault-pc = Instrucción de la CPU { $pc }
# Context: Question ending the copied prompt for a finding that may be intentional; read by an AI assistant. Room: a paragraph.
debug-a5200-prompt-observation = Ayúdame a comprobar si este comportamiento de Atari 5200 es intencional y explícame qué hace la consola.
# Context: Question ending the copied prompt for a likely fault; read by an AI assistant. Room: a paragraph.
debug-a5200-prompt-fault = Ayúdame a encontrar la causa de este resultado en Atari 5200 y sugiere un cambio si hace falta.
# Context: MARIA display list tab in the Atari 7800 debugger.
debug-a7800-dl = Lista de visualización de MARIA

# Context: Empty state of the MARIA display list debugger.
debug-a7800-dl-wait = Esperando al DMA de MARIA…

# Context: Zone list heading in the MARIA display list debugger.
debug-a7800-zones = Zonas

# Context: Raster line selector in the MARIA display list debugger.
debug-a7800-lines = Líneas de barrido

# Context: Object list heading in the MARIA display list debugger.
debug-a7800-objects = Objetos

# Context: Heading above the indexed-colour object preview.
debug-a7800-object-preview = Vista previa del objeto (índices de paleta)

# Context: Atari 7800 debugger toolbar: button that runs to the next line of the loaded source file.
shell-debugger-step-source = Paso de código fuente
# Context: Atari 7800 debugger toolbar: tooltip of the "Step source" button. It follows calls into subroutines.
shell-debugger-step-source-help = Avanzar a la siguiente línea de código y entrar en las llamadas

# Context: Atari 7800 debugger tab and headings above the recent opcode fetches.
debug-a7800-symbols = Símbolos y código fuente
# Context: Atari 7800 debugger, Symbols and source panel: column header for the SALLY (6502) CPU address of each recently fetched opcode.
debug-a7800-fetch-address = Dirección SALLY
# Context: Atari 7800 debugger, Symbols and source panel: column header for the cartridge ROM offset each recently fetched opcode was read from.
debug-a7800-fetch-offset = Desplazamiento en ROM
# Context: Atari 7800 debugger, Symbols and source panel: shown in place of the recent opcode fetches table when nothing was captured.
debug-a7800-fetch-empty = No se capturaron lecturas de códigos de operación en este campo.

## Atari 7800 graphics viewers

# Context: Debugger tab that opens the Atari 7800 graphics viewers (frame, character sheet, palettes, line buffers).
debug-a7800-gfx = Gráficos
# Context: Atari 7800 debugger, Graphics panel: shown when the emulator cannot provide the graphics view at the current stopping point.
debug-a7800-gfx-unavailable = Los visores de gráficos no están disponibles en este punto.
# Context: Atari 7800 debugger, Graphics panel: tab showing the captured video frame.
debug-a7800-gfx-frame = Fotograma
# Context: Atari 7800 debugger, Graphics panel: tab showing cartridge graphics decoded from a chosen address, as pixels or as characters.
debug-a7800-gfx-sheet = Gráficos y caracteres
# Context: Atari 7800 debugger, Graphics panel: tab showing the background colour and the eight MARIA palettes.
debug-a7800-gfx-palettes = Paletas
# Context: Atari 7800 debugger, Graphics panel: tab showing the contents of MARIA's two line RAM buffers.
debug-a7800-gfx-lines = Búferes de línea
# Context: Atari 7800 debugger, Graphics panel: warning that the capture buffer overflowed. { $count } is the number of records lost.
debug-a7800-gfx-dropped = { $count } registros no cupieron en la captura.
# Context: Atari 7800 debugger, Graphics panel: checkbox that draws an outline around each object on the captured frame.
debug-a7800-gfx-objects = Contornos de objetos
# Context: Atari 7800 debugger, Graphics panel: checkbox that draws an outline around each display zone on the captured frame.
debug-a7800-gfx-zones = Contornos de zonas
# Context: Atari 7800 debugger, Graphics panel: note explaining black lines, which were displayed by the TIA (2600 video chip) and are not captured.
debug-a7800-gfx-tia = Algunas líneas capturadas mostraron vídeo de la TIA y aparecen en negro aquí.
# Context: Atari 7800 debugger, Graphics panel: shown instead of the frame before any frame has been captured.
debug-a7800-gfx-wait = Inicie la captura y ejecute o avance para ver el fotograma.
# Context: Atari 7800 debugger, Graphics panel: label above the checkboxes that hide palettes, zones or objects from the drawn image only, without changing the game.
debug-a7800-gfx-hide = Ocultar solo en esta vista
# Context: Atari 7800 debugger, Graphics panel: button that unhides every hidden palette, zone and object.
debug-a7800-gfx-show-all = Mostrar todo
# Context: Atari 7800 debugger, Graphics panel: checkbox that hides one display zone. { $address } is the zone's hexadecimal address, such as $1F00.
debug-a7800-gfx-zone = Zona { $address }
# Context: Atari 7800 debugger, Graphics panel: checkbox that decodes the graphics as character (indirect) mode, where bytes are character codes.
debug-a7800-gfx-characters = Caracteres
# Context: Atari 7800 debugger, Graphics panel: label of the hexadecimal start address of the graphics being decoded.
debug-a7800-gfx-address = Dirección
# Context: Atari 7800 debugger, Graphics panel: label of the number input for how many bytes wide each decoded object is.
debug-a7800-gfx-bytes = Bytes de ancho
# Context: Atari 7800 debugger, Graphics panel: label of the number input for how many scan lines tall each decoded object is.
debug-a7800-gfx-rows = Líneas
# Context: Atari 7800 debugger, Graphics panel: label of the number input choosing which palette (0 to 7) colours the decoded graphics.
debug-a7800-gfx-palette = Paleta
# Context: Atari 7800 debugger, Graphics panel: tag beside the line RAM buffer MARIA is currently displaying.
debug-a7800-gfx-shown = En pantalla
# Context: Atari 7800 debugger, Graphics panel: tag beside the line RAM buffer MARIA is currently filling for a later line.
debug-a7800-gfx-building = En construcción
# Context: Debugger tab that opens the Atari 7800 memory, trace, code/data and profiler views.
debug-a7800-memory = Memoria de Atari 7800
# Context: Atari 7800 debugger, memory panel: memory region choice for the console's work RAM, including its mirrored addresses.
debug-a7800-ram = RAM de consola y espejos
# Context: Atari 7800 debugger, memory panel: memory region choice for the RAM inside the RIOT (6532) chip.
debug-a7800-riot-ram = RAM de RIOT
# Context: Atari 7800 debugger, memory panel: memory region choice for the I/O and timer registers of the RIOT (6532) chip.
debug-a7800-riot-io = Registros de RIOT
# Context: Atari 7800 debugger, memory panel: memory region choice for the registers of the MARIA video chip.
debug-a7800-maria = Registros de MARIA
# Context: Atari 7800 debugger, memory panel: memory region choice for the recorded copy of values written to the write-only TIA registers.
debug-a7800-tia-shadow = Espejo de escritura de TIA
# Context: Atari 7800 debugger, memory panel: memory region choice for the cartridge's ROM.
debug-a7800-cart-rom = ROM del cartucho
# Context: Atari 7800 debugger, memory panel: memory region choice for RAM on the cartridge.
debug-a7800-cart-ram = RAM del cartucho
# Context: Atari 7800 debugger, memory panel: memory region choice for the console's BIOS ROM.
debug-a7800-bios = ROM de BIOS
# Context: Atari 7800 debugger, memory panel: memory region choice for the ROM of the High Score Cartridge (HSC).
debug-a7800-hsc-rom = ROM de HSC
# Context: Atari 7800 debugger, memory panel: memory region choice for the battery-backed save RAM of the High Score Cartridge (HSC).
debug-a7800-hsc-sram = SRAM de HSC
# Context: Atari 7800 debugger, memory panel: memory region choice for the RAM of the XM expansion module.
debug-a7800-xm-ram = RAM de XM
# Context: Atari 7800 debugger, memory panel: tab listing the captured execution and bus events.
debug-a7800-trace = Traza
# Context: Atari 7800 debugger, memory panel: tab of the code/data log, which marks how each cartridge byte was used.
debug-a7800-cdl = Código / datos
# Context: Atari 7800 debugger, memory panel: legend of the code/data log; each two-digit hexadecimal value is a flag bit. DLL is display list list, DL is display list.
debug-a7800-cdl-key = 01 opcode de CPU · 02 operando de CPU · 04 datos de CPU · 08 DLL · 10 DL · 20 mapa de MARIA · 40 gráficos de MARIA
# Context: Atari 7800 debugger, memory panel: column headings above the profiler rows: program counter, storage location, instruction count, clock ticks spent.
debug-a7800-profile-columns = PC · Almacenamiento · Instrucciones · Pulsos
# Context: Atari 7800 debugger, memory panel: placeholder in the search box for finding a byte value, typed in hexadecimal, in the memory view.
debug-a7800-find-byte = Buscar byte hexadecimal
# Context: Atari 7800 debugger, memory panel: heading above the last recorded SALLY CPU write to the selected byte.
debug-a7800-last-writer = Última escritura
# Context: Atari 7800 debugger, memory panel: shown when the captured history holds no write to the selected byte.
debug-a7800-no-writer = Ninguna escritura en el historial capturado
# Context: Atari 7800 debugger, memory panel: label of the number input choosing which page of a long region or log is shown.
debug-a7800-bank = Banco
# Context: Atari 7800 debugger, memory panel: warning that trace records were lost; the number lost follows this text.
debug-a7800-dropped = Registros descartados
## Atari 7800 DMA budget and events
# Context: Debugger tab and heading for MARIA's DMA time per scan line and the DMA and register events.
debug-a7800-dma-budget = Presupuesto DMA y eventos
# Context: Atari 7800 debugger, DMA budget panel: shown before any DMA or register events have been captured.
debug-a7800-dma-wait = Ejecuta o avanza paso a paso la Atari 7800 para capturar la actividad de DMA y los registros.
# Context: Atari 7800 debugger, DMA budget panel: warning that the capture does not cover the whole frame. { $lost } is the number of records lost.
debug-a7800-dma-partial = Captura parcial · { $lost } registros descartados
# Context: Atari 7800 debugger, DMA budget panel: toggle that selects the grid of events by scan line and position, instead of the budget view.
debug-a7800-dma-grid = Cuadrícula de eventos
# Context: Atari 7800 debugger, DMA budget panel: legend entry and event label for time the CPU is stopped by MARIA's HALT signal.
debug-a7800-dma-halt = HALT de MARIA
# Context: Atari 7800 debugger, DMA budget panel: legend entry for where MARIA ran out of DMA time on a line.
debug-a7800-dma-overrun = Límite del presupuesto
# Context: Atari 7800 debugger, DMA budget panel: label of the slider choosing which scan line's figures are shown.
debug-a7800-dma-line = Línea
# Context: Atari 7800 debugger, DMA budget panel: figures for the chosen line. { $dma } is MARIA DMA time in dots, { $cpu } CPU cycles granted, { $slow } slow CPU cycles, { $seen } clock ticks captured.
debug-a7800-dma-line-budget = DMA { $dma } puntos · CPU { $cpu } ciclos concedidos · { $slow } ciclos lentos · { $seen } ticks observados
# Context: Atari 7800 debugger, DMA budget panel: button that filters events to the line's display zone. { $address } is the hexadecimal DLL (display list list) entry address.
debug-a7800-dma-zone = Mostrar eventos de DLL { $address }
# Context: Atari 7800 debugger, DMA budget panel: checkbox that shows DMA passes and CPU cycle events alongside register accesses.
debug-a7800-dma-timing = Tiempos de DMA y CPU
# Context: Atari 7800 debugger, DMA budget panel: button that removes the display zone filter. { $address } is the filtered hexadecimal DLL entry address.
debug-a7800-dma-clear-zone = Quitar filtro de DLL ({ $address })
# Context: Atari 7800 debugger, DMA budget panel: caption of the event grid: rows are scan lines, columns are clock ticks from the start of the line.
debug-a7800-dma-grid-axis = Línea × tick de referencia dentro de la línea
# Context: Atari 7800 debugger, DMA budget panel: button that clears the grid cell filter. { $line } is the selected scan line, { $tick } the selected tick within it.
debug-a7800-dma-show-all = Mostrar todos los eventos (selección { $line } × { $tick })
# Context: Atari 7800 debugger, DMA budget panel: checkbox filtering events of the MARIA video chip.
debug-a7800-dma-maria = MARIA
# Context: Atari 7800 debugger, DMA budget panel: checkbox filtering events of the TIA chip.
debug-a7800-dma-tia = TIA
# Context: Atari 7800 debugger, DMA budget panel: checkbox filtering events of the RIOT (6532) chip.
debug-a7800-dma-riot = RIOT
# Context: Atari 7800 debugger, DMA budget panel: checkbox filtering events of the POKEY sound chip.
debug-a7800-dma-pokey = POKEY
# Context: Atari 7800 debugger, DMA budget panel: checkbox filtering writes to the cartridge's bank switching registers.
debug-a7800-dma-bank = Registros de banco
# Context: Atari 7800 debugger, DMA budget panel: why a DMA pass ended: it reached the end marker of the display list.
debug-a7800-dma-terminator = Terminador
# Context: Atari 7800 debugger, DMA budget panel: why a DMA pass ended: DMA time ran out before the next object header could be read.
debug-a7800-dma-header-cutoff = El presupuesto se agotó antes de la siguiente cabecera
# Context: Atari 7800 debugger, DMA budget panel: why a DMA pass ended: DMA time ran out partway through an object's graphics.
debug-a7800-dma-graphics-cutoff = Objeto actual truncado
# Context: Atari 7800 debugger, DMA budget panel: event row for one MARIA DMA pass. { $request } is when DMA was requested, { $dots } its duration in dots, { $release } when the CPU is due to be released, { $cutoff } the translated reason it ended.
debug-a7800-dma-pass = Solicitud de DMA en { $request } · { $dots } puntos · liberación prevista en { $release } · { $cutoff }
# Context: Atari 7800 debugger, DMA budget panel: event row for MARIA letting the CPU run again.
debug-a7800-dma-release = MARIA liberó HALT
# Context: Atari 7800 debugger, DMA budget panel: event row for MARIA raising a display list interrupt (DLI).
debug-a7800-dma-dli = DLI
# Context: Atari 7800 debugger, DMA budget panel: event label for a CPU cycle run at the slow clock speed.
debug-a7800-dma-slow = Ciclo lento de CPU

# Atari 7800 guest observations
# Context: Debugger tab listing likely programming faults found in the running game.
debug-a7800-guest = Fallos del programa
# Context: Atari 7800 debugger, Guest faults panel: button that clears what was already reported, so the faults can be reported again.
debug-a7800-guest-again = Volver a informar
# Context: Atari 7800 debugger, Guest faults panel: hint that reads of uninitialised RAM are only tracked if the console is restarted while this panel is open.
debug-a7800-guest-ram = Apaga y enciende la consola con este panel abierto para seguir la inicialización de la RAM.
# Context: Atari 7800 debugger, Guest faults panel: shown when no faults have been found.
debug-a7800-guest-empty = Aún no hay observaciones.
# Context: Atari 7800 debugger, Guest faults panel: button that copies a fault description as a prompt for an AI assistant.
debug-a7800-guest-copy = Copiar prompt
# Context: Debugger tab and heading showing the state of the Atari 7800 sound chips.
debug-a7800-audio = Audio de 7800
# Context: Atari 7800 debugger, audio panel: column header for the sound channel number.
debug-a7800-channel = Canal
# Context: Atari 7800 debugger, audio panel: column header for a POKEY channel's counter, also the label before the two YM2151 timer values.
debug-a7800-timer = Temporizador
# Context: Atari 7800 debugger, audio panel: column header for the value a POKEY channel currently feeds to the digital-to-analog converter.
debug-a7800-dac = DAC
# Context: Atari 7800 debugger, audio panel: column header for the note and frequency a POKEY channel is playing.
debug-a7800-pitch = Afinación
# Context: Atari 7800 debugger, audio panel: checkbox that silences one sound channel.
debug-a7800-mute = Silenciar
# Context: Atari 7800 debugger, audio panel: checkbox that plays only the checked sound channels.
debug-a7800-solo = Solo
# Context: Atari 7800 debugger, audio panel: footnote under the POKEY tables about the accuracy of the pitch column; Φ2 is the chip's clock.
debug-a7800-pitch-hint = Las notas de POKEY se calculan con el reloj rápido Φ2 nominal. Los ciclos lentos del bus pueden bajar la afinación.

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Game menu item and command palette row, Atari 5200 only: shows or hides the on-screen keypad. Room: ~24 characters.
shell-menu-keypad = Teclado numérico
# Context: Game menu item and command palette row, Atari 5200 only: opens joystick calibration. Room: ~28 characters.
shell-menu-calibrate-stick = Calibrar joystick…
# Context: Title of the on-screen keypad window (Atari 5200, Jaguar and others). Room: ~20 characters.
keypad-title = Teclado numérico
# Context: Title of the on-screen keyboard window, for a console that takes a keyboard. Room: ~20 characters.
keyboard-title = Teclado
# Context: Keypad window: tab for the controller in one port of the console; $port is 1 to 4. Room: ~10 characters.
keypad-port = Puerto { $port }
# Context: Keypad window: tab for the keys on the console's own case, beside the tabs for its ports. Room: ~10 characters.
keypad-console = Consola
# Context: Screen reader name of a keypad key: $key is the mark on the key, $name is what the game's manual calls it.
keypad-key-named = { $key }: { $name }
# Context: Screen reader name of the picture the player chose to show above the keypad.
keypad-picture-alt = Tu imagen para el teclado de este juego
# Context: Keypad window button: opens joystick calibration. Room: ~28 characters.
keypad-calibrate = Calibrar joystick…
# Context: Keypad window button: picks a PNG file to show above the keys. Room: ~22 characters.
keypad-choose-picture = Elegir imagen…
# Context: Keypad window button: stops showing the chosen picture. Room: ~22 characters.
keypad-remove-picture = Quitar imagen
# Context: Keypad window, help for players using a gamepad. South and East are button positions. Room: two lines.
keypad-pad-hint = Muévete con la cruceta. El botón inferior pulsa la tecla y cierra. El derecho solo cierra.
# Context: Keypad window: the chosen picture file cannot be shown. Room: two lines.
keypad-picture-unreadable = No se puede mostrar esta imagen. Elige un archivo PNG.
# Context: Shown when the chosen keypad picture has a file name that cannot be stored. Room: one or two sentences.
keypad-picture-name = Este nombre de archivo no se puede guardar. Cambia el nombre y vuelve a elegirlo.
# Context: Keypad window checkbox: puts key outlines directly on the chosen card picture instead of below it. Room: ~24 characters.
keypad-keys-on-picture = Teclas sobre la imagen
# Context: Keypad window button: shows or hides the four inset sliders for Keys on the picture. Room: ~16 characters.
keypad-key-area = Área de teclas
# Context: Keypad window slider: left inset of the key area on the card picture, in percent of width. Room: ~14 characters.
keypad-area-left = Izquierda
# Context: Keypad window slider: top inset of the key area on the card picture, in percent of height. Room: ~14 characters.
keypad-area-top = Arriba
# Context: Keypad window slider: right inset of the key area on the card picture, in percent of width. Room: ~14 characters.
keypad-area-right = Derecha
# Context: Keypad window slider: bottom inset of the key area on the card picture, in percent of height. Room: ~14 characters.
keypad-area-bottom = Abajo
# Context: Title of the window with the player's own image over the picture of the game. Room: ~24 characters.
screen-overlay-title = Lámina de pantalla
# Context: Screen overlay window: checkbox that shows the image over the picture. Room: ~16 characters.
screen-overlay-show = Mostrar
# Context: Screen overlay window: screen reader name of the list of the game's overlays.
screen-overlay-slot = Lámina
# Context: Screen overlay window: one row of the list of overlays; $slot is its number, 1 to 8, and $file the name of its file. Room: ~28 characters.
screen-overlay-named = { $slot }: { $file }
# Context: Screen overlay window: stands for the file name in a row that has no file. Room: ~16 characters.
screen-overlay-empty = vacía
# Context: Screen overlay window: help for a row that has no file. Room: three lines.
screen-overlay-empty-help = Elige una imagen PNG para ponerla sobre la imagen del juego, como una lámina de plástico en un televisor. Las zonas transparentes dejan ver el juego.
# Context: Screen overlay window button: picks a PNG file. Room: ~22 characters.
screen-overlay-choose = Elegir imagen…
# Context: Screen overlay window button: takes the image out of this row. The file is kept. Room: ~22 characters.
screen-overlay-remove = Quitar
# Context: Screen overlay window: the chosen file cannot be shown. Room: two lines.
screen-overlay-unreadable = No se puede mostrar esta imagen. Elige un archivo PNG.
# Context: Shown when the chosen overlay has a file name that cannot be stored. Room: one or two sentences.
screen-overlay-name = Este nombre de archivo no se puede guardar. Cambia el nombre y vuelve a elegirlo.
# Context: Screen overlay window: slider for the left edge of the image, in percent of the picture's width. Room: ~16 characters.
screen-overlay-left = Izquierda
# Context: Screen overlay window: slider for the top edge of the image, in percent of the picture's height. Room: ~16 characters.
screen-overlay-top = Arriba
# Context: Screen overlay window: slider for the width of the image, in percent of the picture's width. Room: ~16 characters.
screen-overlay-width = Ancho
# Context: Screen overlay window: slider for the height of the image, in percent of the picture's height. Room: ~16 characters.
screen-overlay-height = Alto
# Context: Screen overlay window: slider for how opaque the image is. Room: ~16 characters.
screen-overlay-opacity = Opacidad
# Context: Screen overlay window: slider for the light of the room on the front of the image. Room: ~16 characters.
screen-overlay-room = Luz ambiente
# Context: Screen overlay window: help under the room light slider. Room: three lines.
screen-overlay-room-help = Cuánto se ve la lámina donde la imagen es oscura.
# Context: Screen overlay window button: puts the image back over the whole picture. Room: ~28 characters.
screen-overlay-reset = Cubrir toda la imagen
# Context: Title of the joystick calibration dialog; $port is the console port, 1 to 4. Room: one line.
calibration-title = Calibrar joystick, puerto { $port }
# Context: Title of the stick calibration dialog; $number is the player's controller, from 1. Room: one line.
calibration-title-left-stick = Calibrar mando { $number }, stick izquierdo
# Context: Title of the stick calibration dialog; $number is the player's controller, from 1. Room: one line.
calibration-title-right-stick = Calibrar mando { $number }, stick derecho
# Context: Title of the dialog that adjusts one stick, trigger or knob. $control is the control and its port. Room: one line.
adjust-title = Ajustar { $control }
# Context: Adjust dialog, above a bar that follows the player's stick or trigger; also the bar's accessible name. Room: one line.
adjust-place = Posición actual
# Context: Adjust dialog, choice for a knob: it goes where the stick is. Room: ~26 characters.
adjust-follow = Seguir el stick
# Context: Adjust dialog, choice for a knob: it turns for as long as the stick is held. Room: ~26 characters.
adjust-turn = Girar al mantener
# Context: Adjust dialog, slider in percent: how far or fast the control moves. Room: ~20 characters.
adjust-sensitivity = Sensibilidad
# Context: Adjust dialog, slider in percent: travel near the rest of a stick or trigger that does nothing. Room: ~20 characters.
adjust-dead-zone = Zona muerta
# Context: Adjust dialog button: exchanges the control's two directions. Room: ~18 characters.
adjust-reverse = Invertir
# Context: Adjust dialog button: puts the knob of the running game in its middle. Room: ~18 characters.
adjust-center = Centrar
# Context: Adjust dialog button: opens the calibration of the stick. Room: ~22 characters.
adjust-calibrate = Calibrar stick…
# Context: Adjust dialog button that closes it. Every change is already in use. Room: ~16 characters.
adjust-done = Listo
# Context: Game menu item, command palette row and quick menu item: shows the switches and knobs on the case of the emulated console. Room: ~24 characters.
shell-menu-console-panel = Controles de la consola
# Context: Title of the window with the switches and knobs on the case of the emulated console. Room: ~24 characters.
console-panel-title = Controles de la consola
# Context: Console controls window: a switch is on. Room: ~8 characters.
console-panel-on = Sí
# Context: Console controls window: a switch is off. Room: ~8 characters.
console-panel-off = No
# Context: Console controls window, button beside a knob: puts it in its middle. Room: ~12 characters.
console-panel-center = Centrar
# Context: Console controls window, accessible name of "Center". $control is the knob. Read by screen readers only.
console-panel-center-for = Centrar { $control }
# Context: One button in the list of shell-chip-start-buttons. $button is its name on the console, $key the key or controller button that presses it. Room: ~16 characters.
console-panel-button-key = { $button }: { $key }
# Context: Console controls window, help for players using a gamepad. South and East are button positions. Room: two lines.
console-panel-pad-hint = Arriba y abajo eligen, izquierda y derecha cambian. El botón inferior conmuta o centra. El derecho cierra.
# Context: Same help when the window has only buttons to press. Room: two lines.
console-panel-pad-hint-buttons = Arriba y abajo eligen. El botón inferior pulsa. El derecho cierra.
# Context: Console controls window, while a recorded movie plays. Room: one line.
console-panel-movie = La grabación mueve estos controles.
# Context: Joystick calibration, step 1. Room: two lines.
calibration-rest = Suelta el stick y elige Siguiente.
# Context: Joystick calibration, step 2. Room: two lines.
calibration-circle = Gira el stick a fondo varias veces y elige Guardar.
# Context: Joystick calibration, help for players using a gamepad. South and East are button positions. Room: two lines.
calibration-pad-hint = Botón inferior: Siguiente o Guardar. Botón derecho: Cancelar.
# Context: Joystick calibration button: go to step 2. Room: ~16 characters.
calibration-next = Siguiente
# Context: Joystick calibration button: keep what was measured. Room: ~16 characters.
calibration-save = Guardar
# Context: Joystick calibration button: go back to step 1. Room: ~18 characters.
calibration-restart = Repetir
# Context: Joystick calibration button: forget the measurements and use the standard range. Room: ~18 characters.
calibration-defaults = Por defecto
# Context: Screen reader name of the square that shows where the stick is.
calibration-plot = Posición del stick

# Atari 5200 debugger
# Context: Atari 5200 memory viewer: name of the address space holding the last values written to the GTIA chip registers. Room: ~24 characters.
debug-a5200-gtia-shadow = Escrituras de GTIA
# Context: Atari 5200 memory viewer: name of the address space holding the last values written to the ANTIC chip registers. Room: ~24 characters.
debug-a5200-antic-shadow = Escrituras de ANTIC
# Context: Atari 5200 memory viewer: name of the address space holding the last values written to the POKEY chip registers. Room: ~24 characters.
debug-a5200-pokey-shadow = Escrituras de POKEY
# Context: Atari 5200 profiler: collapsible heading over the execution cost of each cartridge bank. Room: ~30 characters.
debug-a5200-profile-banks = Totales por banco
# Context: Atari 5200 profiler: name of the code that is in no cartridge bank. Room: ~16 characters.
debug-a5200-unbanked = Sin banco
# Context: Atari 5200 profiler: collapsible heading over the cost of each interrupt handler. Room: ~30 characters.
debug-a5200-profile-interrupts = Rutinas de interrupción
# Context: Atari 5200 profiler row: $name is a hex bank number or the unbanked label; $instructions counts executed instructions; $ticks counts master clock ticks. Room: one line.
debug-a5200-bank-cost = { $name } · { $instructions } instrucciones · { $ticks } ciclos de reloj maestro
# Context: Atari 5200 profiler row: $source is a hardware interrupt name, $address where the handler starts, $entries how often it ran, $ticks its master clock ticks including what it calls. Room: one line.
debug-a5200-handler-cost = { $source } en { $address } · { $entries } entradas · { $ticks } ciclos de reloj maestro, con subrutinas

## PC Engine video viewers (#597).

# Context: Video debugger tab of a PC Engine game. Room: ~10 characters.
shell-debugger-pce-tab = Vídeo
# Context: PC Engine video panel while the other video chip is being read. Room: one line.
shell-debugger-pce-reading = Leyendo la sesión…
# Context: PC Engine video panel when the viewers cannot be read. Room: one line.
shell-debugger-pce-unavailable = Los visores de vídeo no están disponibles en este punto.
# Context: Button that picks one of the two video chips of a SuperGrafx; VDC is the chip name. Room: ~8 characters.
shell-debugger-pce-vdc = VDC { $number }
# Context: Page button in the PC Engine video panel: tile graphics. Room: ~12 characters.
shell-debugger-pce-tiles = Tiles
# Context: Page button and table column: color palette. Room: ~12 characters.
shell-debugger-pce-palette = Paleta
# Context: Page button: chip registers. Room: ~12 characters.
shell-debugger-pce-registers = Registros
# Context: Page button: per-line raster information. Room: ~12 characters.
shell-debugger-pce-raster = Ráster
# Context: Choice of which tiles to show: the background's. Room: ~24 characters.
shell-debugger-pce-background-tiles = Tiles de fondo
# Context: Choice of which tiles to show: the 16×16 sprite blocks. Room: ~24 characters.
shell-debugger-pce-sprite-cells = Bloques de sprites
# Context: Palette picker entry; $number is 0–15. Room: ~14 characters.
shell-debugger-pce-palette-number = Paleta { $number }
# Context: Checkbox: draw sprite cells from the second pair of bit planes. Room: ~28 characters.
shell-debugger-pce-plane-pair = Segundo par de planos
# Context: Tooltip of a sprite cell; $cell and $address are hexadecimal numbers. Room: one line.
shell-debugger-pce-cell-hover = Bloque { $cell } · palabra { $address } de VRAM
# Context: Tooltip of a background tile; $tile and $address are hexadecimal numbers. Room: one line.
shell-debugger-pce-tile-hover = Tile { $tile } · palabra { $address } de VRAM
# Context: Size of the background map (BAT) in tiles. Room: one line.
shell-debugger-pce-bat-size = BAT: { $width }×{ $height } tiles
# Context: Legend of the outline drawn on the map; BXR and BYR are register names. Room: one line.
shell-debugger-pce-bat-window = Contorno: ventana de pantalla en BXR/BYR, continúa al otro lado del mapa
# Context: Tooltip of a map cell; $tile is a hexadecimal number. Room: one line.
shell-debugger-pce-bat-hover = Columna { $column }, fila { $row } · tile { $tile } · paleta { $palette }
# Context: Sprite page: no screen line exceeds the sprite limit. Room: one line.
shell-debugger-pce-no-overflow = Ninguna línea tiene más de 16 bloques de sprite.
# Context: Sprite page warning; $lines is a list such as 3–5, 9. Room: one line.
shell-debugger-pce-overflow-lines = Líneas que superan el límite de sprites: { $lines }
# Context: Slider that picks the screen line to inspect. Room: ~20 characters.
shell-debugger-pce-display-line = Línea de pantalla
# Context: Sprite use of the chosen screen line. Room: one line.
shell-debugger-pce-line-load = Línea { $line }: { $cells } bloques pedidos, se muestran { $limit } como máximo
# Context: Note under the sprite counts; SATB is the sprite table. Room: two lines.
shell-debugger-pce-selection-note = Selección en el orden de la SATB. Un borrado corto puede descartar más bloques.
# Context: Sprite table column: the sprite picture. Room: ~10 characters.
shell-debugger-pce-image = Imagen
# Context: Sprite table column: width and height. Room: ~10 characters.
shell-debugger-pce-size = Tamaño
# Context: Sprite table column: pattern number. Room: ~10 characters.
shell-debugger-pce-pattern = Patrón
# Context: Sprite table column: priority over the background. Room: ~12 characters.
shell-debugger-pce-priority = Prioridad
# Context: Sprite table column: mirroring. Room: ~10 characters.
shell-debugger-pce-flip = Volteo
# Context: Sprite table column: state on the chosen screen line. Room: ~14 characters.
shell-debugger-pce-on-line = En esta línea
# Context: Sprite priority value: drawn over the background. Room: ~10 characters.
shell-debugger-pce-front = Delante
# Context: Sprite priority value: drawn behind the background. Room: ~10 characters.
shell-debugger-pce-behind = Detrás
# Context: Sprite state on the line: displayed. Room: ~12 characters.
shell-debugger-pce-shown = Visible
# Context: Sprite state on the line: cut by the sprite limit. Room: ~12 characters.
shell-debugger-pce-sprite-dropped = Descartado
# Context: Sprite state on the line: half cut by the sprite limit. Room: ~16 characters.
shell-debugger-pce-partly-dropped = Medio descartado
# Context: Heading over the background colors. Room: ~28 characters.
shell-debugger-pce-background-palettes = Paletas de fondo
# Context: Heading over the sprite colors. Room: ~28 characters.
shell-debugger-pce-sprite-palettes = Paletas de sprites
# Context: Tooltip of a color; $index and $value are hexadecimal numbers. Room: one line.
shell-debugger-pce-entry = Entrada { $index } · valor { $value }
# Context: Raster page: where the beam stopped; clocks are master clocks. Room: one line.
shell-debugger-pce-beam = Línea { $line }, reloj { $clocks }, contador de ráster { $counter }
# Context: Programmed horizontal display window in dots. Room: one line.
shell-debugger-pce-horizontal = Horizontal: sinc. { $sync }, inicio { $start }, ancho { $width }, fin { $end } puntos
# Context: Programmed vertical display window in lines. Room: one line.
shell-debugger-pce-vertical = Vertical: sinc. { $sync }, inicio { $start }, alto { $height }, fin { $end } líneas
# Context: Burst mode (display off for the whole field) is active. Room: one line.
shell-debugger-pce-burst-on = Modo ráfaga: activado
# Context: Burst mode is not active. Room: one line.
shell-debugger-pce-burst-off = Modo ráfaga: desactivado
# Context: Registers of the VRAM copy (DMA); values are hexadecimal. Room: one line.
shell-debugger-pce-vram-dma = DMA de VRAM: origen { $source }, destino { $destination }, longitud { $length }
# Context: Sprite table copy that runs when requested. Room: one line.
shell-debugger-pce-satb-once = DMA de SATB: origen { $source }, a petición
# Context: Sprite table copy that runs every field. Room: one line.
shell-debugger-pce-satb-repeat = DMA de SATB: origen { $source }, en cada campo
# Context: Button that starts recording per-line information. Room: ~20 characters.
shell-debugger-pce-start-capture = Iniciar captura
# Context: Button that stops the recording. Room: ~20 characters.
shell-debugger-pce-stop-capture = Detener captura
# Context: Button that empties the recording. Room: ~20 characters.
shell-debugger-pce-clear-capture = Borrar historial
# Context: Note under the recording buttons. Room: two lines.
shell-debugger-pce-capture-hint = Ejecuta o avanza tras iniciar. Detener o cargar un estado descarta las líneas.
# Context: Checkbox: show the field before the one in progress. Room: ~28 characters.
shell-debugger-pce-previous-field = Mostrar campo anterior
# Context: Heading of the recorded lines; $field is the field number. Room: one line.
shell-debugger-pce-field = Campo { $field }
# Context: Raster table column: video line. Room: ~8 characters.
shell-debugger-pce-line = Línea
# Context: Raster table column: the chip's raster counter. Room: ~10 characters.
shell-debugger-pce-counter = Contador
# Context: Raster table column: display, blanking or burst. Room: ~10 characters.
shell-debugger-pce-state = Estado
# Context: Raster table column: clock of the line where the raster interrupt fired. Room: ~12 characters.
shell-debugger-pce-compare-clock = Reloj RCR
# Context: Raster table value: burst mode. Room: ~10 characters.
shell-debugger-pce-burst = Ráfaga
# Context: Raster table value: picture lines. Room: ~10 characters.
shell-debugger-pce-display = Imagen
# Context: Raster table value: lines outside the picture. Room: ~10 characters.
shell-debugger-pce-blanking = Borrado
# Context: SuperGrafx priority chip: width of one of its two windows. Room: one line.
shell-debugger-pce-window = Ancho de la ventana { $number }: { $width }
# Context: SuperGrafx: which video chip the ST0, ST1 and ST2 instructions write. Room: one line.
shell-debugger-pce-st-target = ST0–ST2 escriben en el VDC { $number }
# Context: Button that saves the shown graphics as a PNG file. Room: ~16 characters.
shell-debugger-pce-save-png = Guardar PNG…
# Context: Context menu item: copy the picture. Room: ~24 characters.
shell-debugger-pce-copy-image = Copiar imagen
# Context: Context menu item: save the picture. Room: ~24 characters.
shell-debugger-pce-save-image = Guardar imagen…

# Game Boy Advance debugger panels
# Context: GBA debugger, engine panels: state label of a channel, timer or DMA that is running now. Room: ~32 characters.
debug-gba-active = Activo
# Context: GBA debugger: button that writes the edited value. Room: ~32 characters.
debug-gba-apply = Aplicar
# Context: Title of the GBA audio debugger panel. Room: ~32 characters.
debug-gba-audio = Audio de GBA
# Context: GBA PPU panel: view of the two bitmap pages (modes 3 to 5). Room: ~32 characters.
debug-gba-bitmap = Páginas de mapa de bits
# Context: GBA PPU panel: label before the number of the 16 KiB tile data block. Room: ~32 characters.
debug-gba-charblock = Bloque de caracteres
# Context: GBA events panel: button that forgets the collected events. Room: ~32 characters.
debug-gba-clear = Borrar historial
# Context: GBA debugger: the direct memory access engine. Keep the acronym. Room: ~32 characters.
debug-gba-dma = DMA
# Context: GBA events panel: label before the count of events that did not fit in the log. Room: ~32 characters.
debug-gba-dropped = Eventos descartados
# Context: GBA audio panel: volume envelope of a sound channel. Room: ~32 characters.
debug-gba-envelope = Envolvente
# Context: Title of the GBA events debugger panel. Room: ~32 characters.
debug-gba-events = Eventos de GBA
# Context: GBA events panel: label before the number of the video field. Room: ~32 characters.
debug-gba-field = Campo
# Context: GBA events panel: event type, a Direct Sound FIFO asked for more data. Room: ~32 characters.
debug-gba-fifo-request = Solicitud de recarga FIFO
# Context: GBA debugger: the horizontal blanking period. Keep the term. Room: ~32 characters.
debug-gba-hblank = HBlank
# Context: Title of the GBA I/O register panel. Room: ~32 characters.
debug-gba-io = E/S de GBA
# Context: GBA events panel: event type, the program wrote an I/O register. Room: ~32 characters.
debug-gba-io-write = Escritura de E/S
# Context: GBA events panel: event type, an interrupt was requested. Room: ~32 characters.
debug-gba-irq = Solicitud IRQ
# Context: GBA events panel: button that shows the newest field. Room: ~32 characters.
debug-gba-latest = Último campo
# Context: GBA PPU panel: view of the separate picture layers. Room: ~32 characters.
debug-gba-layers = Capas
# Context: GBA debugger: label before a scanline number. Room: ~32 characters.
debug-gba-line = Línea
# Context: GBA PPU panel: checkbox that redraws the line being displayed from the current registers. Room: ~32 characters.
debug-gba-line-preview = Recomponer la línea visible actual
# Context: GBA PPU panel: view of a background tile map. Room: ~32 characters.
debug-gba-map = Mapa de mosaicos
# Context: GBA audio panel: checkbox that silences one channel in the speakers only; the emulated sound is unchanged. Room: ~32 characters.
debug-gba-mute = Silenciar en la reproducción
# Context: GBA events panel: shown while the log is empty. Room: ~32 characters.
debug-gba-no-events = Ejecuta o avanza un paso para capturar eventos.
# Context: GBA PPU panel: shown when the current video mode has no such picture. Room: ~32 characters.
debug-gba-no-image = Esta imagen no está disponible en el modo actual.
# Context: GBA PPU panel: view of the sprite list. Room: ~32 characters.
debug-gba-oam = Objetos
# Context: GBA PPU panel: sprite drawing cycles a line needs against the cycles it has. Room: ~32 characters.
debug-gba-obj-cost = Demanda / presupuesto de OAM por línea (ciclos)
# Context: GBA events panel: button that opens the panel of the engine behind the event. Room: ~32 characters.
debug-gba-open-engine = Abrir unidad
# Context: GBA events panel: button that shows the instruction that caused the event. Room: ~32 characters.
debug-gba-open-instruction = Abrir instrucción
# Context: GBA PPU panel: view of the color palette. Room: ~32 characters.
debug-gba-palette = Paleta
# Context: GBA PPU panel: note under the palette, background colors are above and sprite colors below. Room: ~32 characters.
debug-gba-palette-banks = BG arriba, OBJ abajo
# Context: GBA audio panel: period of a sound channel. Room: ~32 characters.
debug-gba-period = Período
# Context: GBA audio panel: follows a number, bytes of a FIFO sample word still to be played. Room: ~32 characters.
debug-gba-pipe-bytes = bytes en el búfer de reproducción
# Context: Title of the GBA picture debugger panel. Room: ~32 characters.
debug-gba-ppu = PPU de GBA
# Context: GBA debugger: the cartridge prefetch buffer. Room: ~32 characters.
debug-gba-prefetch = Precarga de Game Pak
# Context: GBA events panel: legend of the raster chart, lines go down and dots go right; D+cycle is the notation used in the details. Room: ~32 characters.
debug-gba-raster-axis = Línea ↓ · Punto → · D+ciclo en los detalles
# Context: GBA debugger: label before the oscillator cycle at which an engine can run again. Room: ~32 characters.
debug-gba-ready = Disponible en el ciclo del oscilador
# Context: GBA debugger: reload value of a timer or DMA counter. Room: ~32 characters.
debug-gba-reload = Recarga
# Context: GBA debugger: units a DMA channel still has to move. Room: ~32 characters.
debug-gba-remaining = Restante
# Context: GBA debugger: state label of a DMA channel that may take the bus. Room: ~32 characters.
debug-gba-runnable = Listo para ejecutar
# Context: GBA PPU panel: button that saves the picture shown, opens a file dialog. Room: ~32 characters.
debug-gba-save = Guardar PNG…
# Context: GBA audio panel: label before the step number of the sound sequencer. Room: ~32 characters.
debug-gba-sequencer = Paso del secuenciador
# Context: GBA audio panel: checkbox that plays only this channel in the speakers. Room: ~32 characters.
debug-gba-solo = Solo en la reproducción
# Context: GBA events panel: button that starts collecting events. Room: ~32 characters.
debug-gba-start = Iniciar captura
# Context: GBA events panel: button that stops collecting events. Room: ~32 characters.
debug-gba-stop = Detener captura
# Context: GBA PPU panel: view of the tile data. Room: ~32 characters.
debug-gba-tiles = Mosaicos
# Context: GBA events panel: event type, a timer overflowed. Room: ~32 characters.
debug-gba-timer = Desbordamiento del temporizador
# Context: GBA audio panel: sample memory of the wave channel. Keep the term. Room: ~32 characters.
debug-gba-wave = RAM de onda
# Context: GBA PPU panel: checkbox that outlines the windows on the picture. Room: ~32 characters.
debug-gba-window-preview = Rectángulos de ventana y ventana OBJ muestreada en la línea actual
# Context: GBA PPU panel: heading of the window and blending registers. Room: ~32 characters.
debug-gba-windows = Ventanas y mezcla de color
# Context: GBA debugger: label before the video mode number or the mode of an engine. Room: ~32 characters.
debug-gba-mode = Modo
# Context: GBA PPU panel: label before the bitmap page number. Room: ~32 characters.
debug-gba-page = Página
# Context: GBA PPU panel: DISPCNT bit that frees sprite memory during horizontal blanking. Room: ~32 characters.
debug-gba-hblank-obj = Acceso OBJ durante HBlank
# Context: GBA PPU panel: DISPCNT bit, sprite tiles are laid out in one dimension. Room: ~32 characters.
debug-gba-obj-layout = OBJ 1D
# Context: GBA PPU panel: DISPCNT bit that turns the picture off. Room: ~32 characters.
debug-gba-blank = Pantalla en blanco forzada
# Context: GBA PPU panel: the current line equals the line chosen for the interrupt. Keep VCOUNT. Room: ~32 characters.
debug-gba-vcount-match = Coincidencia VCOUNT
# Context: GBA PPU panel: drawing priority of a layer or sprite. Room: ~32 characters.
debug-gba-priority = Prioridad
# Context: GBA PPU panel: the mosaic effect. Room: ~32 characters.
debug-gba-mosaic = Mosaico
# Context: GBA PPU panel: label before the number of the 2 KiB tile map block. Room: ~32 characters.
debug-gba-screenblock = Bloque de pantalla
# Context: GBA PPU panel: an affine background repeats beyond its edges. Room: ~32 characters.
debug-gba-wrap = Repetición
# Context: GBA PPU panel: size of a background or sprite. Room: ~32 characters.
debug-gba-size = Tamaño
# Context: GBA DMA registers: how the destination address changes. Room: ~32 characters.
debug-gba-dst-mode = Modo de destino
# Context: GBA DMA registers: how the source address changes. Room: ~32 characters.
debug-gba-src-mode = Modo de origen
# Context: GBA DMA registers: the channel starts again at the next trigger. Room: ~32 characters.
debug-gba-repeat = Repetición
# Context: GBA DMA registers: what triggers the transfer. Room: ~32 characters.
debug-gba-start-timing = Disparo
# Context: GBA registers: enable bit of a channel or timer. Room: ~32 characters.
debug-gba-enable = Habilitación
# Context: GBA timer registers: clock divider. Room: ~32 characters.
debug-gba-prescaler = Preescalador
# Context: GBA timer registers: the timer counts the overflows of the timer before it. Room: ~32 characters.
debug-gba-cascade = Cascada
# Context: GBA registers: WAITCNT bit that tells a Game Boy cartridge from a GBA one. Room: ~32 characters.
debug-gba-pak-type = Tipo de Game Pak
# Context: GBA events panel: event type, DMA refilled a Direct Sound FIFO. Room: ~32 characters.
debug-gba-fifo-refill = Recarga FIFO por DMA
# Context: GBA PPU panel: blending register value, no effect. Room: ~32 characters.
debug-gba-blend-none = Sin efecto de color
# Context: GBA PPU panel: blending register value, two layers are mixed. Room: ~32 characters.
debug-gba-blend-alpha = Mezcla alfa
# Context: GBA PPU panel: blending register value, fade to white. Room: ~32 characters.
debug-gba-blend-light = Aclarar
# Context: GBA PPU panel: blending register value, fade to black. Room: ~32 characters.
debug-gba-blend-dark = Oscurecer
# Context: GBA debugger: button that starts editing a value. Room: ~32 characters.
debug-gba-edit = Editar
# Context: GBA debugger: input label, hexadecimal byte offset of the edit. Room: ~32 characters.
debug-gba-offset = Desplazamiento en bytes (hex)
# Context: GBA debugger: input label, hexadecimal 16-bit value of the edit. Room: ~32 characters.
debug-gba-word = Media palabra (hex)
## Atari 7800 CPU and bus

# Context: Debugger tab for the SALLY CPU's instructions and the bus events shared with MARIA.
debug-a7800-cpu-bus = CPU y bus
# Context: Atari 7800 debugger, CPU and bus panel: button that runs until MARIA starts the next display zone.
debug-a7800-step-zone = Siguiente zona
# Context: Atari 7800 debugger, CPU and bus panel: button that runs until the next display list interrupt (DLI).
debug-a7800-next-dli = Siguiente DLI
# Context: Atari 7800 debugger, CPU and bus panel: choice that lists individual bus events.
debug-a7800-bus-events = Eventos del bus
# Context: Atari 7800 debugger, CPU and bus panel: choice that lists executed instructions.
debug-a7800-instructions = Instrucciones
# Context: Atari 7800 debugger, CPU and bus panel: shown before any activity has been captured.
debug-a7800-cpu-bus-waiting = Reanuda para capturar la actividad de la CPU y del bus.
# Context: Atari 7800 debugger, CPU and bus panel: describes the capture. { $since } is the clock tick it starts at, { $dropped } the number of records lost.
debug-a7800-bus-coverage = Captura desde el ciclo { $since } · { $dropped } descartados
# Context: Atari 7800 debugger, CPU and bus panel: shown in an instruction row when the instruction's bytes could not be read, so it cannot be disassembled.
debug-a7800-bytes-unavailable = Bytes de instrucción no disponibles
# Context: Atari 7800 debugger, CPU and bus panel: tag on an event row where the CPU was given the bus for one access.
debug-a7800-grant = concesión
# Context: Atari 7800 debugger, CPU and bus panel: event row for the CPU being stopped. { $pin } is HALT or WSYNC, { $address } the hexadecimal address it was accessing, { $until } the tick it resumes.
debug-a7800-hold = { $pin } retiene ${ $address } hasta el ciclo { $until }
# Context: Atari 7800 debugger, CPU and bus panel: event row for MARIA giving the bus back to the CPU.
debug-a7800-bus-release = MARIA libera el bus
# Context: Atari 7800 debugger, CPU and bus panel: event row for a display list interrupt (DLI) reaching the CPU.
debug-a7800-dli-delivered = DLI entregada
# Context: Atari 7800 debugger, CPU and bus panel: event row for the CPU entering an interrupt. { $pin } is NMI or IRQ, { $ticks } the delay in clock ticks.
debug-a7800-interrupt-latency = Entrada de { $pin } · { $ticks } ciclos
# Context: Atari 7800 debugger, CPU and bus panel: event row for the CPU entering an interrupt whose delay is unknown. { $pin } is NMI or IRQ.
debug-a7800-interrupt-unavailable = Entrada de { $pin } · latencia no disponible
# Context: Instruction in the Remote debugger section for an Atari 7800 game, above the server address.
debug-a7800-gdb-client = Conecta con un cliente GDB local compatible con MOS 6502.

# Context: Atari 7800 debugger, memory panel: button in the code/data tab that copies the disassembled cartridge as DASM assembler source.
debug-a7800-dasm-copy = Copiar código fuente DASM
# Context: Atari 7800 debugger, memory panel: confirmation shown after the disassembly was copied to the clipboard.
debug-a7800-dasm-copied = Se copió el desensamblado del cartucho al portapapeles.
# Context: Atari 7800 debugger, memory panel: error shown when the disassembly could not be produced.
debug-a7800-dasm-error = No se pudo exportar el desensamblado del cartucho.

# Context: Atari 7800 debugger, memory panel: heading shown when editing the High Score Cartridge save RAM.
debug-a7800-score-editor = Editor de récords
# Context: Atari 7800 debugger, memory panel: warning under the high-score editor heading that all games use the same save and debugger edits are not kept afterwards.
debug-a7800-score-sram = Los juegos comparten este guardado. Los cambios del depurador se quedan en esta sesión.
# Context: Atari 7800 debugger, memory panel: hint shown while the game is running and bytes cannot be edited.
debug-a7800-pause-to-edit = Pausa para editar o congelar bytes.
# Context: Atari 7800 debugger, memory panel: hint shown when paused and no byte is selected.
debug-a7800-select-to-edit = Selecciona un byte de la cuadrícula para editar o congelar un intervalo.
# Context: Atari 7800 debugger, memory panel: placeholder in the text box for the new byte values in hexadecimal.
debug-a7800-edit-bytes = Bytes hexadecimales
# Context: Atari 7800 debugger, memory panel: button that writes the typed bytes starting at the selected address.
debug-a7800-write-bytes = Escribir bytes
# Context: Atari 7800 debugger, memory panel: label of the number input for how many bytes to freeze from the selected address.
debug-a7800-freeze-length = Bytes para congelar
# Context: Atari 7800 debugger, memory panel: button that locks the selected bytes at their current values.
debug-a7800-freeze-bytes = Congelar bytes actuales
# Context: Atari 7800 debugger, memory panel: button beside a frozen address range that releases it.
debug-a7800-unfreeze = Descongelar

## Atari Jaguar video viewers

# Context: Title and menu item of the debugger panel for sound output.
debug-jag-audio = Audio de Jaguar
# Context: Title and menu item of the debugger panel for the CD unit.
debug-jag-cd = Jaguar CD
# Context: Title and menu item of the debugger panel for the save memories.
debug-jag-saves = Dispositivos de guardado
# Context: Title and menu item of the debugger panel for the controllers.
debug-jag-ports = Puertos de mando
# Context: Device panels when the emulation stopped where the device cannot be read.
debug-jag-device-unavailable = Este dispositivo no está disponible en este punto.
# Context: Audio panel label: the serial clock in use. SCLK is a register name.
debug-jag-sclk = SCLK efectivo
# Context: Audio panel, value of Effective SCLK: no clock is running.
debug-jag-sclk-idle = Inactivo
# Context: Audio panel, value of Effective SCLK: the Jerry chip makes the clock.
debug-jag-sclk-internal = Reloj de Jerry
# Context: Audio panel, value of Effective SCLK: the CD unit makes the clock.
debug-jag-sclk-external = Reloj externo
# Context: Audio panel, title of the graph with the console's sound. I²S is the link's name.
debug-jag-i2s-output = Salida I²S
# Context: Audio panel, title of the graph with the disc's sound. CD-DA is the format's name.
debug-jag-cdda-input = Entrada CD-DA
# Context: Audio panel graphs before any sound was recorded.
debug-jag-no-audio = Esperando muestras de audio
# Context: CD and audio panels, note above a list whose oldest entries are gone.
debug-jag-history-cut = Se descartaron { $count } entradas antiguas
# Context: CD panel label: the disc in the tray.
debug-jag-disc = Disco
# Context: CD panel, title of the list with waiting data. FIFO is the hardware's queue.
debug-jag-fifo = FIFO (palabras de 32 bits)
# Context: CD panel label: the half of a queue entry that is kept for the next read.
debug-jag-fifo-low = Palabra baja retenida
# Context: CD panel, title of one session's track list. TOC means table of contents.
debug-jag-toc-session = TOC de la sesión { $session }
# Context: CD panel, title of the log of messages with the drive. DSA is the link's name.
debug-jag-dsa = Registro de comandos y respuestas DSA
# Context: Drive log, kind of entry: sent to the drive.
debug-jag-dsa-command = Comando
# Context: Drive log, kind of entry: received from the drive.
debug-jag-dsa-response = Respuesta
# Context: CD panel, disc number in the list of sectors read.
debug-jag-sector-disc = Disco { $disc }
# Context: Save devices panel, section title: the save memory in the cartridge.
debug-jag-cart-eeprom = EEPROM del cartucho
# Context: Save devices panel, section title: the save memory in the CD unit.
debug-jag-cd-eeprom = EEPROM del CD
# Context: Save devices panel, section title. The product name of a save cartridge.
debug-jag-memory-track = Memory Track
# Context: Save devices panel, when the machine does not have this device.
debug-jag-save-unfitted = Este dispositivo de guardado no está instalado.
# Context: Save devices panel, size and number of the last change.
debug-jag-save-size = { $bytes } bytes · generación { $generation }
# Context: Save devices panel, label of the field to jump to a hexadecimal position.
debug-jag-save-offset = Desplazamiento hex.
# Context: Controller ports panel label: the button row that the game selected.
debug-jag-port-latch = Registro de fila
# Context: Controller ports panel, title of one port.
debug-jag-port = Puerto { $port }
# Context: Controller ports panel: nothing is connected.
debug-jag-port-empty = Vacío
# Context: Controller ports panel, device name: the console's own controller.
debug-jag-port-pad = Mando Jaguar
# Context: Controller ports panel, device name: an adapter for four controllers. A product name.
debug-jag-port-tap = Team Tap
# Context: Controller ports panel, device name: a controller with a turning knob.
debug-jag-port-rotary = Mando giratorio
# Context: Controller ports panel, device name: the knob controller with an identification part.
debug-jag-port-rotary-id = Mando giratorio con diodo de ID
# Context: Controller ports panel, device name: an Atari ST mouse.
debug-jag-port-mouse-st = Ratón ST
# Context: Controller ports panel, device name: a Commodore Amiga mouse.
debug-jag-port-mouse-amiga = Ratón Amiga
# Context: Controller ports panel, device name: an Amiga mouse on an adapter for the Atari ST.
debug-jag-port-mouse-amiga-st = Ratón Amiga con adaptador ST
# Context: Controller ports panel, state of a mouse or knob: position, movement left to report, buttons.
debug-jag-port-encoder = Fase X/Y { $x }/{ $y } · pasos pendientes { $dx }/{ $dy } · botones { $buttons }
# Context: Controller ports panel, title of the button grid. Pro buttons are extra buttons of a later controller.
debug-jag-port-matrix = Filas 0–3 de la matriz · botones Pro
# Context: Controller ports panel, one socket of the Team Tap adapter.
debug-jag-port-socket = Toma { $socket }

# Context: Tab and title of the viewer for the picture's objects.
debug-jag-video-objects = Objetos
# Context: Tab and title of the viewer for the two buffers of one screen line.
debug-jag-video-line-buffers = Búferes de línea
# Context: Tab and title of the palette viewer. CLUT is the hardware's name.
debug-jag-video-clut = CLUT
# Context: Tab and title of the viewer for the beam position and video interrupts.
debug-jag-video-timing = Temporización de vídeo
# Context: Video viewers when the emulation stopped where they cannot be read.
debug-jag-video-unavailable = Los visores de vídeo no están disponibles en este punto.
# Context: Objects viewer status line. OLP and OBF are register names.
debug-jag-video-status = OLP ${ $olp } · OBF { $flag } · { $lines } líneas grabadas
# Context: Objects viewer before any line was recorded.
debug-jag-video-no-pass = Aún no hay ninguna pasada de objetos. Ejecuta el juego o avanza paso a paso.
# Context: Objects viewer while recording is off.
debug-jag-video-start-frame = Inicia la captura y ejecuta un fotograma.
# Context: Objects viewer hint above the recorded picture.
debug-jag-video-click-pixel = Haz clic en un píxel para encontrar el objeto que lo dibujó. Una fila por línea grabada.
# Context: Objects viewer button that saves the picture. The ellipsis means a file dialog follows.
debug-jag-video-save-png = Guardar PNG…
# Context: Objects viewer, title of the graph with the time spent on each line.
debug-jag-video-line-cost = Coste por línea (ticks del sistema)
# Context: Tooltip on one line of the cost graph. VC is the line counter, a phrase is eight bytes.
debug-jag-video-line-row = VC { $vc } · { $objects } objetos · { $phrases } frases · { $ticks } ticks
# Context: State of a recorded line: the object list is still being processed.
debug-jag-video-line-running = en curso
# Context: State of a recorded line: the time ran out before the list ended.
debug-jag-video-line-cut-off = interrumpida
# Context: Objects viewer, title of the list for the chosen line. VC is the line counter.
debug-jag-video-list-at = Lista de objetos en VC { $vc }
# Context: Objects viewer, note below a list that was shortened.
debug-jag-video-omitted = { $count } objetos más sin mostrar.
# Context: Object list header: where the object is in memory. Room: ~10 characters.
debug-jag-video-col-address = Dirección
# Context: Object list header: kind of object. Room: ~10 characters.
debug-jag-video-col-type = Tipo
# Context: Object list header: remaining lines. Room: ~8 characters.
debug-jag-video-col-height = Altura
# Context: Object list header: bits per pixel. Room: ~8 characters.
debug-jag-video-col-depth = Profundidad
# Context: Object list header: zoom factors. Room: ~10 characters.
debug-jag-video-col-scale = Escala
# Context: Object list header: option bits. Room: ~8 characters.
debug-jag-video-col-flags = Indicadores
# Context: Object list header: pixels written to the line. Room: ~8 characters.
debug-jag-video-col-words = Palabras
# Context: Object list header: time spent. Room: ~8 characters.
debug-jag-video-col-ticks = Ticks
# Context: Object list header: result of a branch object. Room: ~12 characters.
debug-jag-video-col-branch = Salto
# Context: Object list, condition of a branch object: the beam is in the second half of the line.
debug-jag-video-second-half = 2.ª mitad
# Context: Object list, condition of a branch object that is never true.
debug-jag-video-never = nunca
# Context: Object list, a branch object that was followed. $target is an address.
debug-jag-video-taken = { $condition } → ${ $target } tomado
# Context: Object list, a branch object that was not followed. $target is an address.
debug-jag-video-not-taken = { $condition } → ${ $target } no tomado
# Context: Details of the chosen object, first line. Header and link are its fields in memory.
debug-jag-video-object-head = { $kind } en ${ $address } · cabecera ${ $header } · enlace ${ $link }
# Context: Details of the chosen object, second line. pitch, dwidth, iwidth, index and firstpix are field names.
debug-jag-video-object-data = Datos ${ $data } · pitch { $pitch } · dwidth { $dwidth } · iwidth { $iwidth } · index { $index } · firstpix { $first }
# Context: Details of the chosen object when none of its lines were drawn. OP is the Object Processor.
debug-jag-video-no-rows = El OP no llegó a las filas de este objeto.
# Context: Details of the chosen object when it has no picture to show.
debug-jag-video-no-bitmap = Sin vista previa del mapa de bits.
# Context: Title of the chosen object's picture, read from the current memory.
debug-jag-video-bitmap = Mapa de bits { $width }×{ $height } de la memoria actual
# Context: Result of a click on the picture: the object that drew that pixel. VC is the line counter.
debug-jag-video-pick-object = VC { $vc } palabra { $word }: objeto { $index }, { $kind } en ${ $address }
# Context: Result of a click on the picture: the object is not in the shortened list.
debug-jag-video-pick-past = VC { $vc } palabra { $word }: dibujada por un objeto fuera del límite de la lista
# Context: Result of a click on the picture: only background is there.
debug-jag-video-pick-none = VC { $vc } palabra { $word }: ningún objeto la escribió
# Context: Line buffers viewer hint. VMODE is a register name.
debug-jag-video-lines-help = 720 palabras cada uno, decodificadas con el VMODE actual. Haz clic en una palabra.
# Context: Line buffers viewer, title of the buffer that is on screen now.
debug-jag-video-buffer-scan = Búfer { $name } · en barrido
# Context: Line buffers viewer, title of the buffer being filled. OP is the Object Processor.
debug-jag-video-buffer-write = Búfer { $name } · búfer de escritura del OP
# Context: Line buffers viewer, the chosen word in buffers A and B.
debug-jag-video-word = Palabra { $word } · A ${ $a } · B ${ $b }
# Context: Palette viewer, number and value of the chosen colour.
debug-jag-video-entry = Entrada { $index } · ${ $value }
# Context: Video timing viewer: current beam position. HC and VC are counter names.
debug-jag-video-beam = Haz: HC { $hc } (mitad { $half }) · VC { $vc } (campo { $field })
# Context: Video timing viewer, beam position of one interrupt, after its sources. HC and VC are counter names.
debug-jag-video-irq-at = en: HC { $hc } (mitad { $half }) · VC { $vc } (campo { $field })
# Context: Video timing viewer: interrupts the game turned on. INT1 is a register name.
debug-jag-video-int-enabled = INT1 habilitadas: { $sources }
# Context: Video timing viewer: interrupts that wait for the processor. INT1 is a register name.
debug-jag-video-int-pending = INT1 pendientes: { $sources }
# Context: Video timing viewer, interrupt source: the line counter.
debug-jag-video-source-video = Vídeo
# Context: Video timing viewer, interrupt source: a stop object of the Object Processor.
debug-jag-video-source-op-stop = Parada del OP
# Context: Video timing viewer: the list of interrupt sources is empty.
debug-jag-video-none = ninguna
# Context: Video timing viewer, title of the interrupt log.
debug-jag-video-irqs = Interrupciones generadas, las más recientes primero
# Context: Video timing viewer: recording is on and the interrupt log is empty.
debug-jag-video-irqs-empty = Ninguna grabada.
# Context: Video timing viewer: recording is off, so there is no interrupt log.
debug-jag-video-irqs-start = Inicia la captura para grabarlas.
# Context: Tab and title of the viewer for blitter commands. The blitter copies and fills memory.
debug-jag-blit-log = Log del blitter
# Context: Blitter log choice: show the previous complete field.
debug-jag-blit-last-field = Último campo completo
# Context: Blitter log choice: show the field that is still being drawn.
debug-jag-blit-running-field = Campo en curso
# Context: Blitter log status line: number of commands and their total time.
debug-jag-blit-status = Órdenes: { $blits } · { $ticks } ticks
# Context: Blitter log warning when recording began in the middle of a field.
debug-jag-blit-partial = La captura empezó a mitad del campo; faltan las órdenes anteriores.
# Context: Blitter log warning when there were too many commands to keep.
debug-jag-blit-omitted = Registro cortado: no se guardaron { $count } órdenes más.
# Context: Blitter log when the chosen field has no commands.
debug-jag-blit-empty = Ninguna orden del blitter en este campo.
# Context: One row of the blitter log: number, line, size, source and destination address generators, time.
debug-jag-blit-row = #{ $index } · VC { $vc } · { $size } · A{ $source } → A{ $destination } · { $ticks } ticks
# Context: Blitter log, mark on a command that the game stopped.
debug-jag-blit-aborted = abortada
# Context: Details of the chosen blitter command. $bits lists hardware flag names.
debug-jag-blit-mode = Orden ${ $command } · { $bits }
# Context: Details of the chosen blitter command: colour shading and depth, each on or off.
debug-jag-blit-shading = Gouraud: { $gouraud } · Z: { $depth }
# Context: Value of Gouraud or Z in the blitter details.
debug-jag-blit-on = sí
# Context: Value of Gouraud or Z in the blitter details.
debug-jag-blit-off = no
# Context: Details of the chosen blitter command: where it reads. bpp means bits per pixel.
debug-jag-blit-source = Origen A{ $generator }: base ${ $base } · píxel ({ $x }, { $y }) · { $bpp } bpp · ancho { $width } · paso X { $step }
# Context: Details of the chosen blitter command: where it writes. bpp means bits per pixel.
debug-jag-blit-destination = Destino A{ $generator }: base ${ $base } · píxel ({ $x }, { $y }) · { $bpp } bpp · ancho { $width } · paso X { $step }
# Context: Value of X step in the blitter details: eight bytes at a time.
debug-jag-blit-step-phrase = frase
# Context: Value of X step in the blitter details: one pixel at a time.
debug-jag-blit-step-pixel = píxel
# Context: Value of X step in the blitter details: the position does not move.
debug-jag-blit-step-hold = fijo
# Context: Value of X step in the blitter details: a fractional amount set by the game.
debug-jag-blit-step-increment = incremento
# Context: Details of the chosen blitter command: time, memory accesses and beam position at the start.
debug-jag-blit-cost = { $ticks } ticks del sistema · { $reads } lecturas · { $writes } escrituras · iniciada en HC { $hc } VC { $vc }
# Context: Blitter details, title of the register table.
debug-jag-blit-registers = Registros al iniciar
# Context: Blitter viewer hint above the picture that marks a command's pixels.
debug-jag-blit-overlay = Líneas de pantalla registradas. Los píxeles marcados muestran bytes escritos por esta orden; una escritura de frase cuenta los ocho bytes.
# Context: Blitter viewer when the command wrote nothing that is on screen.
debug-jag-blit-not-visible = Ninguna línea de pantalla registrada muestra los bytes escritos.
# Context: Blitter viewer warning when a command wrote to too many places to record.
debug-jag-blit-spans-cut = Los rangos escritos superaron el límite del registro; las marcas están incompletas.

## PC Engine event viewer (#603).

# Context: Debugger tab: timeline of hardware events of the PC Engine. Room: ~14 characters.
shell-debugger-pce-events-tab = Eventos PCE
# Context: Button that begins recording events. Room: ~20 characters.
shell-debugger-pce-events-start = Iniciar captura
# Context: Button that stops recording events. Room: ~20 characters.
shell-debugger-pce-events-stop = Detener captura
# Context: Button that empties the recorded history. Room: ~20 characters.
shell-debugger-pce-events-clear = Borrar historial
# Context: Shown while the event capture is off. Room: ~70 characters.
shell-debugger-pce-events-hint = Inicia la captura y ejecuta o avanza el juego para reunir eventos.
# Context: Shown while the recorded events are being fetched. Room: ~30 characters.
shell-debugger-pce-events-reading = Leyendo la sesión…
# Context: Shown when the capture is on and nothing was recorded yet. Room: ~50 characters.
shell-debugger-pce-events-empty = Aún no hay eventos. Ejecuta o avanza el juego.
# Context: List entry that always shows the newest video field. Room: ~30 characters.
shell-debugger-pce-events-latest = Último campo completo
# Context: Label of the list of video fields. Room: ~12 characters.
shell-debugger-pce-events-field-picker = Campo
# Context: One video field, numbered. Room: ~20 characters.
shell-debugger-pce-events-field = Campo { $field }
# Context: Mark on a video field recorded only in part. Room: ~12 characters.
shell-debugger-pce-events-partial = Parcial
# Context: Warning: events beyond the limit were not kept. Room: ~50 characters.
shell-debugger-pce-events-lost = { $count } eventos superaron el límite del campo
# Context: Number of events listed below. Room: ~30 characters.
shell-debugger-pce-events-count = { $count } eventos mostrados
# Context: Accessible name of the plot of events by scanline and position. Room: ~40 characters.
shell-debugger-pce-events-map = Cuadrícula de eventos del campo de PC Engine
# Context: Caption of the plot: rows are scanlines, columns are master clocks. Room: ~40 characters.
shell-debugger-pce-events-axes = Línea ↓ · Reloj maestro →
# Context: Which CPU instruction was running when the event happened. Room: ~40 characters.
shell-debugger-pce-events-during = Durante la instrucción en { $address }
# Context: Button that opens the disassembly at that instruction. Room: ~24 characters.
shell-debugger-pce-events-listing = Ver en el listado
# Context: Filter checkbox: CPU writes to the video display controller. Room: ~16 characters.
shell-debugger-pce-events-vdc = Escrituras VDC
# Context: Filter checkbox: CPU writes to the color encoder. Room: ~16 characters.
shell-debugger-pce-events-vce = Escrituras VCE
# Context: Filter checkbox: CPU writes to the sound generator. Room: ~16 characters.
shell-debugger-pce-events-psg = Escrituras PSG
# Context: Filter checkbox: interrupt activity. Room: ~16 characters.
shell-debugger-pce-events-irq = Interrupciones
# Context: Filter checkbox: direct memory transfers. Room: ~16 characters.
shell-debugger-pce-events-dma = DMA
# Context: Filter checkbox: CD sectors delivered by the drive. Room: ~16 characters.
shell-debugger-pce-events-cd = Sectores de CD
# Context: Filter checkbox: 4-bit samples of the ADPCM decoder. Room: ~16 characters.
shell-debugger-pce-events-adpcm = Nibbles ADPCM
# Context: Event: the video controller raised status bits. Room: ~30 characters.
shell-debugger-pce-events-status = Estado de { $chip } { $bits }
# Context: Event: an interrupt input became active. Room: ~30 characters.
shell-debugger-pce-events-asserted = { $line } activada
# Context: Event: an interrupt input became inactive. Room: ~30 characters.
shell-debugger-pce-events-released = { $line } liberada
# Context: Event: the timer asked for an interrupt. Room: ~30 characters.
shell-debugger-pce-events-timer-set = Petición del temporizador activa
# Context: Event: the timer interrupt request was cleared. Room: ~30 characters.
shell-debugger-pce-events-timer-clear = Petición del temporizador borrada
# Context: Event: the CPU read an interrupt vector. Room: ~40 characters.
shell-debugger-pce-events-handler = Vector de interrupción { $vector } → { $target }
# Context: Event: the drive delivered a data sector. Room: ~30 characters.
shell-debugger-pce-events-data-sector = Sector de datos { $lba }
# Context: Event: playback reached an audio sector. Room: ~30 characters.
shell-debugger-pce-events-audio-sector = Sector CD-DA { $lba }
# Context: Event: the ADPCM decoder read a 4-bit sample. Room: ~40 characters.
shell-debugger-pce-events-nibble = Nibble ADPCM { $value } de { $address }

# Context: Tab and title of the viewer that shows which chip used the main bus over time.
debug-jag-bus-timeline = Arbitraje del bus
# Context: Bus timeline when the emulation stopped where it cannot be read.
debug-jag-bus-unavailable = La cronología del bus no está disponible en este punto.
# Context: Bus timeline, the period on show.
debug-jag-bus-field = Campo · ciclos { $start }–{ $end }
# Context: Bus timeline warning when the field had too many entries. Occupancy is the summary table.
debug-jag-bus-truncated = La cronología alcanzó el límite de registro. La ocupación abarca todo el campo.
# Context: Bus timeline, bus owner: the memory refresh.
debug-jag-bus-refresh = Refresco de DRAM
# Context: Bus timeline table header with three columns.
debug-jag-bus-columns = Ciclos de referencia · Dueño del bus · Maestros en espera
# Context: Bus timeline, bus owner: nobody.
debug-jag-bus-idle = Inactivo
# Context: Bus timeline entry: a memory bank opened another row.
debug-jag-bus-page = Banco de DRAM { $bank } · Apertura de fila { $row }
# Context: Bus timeline, label of the field for a memory address.
debug-jag-bus-address = Dirección de DRAM (hex)
# Context: Bus timeline error below the address field.
debug-jag-bus-invalid-address = Introduce una dirección de DRAM entre $000000 y $1FFFFF.
# Context: Bus timeline button that shows the instruction that last wrote the address.
debug-jag-bus-writer-pc = Ir a la última instrucción de escritura en { $pc }
# Context: Bus timeline result: a chip wrote the address without a processor. DMA is that kind of transfer.
debug-jag-bus-writer-dma = Última escritura: transferencia DMA { $beat } en el ciclo { $at }
# Context: Bus timeline result: a write is known but not where it came from.
debug-jag-bus-writer-unknown = Se registró la última escritura, pero se desconoce su instrucción de origen.
# Context: Bus timeline result: no write since recording began.
debug-jag-bus-writer-missing = No se ha registrado ninguna escritura en este byte desde el ciclo { $from }.

# Context: Atari 7800 debugger, audio panel: label before the YM2151 status register value.
debug-a7800-ym-status = Estado
# Context: Atari 7800 debugger, audio panel: column header for which operators of a YM2151 channel are keyed on (playing).
debug-a7800-ym-key-on = Operadores activos

# Context: Button that starts the search for programming mistakes in the running game.
debug-jag-fault-start = Iniciar detectores
# Context: Button that stops the search for programming mistakes.
debug-jag-fault-stop = Detener detectores
# Context: Button on a finding that lets its rule report once more.
debug-jag-fault-again = Volver a informar
# Context: Note in the panel with programming mistakes.
debug-jag-fault-coverage = Hasta cuatro avisos por regla. Al detener los detectores se borran los hallazgos.
# Context: Panel with programming mistakes while its list is empty.
debug-jag-fault-empty = Aún no se ha detectado nada.
# Context: Finding, first line: which processor used which address.
debug-jag-fault-at = { $cpu } en { $address }.
# Context: Finding, second line: address of the instruction.
debug-jag-fault-pc = Instrucción en { $pc }.
# Context: Finding with advice: a jump outside the chip's own memory (SRAM).
debug-jag-fault-jag-external-branch = Un salto desde memoria externa puede corromper las instrucciones precargadas. Mueve el salto a la SRAM local.
# Context: Finding with advice: a jump right after another jump. The delay slot is the instruction after a jump.
debug-jag-fault-jag-slot-branch = Un salto ocupó la ranura de retardo de un salto tomado. Mueve el segundo salto fuera de la ranura.
# Context: Finding with advice. MOVEI and MOVE PC are instruction names. The delay slot is the instruction after a jump.
debug-jag-fault-jag-slot-move = MOVEI o MOVE PC ocupó la ranura de retardo de un salto tomado. Mueve la instrucción fuera de la ranura.
# Context: Finding with advice for step-by-step execution. MOVEI is an instruction name.
debug-jag-fault-jag-step-movei = Ejecutar paso a paso un MOVEI externo puede vaciar la cola de precarga. Usa una copia en la SRAM local.
# Context: Finding with advice: an address that is not a multiple of the data size.
debug-jag-fault-jag-operand-alignment = Un operando RISC estaba desalineado. Usa la alineación natural.
# Context: Finding with advice: a write used a value before it was ready.
debug-jag-fault-jag-indexed-store = Una escritura indexada leyó un resultado pendiente. Fuerza primero una dependencia de lectura.
# Context: Finding with advice: a late read replaces a newer value in the same register.
debug-jag-fault-jag-load-overwrite = Una lectura externa pendiente tenía el mismo destino. Añade una dependencia de lectura antes de sobrescribir el registro.
# Context: Finding with advice. DMAEN is the name of a control bit.
debug-jag-fault-jag-dsp-dma-store = El DSP escribió una palabra larga en DRAM con DMAEN activo. Desactiva DMAEN antes de acceder a memoria externa.
# Context: Finding with advice: the blitter was still busy. IDLE is the name of a status bit.
debug-jag-fault-jag-active-blitter-write = Se modificaron registros del blitter durante una operación. Espera a IDLE antes de programarlos.
# Context: Finding with advice: a picture object at a wrong address.
debug-jag-fault-jag-object-alignment = La cabecera de un mapa de bits activo estaba desalineada. Alinea las cabeceras fijas a 16 bytes y las escaladas a 32 bytes.
# Context: Finding with advice: a picture list without an end mark. STOP is an object name.
debug-jag-fault-jag-object-no-stop = La lista de objetos terminó sin STOP. Termina la ruta recorrida con un objeto STOP de tipo 4.
# Context: Finding with advice: the save memory was locked. EWEN is a command name.
debug-jag-fault-jag-eeprom-protected = Un comando de programación llegó a una EEPROM protegida. Envía EWEN antes de programarla.

## Game Boy Advance link desk (ADR-0034 D14).

# Context: Heading of the Game Boy Advance link desk.
gba-link-title = Conexión Game Boy Advance
# Context: Button: leave the link desk.
gba-link-back = Volver a la biblioteca
# Context: Button: pause the linked consoles.
gba-link-pause = Pausar
# Context: Button: continue the paused consoles.
gba-link-resume = Continuar
# Context: Button: power off every linked console.
gba-link-end = Terminar sesión
# Context: Label of the console count selector.
gba-link-consoles = Consolas
# Context: Name of one linked console; $number is 1 to 4.
gba-link-console = Consola { $number }
# Context: Title over the screen of the focused console; $number is 1 to 4.
gba-link-console-focus = Consola { $number } · foco
# Context: Label of the choice between one window and a window per console.
gba-link-screens = Pantallas
# Context: Choice: every console in one window.
gba-link-one-window = Una ventana
# Context: Choice: each console in a window of its own.
gba-link-windows = Una ventana por consola
# Context: Checkbox: the console whose window is active is the one heard.
gba-link-follow-focus = El sonido sigue la ventana activa
# Context: Checkbox: the gamepad or keys of console 1 drive whichever console has the focus.
gba-link-follow-controls = Los controles de la consola 1 siguen el foco
# Context: Label of the choice of the focused console, which is heard; F6 and Alt are key names.
gba-link-focus = Foco (F6 o Alt+1–4)
# Context: Title of one console's window; $number is 1 to 4.
gba-link-window-title = Game Boy Advance — Consola { $number }
# Context: Title of the window of the focused console.
gba-link-window-title-focus = Game Boy Advance — Consola { $number } (foco)
# Context: Notice after the player closed one console's window.
gba-link-window-closed = Se cerró una ventana de consola. Todas las consolas se muestran aquí otra vez.
# Context: Error for a console window; $reason is English text from the system.
gba-link-window-failed = No se pudo mostrar una ventana de consola: { $reason }
# Context: Notice: the linked consoles stopped on an error.
gba-link-stopped = La sesión conectada se detuvo.
# Context: Notice: a command was not accepted; $reason is English text from the program.
gba-link-refused = La sesión conectada rechazó la orden: { $reason }
# Context: Notice: the session started without sound; $reason is English text from the system.
gba-link-no-audio = Sin dispositivo de audio: { $reason }
# Context: Button: put the cartridge of the first console in every console.
gba-link-copy-cartridge = Usar el cartucho de la consola 1 en todas
# Context: Button on a console: opens the file picker.
gba-link-choose-cartridge = Elegir cartucho…
# Context: Button on a console: empty its cartridge slot.
gba-link-remove-cartridge = Quitar
# Context: Under a console without a cartridge. Single-Pak is Nintendo's name for one-cartridge multiplayer.
gba-link-empty-slot = Ranura vacía: espera una descarga Single-Pak.
# Context: Explains the empty cartridge slot, in the setup of the link.
gba-link-download-hint = Una consola sin cartucho arranca la BIOS y puede recibir un juego de otra consola.
# Context: Shown instead of the start button while every slot is empty.
gba-link-need-cartridge = Elige un cartucho para al menos una consola.
# Context: Error: a multiboot (.mb) program was chosen as a cartridge.
gba-link-multiboot = Un programa multiboot no es un cartucho. Ábrelo desde la biblioteca.
# Context: Button: power on every console on the cable.
gba-link-start = Iniciar sesión conectada
# Context: Shown until the first picture of the linked consoles.
gba-link-starting = Encendiendo las consolas…
# Context: Shown in the main window while each console has its own.
gba-link-windows-live = Cada consola está en su propia ventana.
# Context: Label before the controller assigned to one console.
gba-link-controls = Controles:
# Context: Controller choice: a gamepad; $number is 1 to 4.
gba-link-pad = Mando { $number }
# Context: Controller choice: a keyboard layout; $number is 1 to 3.
gba-link-keys = Teclado { $number }
# Context: Controller choice: a gamepad and a keyboard layout together.
gba-link-pad-keys = Mando { $pad } + teclado { $keyboard }
# Context: Controller choice: nothing drives this console.
gba-link-unassigned = Sin asignar
# Context: Keys of keyboard 1, in the order: directions, B A, L R, Select, Start.
gba-link-keys-hint-first = Flechas · Z X · A S · Retroceso · Intro
# Context: Keys of keyboard 2, in the order: directions, B A, L R, Select, Start.
gba-link-keys-hint-second = I J K L · N M · U O · H · P
# Context: Keys of keyboard 3 (numeric keypad), in the order: directions, B A, L R, Select, Start.
gba-link-keys-hint-third = Numérico 8 4 6 2 · 0 . · 7 9 · + · Intro

## Atari Jaguar and Jaguar CD (issue #718).

# Context: Performance panel heading: how the Jaguar processors share the memory bus. Room: ~32 characters.
shell-performance-jag-bus = Bus de memoria por procesador
# Context: Performance panel note under the Jaguar bus heading. Room: two lines.
shell-performance-jag-note = Parte de un campo con el bus ocupado. Se cuenta un campo cada pocos segundos.
# Context: Performance panel line under one Jaguar processor; $percent of a field waiting for the bus, $transfers a count. Room: one line.
shell-performance-jag-wait = espera { $percent }% · { $transfers } transferencias

## Atari Jaguar, strings from earlier issues of the epic.

# Context: Title and menu item of the debugger panel that measures where the processors spend time.
shell-debugger-profiler = Perfilador
# Context: Debugger panels, button that starts recording. Room: ~20 characters.
shell-debugger-capture-start = Iniciar captura
# Context: Debugger panels, button that stops recording. Room: ~20 characters.
shell-debugger-capture-stop = Detener captura
# Context: Debugger panels, button that empties the record. Room: ~20 characters.
shell-debugger-capture-clear = Borrar historial
# Context: Profiler summary line. Both values are counts.
shell-debugger-jag-profile-totals = { $instructions } instrucciones · { $ticks } ticks de referencia
# Context: Profiler note that explains how a processor's time is counted.
shell-debugger-jag-profile-time = Cuenta el tiempo desde que empieza la instrucción hasta que se retira. Los tiempos pueden solaparse.
# Context: Profiler warning when the record has gaps. All values are counts.
shell-debugger-jag-profile-loss = Perfil parcial · { $omitted } ejecuciones omitidas · { $unpaired } retiradas sin pareja · { $abandoned } inicios abandonados
# Context: Profiler table header with three columns. Keep the spacing between them.
shell-debugger-jag-profile-columns = Dirección      Veces        Ticks
# Context: Title of the panel that shows how much each chip uses the main bus.
shell-debugger-jag-load = Carga del bus
# Context: Bus load panel, the measured period. $ticks is its length.
shell-debugger-jag-load-field = Último campo de vídeo completo · { $ticks } ticks de referencia
# Context: Bus load table header: the chip that uses the bus. Room: ~16 characters.
shell-debugger-jag-load-master = Maestro
# Context: Bus load table header: percentage of time on the bus. Room: ~16 characters.
shell-debugger-jag-load-busy = Uso del bus
# Context: Bus load table header: how often the chip got the bus. Room: ~16 characters.
shell-debugger-jag-load-grants = Concesiones
# Context: Bus load table header: time spent waiting for the bus. Room: ~16 characters.
shell-debugger-jag-load-wait = Ticks de espera
# Context: Bus load panel before the first measurement.
shell-debugger-jag-load-waiting = Avanza un campo de vídeo completo para ver la carga del bus.
# Context: Bus load table row: the chip that builds the picture. A hardware name.
shell-debugger-jag-object-processor = Object Processor
# Context: Bus load table row: the chip that copies and fills memory. A hardware name.
shell-debugger-jag-blitter = Blitter
