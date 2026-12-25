# SPDX-License-Identifier: MPL-2.0
### Spanish (es) translation of locales/en-US/library.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

## First-run screen, shown in place of the game list before any folder.

# Context: First-run screen heading. Room: one line, ~40 characters.
library-first-run-heading = Añade una carpeta con tus juegos
# Context: First-run screen, help text under the heading. Room: two lines at the default width.
library-first-run-help = La biblioteca muestra los juegos de la carpeta y sus subcarpetas. Puedes añadir o quitar carpetas en Ajustes.
# Context: First-run screen, primary button that opens the folder picker. Room: ~20 characters.
library-first-run-add-folder = Añadir carpeta…
# Context: Accessible name of the game list, also when it is empty. Read by screen readers only.
library-collection = Colección de juegos

## ROM hacks: fan-made versions of a game. Never the emulator's own
## approximations, which are Accuracy workarounds (UX-A2).

# Context: Library game details (Overview) and the game's context menu: looks up ROM hacks for this game. Room: ~24 characters.
library-find-rom-hacks = Buscar hacks de ROM…
# Context: Title of the ROM hacks browser window. Room: ~24 characters.
library-rom-hacks-title = Hacks de ROM

## Game details sidebar and library controls. Added in UX-A5.

# Context: Game details sidebar, Details tab: fold header over the code, header name, file path, CRC32, SHA-1, board and Copy hashes. Closed in the Player view. Room: ~16 characters.
library-details-technical = Técnico
# Context: Game details sidebar, Details tab: heading over what the original package of a title of the build held, such as cards, dice and a screen sheet. Room: ~24 characters.
library-details-box = En la caja
# Context: Game details sidebar, Details tab: heading over the names a game had in other regions, and its file name. Room: ~24 characters.
library-details-names = Otros nombres
# Context: Game details sidebar, Details tab, Other names: the region of one name. Room: ~14 characters.
library-name-region = { $region ->
       [usa] EE. UU.
       [europe] Europa
       [france] Francia
       [brazil] Brasil
       [japan] Japón
       [korea] Corea
       [asia] Asia
      *[world] Mundo
    }
# Context: Systems sidebar entry under All Games that lists the games played most recently. Also its accessible name. Room: ~20 characters.
library-recently-played = Jugados recientemente
# Context: Icon-only Library toolbar button that rescans folders and clears the search and filters. Also its tooltip and accessible name.
library-refresh-library = Actualizar la biblioteca y borrar la búsqueda

## Continue playing shelf at the top of All Games in the Grid. Added in UX-C2.

# Context: Library, Grid view, All Games: heading of the shelf of the games played last, above the grid. Room: one line, ~24 characters.
library-continue-playing = Seguir jugando
# Context: Library, Continue playing shelf: accessible name of one game's card, which starts the game. Read by screen readers only. $title is the game's title.
library-continue-card = Continuar { $title }
# Context: Library, Continue playing shelf: one line under a card's title giving when its latest save state was written. $time is a date or time formatted by the app. Room: ~24 characters, elided.
library-continue-saved = Guardado { $time }
# Context: Library, Continue playing shelf: one line under a card's title when the game has no save state, so its cover is shown instead of a save picture. Room: ~24 characters, elided.
library-continue-no-save = Aún sin estado guardado

## Game details hero, picture filmstrip and picture viewer. Added in UX-C3.

# Context: Game details sidebar, label above the horizontal strip of game pictures. Room: ~20 characters.
library-pictures = Imágenes
# Context: Caption of the front of the game's box, in the picture strip (accessible name) and the picture viewer. Room: ~24 characters.
library-picture-front = Portada
# Context: Caption of the back of the game's box, in the picture strip (accessible name) and the picture viewer. Room: ~24 characters.
library-picture-back = Contraportada
# Context: Caption of the game's title screen picture, in the picture strip (accessible name) and the picture viewer. Room: ~24 characters.
library-picture-title = Pantalla de título
# Context: Caption of a screenshot, in the picture strip (accessible name) and the picture viewer. $index is the screenshot's number, 1 to 5. Room: ~24 characters.
library-picture-screenshot = Captura { $index }
# Context: Picture viewer, bottom bar: which picture is shown out of how many. $index is the picture's position, $total the number of pictures. Room: ~8 characters.
library-viewer-counter = { $index } / { $total }
# Context: Accessible name of the full-screen picture viewer. Read by screen readers only.
library-viewer = Visor de imágenes del juego
# Context: Picture viewer, round arrow button over the left edge of the picture. Accessible name only. Read by screen readers.
library-viewer-previous = Imagen anterior
# Context: Picture viewer, round arrow button over the right edge of the picture. Accessible name only. Read by screen readers.
library-viewer-next = Imagen siguiente
# Context: Picture viewer, bottom bar button that closes the viewer. Room: ~16 characters.
library-viewer-close = Cerrar imagen
# Context: Picture viewer, bottom bar toggle button for title screens and screenshots: show the picture at a whole-number scale, with sharp pixels. Room: ~16 characters.
library-viewer-integer-scale = Escala entera
    .tooltip = Muestra la imagen a una escala entera, con píxeles nítidos
