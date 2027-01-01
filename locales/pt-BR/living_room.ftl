# SPDX-License-Identifier: MPL-2.0
### Brazilian Portuguese (pt-BR) translation of locales/en-US/living_room.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: Living-room home screen, heading of the game shelf. Room: ~20 characters at a large size.
living-room-library = Biblioteca
# Context: Living-room button hint: the controller button that starts the selected game. Room: ~8 characters.
living-room-hint-play = Jogar
# Context: Living-room button hint: the controller button that goes back. Room: ~8 characters.
living-room-hint-back = Voltar

## Controller controls named by position (ADR-0024 §5.4). Screen readers and
## translated text use these, never a vendor's printed label.

# Context: Name of the bottom face button on any controller, read by screen readers and used in hints when the pad type is unknown. Room: ~16 characters.
pad-control-south = Botão de baixo
# Context: Name of the right face button on any controller. Room: ~16 characters.
pad-control-east = Botão da direita
# Context: Name of the left face button on any controller. Room: ~16 characters.
pad-control-west = Botão da esquerda
# Context: Name of the top face button on any controller. Room: ~16 characters.
pad-control-north = Botão de cima
# Context: Name of the left shoulder (bumper) button on a controller. Room: ~16 characters.
pad-control-left-shoulder = Ombro esquerdo
# Context: Name of the right shoulder (bumper) button on a controller. Room: ~16 characters.
pad-control-right-shoulder = Ombro direito
# Context: Name of the left analog trigger on a controller. Room: ~16 characters.
pad-control-left-trigger = Gatilho esquerdo
# Context: Name of the right analog trigger on a controller. Room: ~16 characters.
pad-control-right-trigger = Gatilho direito
# Context: Name of the small left-centre button (Back, Select or View) on a controller. Room: ~16 characters.
pad-control-back = Botão Voltar
# Context: Name of the small right-centre button (Start, Menu or Options) on a controller. Room: ~16 characters.
pad-control-start = Botão Start
# Context: Name of the central system button (Guide or Home) on a controller. Room: ~16 characters.
pad-control-guide = Botão Guia
# Context: Name of the directional pad on a controller. Room: ~16 characters.
pad-control-dpad = Direcional
# Context: Name of the left analog stick on a controller. Room: ~16 characters.
pad-control-left-stick = Analógico esquerdo
# Context: Name of the right analog stick on a controller. Room: ~16 characters.
pad-control-right-stick = Analógico direito

## Living-room screens (UX-D2). Read from a sofa: short words, large type.

# Context: Product name at the top-left of every living-room screen. Keep the brand as is. Room: ~12 characters.
living-room-wordmark = TopEmu
# Context: Living-room top bar, the name of the start screen. Room: ~16 characters.
living-room-home = Início
# Context: Living-room Home when the library has no games. Room: ~120 characters over three lines.
living-room-empty = Nenhum jogo ainda. Pressione Start para abrir o menu e adicionar uma pasta de jogos.
# Context: Living-room Home, the caption under the focused shelf naming the shelf below it. $shelf is a shelf name such as "Mega Drive". Room: ~40 characters.
living-room-next-shelf = A seguir: { $shelf }
# Context: Living-room Home shelf of the games played last, with their latest save states. Room: ~24 characters.
living-room-shelf-continue = Continuar jogando
# Context: Living-room Home shelf of the games added to the library last. Room: ~24 characters.
living-room-shelf-recent = Adicionados recentemente
# Context: Living-room Home shelf of the games the player marked as favourites. Room: ~24 characters.
living-room-shelf-favourites = Favoritos
# Context: Living-room badge under a game's title when the player marked it as a favourite. Room: ~16 characters.
living-room-favourite-badge = Favorito
# Context: Living-room game page status while the game starts. Room: ~16 characters.
living-room-starting = Iniciando…
# Context: Living-room game page status while the game waits for a file that a cloud service downloads; $file is the file's name, never translated. Room: one line.
living-room-downloading = Baixando { $file } da nuvem…

# Context: Living-room button hint: the controller button that opens the selected game's page. Room: ~10 characters.
living-room-hint-open = Abrir
# Context: Living-room button hint: the controller button that activates the selected item. Room: ~10 characters.
living-room-hint-select = Escolher
# Context: Living-room button hint: the shoulder buttons that jump between console shelves. Room: ~10 characters.
living-room-hint-consoles = Consoles
# Context: Living-room button hint: the controller button that opens search. Room: ~10 characters.
living-room-hint-search = Buscar
# Context: Living-room button hint: the controller button that opens the menu. Room: ~10 characters.
living-room-hint-menu = Menu
# Context: Living-room button hint in the picture viewer: the D-pad moves to the previous or next picture. Room: ~10 characters.
living-room-hint-browse = Navegar

