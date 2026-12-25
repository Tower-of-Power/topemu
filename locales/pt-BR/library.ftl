# SPDX-License-Identifier: MPL-2.0
### Brazilian Portuguese (pt-BR) translation of locales/en-US/library.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

## First-run screen, shown in place of the game list before any folder.

# Context: First-run screen heading. Room: one line, ~40 characters.
library-first-run-heading = Adicione uma pasta com seus jogos
# Context: First-run screen, help text under the heading. Room: two lines at the default width.
library-first-run-help = A biblioteca lista os jogos da pasta e das subpastas dela. Você pode adicionar mais pastas, ou removê-las, em Configurações.
# Context: First-run screen, primary button that opens the folder picker. Room: ~20 characters.
library-first-run-add-folder = Adicionar pasta…
# Context: Accessible name of the game list, also when it is empty. Read by screen readers only.
library-collection = Coleção de jogos

## ROM hacks: fan-made versions of a game. Never the emulator's own
## approximations, which are Accuracy workarounds (UX-A2).

# Context: Library game details (Overview) and the game's context menu: looks up ROM hacks for this game. Room: ~24 characters.
library-find-rom-hacks = Buscar ROM hacks…
# Context: Title of the ROM hacks browser window. Room: ~24 characters.
library-rom-hacks-title = ROM hacks

## Game details sidebar and library controls. Added in UX-A5.

# Context: Game details sidebar, Details tab: fold header over the code, header name, file path, CRC32, SHA-1, board and Copy hashes. Closed in the Player view. Room: ~16 characters.
library-details-technical = Técnico
# Context: Game details sidebar, Details tab: heading over what the original package of a title of the build held, such as cards, dice and a screen sheet. Room: ~24 characters.
library-details-box = Na caixa
# Context: Game details sidebar, Details tab: heading over the names a game had in other regions, and its file name. Room: ~24 characters.
library-details-names = Outros nomes
# Context: Game details sidebar, Details tab, Other names: the region of one name. Room: ~14 characters.
library-name-region = { $region ->
       [usa] EUA
       [europe] Europa
       [france] França
       [brazil] Brasil
       [japan] Japão
       [korea] Coreia
       [asia] Ásia
      *[world] Mundo
    }
# Context: Systems sidebar entry under All Games that lists the games played most recently. Also its accessible name. Room: ~20 characters.
library-recently-played = Jogados recentemente
# Context: Icon-only Library toolbar button that rescans folders and clears the search and filters. Also its tooltip and accessible name.
library-refresh-library = Atualizar a biblioteca e limpar a busca

## Continue playing shelf at the top of All Games in the Grid. Added in UX-C2.

# Context: Library, Grid view, All Games: heading of the shelf of the games played last, above the grid. Room: one line, ~24 characters.
library-continue-playing = Continuar jogando
# Context: Library, Continue playing shelf: accessible name of one game's card, which starts the game. Read by screen readers only. $title is the game's title.
library-continue-card = Continuar { $title }
# Context: Library, Continue playing shelf: one line under a card's title giving when its latest save state was written. $time is a date or time formatted by the app. Room: ~24 characters, elided.
library-continue-saved = Salvo { $time }
# Context: Library, Continue playing shelf: one line under a card's title when the game has no save state, so its cover is shown instead of a save picture. Room: ~24 characters, elided.
library-continue-no-save = Nenhum estado salvo ainda

## Game details hero, picture filmstrip and picture viewer. Added in UX-C3.

# Context: Game details sidebar, label above the horizontal strip of game pictures. Room: ~20 characters.
library-pictures = Imagens
# Context: Caption of the front of the game's box, in the picture strip (accessible name) and the picture viewer. Room: ~24 characters.
library-picture-front = Capa frontal
# Context: Caption of the back of the game's box, in the picture strip (accessible name) and the picture viewer. Room: ~24 characters.
library-picture-back = Verso da caixa
# Context: Caption of the game's title screen picture, in the picture strip (accessible name) and the picture viewer. Room: ~24 characters.
library-picture-title = Tela de título
# Context: Caption of a screenshot, in the picture strip (accessible name) and the picture viewer. $index is the screenshot's number, 1 to 5. Room: ~24 characters.
library-picture-screenshot = Captura de tela { $index }
# Context: Picture viewer, bottom bar: which picture is shown out of how many. $index is the picture's position, $total the number of pictures. Room: ~8 characters.
library-viewer-counter = { $index } / { $total }
# Context: Accessible name of the full-screen picture viewer. Read by screen readers only.
library-viewer = Visualizador de imagens do jogo
# Context: Picture viewer, round arrow button over the left edge of the picture. Accessible name only. Read by screen readers.
library-viewer-previous = Imagem anterior
# Context: Picture viewer, round arrow button over the right edge of the picture. Accessible name only. Read by screen readers.
library-viewer-next = Próxima imagem
# Context: Picture viewer, bottom bar button that closes the viewer. Room: ~16 characters.
library-viewer-close = Fechar imagem
# Context: Picture viewer, bottom bar toggle button for title screens and screenshots: show the picture at a whole-number scale, with sharp pixels. Room: ~16 characters.
library-viewer-integer-scale = Escala inteira
    .tooltip = Mostra a imagem em escala inteira, com pixels nítidos