# Context: Picture viewer, bottom bar button that makes the shown picture the game's backdrop at the top of its details. Room: ~20 characters.
library-viewer-set-backdrop = Usar como fondo
# Context: Picture viewer, bottom bar tag shown instead of "Set as backdrop" when the shown picture is already the game's backdrop. Also read by screen readers on that picture in the strip. Room: ~20 characters.
library-viewer-current-backdrop = Fondo actual
# Context: Picture viewer, shown in place of the picture while it downloads. Room: ~24 characters.
library-viewer-loading = Cargando…
# Context: Picture viewer, shown in place of the picture when it cannot be downloaded or read. Room: ~24 characters.
library-viewer-unavailable = Imagen no disponible

## Soundtrack player and the library's Now playing bar. Added in UX-C4.

# Context: Soundtrack tab and Now playing bar: a track without a name in the games repository. $number is its two-digit track number, such as 02. Room: ~24 characters.
library-soundtrack-track = Pista { $number }
# Context: Soundtrack tab and Now playing bar: a cartridge track without a name. $number is its two-digit track number, $command its sound command, such as $05. Room: ~24 characters.
library-soundtrack-track-command = Pista { $number } ({ $command })
# Context: Soundtrack tab, under the album's title: how many tracks and how long the album plays. $duration is a time such as 48:12 or 1:02:05. Room: ~28 characters.
library-soundtrack-summary = { $count ->
        [one] 1 pista · { $duration }
       *[other] { $count } pistas · { $duration }
    }
# Context: Soundtrack tab, under the album's title: where the music of a disc comes from. Room: ~16 characters.
library-soundtrack-source-cd = Audio de CD
# Context: Soundtrack tab, shown instead of the player when the game's file is missing. Room: one line.
library-soundtrack-missing = Falta el archivo del juego.
# Context: Soundtrack tab, shown before the host answers with the game's tracks. Room: one line.
library-soundtrack-looking = Buscando pistas de audio…
# Context: Soundtrack tab, for a disc without audio tracks. Room: one line.
library-soundtrack-no-cd-audio = Este disco no contiene pistas de audio de CD.
# Context: Soundtrack tab: accessible name of the seek line under the current track. Read by screen readers only.
library-soundtrack-position = Posición de la pista
# Context: Soundtrack tab: what a screen reader says for the seek line's value. $elapsed and $total are times such as 0:18 and 2:30. Read by screen readers only.
library-soundtrack-position-value = { $elapsed } de { $total }
# Context: Soundtrack tab, right of the seek line and on the playing track's row: the time left in the track. $time is a time such as 1:12. Room: ~8 characters.
library-soundtrack-remaining = -{ $time }
# Context: Soundtrack tab: accessible name of the large round Play button, which plays or resumes the selected track. Read by screen readers only.
library-soundtrack-play = Reproducir pista
# Context: Soundtrack tab: accessible name of the large round Pause button. Read by screen readers only.
library-soundtrack-pause = Pausar pista
# Context: Soundtrack tab: accessible name of the Previous track button. Read by screen readers only.
library-soundtrack-previous = Pista anterior
# Context: Soundtrack tab: accessible name of the Next track button. Read by screen readers only.
library-soundtrack-next = Pista siguiente
# Context: Soundtrack tab: accessible name of the Shuffle toggle, which plays the album's tracks in a random order. Read by screen readers only, with its on or off state.
library-soundtrack-shuffle = Aleatorio
# Context: Soundtrack tab: accessible name of the Repeat toggle, which plays the current track again and again. Read by screen readers only, with its on or off state.
library-soundtrack-repeat = Repetir pista
# Context: Soundtrack tab: label of the volume slider. Room: ~12 characters.
library-soundtrack-volume = Volumen
# Context: Soundtrack tab: accessible name of one track's row. $number is its two-digit number, $title its name, $time its length such as 2:30. Read by screen readers only.
library-soundtrack-row = { $number }. { $title }, { $time }
# Context: Soundtrack tab: accessible name of the row of the track playing or paused. $time is the time left in it, such as 1:12. Read by screen readers only.
library-soundtrack-row-current = { $number }. { $title }, sonando, quedan { $time }
# Context: Soundtrack tab, when Play is refused because a game is running in front of the library. Room: two lines.
library-soundtrack-blocked-game = El juego está usando el sonido. Ponlo en pausa y vuelve a la biblioteca para escuchar aquí.
# Context: Soundtrack tab, when Play is refused because the music editor is open. Room: two lines.
library-soundtrack-blocked-music = Cierra el editor de música para escuchar aquí.
# Context: Soundtrack tab, when a GBA soundtrack file (GSF) cannot be read. Room: two lines.
library-soundtrack-gsf-unreadable = No se encontraron pistas GSF legibles.
# Context: Soundtrack tab, when a GBA soundtrack track fails to start. $detail is the technical reason, in English. Room: two lines.
library-soundtrack-gsf-failed = No se puede reproducir esta pista GSF: { $detail }
# Context: Accessible name of the Now playing bar at the bottom of the library, which keeps playing a game's soundtrack while the player browses. $title is that game's title. Read by screen readers only.
library-now-playing-region = Banda sonora: { $title }
# Context: Now playing bar: accessible name of the album area (cover and titles), which shows the game and its Soundtrack tab. $track is the track's title, $title the game's. Read by screen readers only.
library-now-playing-show = { $track }, de { $title }. Mostrar la banda sonora
# Context: Now playing bar: accessible name of the round Close button, which stops the music and hides the bar. Read by screen readers only.
library-now-playing-close = Detener y cerrar el reproductor
# Context: Now playing bar: accessible name of the round Play button, which resumes the paused soundtrack. Read by screen readers only.
library-now-playing-play = Reproducir banda sonora
# Context: Now playing bar: accessible name of the round Pause button. Read by screen readers only.
library-now-playing-pause = Pausar banda sonora
# Context: Now playing bar: accessible name of the Next button, which skips to the album's next track. Read by screen readers only.
library-now-playing-next = Siguiente pista de la banda sonora