# Context: Living-room game page button: start the game from its latest save state. Room: ~14 characters.
living-room-action-continue = Continuar
# Context: Living-room game page button: start the game from the beginning. Room: ~14 characters.
living-room-action-play = Jogar
# Context: Living-room game page button: mark the game as a favourite. Room: ~24 characters.
living-room-action-favourite = Adicionar aos favoritos
# Context: Living-room game page button: unmark the game as a favourite. Room: ~24 characters.
living-room-action-unfavourite = Remover dos favoritos
# Context: Living-room game page button: set up the controllers for this game. Room: ~14 characters.
living-room-action-controllers = Controles
# Context: Living-room game page section of the game's save states. Room: ~16 characters.
living-room-section-states = Estados salvos
# Context: Living-room game page section of the game's music tracks. Room: ~16 characters.
living-room-section-soundtrack = Trilha sonora
# Context: Living-room game page section of the game's box art and screenshots. Room: ~16 characters.
living-room-section-pictures = Imagens
# Context: Living-room game page section of the running game's cheats. Room: ~16 characters.
living-room-section-cheats = Trapaças
# Context: Living-room save state tile. $number is the slot number, 1 to 10. Room: ~10 characters.
living-room-slot = Slot { $number }
# Context: Living-room soundtrack tile of a track with no name. $number counts from 1. Room: ~12 characters.
living-room-track = Faixa { $number }
# Context: Living-room soundtrack tile state of the track playing now. Room: ~10 characters.
living-room-track-playing = Tocando
# Context: Living-room soundtrack tile state of the selected track while paused. Room: ~10 characters.
living-room-track-paused = Pausada
# Context: Living-room cheat tile state: the cheat is on. Room: ~6 characters.
living-room-cheat-on = Ativa
# Context: Living-room cheat tile state: the cheat is off. Room: ~6 characters.
living-room-cheat-off = Inativa
# Context: Living-room picture viewer, which picture of how many. Room: ~12 characters.
living-room-picture-position = { $index } de { $count }

# Context: Living-room list answer that leaves the screen without choosing. Room: ~24 characters.
living-room-back = Voltar
# Context: Living-room first run, title of the language screen. Room: ~30 characters.
living-room-first-run-language-title = Escolha seu idioma
# Context: Living-room first run, the language screen's explanation. Room: ~120 characters.
living-room-first-run-language-message = Você pode mudar isso depois em Configurações.
# Context: Living-room first run, title of the screen that asks for the games folder. Room: ~30 characters.
living-room-first-run-folders-title = Onde estão seus jogos?
# Context: Living-room first run, the folders screen's explanation. Room: ~160 characters.
living-room-first-run-folders-message = Escolha a pasta que guarda os arquivos dos seus jogos. O TopEmu lista todos os jogos que encontrar nela e nunca altera os arquivos.
# Context: Living-room first run answer that opens the folder browser. Room: ~30 characters.
living-room-first-run-choose-folder = Escolher uma pasta
# Context: Living-room first run answer that skips choosing a folder. Room: ~30 characters.
living-room-first-run-skip = Pular por enquanto
# Context: Living-room first run, title of the controllers screen. Room: ~30 characters.
living-room-first-run-pads-title = Seu controle está pronto
# Context: Living-room first run, the controllers screen's explanation. Room: ~160 characters.
living-room-first-run-pads-message = Use-o para navegar pela biblioteca. Você pode mudar os botões depois pelo botão Controles de qualquer jogo.
# Context: Living-room first run answer that ends the first run and shows Home. Room: ~30 characters.
living-room-first-run-done = Começar a jogar
# Context: Living-room title when a game needs a BIOS file that is missing. Room: ~40 characters.
living-room-bios-title = Falta um arquivo de BIOS
# Context: Living-room missing BIOS explanation. $system is a console name; $detail is a sentence that names the BIOS file and its SHA-1 hash. Room: ~240 characters.
living-room-bios-message = O { $system } precisa de um arquivo de BIOS. { $detail } Escolha a pasta onde ele está.
# Context: Living-room missing BIOS answer that opens the folder browser. Room: ~30 characters.
living-room-bios-choose = Escolher a pasta de BIOS
# Context: Living-room title when the player must choose which disc or file to start. Room: ~40 characters.
living-room-media-title = Escolha o que iniciar
# Context: Living-room title when a game could not start. Room: ~40 characters.
living-room-launch-error-title = Não foi possível iniciar o jogo
# Context: Living-room answer that tries to start the game again. Room: ~30 characters.
living-room-retry = Tentar de novo
# Context: Living-room answer that opens the folder browser to pick a different game file. Room: ~30 characters.
living-room-choose-file = Escolher outro arquivo
# Context: Living-room title when Continue started the game but could not load its save state. Room: ~40 characters.
living-room-continue-failed-title = Não foi possível carregar seu save
# Context: Living-room answer that starts the game from the beginning instead. Room: ~30 characters.
living-room-play-from-start = Jogar do início