# Context: Picture viewer, bottom bar button that makes the shown picture the game's backdrop at the top of its details. Room: ~20 characters.
library-viewer-set-backdrop = Usar como fundo
# Context: Picture viewer, bottom bar tag shown instead of "Set as backdrop" when the shown picture is already the game's backdrop. Also read by screen readers on that picture in the strip. Room: ~20 characters.
library-viewer-current-backdrop = Fundo atual
# Context: Picture viewer, shown in place of the picture while it downloads. Room: ~24 characters.
library-viewer-loading = Carregando…
# Context: Picture viewer, shown in place of the picture when it cannot be downloaded or read. Room: ~24 characters.
library-viewer-unavailable = Imagem indisponível

## Soundtrack player and the library's Now playing bar. Added in UX-C4.

# Context: Soundtrack tab and Now playing bar: a track without a name in the games repository. $number is its two-digit track number, such as 02. Room: ~24 characters.
library-soundtrack-track = Faixa { $number }
# Context: Soundtrack tab and Now playing bar: a cartridge track without a name. $number is its two-digit track number, $command its sound command, such as $05. Room: ~24 characters.
library-soundtrack-track-command = Faixa { $number } ({ $command })
# Context: Soundtrack tab, under the album's title: how many tracks and how long the album plays. $duration is a time such as 48:12 or 1:02:05. Room: ~28 characters.
library-soundtrack-summary = { $count ->
        [one] { $count } faixa · { $duration }
       *[other] { $count } faixas · { $duration }
    }
# Context: Soundtrack tab, under the album's title: where the music of a disc comes from. Room: ~16 characters.
library-soundtrack-source-cd = Áudio de CD
# Context: Soundtrack tab, shown instead of the player when the game's file is missing. Room: one line.
library-soundtrack-missing = O arquivo do jogo está faltando.
# Context: Soundtrack tab, shown before the host answers with the game's tracks. Room: one line.
library-soundtrack-looking = Procurando faixas de áudio…
# Context: Soundtrack tab, for a disc without audio tracks. Room: one line.
library-soundtrack-no-cd-audio = Este disco não contém faixas de áudio de CD.
# Context: Soundtrack tab: accessible name of the seek line under the current track. Read by screen readers only.
library-soundtrack-position = Posição na faixa
# Context: Soundtrack tab: what a screen reader says for the seek line's value. $elapsed and $total are times such as 0:18 and 2:30. Read by screen readers only.
library-soundtrack-position-value = { $elapsed } de { $total }
# Context: Soundtrack tab, right of the seek line and on the playing track's row: the time left in the track. $time is a time such as 1:12. Room: ~8 characters.
library-soundtrack-remaining = -{ $time }
# Context: Soundtrack tab: accessible name of the large round Play button, which plays or resumes the selected track. Read by screen readers only.
library-soundtrack-play = Tocar faixa
# Context: Soundtrack tab: accessible name of the large round Pause button. Read by screen readers only.
library-soundtrack-pause = Pausar faixa
# Context: Soundtrack tab: accessible name of the Previous track button. Read by screen readers only.
library-soundtrack-previous = Faixa anterior
# Context: Soundtrack tab: accessible name of the Next track button. Read by screen readers only.
library-soundtrack-next = Próxima faixa
# Context: Soundtrack tab: accessible name of the Shuffle toggle, which plays the album's tracks in a random order. Read by screen readers only, with its on or off state.
library-soundtrack-shuffle = Aleatório
# Context: Soundtrack tab: accessible name of the Repeat toggle, which plays the current track again and again. Read by screen readers only, with its on or off state.
library-soundtrack-repeat = Repetir faixa
# Context: Soundtrack tab: label of the volume slider. Room: ~12 characters.
library-soundtrack-volume = Volume
# Context: Soundtrack tab: accessible name of one track's row. $number is its two-digit number, $title its name, $time its length such as 2:30. Read by screen readers only.
library-soundtrack-row = { $number }. { $title }, { $time }
# Context: Soundtrack tab: accessible name of the row of the track playing or paused. $time is the time left in it, such as 1:12. Read by screen readers only.
library-soundtrack-row-current = { $number }. { $title }, tocando agora, faltam { $time }
# Context: Soundtrack tab, when Play is refused because a game is running in front of the library. Room: two lines.
library-soundtrack-blocked-game = O jogo está usando o som. Pause-o e volte à biblioteca para ouvir aqui.
# Context: Soundtrack tab, when Play is refused because the music editor is open. Room: two lines.
library-soundtrack-blocked-music = Feche o editor de música para ouvir aqui.
# Context: Soundtrack tab, when a GBA soundtrack file (GSF) cannot be read. Room: two lines.
library-soundtrack-gsf-unreadable = Nenhuma faixa GSF legível foi encontrada.
# Context: Soundtrack tab, when a GBA soundtrack track fails to start. $detail is the technical reason, in English. Room: two lines.
library-soundtrack-gsf-failed = Não é possível tocar esta faixa GSF: { $detail }
# Context: Accessible name of the Now playing bar at the bottom of the library, which keeps playing a game's soundtrack while the player browses. $title is that game's title. Read by screen readers only.
library-now-playing-region = Trilha sonora: { $title }
# Context: Now playing bar: accessible name of the album area (cover and titles), which shows the game and its Soundtrack tab. $track is the track's title, $title the game's. Read by screen readers only.
library-now-playing-show = { $track }, de { $title }. Mostrar a trilha sonora
# Context: Now playing bar: accessible name of the round Close button, which stops the music and hides the bar. Read by screen readers only.
library-now-playing-close = Parar e fechar o reprodutor
# Context: Now playing bar: accessible name of the round Play button, which resumes the paused soundtrack. Read by screen readers only.
library-now-playing-play = Tocar trilha sonora
# Context: Now playing bar: accessible name of the round Pause button. Read by screen readers only.
library-now-playing-pause = Pausar trilha sonora
# Context: Now playing bar: accessible name of the Next button, which skips to the album's next track. Read by screen readers only.
library-now-playing-next = Próxima faixa da trilha sonora