## Library list, toolbar and pad hints. Migrated in UX-B2.

# Context: Library, title of the systems sidebar (painted over its top), its accessible name and the name of the systems drawer. Room: ~16 characters.
library-systems = Sistemas
# Context: Library, Systems sidebar: the first entry, which lists every game of every system. Room: ~20 characters.
library-systems-all = Todos los juegos
# Context: Library, systems sidebar fold button while the sidebar is a narrow rail: accessible name and tooltip. Room: ~32 characters.
library-systems-open = Abrir barra de sistemas
# Context: Library, systems sidebar fold button while the sidebar is open: accessible name and tooltip. Room: ~32 characters.
library-systems-collapse = Contraer barra de sistemas
# Context: Library, systems sidebar: accessible name and tooltip of one system's row. $system is the system's name (never translated), $count the number of matching games. Room: ~48 characters.
library-system-row = { $count ->
        [one] { $system }, { $count } juego
       *[other] { $system }, { $count } juegos
    }
# Context: Library toolbar, label before the search field. Room: ~10 characters; the toolbar keeps to one line down to ~1000 pt windows.
library-filter = Filtrar
# Context: Library toolbar, placeholder text inside the empty search field. Room: ~28 characters, the field may be 88 pt wide.
library-filter-hint = Título, sistema o región
# Context: Library toolbar, number of games when every game is shown. $total is the number of games. Room: ~16 characters.
library-game-count = { $total ->
        [one] { $total } juego
       *[other] { $total } juegos
    }
# Context: Library toolbar, number of games while a filter hides some. $shown is the number listed, $total the number in the library. Room: ~24 characters.
library-game-count-shown = { $total ->
        [one] { $shown } de { $total } juego
       *[other] { $shown } de { $total } juegos
    }