# Context: Living-room folder browser title when choosing a folder of games. Room: ~30 characters.
living-room-folders-title-library = Escolha uma pasta de jogos
# Context: Living-room folder browser title when choosing the BIOS folder. Room: ~30 characters.
living-room-folders-title-bios = Escolha a pasta de BIOS
# Context: Living-room folder browser title when choosing one game file. Room: ~30 characters.
living-room-folders-title-file = Escolha um arquivo de jogo
# Context: Living-room folder browser, the message at the starting places (home folder, drives). Room: ~80 characters.
living-room-folders-places = Comece por um destes lugares.
# Context: Living-room folder browser when there is no place to start from. Room: ~80 characters.
living-room-folders-none = Nenhuma pasta disponível.
# Context: Living-room folder browser when the folder shown holds nothing to choose. Room: ~80 characters.
living-room-folders-empty = Esta pasta não tem nada para escolher.
# Context: Living-room folder browser row that chooses the folder shown. Room: ~30 characters.
living-room-folders-use = Usar esta pasta
# Context: Living-room folder browser row that shows the parent folder. Room: ~30 characters.
living-room-folders-up = Subir um nível
# Context: Living-room folder browser, what a screen reader adds to a folder row. Room: ~12 characters.
living-room-folders-folder = Pasta
# Context: Living-room folder browser, what a screen reader adds to a file row. Room: ~12 characters.
living-room-folders-file = Arquivo

## The quick menu over a running game (UX-D3, ADR-0024 §6).