## Library list, toolbar and pad hints. Migrated in UX-B2.

# Context: Library, title of the systems sidebar (painted over its top), its accessible name and the name of the systems drawer. Room: ~16 characters.
library-systems = Sistemas
# Context: Library, Systems sidebar: the first entry, which lists every game of every system. Room: ~20 characters.
library-systems-all = Todos os jogos
# Context: Library, systems sidebar fold button while the sidebar is a narrow rail: accessible name and tooltip. Room: ~32 characters.
library-systems-open = Abrir barra de sistemas
# Context: Library, systems sidebar fold button while the sidebar is open: accessible name and tooltip. Room: ~32 characters.
library-systems-collapse = Recolher barra de sistemas
# Context: Library, systems sidebar: accessible name and tooltip of one system's row. $system is the system's name (never translated), $count the number of matching games. Room: ~48 characters.
library-system-row = { $count ->
        [one] { $system }, { $count } jogo
       *[other] { $system }, { $count } jogos
    }
# Context: Library toolbar, label before the search field. Room: ~10 characters; the toolbar keeps to one line down to ~1000 pt windows.
library-filter = Filtrar
# Context: Library toolbar, placeholder text inside the empty search field. Room: ~28 characters, the field may be 88 pt wide.
library-filter-hint = Título, sistema ou região
# Context: Library toolbar, number of games when every game is shown. $total is the number of games. Room: ~16 characters.
library-game-count = { $total ->
        [one] { $total } jogo
       *[other] { $total } jogos
    }
# Context: Library toolbar, number of games while a filter hides some. $shown is the number listed, $total the number in the library. Room: ~24 characters.
library-game-count-shown = { $total ->
        [one] { $shown } de { $total } jogo
       *[other] { $shown } de { $total } jogos
    }