# Context: Library toolbar, why Refresh is disabled while the library folders are being scanned: tooltip and accessible description. Room: one line.
library-refresh-scanning = Explorando las carpetas de la biblioteca.
# Context: Library toolbar, why Refresh is disabled when there is no library folder: tooltip and accessible description. Room: one line.
library-refresh-no-folders = Primero añade una carpeta a la biblioteca.
# Context: Library, empty list after a search. $query is what the player typed. Room: one line.
library-empty-search = Ningún juego coincide con “{ $query }”.
# Context: Library, help under "No games match" in Recently played. Room: one line.
library-empty-search-recent-help = Aquí solo se buscan juegos ya jugados.
# Context: Library, help under "No games match" after a search. Room: one line.
library-empty-search-help = Se buscan títulos, sistemas y regiones.
# Context: Library, empty list when the filters or the chosen system hide every game. Room: one line.
library-empty-filters = Ningún juego coincide con los filtros.
# Context: Library, help under "No games match the filters." Room: one line.
library-empty-filters-help = Cambia un filtro o elige otro sistema.
# Context: Library, Recently played when no game was played yet. Room: one line.
library-empty-recent = Aún no has jugado a nada.
# Context: Library, help under "Nothing played yet." Room: one line.
library-empty-recent-help = Los juegos que inicies aparecerán aquí, primero los más recientes.
# Context: Library, empty list while the first scan of the folders runs. Room: one line.
library-empty-scanning = Explorando tus carpetas…
# Context: Library, help under "Scanning your folders…". Room: one line.
library-empty-scanning-help = Los juegos aparecen aquí a medida que se identifican.
# Context: Library, empty list when the folders hold no game. Room: one line.
library-empty = No hay juegos en la biblioteca.
# Context: Library, help under "No games in the library." Refresh is the toolbar's rescan button. Room: one line.
library-empty-help = Usa Actualizar para buscar juegos en tus carpetas.
# Context: First-run screen, question above the two view choices. TopEmu is the product name. Room: ~32 characters.
library-first-run-audience = ¿Cómo usarás TopEmu?
# Context: First-run screen, first view choice (radio button): the Player view. Room: ~24 characters.
library-first-run-audience-player = Jugar
# Context: First-run screen, second view choice (radio button): the Developer view. Room: ~24 characters.
library-first-run-audience-developer = Crear o depurar juegos
# Context: First-run screen, help under the two view choices. Settings and Help are menu names. Room: two lines.
library-first-run-audience-help = Crear o depurar juegos añade el depurador, el avance por fotogramas y las herramientas de desarrollo. Puedes cambiarlo en Ajustes o en el menú Ayuda.
# Context: Library, Recently played: context menu entry that removes a game from the list (the game and its saves stay). Room: ~32 characters.
library-remove-recent = Quitar de Jugados recientemente
# Context: Library, Recently played: appended to a game's accessible description. $key is the shortcut, such as Delete or ⌘⌫. Read by screen readers only.
library-remove-recent-shortcut = Pulsa { $key } para quitarlo de Jugados recientemente.
# Context: Library, painted over a game's row or card while it is being loaded, beside a spinner. Room: ~12 characters.
library-loading = Cargando…
# Context: Library, accessible description of the game being loaded. $title is the game's title. Read by screen readers only.
library-loading-title = Cargando { $title }…
# Context: Library context menu and game details: starts the two-console Game Gear link for this game. Room: ~28 characters.
library-link-game-gears = Conectar dos Game Gear
# Context: Library, disc menu of a 32X cartridge: pairs it with a Mega CD disc. Room: ~28 characters.
library-disc-pair-mega-cd = Configurar asociación con Mega CD…
# Context: Library, disc menu of a paired 32X cartridge: removes the Mega CD pairing. Room: ~28 characters.
library-disc-unpair-mega-cd = Quitar asociación con Mega CD
# Context: Library, companion disc menu: find the disc to start with on its own. Room: ~24 characters.
library-disc-auto = Detectar automáticamente
# Context: Library, companion disc menu: choose a CUE sheet to start with. CUE is a file type. Room: ~24 characters.
library-disc-cue = Iniciar con CUE…
# Context: Library, companion disc menu: start without a disc. Room: ~12 characters.
library-disc-off = No
# Context: Library, value read by screen readers for a game's system, region or size when it is not known. Room: ~12 characters.
library-value-unknown = Desconocido
# Context: Library, value read by screen readers for "Last played" when the game was never played. Room: ~12 characters.
library-value-never = Nunca
# Context: Library, accessible description of a game's row or card. $system, $region and $size are values or "Unknown"; $played is a date or "Never". Read by screen readers only.
library-row-description = Sistema: { $system }. Región: { $region }. Tamaño: { $size }. Última partida: { $played }.
# Context: Library, appended to the accessible description of an XBAND cartridge. XBAND is a product name. Read by screen readers only.
library-row-xband = Cartucho periférico XBAND.
# Context: Library, one more fact in a game's accessible description. $label is one of the field names below, $value its value. Read by screen readers only.
library-row-field = { $label }: { $value }.
# Context: Name of a game fact: the name stored in the game's header, when it differs from the title. Room: ~16 characters.
library-field-header-name = Nombre en cabecera
# Context: Name of a game fact: the archive (zip, 7z) the game file is in. Room: ~16 characters.
library-field-archive = Archivo comprimido
# Context: Name of a game fact: the disc paired with a cartridge. Room: ~16 characters.
library-field-companion-disc = Disco complementario
# Context: Name of a game fact: the product code, such as T-12046. Room: ~16 characters.
library-field-code = Código
# Context: Name of a game fact: the publisher. Room: ~16 characters.
library-field-publisher = Editora
# Context: Name of a game fact: the release year. Room: ~16 characters.
library-field-year = Año
# Context: Name of a game fact: how well the game runs. Room: ~16 characters.
library-field-compatibility = Compatibilidad
# Context: Library Table, tooltip line over a title: the header name. $name is the name stored in the game. Room: one line.
library-tooltip-header-name = Nombre en cabecera: { $name }
# Context: Library Table, tooltip line over a title: the archive. $archive is a file name. Room: one line.
library-tooltip-archive = Archivo comprimido: { $archive }