# Context: Living-room button hint on Home and a game page while a game runs in the background: Guide returns to it. Room: ~16 characters.
living-room-hint-return = Voltar ao jogo
# Context: Living-room button hint: the D-pad moves between items. Room: ~10 characters.
living-room-hint-move = Mover
# Context: Living-room quick menu button hint: closes the menu and plays on. Room: ~10 characters.
living-room-hint-resume = Continuar
# Context: Living-room save states button hint: the button that saves into the selected slot. Room: ~10 characters.
living-room-hint-save = Salvar
# Context: Living-room save states button hint: the button that loads the selected slot and plays. Room: ~10 characters.
living-room-hint-load = Carregar
# Context: Living-room button hint in the quick menu's display options and in Settings: the buttons that change the selected option or step a setting to its next value. Room: ~10 characters.
living-room-hint-change = Mudar
# Context: Living-room game page button while the game runs in the background: bring it back in front. Room: ~14 characters.
living-room-action-resume = Continuar
# Context: Living-room quick menu action: close the menu and play on. Room: ~24 characters.
living-room-quick-resume = Continuar
# Context: Living-room quick menu action: save the game's state into the selected slot. Room: ~24 characters.
living-room-quick-save-state = Salvar estado
# Context: Living-room quick menu action: load the selected slot's state and play. Room: ~24 characters.
living-room-quick-load-state = Carregar estado
# Context: Living-room quick menu action: open every save slot with its picture. Room: ~24 characters.
living-room-quick-states = Todos os estados salvos
# Context: Living-room quick menu action: step the game back one moment. Room: ~24 characters.
living-room-quick-rewind = Retroceder
# Context: Living-room quick menu action: restart the game, like the console's reset button. Room: ~24 characters.
living-room-quick-reset = Reiniciar
# Context: Living-room quick menu action: shows the switches and knobs on the case of the emulated console. Room: ~24 characters.
living-room-quick-console-panel = Controles do console
# Context: Living-room quick menu action and panel title: which controller each player uses. Room: ~24 characters.
living-room-quick-controllers = Controles
# Context: Living-room quick menu action and panel title: picture options that change while playing. Room: ~24 characters.
living-room-quick-display = Tela
# Context: Living-room quick menu action: open the full settings over the paused game. Room: ~24 characters.
living-room-quick-settings = Configurações
# Context: Living-room quick menu action: leave the game paused in the background and show Home. Room: ~24 characters.
living-room-quick-back-home = Voltar ao Início
# Context: Living-room quick menu action and confirmation answer: end the game. Room: ~24 characters.
living-room-quick-quit = Sair do jogo
# Context: Living-room quick menu subtitle while the game is still pausing; nothing can be chosen yet. Room: ~40 characters.
living-room-quick-pausing = Pausando…
# Context: Living-room quick menu subtitle. $facts is the console, year and region line, possibly empty. Room: ~60 characters.
living-room-quick-paused = Pausado · { $facts }
# Context: Living-room quick menu subtitle when the game has no console, year or region line. Room: ~20 characters.
living-room-quick-paused-plain = Pausado
# Context: Living-room quick menu, label above the running game's name. Room: ~20 characters.
living-room-quick-now-playing = Jogando agora
# Context: Living-room quick menu: a save waits until the game runs again to be written. $number is the slot number. Room: ~60 characters.
living-room-quick-save-queued = O slot { $number } será salvo quando o jogo continuar
# Context: Living-room save state tile: its save waits until the game runs again. Room: ~24 characters.
living-room-quick-save-queued-short = Salva ao continuar
# Context: Living-room save state tile of a slot that holds a state with no known save time. Room: ~16 characters.
living-room-quick-slot-saved = Salvo
# Context: Living-room save state tile of a slot with no state. Room: ~16 characters.
living-room-quick-slot-empty = Vazio
# Context: Living-room Controllers panel when the running game has no player rows to change. Room: ~120 characters.
living-room-quick-controllers-none = Este jogo não tem controles para ajustar aqui. Use Configurações para os controles dele.
# Context: Living-room Controllers panel button: give this player the controller that presses it. Room: ~24 characters.
living-room-quick-use-controller = Usar este controle
# Context: Living-room Controllers panel button: exchange controllers with another player. $player is that player's name, such as "Player 2". Room: ~24 characters.
living-room-quick-swap = Trocar com { $player }
# Context: Living-room Display panel option: scale the picture by whole multiples only. Room: ~30 characters.
living-room-quick-integer-scaling = Escala inteira
# Context: Living-room Display panel option: the picture effect, such as scanlines. Room: ~30 characters.
living-room-quick-shader = Shader
# Context: Living-room Display panel value of an option that is on. Room: ~8 characters.
living-room-quick-value-on = Ligado
# Context: Living-room Display panel value of an option that is off, and the shader preset Off. Room: ~8 characters.
living-room-quick-value-off = Desligado
# Context: Living-room question before ending a game. $title is the game's name. Room: ~40 characters.
living-room-quick-quit-title = Sair de { $title }?
# Context: Living-room question before ending a game, its explanation. Room: ~120 characters.
living-room-quick-quit-message = O progresso desde o último save será perdido.
# Context: Living-room answer that keeps the game running instead of quitting. Room: ~24 characters.
living-room-quick-keep-playing = Continuar jogando

## Home menu (UX-D5): Start on any living-room screen.

# Context: Living-room top bar, the name of the menu the Start button opens. Room: ~16 characters.
living-room-menu = Menu
# Context: Living-room Home menu answer that leaves the living room for the desktop interface. Room: ~30 characters.
living-room-menu-desktop = Mudar para o desktop
# Context: Living-room Home menu answer that brings the game running in the background back. Room: ~30 characters.
living-room-menu-return = Voltar ao jogo
# Context: Living-room Home menu answer that quits the application. Keep the brand as is. Room: ~30 characters.
living-room-menu-quit = Sair do TopEmu
# Context: Living-room Home menu answer that opens the living room's Settings screen. Room: ~30 characters.
living-room-menu-settings = Configurações

## Settings, Controllers and Search (UX-D4): the settings tree, player
## controls and an on-screen keyboard, driven by a pad.