# Context: Library toolbar, why Refresh is disabled while the library folders are being scanned: tooltip and accessible description. Room: one line.
library-refresh-scanning = Escaneando as pastas da biblioteca.
# Context: Library toolbar, why Refresh is disabled when there is no library folder: tooltip and accessible description. Room: one line.
library-refresh-no-folders = Adicione uma pasta à biblioteca primeiro.
# Context: Library, empty list after a search. $query is what the player typed. Room: one line.
library-empty-search = Nenhum jogo corresponde a “{ $query }”.
# Context: Library, help under "No games match" in Recently played. Room: one line.
library-empty-search-recent-help = Aqui só são buscados jogos já jogados.
# Context: Library, help under "No games match" after a search. Room: one line.
library-empty-search-help = A busca considera títulos, sistemas e regiões.
# Context: Library, empty list when the filters or the chosen system hide every game. Room: one line.
library-empty-filters = Nenhum jogo corresponde aos filtros.
# Context: Library, help under "No games match the filters." Room: one line.
library-empty-filters-help = Mude um filtro ou escolha outro sistema.
# Context: Library, Recently played when no game was played yet. Room: one line.
library-empty-recent = Nada jogado ainda.
# Context: Library, help under "Nothing played yet." Room: one line.
library-empty-recent-help = Os jogos que você iniciar aparecem aqui, do mais recente ao mais antigo.
# Context: Library, empty list while the first scan of the folders runs. Room: one line.
library-empty-scanning = Escaneando suas pastas…
# Context: Library, help under "Scanning your folders…". Room: one line.
library-empty-scanning-help = Os jogos aparecem aqui conforme são identificados.
# Context: Library, empty list when the folders hold no game. Room: one line.
library-empty = Nenhum jogo na biblioteca.
# Context: Library, help under "No games in the library." Refresh is the toolbar's rescan button. Room: one line.
library-empty-help = Use Atualizar para procurar jogos nas suas pastas.
# Context: First-run screen, question above the two view choices. TopEmu is the product name. Room: ~32 characters.
library-first-run-audience = Como você vai usar o TopEmu?
# Context: First-run screen, first view choice (radio button): the Player view. Room: ~24 characters.
library-first-run-audience-player = Jogar
# Context: First-run screen, second view choice (radio button): the Developer view. Room: ~24 characters.
library-first-run-audience-developer = Criar ou depurar jogos
# Context: First-run screen, help under the two view choices. Settings and Help are menu names. Room: two lines.
library-first-run-audience-help = Criar ou depurar jogos adiciona o depurador, o avanço quadro a quadro e as ferramentas de desenvolvedor. Você pode mudar isso em Configurações ou no menu Ajuda.
# Context: Library, Recently played: context menu entry that removes a game from the list (the game and its saves stay). Room: ~32 characters.
library-remove-recent = Remover de Jogados recentemente
# Context: Library, Recently played: appended to a game's accessible description. $key is the shortcut, such as Delete or ⌘⌫. Read by screen readers only.
library-remove-recent-shortcut = Pressione { $key } para remover de Jogados recentemente.
# Context: Library, painted over a game's row or card while it is being loaded, beside a spinner. Room: ~12 characters.
library-loading = Carregando…
# Context: Library, accessible description of the game being loaded. $title is the game's title. Read by screen readers only.
library-loading-title = Carregando { $title }…
# Context: Library context menu and game details: starts the two-console Game Gear link for this game. Room: ~28 characters.
library-link-game-gears = Conectar dois Game Gears
# Context: Library, disc menu of a 32X cartridge: pairs it with a Mega CD disc. Room: ~28 characters.
library-disc-pair-mega-cd = Configurar pareamento do Mega CD…
# Context: Library, disc menu of a paired 32X cartridge: removes the Mega CD pairing. Room: ~28 characters.
library-disc-unpair-mega-cd = Remover pareamento do Mega CD
# Context: Library, companion disc menu: find the disc to start with on its own. Room: ~24 characters.
library-disc-auto = Detectar automaticamente
# Context: Library, companion disc menu: choose a CUE sheet to start with. CUE is a file type. Room: ~24 characters.
library-disc-cue = Iniciar com CUE…
# Context: Library, companion disc menu: start without a disc. Room: ~12 characters.
library-disc-off = Desligado
# Context: Library, value read by screen readers for a game's system, region or size when it is not known. Room: ~12 characters.
library-value-unknown = Desconhecido
# Context: Library, value read by screen readers for "Last played" when the game was never played. Room: ~12 characters.
library-value-never = Nunca
# Context: Library, accessible description of a game's row or card. $system, $region and $size are values or "Unknown"; $played is a date or "Never". Read by screen readers only.
library-row-description = Sistema: { $system }. Região: { $region }. Tamanho: { $size }. Jogado pela última vez: { $played }.
# Context: Library, appended to the accessible description of an XBAND cartridge. XBAND is a product name. Read by screen readers only.
library-row-xband = Cartucho periférico XBAND.
# Context: Library, one more fact in a game's accessible description. $label is one of the field names below, $value its value. Read by screen readers only.
library-row-field = { $label }: { $value }.
# Context: Name of a game fact: the name stored in the game's header, when it differs from the title. Room: ~16 characters.
library-field-header-name = Nome no cabeçalho
# Context: Name of a game fact: the archive (zip, 7z) the game file is in. Room: ~16 characters.
library-field-archive = Arquivo compactado
# Context: Name of a game fact: the disc paired with a cartridge. Room: ~16 characters.
library-field-companion-disc = Disco complementar
# Context: Name of a game fact: the product code, such as T-12046. Room: ~16 characters.
library-field-code = Código
# Context: Name of a game fact: the publisher. Room: ~16 characters.
library-field-publisher = Editora
# Context: Name of a game fact: the release year. Room: ~16 characters.
library-field-year = Ano
# Context: Name of a game fact: how well the game runs. Room: ~16 characters.
library-field-compatibility = Compatibilidade
# Context: Library Table, tooltip line over a title: the header name. $name is the name stored in the game. Room: one line.
library-tooltip-header-name = Nome no cabeçalho: { $name }
# Context: Library Table, tooltip line over a title: the archive. $archive is a file name. Room: one line.
library-tooltip-archive = Arquivo compactado: { $archive }