## Controller hints at the bottom of the library, painted while a controller is in use.

# Context: Library controller hint: what the X button does in the game details (fold them). Room: ~10 characters.
library-hint-fold = Plegar
# Context: Library controller hint: what the X button does in the game details (open them). Room: ~10 characters.
library-hint-open = Abrir
# Context: Library controller hint: the A button starts the selected game. Room: ~10 characters.
library-hint-play = Jugar
# Context: Library controller hint: the X button opens the game details. Room: ~10 characters.
library-hint-details = Detalles
# Context: Library controller hint: the X button on a table header opens the list of columns to show. Room: ~10 characters.
library-hint-columns = Columnas
# Context: Library controller hint: the A button on a table header sorts by that column. Room: ~10 characters.
library-hint-sort = Ordenar
# Context: Library controller hint: the shoulder buttons move between the library's areas. Room: ~10 characters.
library-hint-areas = Áreas
# Context: Library controller hint: the D-pad Left moves to the systems sidebar. Room: ~10 characters.
library-hint-systems = Sistemas
# Context: Library controller hint: the D-pad Up and Down pick a system. Room: ~10 characters.
library-hint-system = Sistema
# Context: Library controller hint: the A button moves from the systems sidebar to the games. Room: ~14 characters.
library-hint-to-games = A los juegos
# Context: Library controller hint, key cap: the D-pad's Left direction. Room: ~6 characters.
library-hint-key-left = Izq.
# Context: Library controller hint, key cap: the D-pad's Up and Down directions. Room: ~8 characters.
library-hint-key-up-down = Arr. Ab.
# Context: Game details controller hint: the A button chooses the focused control. Room: ~10 characters.
library-hint-choose = Elegir
# Context: Game details controller hint: the B button goes back. Room: ~10 characters.
library-hint-back = Atrás
# Context: Game details controller hint: the X button closes the details. Room: ~10 characters.
library-hint-close = Cerrar
# Context: Game details controller hint: the D-pad Up and Down move between controls. Room: ~10 characters.
library-hint-controls = Controles
# Context: Game details controller hint: the D-pad Left and Right move between tabs. Room: ~10 characters.
library-hint-tabs = Pestañas

## Compatibility states: how well a game runs, from the games repository. Painted beside a five-bar meter.

# Context: Compatibility state: plays from start to finish with nothing wrong. Painted beside the meter in a Table cell 88 pt wide. Room: ~10 characters.
library-compat-perfect = Perfecto
# Context: Compatibility state: can be finished, small problems. Room: ~10 characters.
library-compat-playable = Jugable
# Context: Compatibility state: reaches gameplay, with problems. Room: ~10 characters.
library-compat-ingame = En juego
# Context: Compatibility state: shows its intro or menus, then stops. Room: ~10 characters.
library-compat-intro = Intro
# Context: Compatibility state: starts and shows a picture. Room: ~10 characters.
library-compat-loads = Carga
# Context: Compatibility state: does not start. Room: ~10 characters.
library-compat-nothing = Nada
# Context: Compatibility state: nobody tested the game yet. Room: ~10 characters.
library-compat-untested = Sin probar
# Context: Game details, meaning of the Perfect compatibility state. Room: one line.
library-compat-perfect-says = Se juega de principio a fin sin ningún fallo.
# Context: Game details, meaning of the Playable compatibility state. Room: one line.
library-compat-playable-says = Se puede terminar. Fallos menores.
# Context: Game details, meaning of the In-game compatibility state. Room: one line.
library-compat-ingame-says = Llega a jugarse, con fallos que pueden detenerte.
# Context: Game details, meaning of the Intro compatibility state. Room: one line.
library-compat-intro-says = Muestra su introducción o menús y se detiene.
# Context: Game details, meaning of the Loads compatibility state. Room: one line.
library-compat-loads-says = Arranca y muestra una imagen. No se ha comprobado más.
# Context: Game details, meaning of the Nothing compatibility state. Room: one line.
library-compat-nothing-says = No arranca.
# Context: Game details, meaning of the Untested compatibility state. Room: one line.
library-compat-untested-says = Nadie lo ha probado todavía.