# Context: Living-room button hint: the D-pad steps the focused setting left or right. Room: ~10 characters.
living-room-hint-adjust = Ajustar
# Context: Living-room button hint: the shoulder buttons show the next tab of settings. Room: ~10 characters.
living-room-hint-tabs = Abas
# Context: Living-room button hint: Guide cancels the wait for a button press. Room: ~10 characters.
living-room-hint-cancel = Cancelar
# Context: Living-room button hint: Guide leaves the controller test. Room: ~12 characters.
living-room-hint-stop-test = Parar teste
# Context: Living-room button hint: the shoulder buttons show the next player's buttons. Room: ~10 characters.
living-room-hint-player = Próximo
# Context: Living-room button hint: the shoulder buttons move between player cards. Room: ~10 characters.
living-room-hint-players = Jogadores
# Context: Living-room button hint: the button that types the focused key of the on-screen keyboard. Room: ~10 characters.
living-room-hint-type = Digitar
# Context: Living-room button hint: the button that deletes the last character typed. Room: ~10 characters.
living-room-hint-delete = Apagar
# Context: Living-room button hint: the button that types a space. Room: ~10 characters.
living-room-hint-space = Espaço
# Context: Living-room button hint: the triggers jump to the games of the next or previous letter. Room: ~12 characters.
living-room-hint-letter = Ir para letra