## Controller hints at the bottom of the library, painted while a controller is in use.

# Context: Library controller hint: what the X button does in the game details (fold them). Room: ~10 characters.
library-hint-fold = Recolher
# Context: Library controller hint: what the X button does in the game details (open them). Room: ~10 characters.
library-hint-open = Abrir
# Context: Library controller hint: the A button starts the selected game. Room: ~10 characters.
library-hint-play = Jogar
# Context: Library controller hint: the X button opens the game details. Room: ~10 characters.
library-hint-details = Detalhes
# Context: Library controller hint: the X button on a table header opens the list of columns to show. Room: ~10 characters.
library-hint-columns = Colunas
# Context: Library controller hint: the A button on a table header sorts by that column. Room: ~10 characters.
library-hint-sort = Ordenar
# Context: Library controller hint: the shoulder buttons move between the library's areas. Room: ~10 characters.
library-hint-areas = Áreas
# Context: Library controller hint: the D-pad Left moves to the systems sidebar. Room: ~10 characters.
library-hint-systems = Sistemas
# Context: Library controller hint: the D-pad Up and Down pick a system. Room: ~10 characters.
library-hint-system = Sistema
# Context: Library controller hint: the A button moves from the systems sidebar to the games. Room: ~14 characters.
library-hint-to-games = Ir aos jogos
# Context: Library controller hint, key cap: the D-pad's Left direction. Room: ~6 characters.
library-hint-key-left = Esq.
# Context: Library controller hint, key cap: the D-pad's Up and Down directions. Room: ~8 characters.
library-hint-key-up-down = Cima Baixo
# Context: Game details controller hint: the A button chooses the focused control. Room: ~10 characters.
library-hint-choose = Escolher
# Context: Game details controller hint: the B button goes back. Room: ~10 characters.
library-hint-back = Voltar
# Context: Game details controller hint: the X button closes the details. Room: ~10 characters.
library-hint-close = Fechar
# Context: Game details controller hint: the D-pad Up and Down move between controls. Room: ~10 characters.
library-hint-controls = Controles
# Context: Game details controller hint: the D-pad Left and Right move between tabs. Room: ~10 characters.
library-hint-tabs = Abas

## Compatibility states: how well a game runs, from the games repository. Painted beside a five-bar meter.

# Context: Compatibility state: plays from start to finish with nothing wrong. Painted beside the meter in a Table cell 88 pt wide. Room: ~10 characters.
library-compat-perfect = Perfeito
# Context: Compatibility state: can be finished, small problems. Room: ~10 characters.
library-compat-playable = Jogável
# Context: Compatibility state: reaches gameplay, with problems. Room: ~10 characters.
library-compat-ingame = No jogo
# Context: Compatibility state: shows its intro or menus, then stops. Room: ~10 characters.
library-compat-intro = Introdução
# Context: Compatibility state: starts and shows a picture. Room: ~10 characters.
library-compat-loads = Carrega
# Context: Compatibility state: does not start. Room: ~10 characters.
library-compat-nothing = Nada
# Context: Compatibility state: nobody tested the game yet. Room: ~10 characters.
library-compat-untested = Não testado
# Context: Game details, meaning of the Perfect compatibility state. Room: one line.
library-compat-perfect-says = Roda do início ao fim sem nenhum problema.
# Context: Game details, meaning of the Playable compatibility state. Room: one line.
library-compat-playable-says = Pode ser concluído. Pequenos problemas.
# Context: Game details, meaning of the In-game compatibility state. Room: one line.
library-compat-ingame-says = Chega à jogabilidade, com problemas que podem impedir o avanço.
# Context: Game details, meaning of the Intro compatibility state. Room: one line.
library-compat-intro-says = Mostra a introdução ou os menus e para.
# Context: Game details, meaning of the Loads compatibility state. Room: one line.
library-compat-loads-says = Inicia e mostra uma imagem. Não foi verificado além disso.
# Context: Game details, meaning of the Nothing compatibility state. Room: one line.
library-compat-nothing-says = Não inicia.
# Context: Game details, meaning of the Untested compatibility state. Room: one line.
library-compat-untested-says = Ninguém testou ainda.