## Library Filters menu and the active filter chips.

# Context: Library toolbar, the Filters menu button when no filter is on. Room: ~10 characters.
library-filters = Filtros
# Context: Library toolbar, the Filters menu button with filters on. $count is how many. Room: ~14 characters.
library-filters-count = Filtros · { $count }
# Context: Filters menu, heading over the region check boxes. Room: ~16 characters.
library-filters-region = Región
# Context: Filters menu, heading over the compatibility state check boxes. Room: ~16 characters.
library-filters-compatibility = Compatibilidad
# Context: Filters menu check box and active filter chip: games with fan-made ROM hacks. Room: ~20 characters.
library-filter-hacks = Con hacks de ROM
# Context: Filters menu check box and active filter chip: games with cheats. Room: ~20 characters.
library-filter-cheats = Con trucos
# Context: Filters menu check box and active filter chip: games with save states. Room: ~20 characters.
library-filter-saves = Con guardados
# Context: Accessible name of an active filter chip, which removes the filter. $filter is the filter's name. Read by screen readers only.
library-filter-remove = Quitar el filtro { $filter }

## Library views, columns and sorting.

# Context: Library toolbar, accessible name of the three-segment view switch (Table, Grid, List). Read by screen readers only.
library-view = Vista
# Context: Library toolbar, view switch segment (an icon): accessible name and tooltip, followed by its shortcut in brackets. Room: ~16 characters.
library-view-table = Vista de tabla
# Context: Library toolbar, view switch segment (an icon): accessible name and tooltip, followed by its shortcut in brackets. Room: ~16 characters.
library-view-grid = Vista de cuadrícula
# Context: Library toolbar, view switch segment (an icon): accessible name and tooltip, followed by its shortcut in brackets. Room: ~16 characters.
library-view-list = Vista de lista
# Context: Library toolbar, the Sort menu button. $column is a column name below, $arrow ↑ or ↓ for the order. Room: ~24 characters; the toolbar measures the longest column name.
library-sort = Orden: { $column } { $arrow }
# Context: Library Table column header, Sort menu entry and column picker: the game's system. Room: ~14 characters.
library-column-system = Sistema
# Context: Library Table column header, Sort menu entry and column picker: the game's title. Room: ~14 characters.
library-column-title = Título
# Context: Library Table column header, Sort menu entry and column picker: the name stored in the game's header. Room: ~14 characters.
library-column-header-name = Nombre cabecera
# Context: Library Table column header, Sort menu entry and column picker: the file size. Room: ~14 characters.
library-column-size = Tamaño
# Context: Library Table column header, Sort menu entry and column picker: the game's regions. Room: ~14 characters.
library-column-region = Región
# Context: Library Table column header, Sort menu entry and column picker: how well the game runs. Room: ~14 characters.
library-column-compatibility = Compatibilidad
# Context: Library Table column header, Sort menu entry and column picker: when the game was last played. Room: ~14 characters.
library-column-last-played = Última partida
# Context: Library table, a column header's accessible description. $key is the shortcut, Shift+F10. Read by screen readers only.
library-columns-shortcut = Pulsa { $key } para elegir las columnas.

## Game details sidebar: hero, tabs, actions and the Details tab. Migrated in UX-B2.