# Context: Living-room Settings screen title. Room: ~20 characters.
living-room-settings-title = Configurações
# Context: Living-room Settings, the value of a setting that is on. Room: ~8 characters.
living-room-settings-on = Ligado
# Context: Living-room Settings, the value of a setting that is off. Room: ~8 characters.
living-room-settings-off = Desligado
# Context: Living-room Settings, a value in percent, such as a volume or an interface scale. Room: ~8 characters.
living-room-settings-percent = { $percent }%
# Context: Living-room Settings, a duration in milliseconds, such as the audio latency. Room: ~10 characters.
living-room-settings-milliseconds = { $milliseconds } ms
# Context: Living-room Settings page: the game folders and pictures. Room: ~20 characters.
living-room-settings-page-library = Biblioteca
# Context: Living-room Settings page: volume and audio output. Room: ~20 characters.
living-room-settings-page-audio = Áudio
# Context: Living-room Settings page: video output. Room: ~20 characters.
living-room-settings-page-video = Vídeo
# Context: Living-room Settings page: interface size, TV margins, motion and language. Room: ~20 characters.
living-room-settings-page-display = Tela
# Context: Living-room Settings, motion value: follow the operating system's reduce-motion setting. Room: ~20 characters.
living-room-settings-motion-os = Seguir o sistema
# Context: Living-room Settings, motion value: all animations. Room: ~20 characters.
living-room-settings-motion-full = Completo
# Context: Living-room Settings, motion value: fewer animations. Room: ~20 characters.
living-room-settings-motion-reduced = Reduzido
# Context: Living-room Settings row that adds a games folder with the controller folder browser. Room: ~30 characters.
living-room-settings-add-folder = Adicionar pasta de jogos
# Context: Living-room Settings help line for adding a games folder. Room: ~90 characters.
living-room-settings-add-folder-help = Escolha uma pasta de jogos com o controle. Os jogos dela entram na biblioteca.
# Context: Living-room Settings row that scans the games folders again. Room: ~30 characters.
living-room-settings-rescan = Escanear as pastas de novo
# Context: Living-room Settings, the value shown while the folders are being scanned. Room: ~16 characters.
living-room-settings-scanning = Escaneando…
# Context: Living-room Settings help line for scanning the folders again. Room: ~90 characters.
living-room-settings-rescan-help = Procura jogos adicionados às suas pastas ou removidos delas.
# Context: Living-room Settings row: download box art and screenshots from the internet. Room: ~30 characters.
living-room-settings-pictures = Baixar imagens
# Context: Living-room Settings help line for downloading pictures. Room: ~90 characters.
living-room-settings-pictures-help = Capas, capturas de tela e fundos dos seus jogos, guardados neste computador.
# Context: Living-room Settings row: look games up in the online games database. Room: ~30 characters.
living-room-settings-online = Detalhes on-line dos jogos
# Context: Living-room Settings help line for the online games database. Room: ~90 characters.
living-room-settings-online-help = Busca on-line os nomes, anos e imagens dos seus jogos.
# Context: Living-room Settings, a folder row's value after the first press: the next press removes it. Room: ~24 characters.
living-room-settings-remove-again = Pressione de novo para remover
# Context: Living-room Settings help line for a games folder row. Room: ~90 characters.
living-room-settings-folder-help = Pressione duas vezes para remover esta pasta da biblioteca. Os arquivos ficam onde estão.
# Context: Living-room Settings row: the volume of everything TopEmu plays. Room: ~30 characters.
living-room-settings-volume = Volume
# Context: Living-room Settings help line for the volume. Room: ~90 characters.
living-room-settings-volume-help = Esquerda e direita abaixam e aumentam o volume.
# Context: Living-room Settings row: silence all sound. Room: ~30 characters.
living-room-settings-mute = Mudo
# Context: Living-room Settings help line for mute. Room: ~90 characters.
living-room-settings-mute-help = Silencia todos os jogos e a interface.
# Context: Living-room Settings row: the speakers or headphones sound plays on. Room: ~30 characters.
living-room-settings-device = Saída de áudio
# Context: Living-room Settings, audio output value: the operating system's default device. Room: ~24 characters.
living-room-settings-device-default = Padrão do sistema
# Context: Living-room Settings help line for the audio output. Room: ~90 characters.
living-room-settings-device-help = Onde o som toca. Muda na hora.
# Context: Living-room Settings row: how far ahead sound is prepared. Room: ~30 characters.
living-room-settings-latency = Latência de áudio
# Context: Living-room Settings, audio latency value: chosen automatically. Room: ~16 characters.
living-room-settings-latency-auto = Automática
# Context: Living-room Settings help line for the audio latency. Room: ~90 characters.
living-room-settings-latency-help = Menor responde mais rápido; aumente se o som estalar.
# Context: Living-room Settings row: wait for the display before showing each frame. Room: ~30 characters.
living-room-settings-vsync = Sincronia vertical
# Context: Living-room Settings help line for vertical sync. Room: ~90 characters.
living-room-settings-vsync-help = Evita que a imagem rasgue. Desligue só se os jogos parecerem lentos para responder.
# Context: Living-room Settings row: how large text and buttons are. Room: ~30 characters.
living-room-settings-scale = Tamanho da interface
# Context: Living-room Settings help line for the interface size. Room: ~90 characters.
living-room-settings-scale-help = Deixa o texto e os botões maiores ou menores nesta tela.
# Context: Living-room Settings row: the empty margin kept around the edges of the TV. Room: ~30 characters.
living-room-settings-safe-area = Margens da TV
# Context: Living-room Settings help line for the TV margins. Room: ~90 characters.
living-room-settings-safe-area-help = Aumente se as bordas da tela forem cortadas na sua TV.
# Context: Living-room Settings row: how much the interface animates. Room: ~30 characters.
living-room-settings-motion = Movimento
# Context: Living-room Settings help line for motion. Room: ~90 characters.
living-room-settings-motion-help = Reduzido mantém a interface parada: sem blocos crescendo nem prateleiras deslizando.
# Context: Living-room Settings row: the language of the interface. Room: ~30 characters.
living-room-settings-language = Idioma
# Context: Living-room Settings help line for the language. Room: ~90 characters.
living-room-settings-language-help = Muda o idioma da interface na hora.
# Context: Living-room Settings row that opens the controllers screen of a console. Room: ~30 characters.
living-room-settings-controllers = Controles e botões
# Context: Living-room Settings help line for the controllers row; $system is a console name. Room: ~90 characters.
living-room-settings-controllers-help = Escolha quem joga com qual controle no { $system } e defina os botões.
# Context: Living-room Settings help line for a setting that cannot change now; $help is the setting's own help. Room: ~90 characters.
living-room-settings-locked = Bloqueado: { $help }
# Context: Living-room Settings, a page with nothing to set. Room: ~90 characters.
living-room-settings-empty = Nada para ajustar aqui.