## Library Filters menu and the active filter chips.

# Context: Library toolbar, the Filters menu button when no filter is on. Room: ~10 characters.
library-filters = Filtros
# Context: Library toolbar, the Filters menu button with filters on. $count is how many. Room: ~14 characters.
library-filters-count = Filtros · { $count }
# Context: Filters menu, heading over the region check boxes. Room: ~16 characters.
library-filters-region = Região
# Context: Filters menu, heading over the compatibility state check boxes. Room: ~16 characters.
library-filters-compatibility = Compatibilidade
# Context: Filters menu check box and active filter chip: games with fan-made ROM hacks. Room: ~20 characters.
library-filter-hacks = Tem ROM hacks
# Context: Filters menu check box and active filter chip: games with cheats. Room: ~20 characters.
library-filter-cheats = Tem trapaças
# Context: Filters menu check box and active filter chip: games with save states. Room: ~20 characters.
library-filter-saves = Tem saves
# Context: Accessible name of an active filter chip, which removes the filter. $filter is the filter's name. Read by screen readers only.
library-filter-remove = Remover filtro { $filter }

## Library views, columns and sorting.

# Context: Library toolbar, accessible name of the three-segment view switch (Table, Grid, List). Read by screen readers only.
library-view = Exibição
# Context: Library toolbar, view switch segment (an icon): accessible name and tooltip, followed by its shortcut in brackets. Room: ~16 characters.
library-view-table = Tabela
# Context: Library toolbar, view switch segment (an icon): accessible name and tooltip, followed by its shortcut in brackets. Room: ~16 characters.
library-view-grid = Grade
# Context: Library toolbar, view switch segment (an icon): accessible name and tooltip, followed by its shortcut in brackets. Room: ~16 characters.
library-view-list = Lista
# Context: Library toolbar, the Sort menu button. $column is a column name below, $arrow ↑ or ↓ for the order. Room: ~24 characters; the toolbar measures the longest column name.
library-sort = Ordem: { $column } { $arrow }
# Context: Library Table column header, Sort menu entry and column picker: the game's system. Room: ~14 characters.
library-column-system = Sistema
# Context: Library Table column header, Sort menu entry and column picker: the game's title. Room: ~14 characters.
library-column-title = Título
# Context: Library Table column header, Sort menu entry and column picker: the name stored in the game's header. Room: ~14 characters.
library-column-header-name = Nome no cabeçalho
# Context: Library Table column header, Sort menu entry and column picker: the file size. Room: ~14 characters.
library-column-size = Tamanho
# Context: Library Table column header, Sort menu entry and column picker: the game's regions. Room: ~14 characters.
library-column-region = Região
# Context: Library Table column header, Sort menu entry and column picker: how well the game runs. Room: ~14 characters.
library-column-compatibility = Compatibilidade
# Context: Library Table column header, Sort menu entry and column picker: when the game was last played. Room: ~14 characters.
library-column-last-played = Última vez
# Context: Library table, a column header's accessible description. $key is the shortcut, Shift+F10. Read by screen readers only.
library-columns-shortcut = Pressione { $key } para escolher as colunas.

## Game details sidebar: hero, tabs, actions and the Details tab. Migrated in UX-B2.