# Context: Library, accessible name of the game details sidebar (or sheet). Read by screen readers only.
library-details = Detalles del juego
# Context: Library, the narrow rail's button that opens the game details: accessible name. Read by screen readers only.
library-details-open = Abrir detalles del juego
# Context: Game details sidebar, chevron button at the hero's top right that folds the details: accessible name and tooltip. Room: ~24 characters.
library-details-fold = Plegar detalles del juego
# Context: Game details as a narrow sheet: button painted at the hero's top left that returns to the list. Room: ~8 characters; the button is 56 pt wide.
library-details-back = Atrás
# Context: Game details, accessible name of the row of tabs. Read by screen readers only.
library-details-sections = Secciones de detalles del juego
# Context: Game details tab. The five tabs share one row in the 360 pt sidebar. Room: ~10 characters.
library-tab-details = Detalles
# Context: Game details tab: the game's music player. The five tabs share one row in the 360 pt sidebar. Room: ~10 characters.
library-tab-soundtrack = Banda sonora
# Context: Game details tab: save states and save RAM. The five tabs share one row in the 360 pt sidebar. Room: ~10 characters.
library-tab-saves = Guardados
# Context: Game details tab: the game's cheat codes. The five tabs share one row in the 360 pt sidebar. Room: ~10 characters.
library-tab-cheats = Trucos
# Context: Game details, primary button that starts the game. Room: ~16 characters.
library-play = Jugar
# Context: Game details, accessible name of the "…" button beside Play, which opens more actions. Read by screen readers only.
library-more-actions = Más acciones del juego
# Context: Game details "…" menu and context menu: opens this game's settings. Room: ~24 characters.
library-game-settings = Ajustes del juego
# Context: Game details "…" menu: shows the game file in the system's file manager. Room: ~24 characters.
library-show-in-folder = Mostrar en carpeta
# Context: Game details "…" menu and Technical fold: copies the game's CRC32 and SHA-1 hashes. Room: ~16 characters.
library-copy-hashes = Copiar hashes
# Context: Game details, Technical fold: name of the game file. Room: ~12 characters.
library-field-file = Archivo
# Context: Game details, Technical fold: the cartridge board, such as a mapper name. Room: ~12 characters.
library-field-board = Placa
# Context: Game details of a Mega CD or 32X CD disc: label of the choice of the console it starts on, also a submenu of the "…" menu. Room: ~20 characters.
library-disc-system = Sistema del disco
# Context: Disc system submenu: start the disc on a Mega CD. Mega CD is a system name. Room: ~20 characters.
library-disc-use-mega-cd = Usar Mega CD
# Context: Disc system submenu: start the disc on a 32X CD. 32X CD is a system name. Room: ~20 characters.
library-disc-use-32x-cd = Usar 32X CD
# Context: Game details, Neo Geo games: label before the support chip (the chip's value is data). Room: ~12 characters.
library-neogeo-support = Soporte
# Context: Game details, Neo Geo games: chip for a set that runs only on the home console. AES is a hardware name. Room: ~12 characters.
library-neogeo-aes-only = Solo AES
# Context: Game details, Neo Geo games: label before the set picker. Room: ~12 characters.
library-neogeo-version = Versión
# Context: Game details, Neo Geo set picker entry. $version is the set's label, $kind parent or clone, $support the support status (data). Room: ~40 characters.
library-neogeo-version-choice = { $version } ({ $kind ->
        [parent] Principal
       *[clone] Clon
    } · { $support })
# Context: Game details, Details tab: heading of guest diagnostics notes. Room: ~28 characters.
library-developer-notes = Notas para desarrolladores
# Context: Game details, Details tab: copies a developer note's prompt. Room: ~14 characters.
library-developer-notes-copy = Copiar prompt

## Game details: compatibility card.

# Context: Game details, compatibility card: opens the game's compatibility report. Room: ~16 characters.
library-compat-view-report = Ver informe
# Context: Game details, compatibility card: opens a form to report a problem with the game. Room: ~20 characters.
library-compat-report = Informar de un problema
# Context: Tooltip on "Report a problem" when the game has no report yet and a diagnostic log exists. Room: two lines.
library-compat-report-new-with-log = Abre el formulario de juego nuevo y copia el título sugerido. Adjunta el registro de diagnóstico de la carpeta Logs.
# Context: Tooltip on "Report a problem" when the game has no report yet. Room: one line.
library-compat-report-new = Abre el formulario de juego nuevo y copia el título sugerido
# Context: Tooltip on "Report a problem" when the game has a report and a diagnostic log exists. Room: two lines.
library-compat-report-existing-with-log = Abre la incidencia y copia la nota del registro de diagnóstico para tu comentario. Adjunta el archivo de la carpeta Logs.
# Context: Compatibility card byline: a person checked the game. Room: one line.
library-compat-checked = Comprobado por una persona.
# Context: Compatibility card byline. $build is a seven-character build id. Room: one line.
library-compat-checked-build = Comprobado por una persona en la compilación { $build }.
# Context: Compatibility card byline. $date is a date such as 5 Mar 2026. Room: one line.
library-compat-checked-date = Comprobado por una persona, { $date }.
# Context: Compatibility card byline. $build is a seven-character build id, $date a date such as 5 Mar 2026. Room: one line.
library-compat-checked-build-date = Comprobado por una persona en la compilación { $build }, { $date }.
# Context: Compatibility card byline: only an automatic check ran. Room: one line.
library-compat-automatic = Solo comprobación automática. Nadie lo ha jugado entero todavía.
# Context: Compatibility card byline: only an automatic check ran. $build is a seven-character build id. Room: one line.
library-compat-automatic-build = Solo comprobación automática, en la compilación { $build }. Nadie lo ha jugado entero todavía.
# Context: Compatibility card byline, alone or after the sentences above: the automatic result is from an older build. Room: one line.
library-compat-stale = Resultado automático de una compilación anterior.
# Context: Compatibility card, the date a person checked the game. $day is the day of the month, $month its number (1 to 12), $year the year. Room: ~12 characters.
library-compat-date = { $day } { $month ->
        [1] ene
        [2] feb
        [3] mar
        [4] abr
        [5] may
        [6] jun
        [7] jul
        [8] ago
        [9] sept
        [10] oct
        [11] nov
       *[12] dic
    } { $year }