# Context: Living-room Controllers screen title; $system is a console name. Room: ~40 characters.
living-room-controllers-title = Controles · { $system }
# Context: Living-room Controllers row: give this player the controller of the next button pressed. Room: ~30 characters.
living-room-controllers-assign = Atribuir pressionando
# Context: Living-room Controllers help for assigning by press; $player is "Player 1" and so on. Room: ~90 characters.
living-room-controllers-assign-help = Pressione um botão no controle que { $player } deve usar.
# Context: Living-room Controllers, full-screen prompt while waiting to assign a controller; $player is "Player 1" and so on. Room: ~60 characters.
living-room-controllers-assign-prompt = Pressione qualquer botão no controle de { $player }
# Context: Living-room Controllers row: exchange controllers with another player; $player is "Player 2" and so on. Room: ~30 characters.
living-room-controllers-swap = Trocar com { $player }
# Context: Living-room Controllers help for swapping players; $player is "Player 2" and so on. Room: ~90 characters.
living-room-controllers-swap-help = Este jogador e { $player } trocam de controle.
# Context: Living-room Controllers row: set every button one by one. Room: ~30 characters.
living-room-controllers-guided = Configurar todos os botões
# Context: Living-room Controllers help for setting up all buttons. Room: ~90 characters.
living-room-controllers-guided-help = Pressione cada botão quando pedido. Guia interrompe; botões já definidos continuam definidos.
# Context: Living-room Controllers, under the prompt during "Set up all buttons": which button of how many. Room: ~60 characters.
living-room-controllers-guided-progress = Botão { $step } de { $steps }. Guia interrompe; botões já definidos continuam definidos.
# Context: Living-room Controllers row: light up the buttons each press drives. Room: ~30 characters.
living-room-controllers-test = Testar botões
# Context: Living-room Controllers help for testing buttons. Room: ~90 characters.
living-room-controllers-test-help = Pressione os botões para ver o que fazem. Guia encerra o teste.
# Context: Living-room Controllers row: return a player's buttons to the defaults. Room: ~30 characters.
living-room-controllers-reset = Restaurar padrões
# Context: Living-room Controllers help for the reset; $player is "Player 1" and so on. Room: ~90 characters.
living-room-controllers-reset-help = { $player } volta aos botões padrão.
# Context: Living-room Controllers help for a button row. Room: ~90 characters.
living-room-controllers-binding-help = Selecione e pressione o botão que você quer para ele.
# Context: Living-room Controllers, full-screen prompt while waiting for a button; $action is the console's button, such as "Start"; $player is "Player 1". Room: ~60 characters.
living-room-controllers-press = Pressione o botão para { $action } em { $player }
# Context: Living-room Controllers, under the prompt: how to cancel. Room: ~60 characters.
living-room-controllers-cancel-help = Pressione Guia para cancelar.
# Context: Living-room Controllers, the note after a wait was cancelled. Room: ~60 characters.
living-room-controllers-cancelled = Cancelado. Nada mudou.
# Context: Living-room Controllers, a button row's value while it waits for a press. Room: ~20 characters.
living-room-controllers-waiting = Aguardando…
# Context: Living-room Controllers, conflict answer: the other button takes this one's old control. Room: ~30 characters.
living-room-controllers-conflict-swap = Trocar os dois botões
# Context: Living-room Controllers, conflict answer: one control presses both buttons. Room: ~30 characters.
living-room-controllers-conflict-keep = Manter os dois
# Context: Living-room Controllers when the console has no player ports. Room: ~90 characters.
living-room-controllers-empty = Este console não tem controles para ajustar.

# Context: Living-room Search screen title. Room: ~20 characters.
living-room-search-title = Buscar
# Context: Living-room Search, the query box before anything is typed. Room: ~30 characters.
living-room-search-placeholder = Digite o nome de um jogo
# Context: Living-room Search, on-screen keyboard key that types a space. Room: ~10 characters.
living-room-search-space = Espaço
# Context: Living-room Search, on-screen keyboard key that deletes the last character. Room: ~8 characters.
living-room-search-delete = Apagar
# Context: Living-room Search, on-screen keyboard key that empties the query. Room: ~8 characters.
living-room-search-clear = Limpar
# Context: Living-room Search, on-screen keyboard key that moves to the results. Room: ~8 characters.
living-room-search-done = Pronto
# Context: Living-room Search, how many games match. Room: ~24 characters.
living-room-search-count =
    { $count ->
        [0] Nenhum jogo
        [one] { $count } jogo
       *[other] { $count } jogos
    }
# Context: Living-room Search, what a screen reader adds to each key: the query so far and how many games match. Room: ~90 characters.
living-room-search-key-help = Busca: { $query }. { $count }.
# Context: Living-room Search when no game matches. Room: ~90 characters.
living-room-search-empty = Nenhum nome de jogo contém o que você digitou. Apague uma letra ou tente outra palavra.

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Living-room quick menu action, Atari 5200 only: shows the on-screen keypad. Room: ~24 characters.
living-room-quick-keypad = Teclado numérico