# Context: Library, accessible name of the game details sidebar (or sheet). Read by screen readers only.
library-details = Detalhes do jogo
# Context: Library, the narrow rail's button that opens the game details: accessible name. Read by screen readers only.
library-details-open = Abrir detalhes do jogo
# Context: Game details sidebar, chevron button at the hero's top right that folds the details: accessible name and tooltip. Room: ~24 characters.
library-details-fold = Recolher detalhes do jogo
# Context: Game details as a narrow sheet: button painted at the hero's top left that returns to the list. Room: ~8 characters; the button is 56 pt wide.
library-details-back = Voltar
# Context: Game details, accessible name of the row of tabs. Read by screen readers only.
library-details-sections = Seções dos detalhes do jogo
# Context: Game details tab. The five tabs share one row in the 360 pt sidebar. Room: ~10 characters.
library-tab-details = Detalhes
# Context: Game details tab: the game's music player. The five tabs share one row in the 360 pt sidebar. Room: ~10 characters.
library-tab-soundtrack = Trilha sonora
# Context: Game details tab: save states and save RAM. The five tabs share one row in the 360 pt sidebar. Room: ~10 characters.
library-tab-saves = Saves
# Context: Game details tab: the game's cheat codes. The five tabs share one row in the 360 pt sidebar. Room: ~10 characters.
library-tab-cheats = Trapaças
# Context: Game details, primary button that starts the game. Room: ~16 characters.
library-play = Jogar
# Context: Game details, accessible name of the "…" button beside Play, which opens more actions. Read by screen readers only.
library-more-actions = Mais ações do jogo
# Context: Game details "…" menu and context menu: opens this game's settings. Room: ~24 characters.
library-game-settings = Configurações do jogo
# Context: Game details "…" menu: shows the game file in the system's file manager. Room: ~24 characters.
library-show-in-folder = Mostrar na pasta
# Context: Game details "…" menu and Technical fold: copies the game's CRC32 and SHA-1 hashes. Room: ~16 characters.
library-copy-hashes = Copiar hashes
# Context: Game details, Technical fold: name of the game file. Room: ~12 characters.
library-field-file = Arquivo
# Context: Game details, Technical fold: the cartridge board, such as a mapper name. Room: ~12 characters.
library-field-board = Placa
# Context: Game details of a Mega CD or 32X CD disc: label of the choice of the console it starts on, also a submenu of the "…" menu. Room: ~20 characters.
library-disc-system = Sistema do disco
# Context: Disc system submenu: start the disc on a Mega CD. Mega CD is a system name. Room: ~20 characters.
library-disc-use-mega-cd = Usar Mega CD
# Context: Disc system submenu: start the disc on a 32X CD. 32X CD is a system name. Room: ~20 characters.
library-disc-use-32x-cd = Usar 32X CD
# Context: Game details, Neo Geo games: label before the support chip (the chip's value is data). Room: ~12 characters.
library-neogeo-support = Suporte
# Context: Game details, Neo Geo games: chip for a set that runs only on the home console. AES is a hardware name. Room: ~12 characters.
library-neogeo-aes-only = Só AES
# Context: Game details, Neo Geo games: label before the set picker. Room: ~12 characters.
library-neogeo-version = Versão
# Context: Game details, Neo Geo set picker entry. $version is the set's label, $kind parent or clone, $support the support status (data). Room: ~40 characters.
library-neogeo-version-choice = { $version } ({ $kind ->
        [parent] Principal
       *[clone] Clone
    } · { $support })
# Context: Game details, Details tab: heading of guest diagnostics notes. Room: ~28 characters.
library-developer-notes = Notas para desenvolvedores
# Context: Game details, Details tab: copies a developer note's prompt. Room: ~14 characters.
library-developer-notes-copy = Copiar prompt

## Game details: compatibility card.

# Context: Game details, compatibility card: opens the game's compatibility report. Room: ~16 characters.
library-compat-view-report = Ver relatório
# Context: Game details, compatibility card: opens a form to report a problem with the game. Room: ~20 characters.
library-compat-report = Relatar um problema
# Context: Tooltip on "Report a problem" when the game has no report yet and a diagnostic log exists. Room: two lines.
library-compat-report-new-with-log = Abre o formulário de jogo novo e copia o título sugerido. Anexe o log de diagnóstico da pasta Logs.
# Context: Tooltip on "Report a problem" when the game has no report yet. Room: one line.
library-compat-report-new = Abre o formulário de jogo novo e copia o título sugerido da issue
# Context: Tooltip on "Report a problem" when the game has a report and a diagnostic log exists. Room: two lines.
library-compat-report-existing-with-log = Abre a issue e copia a nota do log de diagnóstico para o seu comentário. Anexe o arquivo da pasta Logs.
# Context: Compatibility card byline: a person checked the game. Room: one line.
library-compat-checked = Verificado por uma pessoa.
# Context: Compatibility card byline. $build is a seven-character build id. Room: one line.
library-compat-checked-build = Verificado por uma pessoa na build { $build }.
# Context: Compatibility card byline. $date is a date such as 5 Mar 2026. Room: one line.
library-compat-checked-date = Verificado por uma pessoa em { $date }.
# Context: Compatibility card byline. $build is a seven-character build id, $date a date such as 5 Mar 2026. Room: one line.
library-compat-checked-build-date = Verificado por uma pessoa na build { $build }, em { $date }.
# Context: Compatibility card byline: only an automatic check ran. Room: one line.
library-compat-automatic = Só verificação automática. Ninguém jogou até o fim ainda.
# Context: Compatibility card byline: only an automatic check ran. $build is a seven-character build id. Room: one line.
library-compat-automatic-build = Só verificação automática, na build { $build }. Ninguém jogou até o fim ainda.
# Context: Compatibility card byline, alone or after the sentences above: the automatic result is from an older build. Room: one line.
library-compat-stale = Resultado automático de uma build mais antiga.
# Context: Compatibility card, the date a person checked the game. $day is the day of the month, $month its number (1 to 12), $year the year. Room: ~12 characters.
library-compat-date = { $day } { $month ->
        [1] jan
        [2] fev
        [3] mar
        [4] abr
        [5] mai
        [6] jun
        [7] jul
        [8] ago
        [9] set
        [10] out
        [11] nov
       *[12] dez
    } { $year }