## Game details: ROM hacks, Saves and Cheats tabs.

# Context: Game details, ROM hacks tab, when the games repository lists none. Room: one line.
library-hacks-none = No hay hacks de ROM en la lista.
# Context: Game details, ROM hacks tab, under a hack: it patches the player's exact ROM. Room: ~24 characters.
library-hack-matches = Hecho para tu ROM
# Context: Game details, ROM hacks tab, under a hack: it needs a different dump of the game. Room: ~24 characters.
library-hack-other-dump = Necesita otro volcado
# Context: Game details, ROM hacks tab, under a button that starts the game with overlay packs from the Packs folder. Room: ~40 characters.
library-variant-pack = De tu carpeta de paquetes
# Context: Game details, ROM hacks tab, under the name of an overlay pack that cannot be applied; $error is one technical sentence in English. Room: two or three lines.
library-variant-refused = No se puede usar. { $error }
# Context: Game details, ROM hacks tab: a fold with the checksums of the original ROM, each pack and the result. Room: ~24 characters.
library-variant-identity = Sumas de verificación
# Context: Game details, ROM hacks tab, checksum list: the ROM before any pack. Room: ~14 characters.
library-variant-base = Original
# Context: Game details, ROM hacks tab, checksum list: pack number $number, in the order they apply. Room: ~14 characters.
library-variant-link = Paquete { $number }
# Context: Game details, ROM hacks tab, checksum list: the ROM after every pack. Room: ~14 characters.
library-variant-result = Resultado
# Context: Game details, ROM hacks tab: a fold listing packs of the Packs folder that have errors, for any game. Room: ~36 characters.
library-packs-refused = Paquetes con errores
# Context: Game details, ROM hacks tab: a button that opens a file dialog to choose an overlay pack for this game. Room: ~24 characters.
library-pack-add = Añadir paquete…
# Context: Game details, ROM hacks tab: a button that forgets a pack the player added; the pack's files stay. $name is its name. Room: ~30 characters.
library-pack-remove = Quitar { $name }
# Context: Game details, ROM hacks tab, under a pack the player added that lists another game or dump, or is another kind of pack. Room: two lines.
library-pack-unused = Este paquete no cambia esta versión del juego.
# Context: Notice when a pack was chosen whose path has characters the settings file cannot hold. Room: one or two lines.
library-pack-bad-path = No se puede recordar este paquete. Cambia el nombre de la carpeta o del archivo y vuelve a añadirlo.
# Context: Game details, Saves tab, before the host reports the game's saves. Room: one line.
library-saves-checking = Comprobando archivos de guardado…
# Context: Game details, Saves tab: the game's battery save. $value is a size or a dash. The three spaces align the value. Room: ~24 characters.
library-saves-ram = RAM de guardado   { $value }
# Context: Game details, Saves tab, label under a save state picture. $number is the slot, from 1. Room: ~8 characters, under a 52 pt picture.
library-saves-slot = Ranura { $number }
# Context: Game details, Cheats tab, when the games repository lists none. Room: one line.
library-cheats-none = No hay trucos en la lista.
# Context: Game details, Cheats tab, help: where to turn cheats on. View and Cheats are menu names. Room: one line.
library-cheats-help = Activa los trucos durante la partida desde Ver y luego Trucos.

## Game Boy capability badges.

# Context: Library table, list and details badge for a Game Boy cartridge with Super Game Boy enhancements. Room: ~16 characters.
library-badge-sgb-enhanced = SGB Enhanced
# Context: Library row accessible description appended for an SGB Enhanced cartridge. Read by screen readers only.
library-row-sgb-enhanced = Mejorado para Super Game Boy.

## Media attached to a game (ADR-0066): cartridges in other slots.

# Context: Game details, Details tab: heading over one menu for each further slot of the console. Room: ~24 characters.
library-attached = Conectado
# Context: Game details, Attached menu: the slot is empty. Room: ~24 characters.
library-attached-nothing = Nada
# Context: Game details, Attached menu, last entry: opens a file dialog. Room: ~24 characters.
library-attached-file = Elegir un archivo…
# Context: Game details, help under the Attached menus. Room: two lines.
library-attached-help = Los cambios se aplican la próxima vez que se inicie el juego.
# Context: Game details, Attached menu: the stored setting of this slot cannot be read. Room: ~24 characters.
library-attached-unknown = Ajuste ilegible