## Game details: ROM hacks, Saves and Cheats tabs.

# Context: Game details, ROM hacks tab, when the games repository lists none. Room: one line.
library-hacks-none = Nenhum ROM hack listado.
# Context: Game details, ROM hacks tab, under a hack: it patches the player's exact ROM. Room: ~24 characters.
library-hack-matches = Feito para a sua ROM
# Context: Game details, ROM hacks tab, under a hack: it needs a different dump of the game. Room: ~24 characters.
library-hack-other-dump = Exige outro dump
# Context: Game details, ROM hacks tab, under a button that starts the game with overlay packs from the Packs folder. Room: ~40 characters.
library-variant-pack = Da sua pasta de pacotes
# Context: Game details, ROM hacks tab, under the name of an overlay pack that cannot be applied; $error is one technical sentence in English. Room: two or three lines.
library-variant-refused = Não pode ser usado. { $error }
# Context: Game details, ROM hacks tab: a fold with the checksums of the original ROM, each pack and the result. Room: ~24 characters.
library-variant-identity = Checksums
# Context: Game details, ROM hacks tab, checksum list: the ROM before any pack. Room: ~14 characters.
library-variant-base = Original
# Context: Game details, ROM hacks tab, checksum list: pack number $number, in the order they apply. Room: ~14 characters.
library-variant-link = Pacote { $number }
# Context: Game details, ROM hacks tab, checksum list: the ROM after every pack. Room: ~14 characters.
library-variant-result = Resultado
# Context: Game details, ROM hacks tab: a fold listing packs of the Packs folder that have errors, for any game. Room: ~36 characters.
library-packs-refused = Pacotes com erros
# Context: Game details, ROM hacks tab: a button that opens a file dialog to choose an overlay pack for this game. Room: ~24 characters.
library-pack-add = Adicionar pacote…
# Context: Game details, ROM hacks tab: a button that forgets a pack the player added; the pack's files stay. $name is its name. Room: ~30 characters.
library-pack-remove = Remover { $name }
# Context: Game details, ROM hacks tab, under a pack the player added that lists another game or dump, or is another kind of pack. Room: two lines.
library-pack-unused = Este pacote não altera esta versão do jogo.
# Context: Notice when a pack was chosen whose path has characters the settings file cannot hold. Room: one or two lines.
library-pack-bad-path = Não é possível lembrar este pacote. Renomeie a pasta ou o arquivo e adicione de novo.
# Context: Game details, Saves tab, before the host reports the game's saves. Room: one line.
library-saves-checking = Verificando os arquivos de save…
# Context: Game details, Saves tab: the game's battery save. $value is a size or a dash. The three spaces align the value. Room: ~24 characters.
library-saves-ram = RAM de save   { $value }
# Context: Game details, Saves tab, label under a save state picture. $number is the slot, from 1. Room: ~8 characters, under a 52 pt picture.
library-saves-slot = Slot { $number }
# Context: Game details, Cheats tab, when the games repository lists none. Room: one line.
library-cheats-none = Nenhuma trapaça listada.
# Context: Game details, Cheats tab, help: where to turn cheats on. View and Cheats are menu names. Room: one line.
library-cheats-help = Ative trapaças durante o jogo em Exibir, depois Trapaças.

## Game Boy capability badges.

# Context: Library table, list and details badge for a Game Boy cartridge with Super Game Boy enhancements. Room: ~16 characters.
library-badge-sgb-enhanced = SGB Enhanced
# Context: Library row accessible description appended for an SGB Enhanced cartridge. Read by screen readers only.
library-row-sgb-enhanced = Compatível com Super Game Boy.

## Media attached to a game (ADR-0066): cartridges in other slots.

# Context: Game details, Details tab: heading over one menu for each further slot of the console. Room: ~24 characters.
library-attached = Conectado
# Context: Game details, Attached menu: the slot is empty. Room: ~24 characters.
library-attached-nothing = Nada
# Context: Game details, Attached menu, last entry: opens a file dialog. Room: ~24 characters.
library-attached-file = Escolher um arquivo…
# Context: Game details, help under the Attached menus. Room: two lines.
library-attached-help = As mudanças valem na próxima vez que o jogo iniciar.
# Context: Game details, Attached menu: the stored setting of this slot cannot be read. Room: ~24 characters.
library-attached-unknown = Ajuste ilegível
