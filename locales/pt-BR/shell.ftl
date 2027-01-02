# SPDX-License-Identifier: MPL-2.0
### Brazilian Portuguese (pt-BR) translation of locales/en-US/shell.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# The product name. A term: never translated, referenced as { -product-name }.
-product-name = TopEmu

## Game menu (UX-A2): opening, the session, states and Quit.

# Context: Menu bar title of the Game menu. Room: ~10 characters.
shell-menu-game = Jogo
# Context: Game menu item that opens the game file picker. The toolbar button says the same without the ellipsis. Room: ~24 characters.
shell-menu-open-game = Abrir jogo…
# Context: Game menu submenu that lists the consoles that start on their BIOS alone, without a game. Also heads the library systems list's context menu. Room: ~32 characters.
shell-menu-start-console = Iniciar console sem jogo
# Context: Item of Start console without a game: a Mega LD (LaserActive) set to the USA, with an empty tray. Room: ~24 characters.
shell-menu-console-mega-ld-usa = Mega LD (EUA)
# Context: Item of Start console without a game: a Mega LD (LaserActive) set to Japan, with an empty tray. Room: ~24 characters.
shell-menu-console-mega-ld-japan = Mega LD (Japão)
# Context: Item of Start console without a game: a Neo Geo CD with no disc. Room: ~24 characters.
shell-menu-console-neo-geo-cd = Neo Geo CD
# Context: Game menu submenu, shown only with a disc drive: the tray and the discs. Room: ~16 characters.
shell-menu-disc = Disco
# Context: Game menu item that steps the game back, as the toolbar's Rewind button does. Same text as that button. Room: ~16 characters.
shell-menu-rewind = Retroceder
# Context: Game menu item that turns fast-forward on or off. Same text as the toolbar button. Room: ~16 characters.
shell-menu-fast-forward = Avanço rápido
# Context: Game menu item that saves the state to the selected slot. Same text as the toolbar button. Room: ~16 characters.
shell-menu-save-state = Salvar estado
# Context: Game menu item that loads the state of the selected slot. Same text as the toolbar button. Room: ~16 characters.
shell-menu-load-state = Carregar estado
# Context: Accessible description of Save state and Load state: the slot they act on. Read by screen readers only.
shell-menu-state-slot = Slot { $slot }
# Context: Game menu item that opens the state slots dialog. Room: ~24 characters.
shell-menu-state-slots = Slots de estado…
# Context: Title of the dialog that lists the state slots, with their pictures. Room: ~24 characters.
shell-slots-title = Slots de estado
# Context: Game menu item that saves a screenshot. Same text as the toolbar button. Room: ~16 characters.
shell-menu-screenshot = Captura de tela
# Context: Game menu item that quits the application. Room: ~24 characters.
shell-menu-quit = Sair

## Settings menu. Migrated in UX-B1.

# Context: Settings menu item that opens the global Settings window. Room: ~24 characters.
shell-menu-open-settings = Abrir configurações…
# Context: Settings menu item that opens Settings on the Controls page. Same name as the page. Room: ~24 characters.
shell-menu-controls = Controles

## View menu (UX-A2).

# Context: View menu item that hides every part of the interface but the game, for screen capture (OBS and the like). Escape brings it back. Room: ~32 characters.
shell-menu-hide-interface = Ocultar interface (captura)
# Context: View menu item and command palette entry that switches to the living room, the full-screen interface for a TV and a controller (UX-D5). Room: ~24 characters.
shell-menu-living-room = Sala de estar

## Tools menu (UX-A2).

# Context: Tools menu item that looks up fan-made ROM hacks of the running game. Never the emulator's Accuracy workarounds. Room: ~24 characters.
shell-menu-rom-hacks = ROM hacks…
# Context: Tools menu item and item of a library game's context menu. Asks for an IPS, BPS, UPS or xdelta file and starts the game with it applied. Room: ~28 characters.
shell-menu-apply-patch-file = Aplicar arquivo de patch…
# Context: Tools menu item, shown while a patched game runs. Asks where to write a copy of the patched ROM. Room: ~28 characters.
shell-menu-export-patched-rom = Exportar ROM com patch…
# Context: Tools menu item. Starts recording the player's input, with the present state of the game, to a movie file. Room: ~28 characters.
shell-menu-record-movie = Gravar filme daqui
# Context: Tooltip of the menu item shell-menu-record-movie. "Saved state" is the same thing as a save state slot. Room: two lines.
shell-menu-record-movie-help = O arquivo do filme contém um estado salvo do jogo. Uma gravação desde o início não contém.
# Context: Tools menu item. Starts the running game again and records the player's input from that power-on to a movie file. Room: ~28 characters.
shell-menu-record-movie-start = Gravar filme desde o início
# Context: Tooltip of the menu item shell-menu-record-movie-start. "From here" is the other command, shell-menu-record-movie. Room: two lines.
shell-menu-record-movie-start-help = O arquivo do filme não contém nenhum estado salvo do jogo. Uma gravação daqui contém.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list: this machine has no recording. Room: two lines.
shell-movie-no-system = Ainda não é possível gravar filmes deste jogo.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list. $part is the name of an accessory or a chip, such as "XBAND" or "Super Game Boy", and is not translated. Room: two lines.
shell-movie-no-part = Ainda não é possível gravar filmes com { $part }.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list. "Accurate" is the execution profile (execution-exact). Room: two lines.
shell-movie-no-lighter = Filmes exigem o perfil Preciso. Selecione Preciso nas configurações do jogo e abra o jogo novamente.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list: the game uses a modem. Room: two lines.
shell-movie-no-line = Um filme não guarda o que chega pela linha do modem.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list: several consoles run together over a link cable. Room: two lines.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list: cheats are on. Room: two lines.
shell-movie-no-cheats = As trapaças alteraram este jogo. Grave desde o início.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list: the user changed the game's memory in the debugger, or used a cheat that is off now. Room: two lines.
shell-movie-no-modified = O depurador ou uma trapaça alterou este jogo. Grave desde o início.
# Context: Tooltip of a disabled menu item that records a movie, also after its name in the command list, for "Record movie from power-on": the game runs from a patch or another source that is not a file alone. Room: two lines.
shell-movie-no-restart = Não é possível iniciar este jogo de novo a partir do arquivo. Grave daqui.
# Context: Tools menu item while a movie records. Ends the recording and writes the file. Room: ~28 characters.
shell-menu-stop-movie = Parar e salvar filme
# Context: Tools menu item while a movie plays. Ends the playback; the game goes on live. Room: ~28 characters.
shell-menu-stop-playback = Parar reprodução do filme
# Context: Tools menu item. Asks for a movie file and plays it on the running game. Room: ~28 characters.
shell-menu-play-movie = Reproduzir filme…

## Input roll

# Context: Tools menu and title of the movie input editor.
shell-roll-title = Entradas
# Context: Short label in the movie input editor.
shell-roll-current = Turno atual { $turn }
# Context: The edit invalidated the displayed machine state.
shell-roll-stale = Vá a um turno para atualizar a prévia
# Context: Movie end turn and number of timeline edits.
shell-roll-counts = Fim { $end } · Regravações { $count }
# Context: Writes the entire edited movie and ends the paused preview.
shell-roll-finish = Salvar filme e fechar
# Context: Short label in the movie input editor.
shell-roll-turn = Turno
# Context: Short label in the movie input editor.
shell-roll-show = Ver linha
# Context: Short label in the movie input editor.
shell-roll-seek = Ir ao turno
# Context: Short label in the movie input editor.
shell-roll-markers = Marcadores
# Context: Short label in the movie input editor.
shell-roll-hold = Manter pressionados
# Context: Short label in the movie input editor.
shell-roll-insert = Inserir linhas
# Context: Short label in the movie input editor.
shell-roll-delete = Excluir linhas
# Context: Short label in the movie input editor.
shell-roll-marker = Marcador
# Context: Short label in the movie input editor.
shell-roll-set = Marcar
# Context: Short label in the movie input editor.
shell-roll-remove = Remover marcador
# Context: The input roll is waiting for a movie command to finish.
shell-roll-busy = Atualizando filme…
# Context: Help above the editable grid. Keep the two symbols.
shell-roll-hint = Escolha um turno. Clique ou arraste um botão para alterá-lo. → Turno atual   ◆ Quadro-chave
# Context: Column counting records other than gamepad samples.
shell-roll-others = Outros eventos
# Context: Heading above one group of gamepad buttons. Both numbers start at one.
shell-roll-pad = Posto { $seat } · Porta { $port }
# Context: Short label in the movie input editor.
shell-roll-end = Fim
# Context: Short label in the movie input editor.
shell-roll-apply = Aplicar amostra
# Context: Short label in the movie input editor.
shell-roll-mouse = Mouse
# Context: Short label in the movie input editor.
shell-roll-gun = Pistola
# Context: Short label in the movie input editor.
shell-roll-paddle = Controle giratório
# Context: Short label in the movie input editor.
shell-roll-device = Controle
# Context: Short label in the movie input editor.
shell-roll-keyboard = Teclado
# Context: Short label in the movie input editor.
shell-roll-buttons = Botões
# Context: Short label in the movie input editor.
shell-roll-offscreen = Fora da tela
# Context: Short label in the movie input editor.
shell-roll-fire = Disparo
# Context: Short label in the movie input editor.
shell-roll-held = Pressionada
# Context: Short label in the movie input editor.
shell-roll-reset = Reiniciar
# Context: Short label in the movie input editor.
shell-roll-seat = Posto { $seat }
# Context: Short label in the movie input editor.
shell-roll-field = Campo
# Context: Help in the read-only field view of linked machines.
shell-roll-live = Entradas por campo, da mais recente à mais antiga. Execute ou avance as máquinas para ver as entradas.

## Status line chips (UX-A2).

# Context: Status line chip shown when one emulator approximation (HACK-00xx) was used. Not fan ROM hacks. Room: ~24 characters.
shell-chip-accuracy-workaround = Ajuste de precisão
# Context: Compact status line label for one emulator approximation when the bar is narrow. Room: ~14 characters.
shell-chip-accuracy-workaround-short = Ajuste
# Context: Status line chip shown when several emulator approximations (HACK-00xx) were used. Not fan ROM hacks. Room: ~24 characters.
shell-chip-accuracy-workarounds = Ajustes de precisão
# Context: Compact status line label for several emulator approximations when the bar is narrow. Room: ~14 characters.
shell-chip-accuracy-workarounds-short = Ajustes

## Quiet play (UX-A3).

# Context: Status line chip of the Player view with no game running, in place of "Ready": how many games the library lists. Room: ~16 characters.
shell-chip-game-count = { $count ->
        [0] Nenhum jogo
        [one] { $count } jogo
       *[other] { $count } jogos
    }
# Context: Notice over the paused game after the player asked to save the state while no completed picture exists (just after loading a state). The save is written by itself as soon as the game runs again. Room: ~60 characters.
shell-notice-save-queued = O slot { $slot } será salvo quando o jogo continuar.
# Context: Short-lived notice after the player locked time in the compare view. Room: one or two lines.
shell-notice-lock-on = Tempo travado. Os dois jogos correm, pausam, retrocedem e salvam juntos.
# Context: Short-lived notice after time was unlocked in the compare view. Room: one line.
shell-notice-lock-off = Tempo destravado. Cada jogo corre por conta própria.
# Context: Short-lived notice; $slot is the slot's number. Room: one line.
shell-notice-both-saved = As duas telas: slot { $slot } salvo
# Context: Short-lived notice; $slot is the slot's number. Room: one line.
shell-notice-both-loaded = As duas telas: slot { $slot } carregado
# Context: Notice when Apply patch file failed; $error is one sentence saying why, sometimes technical and in English. Room: one or two lines.
shell-notice-patch-failed = O patch não foi aplicado. { $error }
# Context: The reason in shell-notice-patch-failed when the game is a disc, a PC-FX program or a Neo Geo set. Room: one or two lines.
shell-notice-patch-not-one-rom = Isso funciona com jogos de um único arquivo ROM, não com discos nem conjuntos de Neo Geo.
# Context: The reason in shell-notice-patch-failed when the patched ROM equals the original. "It" is the patch. Room: one line.
shell-notice-patch-no-change = Ele não muda este jogo.
# Context: Notice after a game started with a patch that holds no checksum, such as IPS. Room: two lines.
shell-notice-patch-unchecked = Este patch não sabe se esta é a ROM certa. Se o jogo falhar, tente outra versão dele.
# Context: Short-lived notice after Export patched ROM wrote the file; $file is its name. Room: one line.
shell-notice-patched-rom-exported = { $file } exportado
# Context: Notice when the file chosen for Export patched ROM is the unpatched game itself, which is never overwritten. Room: one or two lines.
shell-notice-patched-rom-original = Escolha outro arquivo. Este é o jogo original.
# Context: Notice when Export patched ROM ended without a result. Room: one or two lines.
shell-notice-patched-rom-stopped = A ROM com patch não foi gravada. A exportação parou.
# Context: Notice after a movie recording ended; $file is the file name. Room: one or two lines.
shell-notice-movie-saved = Filme salvo: { $file }
# Context: Error when a movie recording could not be written; $error is the reason. Room: one or two lines.
shell-notice-movie-not-saved = O filme não foi salvo: { $error }
# Context: Error when the game refuses to record or play a movie, or refuses a command during one; $reason is an English phrase. Room: one or two lines.
shell-notice-movie-refused = Filme: { $reason }
# Context: Title of the dialog when a movie stops before its end. Room: ~40 characters.
shell-notice-movie-stopped = O filme parou
# Context: Notice at the end of a movie that matched everywhere. Room: one line.
shell-notice-movie-reproduced = O filme terminou. O jogo o reproduziu.
# Context: Notice at the end of a movie; $turn is the field of the first difference. Room: one line.
shell-notice-movie-ended-diverged = O filme terminou. A primeira diferença foi no campo { $turn }.
# Context: Notice at the end of a movie that could not be confirmed. Room: one line.
shell-notice-movie-ended-unchecked = O filme terminou. O resultado não foi confirmado.
# Context: Follows the notice at the end of a movie. The game runs without the save file. Room: two lines.
shell-notice-movie-go-on = Retome para continuar jogando. Seu arquivo de save só volta a ser usado quando você iniciar o jogo de novo.
# Context: Dialog line when the game went another way than the movie, seen at field $turn. Room: one line.
shell-notice-movie-diverged = No campo { $turn } o jogo não está onde o filme estava.
# Context: Dialog line; $turn is the last field where game and movie agreed. Room: one line.
shell-notice-movie-last-match = A última coincidência foi no campo { $turn }.
# Context: Dialog line when game and movie never agreed. Room: one line.
shell-notice-movie-never-matched = Eles nunca coincidiram.
# Context: Dialog line after the one that says when game and movie last matched. $profile is the name of an execution profile, such as execution-exact. Room: one line.
shell-notice-movie-profile = O filme foi gravado no perfil { $profile }.
# Context: Last dialog line: what resuming does. Room: one line.
shell-notice-movie-diverged-go-on = Retome para ver o resto sem comparar.
# Context: Dialog line when the game refused an input of the movie at field $turn; $error is technical. Room: two lines.
shell-notice-movie-event-refused = O jogo recusou uma entrada do filme no campo { $turn }: { $error }
# Context: Reason why a movie cannot play on the running game. Room: one line.
shell-notice-movie-not-here = este jogo não reproduz filmes
# Context: Reason why a movie does not play on the running Magnavox Odyssey game: another game card was in the console. Room: one line.
shell-notice-movie-other-card = o filme foi gravado com outro cartão
# Context: Reason why a file does not open as a movie; $error is technical. Room: one line.
shell-notice-movie-unreadable = o arquivo não é um filme legível ({ $error })
# Context: Notice after something failed while time was locked; $error is the technical reason in English. Room: one or two lines.
shell-notice-both-failed = As duas telas: não funcionou. { $error }
# Context: Title of a dialog: locking or unlocking time was not possible. Room: one line.
shell-notice-lock-refused-title = A trava do tempo não foi alterada
# Context: Dialog text: why time cannot be locked. Hardcore is the achievements mode without save states. Room: one or two lines.
shell-notice-lock-hardcore = Desligue o Hardcore primeiro. Dois jogos na mesma linha do tempo não contam para conquistas.
# Context: Dialog text: why time cannot be locked; $title is a game's name. Room: one or two lines.
shell-notice-lock-media = “{ $title }” usa uma mídia ou um núcleo que este modo não consegue reiniciar.
# Context: Dialog text: why time cannot be locked or unlocked now; $title is a game's name. Room: one or two lines.
shell-notice-lock-no-state = Não foi possível guardar o ponto em “{ $title }”. Deixe o jogo correr um instante e tente de novo.
# Context: Short-lived notice when an Atari 5200 game starts on the built-in open BIOS because the original one is not available. Room: one or two lines.
shell-notice-a5200-open-bios = A BIOS original está indisponível. Usando a BIOS aberta integrada do Atari 5200.
# Context: Short-lived notice when the player opens an archive that holds several games and the first one starts; $title is that game's name. Room: two lines.
shell-notice-archive-first = “{ $title }” foi iniciado, o primeiro de vários jogos deste arquivo. Adicione a pasta à biblioteca para escolher outro.

## Quick menu and background session (UX-A4).

# Context: Game menu item that keeps the running game alive and paused and shows the library in front of it. Also the quick menu's last item. Room: ~24 characters.
shell-menu-back-to-library = Voltar à biblioteca
# Context: Game menu item, in place of Back to library while a game waits behind the library: brings it back in front. Room: ~24 characters.
shell-menu-return-to-game = Voltar ao jogo
# Context: Title of the quick menu that Escape or the controller's Guide button opens over the paused game. Room: ~24 characters.
shell-quick-menu-title = Menu rápido
# Context: Quick menu item that closes the menu and lets the game run again. Room: ~24 characters.
shell-quick-menu-resume = Continuar
# Context: Quick menu item that restarts the game, as the console's reset button does. Room: ~24 characters.
shell-quick-menu-reset = Reiniciar
# Context: Quick menu item that opens the Settings window over the game. Room: ~24 characters.
shell-quick-menu-settings = Configurações
# Context: Line in the quick menu while the game finishes its picture and pauses, before the items appear (a fraction of a second). Room: ~32 characters.
shell-quick-menu-pausing = Pausando o jogo…
# Context: Line in the quick menu after Save state was chosen when no completed picture existed: the save is written as soon as the game runs again. Room: ~40 characters.
shell-quick-menu-save-queued = Salvando quando o jogo continuar
# Context: Controller hint at the foot of the quick menu, after the D-pad's name or glyph: moving between items. Room: ~10 characters.
shell-quick-menu-hint-move = Mover
# Context: Controller hint at the foot of the quick menu, after the South button's glyph: choosing the selected item. Room: ~10 characters.
shell-quick-menu-hint-select = Escolher
# Context: Controller hint at the foot of the quick menu, after the East button's glyph: closing the menu and playing on. Room: ~10 characters.
shell-quick-menu-hint-resume = Continuar
# Context: What a screen reader says for one controller hint of the quick menu; $control is the control named by its position ("South button"), $action one of the hint words above. Read by screen readers only.
shell-quick-menu-hint = { $control }: { $action }
# Context: Label at the start of the strip on top of the library while a game waits behind it, before the game's title. Room: ~16 characters.
shell-now-playing = Jogando agora
# Context: Button of the Now playing strip that brings the waiting game back in front. Room: ~12 characters.
shell-now-playing-resume = Continuar
# Context: Button of the Now playing strip that ends the waiting game, as Game > Stop does. Room: ~12 characters.
shell-now-playing-stop = Parar
# Context: What a screen reader says for the Now playing strip; $title is the waiting game's title. Read by screen readers only.
shell-now-playing-region = Jogando agora: { $title }

## Help menu. Migrated in UX-B1.

# Context: Help menu item that opens the About dialog. Room: ~24 characters.
shell-menu-about = Sobre o { -product-name }

## Audio output notices (UX-A9).

# Context: Notice when the chosen audio output device cannot be opened; $device is its name; $error is the system's reason. Room: one line.
shell-audio-device-fallback = { $device } não está disponível ({ $error }). O som toca no dispositivo padrão do sistema.
# Context: Notice when the chosen audio output device is unplugged while playing; $device is its name. Room: one line.
shell-audio-device-unplugged = { $device } foi desconectado. O som passou para o dispositivo padrão do sistema.
# Context: Notice when the chosen audio driver does not start; $driver is its name; $error is SDL's reason. Room: one line.
shell-audio-driver-failed = O driver de áudio { $driver } não iniciou ({ $error }). O driver automático está em uso.
# Context: Notice when an audio output change is made while the Music editor owns the output. Room: one line.
shell-audio-change-after-music = A saída de áudio muda quando você fechar Música.
# Context: Notice when the audio output cannot be reopened after a change; $error is the system's reason. Room: one line.
shell-audio-reopen-failed = Não foi possível reabrir a saída de áudio: { $error }

## Command palette (UX-A6).

# Context: Title of the command palette, the searchable list of commands that Ctrl+K (⌘K on macOS) opens over the window. Room: ~24 characters.
shell-palette-title = Paleta de comandos
# Context: Accessible name of the command palette's search box. Read by screen readers only.
shell-palette-search = Buscar comandos
# Context: Placeholder text in the empty search box of the command palette. Room: ~40 characters.
shell-palette-search-hint = Digite para filtrar os comandos
# Context: Line in the command palette when no command matches the search text. Room: ~32 characters.
shell-palette-empty = Nenhum comando encontrado
# Context: Keyboard hint at the foot of the command palette. Room: one line.
shell-palette-hint = Cima e Baixo movem, Enter executa, Esc fecha
# Context: Section name at the right of a command palette row, and searched with it: the Game menu's commands. Same as the menu title. Room: ~10 characters.
shell-palette-section-game = Jogo
# Context: Section name at the right of a command palette row: the Settings menu's commands. Same as the menu title. Room: ~10 characters.
shell-palette-section-settings = Configurações
# Context: Section name at the right of a command palette row: the View menu's commands. Same as the menu title. Room: ~10 characters.
shell-palette-section-view = Exibir
# Context: Section name at the right of a command palette row: the Tools menu's commands. Same as the menu title. Room: ~10 characters.
shell-palette-section-tools = Ferramentas
# Context: Section name at the right of a command palette row: the Debug menu's commands (Developer view only). Same as the menu title. Room: ~10 characters.
shell-palette-section-debug = Depurar
# Context: Section name at the right of a command palette row: the Help menu's commands. Same as the menu title. Room: ~10 characters.
shell-palette-section-help = Ajuda
# Context: Command palette row that chooses a cassette recording for the Atari 2600 Supercharger. Same as the Game menu item. Room: ~32 characters.
shell-palette-open-tape = Abrir fita…
# Context: Command palette row that opens the Neo Geo memory card and cabinet manager. Same as the Game menu item. Room: ~32 characters.
shell-palette-neo-geo-manager = Memory card e gabinete…
# Context: Command palette row that opens the RetroAchievements drawer. Same as the Game menu item. Room: ~32 characters.
shell-palette-achievements = Conquistas
# Context: Command palette row that ends the running game, as Game > Stop does. Room: ~32 characters.
shell-palette-stop = Parar
# Context: Command palette row that opens Settings on the BIOS page. Same as the Settings menu item. Room: ~32 characters.
shell-palette-bios = BIOS…
# Context: Command palette row that opens the settings of the running or selected game. Same as the Settings menu item. Room: ~32 characters.
shell-palette-game-settings = Configurações do jogo…
# Context: Command palette row that scans the library folders again. Same as the View menu item. Room: ~32 characters.
shell-palette-refresh-library = Atualizar biblioteca
# Context: Command palette row that shows or hides the toolbar, as the View menu's Toolbar check box does. Room: ~32 characters.
shell-palette-toolbar = Mostrar ou ocultar a barra de ferramentas
# Context: Command palette row that shows or hides the cheats panel, as the View menu's Cheats check box does. Room: ~32 characters.
shell-palette-cheats = Mostrar ou ocultar trapaças
# Context: Command palette row, Developer view only, that shows or hides the performance panel, as the View menu's Performance check box does. Room: ~40 characters.
shell-palette-performance-panel = Mostrar ou ocultar o painel de desempenho
# Context: Command palette row that enters or leaves fullscreen. Same as the View menu item. Room: ~32 characters.
shell-palette-fullscreen = Tela cheia
# Context: Command palette row that turns integer scaling of the picture on or off. Same as the View menu item. Room: ~32 characters.
shell-palette-integer-scaling = Escala inteira
# Context: View menu item and command palette row: opens the window for the player's own image over the picture of the game, like the plastic sheets once put on a television. Room: ~32 characters.
shell-menu-screen-overlay = Película de tela…
# Context: Command palette row, shown only while the shader is off after a failure, that tries the chosen shader again. Room: ~32 characters.
shell-palette-retry-shader = Reativar o shader
# Context: Command palette row, Developer view only, that opens the Music editor. Same as the Tools menu item. Room: ~32 characters.
shell-palette-music = Música
# Context: Command palette row, Developer view only, that chooses a second game to run beside the current one. Same as the Tools menu item. Room: ~40 characters.
shell-palette-compare = Comparar com outro jogo…
# Context: Command palette row, shown while two games are compared, that ends the comparison. Same as the Tools menu item. Room: ~32 characters.
shell-palette-leave-compare = Sair da comparação
# Context: Command palette row, Developer view only, that records 120 seconds of performance data. Same as the Debug menu item. Room: ~40 characters.
shell-palette-record-performance = Gravar desempenho (120 s)
# Context: Command palette row, Developer view only, shown while a performance recording runs: it stops the recording. Room: ~40 characters.
shell-palette-stop-recording = Parar gravação de desempenho
# Context: Command palette row, Developer view only, that opens the debugger workspace beside the game. Same as the Debug menu item. Room: ~32 characters.
shell-palette-open-debugger = Abrir depurador
# Context: Command palette row, Developer view only, shown while the debugger workspace is open: it closes it. Room: ~32 characters.
shell-palette-close-debugger = Fechar depurador
# Context: Command palette row, Developer view only, that opens the debugger with one layout preset; $preset is the preset's name (Debug, Graphics or Audio, below). Room: ~40 characters.
shell-palette-debugger-preset = Layout do depurador: { $preset }
# Context: Command palette row, Developer view only, that opens a memory window. Same as the Debug menu item. Room: ~32 characters.
shell-palette-memory = Memória
# Context: Command palette row, Developer view only, that opens the event viewer. Same as the Debug menu item. Room: ~32 characters.
shell-palette-event-viewer = Visualizador de eventos
# Context: Command palette row, Developer view only, shown while the event viewer is open: it closes it. Room: ~32 characters.
shell-palette-close-event-viewer = Fechar visualizador de eventos
# Context: Command palette row, Developer view only, that turns integrity mode on (no debugger, no state edits). Same as the Debug menu item. Room: ~32 characters.
shell-palette-integrity-on = Ativar modo de integridade
# Context: Command palette row, Developer view only, shown while integrity mode is on: it turns it off. Room: ~32 characters.
shell-palette-integrity-off = Desativar modo de integridade
# Context: Command palette row in the Player view that switches to the Developer view, as Help > Developer tools does. Room: ~32 characters.
shell-palette-developer-tools-on = Mostrar ferramentas de desenvolvedor
# Context: Command palette row in the Developer view that switches back to the Player view, as Help > Developer tools does. Room: ~32 characters.
shell-palette-developer-tools-off = Ocultar ferramentas de desenvolvedor

## Debugger layout presets (UX-A6).

# Context: Label before the three layout preset buttons at the top of the debugger workspace, and the accessible name of the group. Room: ~12 characters.
shell-debugger-layout = Layout
# Context: Debugger button that steps a Jaguar GPU branch and its delay slot.
shell-debugger-step-delay-slot = Executar o desvio e seu slot de atraso
# Context: Debugger layout preset button: the CPU workspace (registers, memory, listing, breakpoints). Also the $preset of "Debugger layout: { $preset }". Room: ~10 characters.
shell-debugger-preset-debug = Depurar
# Context: Debugger layout preset button: the graphics viewers (raster, sprite chip, video hardware). Also the $preset of "Debugger layout: { $preset }". Room: ~10 characters.
shell-debugger-preset-graphics = Gráficos
# Context: Debugger layout preset button: the sound chip viewers. Also the $preset of "Debugger layout: { $preset }". Room: ~10 characters.
shell-debugger-preset-audio = Áudio
# Context: Tooltip of the Debug layout preset button, also read by screen readers. Room: one line.
shell-debugger-preset-debug-description = Registradores, memória, a listagem e os breakpoints, seguindo o contador de programa
# Context: Tooltip of the Graphics layout preset button, also read by screen readers. Room: one line.
shell-debugger-preset-graphics-description = O visualizador do chip de vídeo deste sistema: raster, sprites ou tiles
# Context: Tooltip of the Audio layout preset button, also read by screen readers. Room: one line.
shell-debugger-preset-audio-description = O visualizador do chip de som deste sistema

## Menu bar titles and the remaining menu items (UX-B1).

# Context: Menu bar title of the Settings menu. Room: ~10 characters.
shell-menu-settings = Configurações
# Context: Menu bar title of the View menu. Room: ~10 characters.
shell-menu-view = Exibir
# Context: Menu bar title of the Tools menu. Room: ~10 characters.
shell-menu-tools = Ferramentas
# Context: Menu bar title of the Debug menu, Developer view only. Room: ~10 characters.
shell-menu-debug = Depurar
# Context: Menu bar title of the Help menu. Room: ~10 characters.
shell-menu-help = Ajuda
# Context: Menu bar title of the Console menu, shown while an Atari 2600 or 7800 runs: its console switches. Room: ~10 characters.
shell-menu-console = Console
# Context: Game menu item and toolbar button that pauses the running game. Same text in both. Room: ~12 characters.
shell-menu-pause = Pausar
# Context: Game menu item and toolbar button that lets the paused game run again. Same text in both. Room: ~12 characters.
shell-menu-resume = Continuar
# Context: Game menu item and toolbar button, in place of Reset while an Atari 2600 or 7800 runs: turns the console off and on. Also the first button of the console switches bar. Room: ~12 characters.
shell-menu-power = Ligar/desligar
# Context: Game menu submenu, shown for a 32X cartridge or a game paired with a Mega CD disc: the disc that plays with it. Room: ~24 characters.
shell-menu-mega-cd-pairing = Pareamento do Mega CD
# Context: Game menu submenu for a cartridge that can play with a companion disc. Room: ~24 characters.
shell-menu-companion-disc = Disco complementar
# Context: Game menu item, Mega CD and PC Engine: reads the console's backup RAM from a file. Room: ~24 characters.
shell-menu-import-backup-ram = Importar RAM de backup…
# Context: Game menu item, Mega CD and PC Engine: writes the console's backup RAM to a file. Room: ~24 characters.
shell-menu-export-backup-ram = Exportar RAM de backup…
# Context: Game menu item, PC Engine: reads the Tennokoe Bank save card from a file. Room: ~32 characters.
shell-menu-import-tennokoe-bank = Importar Tennokoe Bank…
# Context: Game menu item, PC Engine: writes the Tennokoe Bank save card to a file. Room: ~32 characters.
shell-menu-export-tennokoe-bank = Exportar Tennokoe Bank…
# Context: Game menu item, PC Engine: reads the Memory Base 128 from a file. Room: ~32 characters.
shell-menu-import-memory-base = Importar Memory Base 128…
# Context: Game menu item, PC Engine: writes the Memory Base 128 to a file. Room: ~32 characters.
shell-menu-export-memory-base = Exportar Memory Base 128…
# Context: Game menu item, GBA e-Reader only: reads a card file and swipes it; e-Reader is the product name. Room: ~24 characters.
shell-menu-scan-ereader-card = Ler cartão do e-Reader…
# Context: Game menu and command palette item: shows which memory card is in each slot of the console. Room: ~24 characters.
shell-menu-memory-cards = Cartões de memória…
# Context: Heading of the memory cards of a game, in the Saves tab and as a window title. Room: ~24 characters.
memory-cards-title = Cartões de memória
# Context: Memory cards of a game (Saves tab and the window over the game): choice, the card that all games of the console share in this slot. Room: ~28 characters.
memory-cards-shared = Cartão compartilhado
# Context: Memory cards of a game (Saves tab and the window over the game): choice, the shared card of another slot; $slot is its name, such as "Memory card slot 2". Room: ~40 characters.
memory-cards-shared-of = Cartão compartilhado · { $slot }
# Context: Memory cards of a game (Saves tab and the window over the game): choice, nothing in the slot. Room: ~28 characters.
memory-cards-none = Sem cartão
# Context: Memory cards of a game (Saves tab and the window over the game): choice, makes an empty card and puts it in. Room: ~28 characters.
memory-cards-new = Novo cartão para este jogo
# Context: Memory cards of a game (Saves tab and the window over the game): shown in place of a title when the chosen card is not known. Room: ~28 characters.
memory-cards-missing = Cartão desconhecido
# Context: Memory cards of a game (Saves tab and the window over the game): a card without a title; $number is an 8-digit hexadecimal identifier. Room: ~28 characters.
memory-cards-numbered = Cartão { $number }
# Context: Memory cards of a game (Saves tab and the window over the game): button, reads a card from a file and puts it in. Room: ~14 characters.
memory-cards-import = Importar…
# Context: Memory cards of a game (Saves tab and the window over the game): button, writes a copy of the card to a file. Room: ~14 characters.
memory-cards-export = Exportar…
# Context: Memory cards of a game (Saves tab and the window over the game): below a new card, which the game or the console formats. Room: one line.
memory-cards-unformatted = Cartão novo. Ainda não há nada salvo nele.
# Context: Memory cards of a game (Saves tab and the window over the game): how full the card is; $used and $free are counts of blocks, the unit of the console. Room: one line.
memory-cards-blocks = Blocos: { $used } usados, { $free } livres
# Context: Memory cards of a game (Saves tab and the window over the game): one save on the card; $title is the name that its game gave it, $blocks its size in blocks. Room: one line, cut at the end.
memory-cards-file = { $title } · { $blocks }
# Context: Memory cards of a game (Saves tab): button, deletes the chosen save from the card after a question. Room: ~14 characters.
memory-cards-delete = Apagar…
# Context: Memory cards of a game (Saves tab): button, copies the chosen save to the card named above it. Room: ~14 characters.
memory-cards-copy = Copiar
# Context: Memory cards of a game (Saves tab): button, moves the chosen save to the card named above it after a question. Room: ~14 characters.
memory-cards-move = Mover…
# Context: Memory cards of a game (Saves tab): label of the list of cards that the chosen save can be copied or moved to. Room: ~28 characters.
memory-cards-other-card = Copiar ou mover para
# Context: Memory cards of a game (Saves tab): asked before a save is deleted; $title is the name of the save. Room: a paragraph.
memory-cards-delete-question = Apagar “{ $title }” deste cartão? Antes, uma cópia do cartão inteiro vai para os backups.
# Context: Memory cards of a game (Saves tab): button that deletes the save, below memory-cards-delete-question. Room: ~14 characters.
memory-cards-delete-confirm = Apagar
# Context: Memory cards of a game (Saves tab): asked before a save is moved; $title is the name of the save, $card the title of the other card. Room: a paragraph.
memory-cards-move-question = Mover “{ $title }” para “{ $card }”? O save sai deste cartão. Antes, cópias dos dois cartões vão para os backups.
# Context: Memory cards of a game (Saves tab): button that moves the save, below memory-cards-move-question. Room: ~14 characters.
memory-cards-move-confirm = Mover
# Context: Memory cards of a game (Saves tab): message after a save was deleted. Room: one line.
memory-cards-file-deleted = Save apagado
# Context: Memory cards of a game (Saves tab): message after a save was copied. Room: one line.
memory-cards-file-copied = Save copiado
# Context: Memory cards of a game (Saves tab): message after a save was moved. Room: one line.
memory-cards-file-moved = Save movido
# Context: Memory cards of a game (Saves tab): message, the card is in the console of a game that runs, so it does not change. Room: a paragraph.
memory-cards-busy = Um jogo em execução está usando este cartão. Feche o jogo e tente de novo.
# Context: Memory cards of a game (Saves tab): message, the card changed since its saves were listed. Room: a paragraph.
memory-cards-file-gone = Este save não está mais no cartão. Veja a lista de novo.
# Context: Memory cards of a game (Saves tab): message, the other card has a save with the same name. Room: a paragraph.
memory-cards-file-there = O outro cartão já tem este save. Apague-o lá primeiro.
# Context: Memory cards of a game (Saves tab): message, a card is new, and a game or the console formats it at the first save. Room: a paragraph.
memory-cards-file-new-card = O outro cartão é novo. Salve nele a partir de um jogo primeiro, para que seja formatado.
# Context: Memory cards of a game (Saves tab): message, the save does not fit; $needed and $free are counts of blocks, the unit of the console. Room: a paragraph.
memory-cards-file-full = O outro cartão está cheio demais. O save precisa de { $needed } blocos, e há { $free } livres.
# Context: Memory cards of a game (Saves tab): message, the card or the save on it is damaged, so nothing was changed. Room: a paragraph.
memory-cards-file-damaged = O cartão ou este save está danificado, então nada foi mudado.
# Context: Memory cards of a game (Saves tab and the window over the game): the card's own file does not have the size of a card. Room: a paragraph.
memory-cards-damaged = Este cartão não pode ser usado. O arquivo dele tem o tamanho errado.
# Context: Memory cards of a game (Saves tab and the window over the game): the stored choice for the slot cannot be read. Room: a paragraph.
memory-cards-setting = O cartão escolhido para este slot é desconhecido. Escolha outro.
# Context: Memory cards of a game (Saves tab and the window over the game): message, the chosen card is already in another slot; $slot is that slot's name. Room: a paragraph.
memory-cards-in-use = Este cartão já está em: { $slot }. Um cartão só pode ficar em um slot.
# Context: Memory cards of a game (Saves tab and the window over the game): message, the running console did not take the card; $slot is the slot's name. Room: a paragraph.
memory-cards-refused = Não foi possível trocar o cartão em: { $slot }.
# Context: Memory cards of a game (Saves tab and the window over the game): message, the file to import has another size than a card; $found and $expected are counts of bytes. Room: a paragraph.
memory-cards-import-size = Este arquivo não é um cartão de memória para este console. Ele tem { $found } bytes, e um cartão tem { $expected }.
# Context: Memory cards of a game (Saves tab and the window over the game): message, the file to import has the size of a card and other contents. Room: a paragraph.
memory-cards-import-other = Este arquivo não é um cartão de memória para este console. O tamanho está certo, mas o conteúdo não é um cartão.
# Context: Memory cards of a game (Saves tab and the window over the game): message after a copy of the card was written. Room: one line.
memory-cards-exported = Cartão de memória exportado
# Context: Memory cards of a game (Saves tab and the window over the game): message, the copy cannot go into the folder of the program's own saves. Room: a paragraph.
memory-cards-export-live = Escolha uma pasta diferente da de saves. O TopEmu guarda nela os cartões em uso.
# Context: Memory cards of a game (Saves tab and the window over the game): message, a copy was asked for a slot without a card, or with a card that has no file yet. Room: a paragraph.
memory-cards-export-empty = Não há cartão para exportar neste slot, ou ainda não há nada salvo nele.
# Context: Message: a state was saved with other memory cards in the console; $number is the state's slot. Room: a paragraph.
memory-cards-state = O slot { $number } foi salvo com outros cartões de memória no console.
# Context: Message: a state was saved while a memory card slot was empty; $number is the state's slot, $slot the name of the card slot. Room: a paragraph.
memory-cards-state-empty = O slot { $number } foi salvo sem cartão em: { $slot }. Tire o cartão e carregue de novo.
# Context: Message: a state was saved with another memory card; $number is the state's slot, $card the title of the card, $slot the name of the card slot. Room: a paragraph.
memory-cards-state-other = O slot { $number } foi salvo com o cartão “{ $card }” em: { $slot }. Coloque esse cartão e carregue de novo.
# Context: Message: a state was saved with a memory card that is no longer there; $number is the state's slot, $slot the name of the card slot. Room: a paragraph.
memory-cards-state-missing = O slot { $number } foi salvo com um cartão que não está mais aqui, em: { $slot }.
# Context: Button below memory-cards-state-other: puts that memory card in and loads the state. Room: ~24 characters.
memory-cards-state-put-in = Colocar e carregar
# Context: Button below memory-cards-state-empty: takes the memory card out and loads the state. Room: ~24 characters.
memory-cards-state-take-out = Retirar e carregar
# Context: Game menu and command palette item: shows the clock that the console or the cartridge keeps. Room: ~24 characters.
shell-menu-clock = Relógio…
# Context: Title of the Clock window over a game: the clock that the console or the cartridge keeps. Room: ~24 characters.
clock-title = Relógio
# Context: Clock window over a game: in place of the date, when the clock holds no real date. Room: ~32 characters.
clock-no-date = Sem data válida
# Context: Clock window over a game: a length of time, or a clock that counts days instead of a date. $days is a count, $time hours, minutes and seconds such as 04:05:06. Room: ~32 characters.
clock-span =
    { $days ->
        [one] { $days } dia, { $time }
       *[other] { $days } dias, { $time }
    }
# Context: Clock window over a game: where the date came from when the game started. $source is host (the time of this computer), fixed (the fixed date of the settings) or entered (a date typed by the player). Room: one line.
clock-source =
    { $source ->
        [host] No início: hora do computador
        [fixed] No início: data fixa
       *[entered] No início: data digitada
    }
# Context: Clock window over a game: how long the game was closed, which its saved clock caught up at the start; $span is clock-span. Room: one line.
clock-away = Adiantado no início: { $span }
# Context: Clock window over a game: button, sets the clock to the time of this computer. Room: ~32 characters.
clock-set-now = Ajustar para agora
# Context: Clock window over a game: label of the field where the player types a date and a time. Room: ~32 characters.
clock-set-label = Data e hora
# Context: Clock window over a game: button beside that field, sets the clock to the typed date. Room: ~14 characters.
clock-set = Ajustar
# Context: Clock window over a game: below the field when it does not hold a date; $example is a date in the form that the field takes. Room: one line.
clock-set-form = Digite uma data como { $example }
# Context: Clock window over a game: label of the number and the unit of time to advance the clock by. Room: ~32 characters.
clock-advance-label = Adiantar em
# Context: Clock window over a game: button, moves the clock ahead by that time. Room: ~14 characters.
clock-advance = Adiantar
# Context: Clock window over a game: choice of the unit beside the number to advance by. $unit is minutes, hours or days. Room: ~12 characters.
clock-unit =
    { $unit ->
        [minutes] minutos
        [hours] horas
       *[days] dias
    }
# Context: Clock window over a game: message, the running game did not take the change: a movie plays, or the session allows no changes. Room: a paragraph.
clock-refused = Não foi possível mudar o relógio. Um filme ou as regras desta sessão não permitem.
# Context: Message after a start: the clock of this computer is earlier than at the last save, so the clock of the game did not move. Room: a paragraph.
clock-notice-went-back = O relógio deste computador está antes do último salvamento. O relógio do jogo continua de onde estava.
# Context: Message after a start: the save has a clock but does not say when it was written. "Clock" is the title of the window. Room: a paragraph.
clock-notice-no-stamp = Este salvamento não diz quando foi gravado, então o relógio do jogo continua da própria data. Em Jogo → Relógio você pode ajustar para agora.
# Context: Game menu and command palette item, only while the saves of the game no longer reach their file: writes the present ones to it. save-detached-loaded and save-detached-replaced quote it. Room: ~28 characters.
shell-menu-keep-saves = Manter estes saves
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: nothing is in it yet. Room: one line.
console-memory-new = Como nova. Ainda não há nada salvo nela.
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: what it is. Room: two lines.
console-memory-shared = O console guarda esta memória. Todos os jogos dele a compartilham.
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: button, asks before it erases. Room: ~20 characters.
console-memory-reset = Restaurar…
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: the question before the reset, above console-memory-confirm and console-memory-cancel. Room: a paragraph.
console-memory-question = Apagar o que este console guarda para todos os jogos dele? Uma cópia vai para os backups. O que está em cartuchos, cartões e estados fica.
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: button, erases it. Room: ~14 characters.
console-memory-confirm = Apagar
# Context: Saves tab of a library game, the memory that the console itself keeps for all its games: button, leaves it as it is. Room: ~14 characters.
console-memory-cancel = Cancelar
# Context: Message after the memory of a console was erased. Room: one line.
console-memory-done = A memória do console está como nova
# Context: Message: the memory of a console cannot be erased while a game runs on it. Room: a paragraph.
console-memory-in-use = Um jogo em execução usa esta memória. Feche o jogo e tente de novo.
# Context: Help menu check item that switches between the Player and the Developer view. Room: ~24 characters.
shell-menu-developer-tools = Ferramentas de desenvolvedor
# Context: What a screen reader says about the Developer tools check item. Read by screen readers only.
shell-menu-developer-tools-description = Mostra o depurador, o avanço quadro a quadro, os visualizadores e as ferramentas de desenvolvedor.
# Context: Shortcut column of the View menu's Hide interface item: Escape brings the interface back. Room: ~12 characters.
shell-menu-hide-interface-shortcut = Esc para sair
# Context: What a screen reader says about the Hide interface item. Read by screen readers only.
shell-menu-hide-interface-description = Oculta a interface para captura. Pressione Esc para restaurá-la.
# Context: View menu check item that shows or hides the toolbar. Room: ~16 characters.
shell-menu-toolbar = Barra de ferramentas
# Context: View menu, why the Toolbar check item is ticked and cannot be changed in fullscreen: tooltip and accessible description. Room: one line.
shell-menu-toolbar-fullscreen = Em tela cheia, a barra de ferramentas sempre aparece com a barra de menus.
# Context: View menu check item that shows or hides the cheats panel. Room: ~16 characters.
shell-menu-cheats = Trapaças
# Context: View menu check item, Developer view only, that shows or hides the performance panel. Room: ~16 characters.
shell-menu-performance = Desempenho
# Context: Game menu submenu for local link cable sessions.
shell-menu-link-consoles = Conectar consoles
# Context: Command palette action. $console is the console name. Room: ~30 characters.
shell-palette-link-console = Conectar { $console }
# Context: Game menu item that links two Game Gears by their link cable, each with a cartridge. Room: ~24 characters.
shell-menu-link-game-gears = Conectar dois Game Gears
# Context: Game menu submenu while two Game Gears are linked: which one's sound plays. Room: ~16 characters.
shell-menu-audio-focus = Foco do áudio
# Context: Radio item of Audio focus: the sound of the left Game Gear. Room: ~24 characters.
shell-menu-game-gear-a-left = Game Gear A (esquerda)
# Context: Radio item of Audio focus: the sound of the right Game Gear. Room: ~24 characters.
shell-menu-game-gear-b-right = Game Gear B (direita)
# Context: View menu submenu while two Game Gears are linked: which screens are shown. Room: ~24 characters.
shell-menu-game-gear-screens = Telas de Game Gear
# Context: Radio item of Game Gear screens: both screens next to each other. Room: ~24 characters.
shell-menu-side-by-side = Lado a lado
# Context: Radio item of Game Gear screens: the left Game Gear's screen alone. Room: ~24 characters.
shell-menu-game-gear-a-only = Só o Game Gear A
# Context: Radio item of Game Gear screens: the right Game Gear's screen alone. Room: ~24 characters.
shell-menu-game-gear-b-only = Só o Game Gear B
# Context: View menu submenu, enabled while a 32X game runs: which pictures the window shows. Room: ~24 characters.
shell-menu-mars-view = Exibição de vídeo do 32X
# Context: Radio item of 32X video view: the mixed picture, as a TV shows it. Room: ~24 characters.
shell-mars-view-composite = Composto
# Context: Radio item of 32X video view: the Mega Drive's own layer alone. Room: ~24 characters.
shell-mars-view-mega-drive = Só o Mega Drive
# Context: Radio item of 32X video view: the 32X's own layer alone. Room: ~24 characters.
shell-mars-view-mars = Só o 32X
# Context: Radio item of 32X video view: the Mega Drive and 32X layers next to each other. Room: ~24 characters.
shell-mars-view-side-by-side = Lado a lado
# Context: Check item of 32X video view, shown with the side-by-side view: adds the mixed picture as a third pane. Room: ~32 characters.
shell-mars-view-composite-pane = Lado a lado + composto
# Context: Caption painted over the third pane of the 32X side-by-side view: the mixed picture. The other panes say Mega Drive and 32X, never translated. Room: ~12 characters.
shell-mars-pane-composite = Composto
# Context: Line in the middle of the game area until the game draws its first picture. Room: one line.
shell-waiting-first-frame = Aguardando o primeiro quadro…
# Context: Line under Record performance in the Debug menu and in the performance panel while recording; $seconds is the time recorded so far, of 120. Room: ~16 characters.
shell-recording-progress = ● { $seconds } s / 120 s

## Mouse and keyboard capture (UX-B1).

# Context: Menu bar title while the emulated mouse holds the pointer. Room: ~16 characters.
shell-menu-mouse-captured = Mouse capturado
# Context: Menu bar title of the mouse menu while a game with a mouse runs and the pointer is free. Room: ~16 characters.
shell-menu-mouse-input = Entrada do mouse
# Context: Help line in the mouse menu while the pointer is captured. Ctrl+Shift+M is a key name and stays as it is. Room: one line.
shell-mouse-release-help = Ctrl+Shift+M libera o mouse.
# Context: Help line in the mouse menu while the pointer is free. Ctrl+Shift+M is a key name and stays as it is. Room: one line.
shell-mouse-capture-help = Ctrl+Shift+M captura o mouse nesta janela.
# Context: Help line in the mouse menu: how the emulated mouse's buttons map. Mega Mouse is a product name. Room: a short paragraph.
shell-mouse-buttons-help = Os cliques esquerdo e direito são os botões do mouse. O Mega Mouse também usa o clique do meio. Enter pressiona Start quando nenhum controle usa essa tecla.
# Context: Mouse menu item that gives the pointer back to the desktop. Room: ~24 characters.
shell-menu-release-mouse = Liberar mouse
# Context: Mouse menu item that gives the pointer to the emulated mouse. Room: ~24 characters.
shell-menu-capture-mouse = Capturar mouse
# Context: Menu bar title while the emulated Mega Drive keyboard holds the keyboard. Room: ~20 characters.
shell-menu-keyboard-captured = Teclado capturado
# Context: Menu bar title of the keyboard menu while a game with an emulated keyboard runs and the keyboard is free. Room: ~20 characters.
shell-menu-keyboard-input = Entrada do teclado
# Context: Menu bar title of the SC-3000 keyboard menu. SC-3000 is a computer's name, never translated. Room: ~20 characters.
shell-menu-sc3000-input = Entrada do SC-3000
# Context: Keyboard menu item that gives the keyboard back to the interface, Mega Drive keyboard; the key names stay as they are. Room: ~32 characters.
shell-menu-release-keyboard-md = Liberar teclado (Ctrl+Alt+Esc)
# Context: Keyboard menu item that gives the keyboard back to the interface, SC-3000; the key name stays as it is. Room: ~32 characters.
shell-menu-release-keyboard = Liberar teclado (Esc)
# Context: Keyboard menu item that gives the keyboard to the emulated computer. Room: ~24 characters.
shell-menu-capture-keyboard = Capturar teclado
# Context: Chip over the bottom of the picture while the emulated mouse holds the pointer. Room: ~16 characters.
shell-capture-mouse-captured = Mouse capturado
# Context: Chip over the bottom of the picture for a few seconds after a game with a mouse starts. Room: ~16 characters.
shell-capture-mouse-available = Mouse disponível
# Context: Hint above the Mouse captured chip. Ctrl+Shift+M is a key name and stays as it is. Room: one line.
shell-capture-mouse-release-hint = Ctrl+Shift+M libera o mouse
# Context: Hint above the Mouse available chip. Ctrl+Shift+M is a key name and stays as it is. Room: one line.
shell-capture-mouse-capture-hint = Ctrl+Shift+M captura o mouse
# Context: Chip over the bottom of the picture while the emulated keyboard holds the keyboard. Room: ~20 characters.
shell-capture-keyboard-captured = Teclado capturado
# Context: Hint above the Keyboard captured chip. Ctrl+Alt+Esc is a key name and stays as it is. Room: one line.
shell-capture-keyboard-release-hint = Ctrl+Alt+Esc libera o teclado
# Context: Hotkey name on the Hotkeys page and command palette for toggling typing mode. Room: ~24 characters.
shell-hotkey-type-in-game = Digitar no jogo
# Context: Menu bar, quick menu, palette and panel button to start typing on a guest keyboard. Room: ~24 characters.
shell-menu-type-in-game = Digitar no jogo
# Context: Menu, quick menu and palette item to start typing on one of two guest keyboards. Room: ~40 characters.
shell-menu-type-in-game-device = Digitar no jogo — { $device }
# Context: Menu bar item to leave typing mode; $keys is the release shortcut. Room: ~40 characters.
shell-menu-stop-typing = Parar de digitar ({ $keys })
# Context: Palette, quick menu and panel button to leave typing mode. Room: ~28 characters.
shell-menu-stop-typing-plain = Parar de digitar no jogo
# Context: Palette and quick menu item to stop typing on one of two keyboards. Room: ~40 characters.
shell-menu-stop-typing-device = Parar de digitar — { $device }
# Context: Menu bar item to stop typing on one of two keyboards; $keys is the release shortcut. Room: ~48 characters.
shell-menu-stop-typing-device-keys = Parar de digitar — { $device } ({ $keys })
# Context: Status chip over the game while typing mode is active; $device names the guest keyboard. Room: ~32 characters.
shell-typing-active = Digitando: { $device }
# Context: Help line under the typing-mode chip; $keys names the release chord or Esc. Room: ~56 characters.
shell-typing-release-hint = { $keys } ou menu Teclado encerra a digitação
# Context: Combined release keys when plain Esc also leaves typing mode; $chord is Ctrl+Alt+Esc or Control+Option+Esc. Room: ~32 characters.
shell-typing-keys-escape = Esc ou { $chord }

## Disc menu and Achievements item (UX-B1).

# Context: Disc submenu item that opens the console's disc tray. Room: ~16 characters.
shell-menu-open-tray = Abrir bandeja
# Context: Disc submenu item that closes the console's disc tray. Room: ~16 characters.
shell-menu-close-tray = Fechar bandeja
# Context: Game menu submenu for Famicom Disk System disk-side controls. Room: ~12 characters.
shell-menu-disk = Disco
# Context: FDS Disk submenu item that ejects the disk. Room: ~16 characters.
shell-menu-eject-disk = Ejetar disco
# Context: FDS Disk submenu item that inserts the selected disk side. Room: ~16 characters.
shell-menu-insert-disk = Inserir disco
# Context: FDS Disk submenu item fallback for a disk side without a custom label; $number counts from 1. Room: ~16 characters.
shell-menu-disk-side = Lado { $number }
# Context: Tooltip of a disabled FDS disk side while a disk is still inserted. Room: one line.
shell-menu-fds-side-closed = Ejete o disco para trocar de lado.
# Context: Disc submenu, Mega LD only: the LaserDisc sides to turn to. Room: ~16 characters.
shell-menu-flip-side = Virar o lado
# Context: Tooltip of the disabled Flip side submenu while the tray is closed. Room: one line.
shell-menu-flip-side-closed = Abra a bandeja para trocar de lado.
# Context: Disc submenu item for the disc or side now in the tray; $title is its name from the disc set. Room: ~32 characters.
shell-menu-disc-selected = { $title } ✓
# Context: Disc submenu item, and status line chip, for an empty tray. Room: ~16 characters.
shell-menu-no-disc = Sem disco
# Context: Disabled Disc submenu item while no disc set is open. Room: ~16 characters.
shell-menu-disc-placeholder = Disco…
# Context: Tooltip of the disabled Disc… item on a Mega LD. MMI is a file type, never translated. Room: one line.
shell-menu-disc-mega-ld-hint = Abra um arquivo MMI para tocar um LaserDisc.
# Context: Tooltip of the disabled Disc… item on a Mega CD. M3U is a file type, never translated. Room: one line.
shell-menu-disc-mega-cd-hint = Abra uma imagem de disco ou uma playlist M3U para iniciar uma nova sessão de Mega CD com esse conjunto de discos.
# Context: Disc submenu item and status line chip for a disc of a set without its own name; $number counts from 1. Room: ~16 characters.
shell-menu-disc-number = Disco { $number }
# Context: Disabled Game menu item when RetroAchievements cannot run in this session. Room: ~32 characters.
shell-menu-achievements-unavailable = Conquistas (indisponível)
# Context: Tooltip and screen reader description of Achievements (Unavailable). Room: one line.
shell-menu-achievements-unavailable-reason = RetroAchievements não está disponível nesta sessão.
# Context: Game menu item while signed out of RetroAchievements. Room: ~32 characters.
shell-menu-achievements-signed-out = Conquistas (desconectado)
# Context: Tooltip and screen reader description of Achievements (Signed out). Room: one line.
shell-menu-achievements-signed-out-reason = Entre em Configurações → RetroAchievements.

## Debug menu (UX-B1).

# Context: Quiet line in the Debug menu while a Mega CD game runs: what that session cannot do. Room: one line.
shell-debugger-notice-mega-cd = Retroceder, run-ahead e depurador indisponíveis.
# Context: Quiet line in the Debug menu while a 32X CD game runs with the Accurate profile. Room: one line.
shell-debugger-notice-32x-cd = Retroceder e run-ahead indisponíveis.
# Context: Quiet line in the Debug menu while a 32X CD game runs without the Accurate profile. Accurate is the name of an accuracy setting. Room: one line.
shell-debugger-notice-32x-cd-exact = O depurador do 32X CD exige Preciso.
# Context: Quiet line in the Debug menu while a Mega LD game runs. Room: one line.
shell-debugger-notice-mega-ld = Depurador do Mega LD indisponível.
# Context: Debug menu item and command palette row that opens the video chip's colour palette viewer. VDP is a chip name, never translated. Room: ~32 characters.
shell-viewer-palette = Paleta do VDP
# Context: Debug menu item and command palette row: the Mega Drive VDP's tile viewer. VDP and VRAM are chip names. Room: ~32 characters.
shell-viewer-tiles = Tiles da VRAM do VDP
# Context: Debug menu item and command palette row: the Mega Drive VDP's background plane viewer. Room: ~32 characters.
shell-viewer-planes = Planos do VDP
# Context: Debug menu item and command palette row: the VDP's sprite viewer. Room: ~32 characters.
shell-viewer-sprites = Sprites do VDP
# Context: Debug menu item and command palette row: the Mega Drive VDP's register viewer. VSRAM is a memory's name. Room: ~32 characters.
shell-viewer-registers = Registradores do VDP e VSRAM
# Context: Debug menu item and command palette row: the Master System VDP's pattern viewer. Room: ~32 characters.
shell-viewer-sms-tiles = Padrões da VRAM do VDP
# Context: Debug menu item and command palette row: the Master System VDP's name table viewer. Room: ~32 characters.
shell-viewer-sms-planes = Tabela de nomes do VDP
# Context: Debug menu item and command palette row: the Master System VDP's register viewer. Room: ~32 characters.
shell-viewer-sms-registers = Registradores do VDP

## Hotkey actions: menu items, the command palette and the Hotkeys page (UX-B1).

# Context: Hotkey action and menu item that restarts the game, as the console's reset button does. Room: ~32 characters.
shell-hotkey-reset = Reiniciar
# Context: Hotkey action that pauses or resumes the game. Room: ~32 characters.
shell-hotkey-toggle-pause = Pausar / Continuar
# Context: Hotkey action and Debug menu item that runs the paused game for one frame. Room: ~32 characters.
shell-hotkey-advance-frame = Avançar quadro
# Context: Hotkey action and Debug menu item that steps the game back by one field (half a frame). Room: ~32 characters.
shell-hotkey-rewind-field = Retroceder um campo
# Context: Hotkey action that loads the selected state slot. Room: ~32 characters.
shell-hotkey-load-slot = Carregar slot selecionado
# Context: Hotkey action that saves to the selected state slot. Room: ~32 characters.
shell-hotkey-save-slot = Salvar no slot selecionado
# Context: Hotkey action that selects the previous state slot. Room: ~32 characters.
shell-hotkey-previous-slot = Slot anterior
# Context: Hotkey action that selects the next state slot. Room: ~32 characters.
shell-hotkey-next-slot = Próximo slot
# Context: Hotkey action and Debug menu item that lets the game run on from a debugger stop. Room: ~32 characters.
shell-hotkey-continue = Continuar
# Context: Hotkey action and Debug menu item that runs one CPU instruction. Room: ~32 characters.
shell-hotkey-step-instruction = Executar uma instrução
# Context: Hotkey action that saves a screenshot. Room: ~32 characters.
shell-hotkey-screenshot = Fazer captura de tela
# Context: Hotkey action: rewinds while the key is held. Room: ~32 characters.
shell-hotkey-rewind-hold = Retroceder (segurar)
# Context: Hotkey action: fast-forwards while the key is held. Room: ~32 characters.
shell-hotkey-fast-forward-hold = Avanço rápido (segurar)
# Context: Hotkey action: turns fast-forward on or off. Room: ~32 characters.
shell-hotkey-fast-forward-toggle = Avanço rápido (alternar)
# Context: Hotkey action: reloads the Justifier light gun. Justifier is a product name. Room: ~32 characters.
shell-hotkey-justifier-reload = Recarregar Justifier
# Context: Hotkey action that raises the volume. Room: ~32 characters.
shell-hotkey-volume-up = Aumentar volume
# Context: Hotkey action that lowers the volume. Room: ~32 characters.
shell-hotkey-volume-down = Diminuir volume
# Context: Hotkey action that steps through the 32X video views. Room: ~32 characters.
shell-hotkey-cycle-32x-view = Alternar exibição de vídeo do 32X
# Context: Hotkey action and Console menu item: the Atari 2600's Game Reset switch, the 7800's Reset switch. Room: ~40 characters.
shell-hotkey-console-game-reset = Atari Game Reset
# Context: Hotkey action and Console menu item: the Select switch of the Atari 2600 and 7800. Room: ~40 characters.
shell-hotkey-console-select = Atari Select
# Context: Hotkey action: flips the Atari 2600's TV type switch between Color and black and white. Room: ~40 characters.
shell-hotkey-console-tv-type = Atari 2600 tipo de TV (Cor / P&B)
# Context: Hotkey action: flips the left difficulty switch of the Atari 2600 or 7800. Room: ~40 characters.
shell-hotkey-console-left-difficulty = Atari dificuldade esquerda (A / B)
# Context: Hotkey action: flips the right difficulty switch of the Atari 2600 or 7800. Room: ~40 characters.
shell-hotkey-console-right-difficulty = Atari dificuldade direita (A / B)
# Context: Hotkey action and Console menu item: the Atari 7800's Pause button, which the game reads. It does not pause the emulator. Room: ~40 characters.
shell-hotkey-console-pause = Atari 7800 Pause
# Context: Hotkey action and Game menu item: the Neo Geo Pocket's Power switch, which ends the game. Room: ~32 characters.
shell-hotkey-pocket-power = Neo Geo Pocket Power
# Context: Hotkey action and Game menu item: the Neo Geo arcade cabinet's first coin slot. Room: ~32 characters.
shell-hotkey-neogeo-coin1 = Neo Geo Ficha 1
# Context: Hotkey action and Game menu item: the Neo Geo arcade cabinet's second coin slot. Room: ~32 characters.
shell-hotkey-neogeo-coin2 = Neo Geo Ficha 2
# Context: Hotkey action and Game menu item: the Neo Geo arcade board's Test switch. Room: ~32 characters.
shell-hotkey-neogeo-test = Neo Geo chave de teste
# Context: Hotkey action and Game menu item: the Neo Geo arcade cabinet's Service button. Room: ~32 characters.
shell-hotkey-neogeo-service = Neo Geo botão de serviço
# Context: Hotkey action: makes screen 1 of the compare view wait while the other plays, or lets it play again. Room: ~32 characters.
shell-hotkey-compare-hold-one = Comparação: tela 1 espera
# Context: Hotkey action: the same for screen 2. Room: ~32 characters.
shell-hotkey-compare-hold-two = Comparação: tela 2 espera
# Context: Hotkey action: runs one frame of screen 1 of the compare view while paused. Room: ~32 characters.
shell-hotkey-compare-advance-one = Comparação: avançar tela 1
# Context: Hotkey action: the same for screen 2. Room: ~32 characters.
shell-hotkey-compare-advance-two = Comparação: avançar tela 2
# Context: Hotkey action: enters or leaves fullscreen. Room: ~32 characters.
shell-hotkey-fullscreen = Tela cheia

## Toolbar (UX-B1).

# Context: What a screen reader says for the toolbar. Read by screen readers only.
shell-toolbar-region = Comandos do emulador
# Context: Toolbar button that opens the game file picker. The Game menu item says the same with an ellipsis. Room: ~12 characters under the icon.
shell-toolbar-open-game = Abrir jogo
# Context: Toolbar button that opens the settings of the running or selected game. Room: ~14 characters under the icon.
shell-toolbar-game-settings = Configurar jogo
# Context: Toolbar button that opens the global Settings window. Room: ~12 characters under the icon.
shell-toolbar-settings = Configurações
# Context: What a screen reader says for the toolbar's Settings button. Read by screen readers only.
shell-toolbar-open-settings-name = Abrir configurações
# Context: What a screen reader says for the toolbar's Game settings button. Read by screen readers only.
shell-toolbar-open-game-settings-name = Abrir configurações do jogo
# Context: Tooltip of the disabled Game settings button with no game running and none selected. Room: one line.
shell-toolbar-game-settings-needs-game = Inicie um jogo ou selecione um na biblioteca para mudar as configurações dele.
# Context: Tooltip of the disabled Game settings button while a disc player runs with no disc. Room: one line.
shell-toolbar-game-settings-no-disc = Um reprodutor sem disco não tem configurações de jogo.
# Context: Tooltip of the disabled Rewind button while a companion disc plays. Room: one line.
shell-toolbar-rewind-unavailable = Retroceder não está disponível com um disco complementar.
# Context: Tooltip of a toolbar button held down to act; $title is the button's name, $key the key that does the same, never translated. Room: one line.
shell-toolbar-hint-hold = { $title } (segure { $key })
# Context: Tooltip of a toolbar button; $title is the button's name, $key the key that does the same, never translated. Room: one line.
shell-toolbar-hint-key = { $title } ({ $key })
# Context: What a screen reader says about the Rewind buttons of the toolbar and the compare view. Read by screen readers only.
shell-rewind-hold-description = Segure para retroceder. Ative com Enter para voltar um campo.
# Context: Tooltip and screen reader description of the disabled Save state command while the game is stopped inside a frame in the debugger. Advance frame names the Debug menu item. Room: one line.
shell-save-needs-picture = Salvar exige uma imagem completa. Escolha Avançar quadro primeiro.
# Context: The same reason inside the State slots dialog, under its buttons. Room: two lines.
shell-save-needs-picture-in-picker = Salvar exige uma imagem completa. Feche esta janela e escolha Avançar quadro.

## Status line chips (UX-B1). A chip is a few words; its description is the tooltip and what a screen reader says.

# Context: Status line chip while a game loads; $title is the game's title. Room: ~40 characters with the title.
shell-chip-loading = Carregando { $title }…
# Context: Status line chip while a game takes more than a second to load; $title is the game's title, $seconds whole seconds. Room: ~40 characters with the title.
shell-chip-loading-seconds = Carregando { $title }… { $seconds } s
# Context: Description of the Loading chip; $title is the game's title. Room: a sentence or two.
shell-chip-loading-description = O { -product-name } está preparando { $title }. Ele inicia assim que estiver pronto, ou uma janela explica por que não pôde iniciar.
# Context: Status line chip while a game waits for a file that a cloud service (iCloud, OneDrive) downloads; $title is the game's title, $seconds whole seconds, $file the file's name, never translated. Room: ~60 characters with the names.
shell-chip-loading-cloud = Carregando { $title }… { $seconds } s, baixando { $file } da nuvem
# Context: Description of the same chip; $file is the file's name, $title the game's title. Room: a sentence or two.
shell-chip-loading-cloud-description = { $file } está só na nuvem, não neste computador. { $title } inicia quando o download terminar.
# Context: Description of the Cancel launch button beside the Loading chip; $title is the game's title. Room: a sentence or two.
shell-chip-cancel-launch-description = Parar de esperar { $title }. O jogo em execução continua.
# Context: Status line chip after writes of the game's save memory failed; $count is how many. Room: ~32 characters.
shell-chip-save-failures = { $count ->
        [one] RAM de save: { $count } gravação falhou
       *[other] RAM de save: { $count } gravações falharam
    }
# Context: Description of the Save RAM chip; $count is how many writes failed. Room: a sentence or two.
shell-chip-save-failures-description = { $count ->
        [one] A última gravação da RAM de save falhou. Ela será tentada de novo.
       *[other] As últimas { $count } gravações da RAM de save falharam. Elas serão tentadas de novo.
    }
# Context: Status line chip when the chosen shader was turned off after a failure. Room: ~16 characters.
shell-chip-shader-off = Shader desligado
# Context: Description of the Shader off chip; $reason is a sentence saying why, View and Turn the shader back on name the menu and its item. Room: a sentence or two.
shell-chip-shader-off-description = { $reason } Exibir, Reativar o shader, tenta de novo.
# Context: Status line chip while a different sound mix or a muted sound source is chosen. Room: ~16 characters.
shell-chip-audio-mix = Mixagem de áudio
# Context: Description of the Audio mix chip. Room: one sentence.
shell-chip-audio-mix-description = Um perfil de mixagem alternativo ou uma fonte silenciada está ativa.
# Context: Status line chip while integrity mode is on (no debugger, no state edits). Room: ~16 characters.
shell-chip-integrity = Modo de integridade
# Context: Description of the Integrity mode chip. Room: one sentence.
shell-chip-integrity-description = Carregamentos, retroceder e mudanças de hacks são recusados.
# Context: Status line chip, Developer view: the selected state slot; $slot is its number. Also the notice when the slot changes. Room: ~10 characters.
shell-chip-slot = Slot { $slot }
# Context: Description of the Slot chip. Room: one sentence.
shell-chip-slot-description = O slot de save selecionado.
# Context: Status line chip when the preferred video backend failed and another draws; $backend is its name (Vulkan, Metal…), never translated. Room: ~24 characters.
shell-chip-video-fallback = Vídeo { $backend } (alternativo)
# Context: Description of the video fallback chip; $backend is the backend's name. Room: a sentence or two.
shell-chip-video-fallback-description = O backend de vídeo preferido falhou. Desenhando com { $backend }.
# Context: Status line chip, Developer view: the video backend; $backend is its name, never translated. Room: ~20 characters.
shell-chip-video = Vídeo { $backend }
# Context: Description of the video chip; $backend is the backend's name. Room: one sentence.
shell-chip-video-description = Desenhando com { $backend }.
# Context: Status line chip for a cartridge's bank-switching scheme (Atari 2600); $short is the scheme's name, never translated, $source where it came from (below). Room: ~32 characters.
shell-chip-scheme = Esquema { $short } · { $source }
# Context: Status line chip for a cartridge's board; $short names its chips (SRAM, EEPROM), never translated, $source where the reading came from (below). Room: ~32 characters.
shell-chip-board = Placa { $short } · { $source }
# Context: Description of the board chip; $board names the whole board, $source says how it was identified (below, lowercase). Room: a sentence.
shell-chip-board-description = Placa do cartucho: { $board }, { $source }.
# Context: Status line chip after external debug edits changed the running session. Room: ~16 characters.
shell-chip-debug-modified = Alterado na depuração
# Context: Description of the Debug-modified chip. Room: one sentence.
shell-chip-debug-modified-description = Edições externas de depuração alteraram esta sessão.
# Context: Status line chip, a short abbreviation for "debugger", while the debugger can stop the game. Room: ~4 characters.
shell-chip-debugger-armed = DBG
# Context: Description of the DBG chip. Room: one sentence.
shell-chip-debugger-armed-description = O depurador está armado: um breakpoint ou um passo pode parar o jogo.
# Context: Status line chip while a movie records; $turn counts the recorded fields. Room: ~12 characters.
shell-chip-movie = REC { $turn }
# Context: Description of the movie chip; $turn is the number of recorded fields and $rerecords how often the player went back and recorded again. Room: two lines.
shell-chip-movie-description = Gravando um filme: { $turn } campos, { $rerecords } regravações. Selecione para parar e salvar.
# Context: Added to the description of the movie chip after a debugger write. Room: one sentence.
shell-chip-movie-tainted = O depurador alterou o jogo durante esta gravação.
# Context: Status line chip while a movie plays; $turn counts the fields played. Room: ~12 characters.
shell-chip-movie-playing = PLAY { $turn }
# Context: Description of the chip while a movie plays; $turn of $end fields, $rerecords how often it was recorded again. Room: two lines.
shell-chip-movie-playing-description = Reproduzindo um filme: campo { $turn } de { $end }, { $rerecords } regravações. Selecione para parar.
# Context: Status line chip while the game is paused at the end of a movie. Room: ~12 characters.
shell-chip-movie-ended = FIM
# Context: Description of that chip; $end is the number of fields. Room: one sentence.
shell-chip-movie-ended-description = O filme terminou após { $end } campos. Retome para continuar jogando.
# Context: Added to the description of the movie chip after the game went another way than the movie. Room: one sentence.
shell-chip-movie-diverged = O jogo seguiu um caminho diferente do filme.
# Context: Added to the description of the movie chip when the game is not compared with the movie. Room: one sentence.
shell-chip-movie-unchecked = O jogo não está sendo comparado com o filme.
# Context: Status line chip: how much rewind history is kept; $seconds has one decimal. Room: ~20 characters.
shell-chip-rewind = Retroceder { $seconds } s
# Context: Status line chip while rewinding: the history left; $seconds has one decimal. Room: ~20 characters.
shell-chip-rewinding = Retrocedendo { $seconds } s
# Context: Status line chip when the rewind memory budget shortened the history; $seconds has one decimal. Room: ~28 characters.
shell-chip-rewind-limited = Retroceder { $seconds } s · limite de RAM
# Context: Status line chip while rewinding a history the memory budget shortened; $seconds has one decimal. Room: ~28 characters.
shell-chip-rewinding-limited = Retrocedendo { $seconds } s · limite de RAM
# Context: Description of the rewind chip. Room: one sentence.
shell-chip-rewind-description = Tempo restante para retroceder.
# Context: Description of the rewind chip when the memory budget shortened the history. Room: one sentence.
shell-chip-rewind-limited-description = O orçamento de RAM para retroceder encurtou o histórico disponível.
# Context: Status line chip while fast-forward runs with no speed cap and no measurement yet. FF abbreviates fast-forward. Room: ~16 characters.
shell-chip-fast-forward-unlimited = AR ilimitado
# Context: Status line chip while fast-forward runs; $speed is the speed multiple (2.5). FF abbreviates fast-forward. Room: ~10 characters.
shell-chip-fast-forward = AR ×{ $speed }
# Context: Description of the fast-forward chip. Room: one sentence.
shell-chip-fast-forward-description = O avanço rápido está ligado.
# Context: Description of the Accuracy workaround chips; $names lists the workarounds by id and title, never translated. Room: a paragraph.
shell-chip-accuracy-workarounds-description = O emulador usou aproximações para comportamentos que ainda precisam ser medidos no hardware real. { $names }.
# Context: Description of the idle chips (Ready, the game count). Room: one sentence.
shell-chip-idle-description = Nenhum jogo em execução.
# Context: Status line chip, Developer view, with no game running. Room: ~10 characters.
shell-chip-ready = Pronto
# Context: Status line chip on a console whose games start with buttons on its own case. It must be true at any moment, so it does not say that the console waits. $buttons lists them with the key that presses each, as in "Time (1): A · Start (4): Enter". Choosing the chip opens the Console controls window. Room: ~50 characters besides the list.
shell-chip-start-buttons = Botões do console: { $buttons }
# Context: The same chip in a narrow window. Room: ~24 characters.
shell-chip-start-buttons-short = Botões do console
# Context: Description of that chip. "Console controls" is the window of console-panel-title. Room: two sentences.
shell-chip-start-buttons-description = O console inicia os jogos com os botões do próprio aparelho. Selecione para abrir Controles do console, que lista as teclas de cada um e os aperta com o mouse.
# Context: Status chip for a keyboard or keypad. $keys names the bound host keys, $panel the panel that opens on click. Room: ~50 characters.
shell-chip-start-keys = Teclas para iniciar · { $keys } · { $panel }
# Context: Same chip in a narrow window or with no host binding. $panel is the clickable panel's name. Room: ~30 characters.
shell-chip-start-keys-short = Iniciar · { $panel }
# Context: Tooltip and screen reader description of the start keys chip. Room: two sentences.
shell-chip-start-keys-description = Selecione para pressionar uma tecla com o mouse. Veja todas as teclas em Configurações → Controles.
# Context: Status line chip while the game is paused. Room: ~10 characters.
shell-chip-paused = Pausado
# Context: Description of the Paused chip. Room: one sentence.
shell-chip-paused-description = O jogo está pausado.
# Context: Description of the status line chip Waiting (shell-compare-waiting) under one of two machines that run side by side. Room: one sentence.
shell-chip-waiting-description = Esta tela espera enquanto a outra roda.
# Context: Last status line chip of a narrow bar; $count is how many more chips had no room. Its tooltip lists them. Room: ~4 characters.
shell-chip-more = +{ $count }
# Context: Status line chip: the emulation speed; $percent is a whole percentage with its sign ("98 %"). Room: ~12 characters.
shell-chip-speed = Velocidade { $percent }
# Context: Description of the speed chip at full speed; $percent as in the chip. Room: one sentence.
shell-chip-speed-full-description = Rodando a { $percent }, velocidade total.
# Context: Description of the speed chip below full speed; $percent as in the chip. Room: one sentence.
shell-chip-speed-slow-description = Rodando a { $percent }, abaixo da velocidade total.
# Context: Status line chip, Developer view, while the speed is not measured yet. Room: ~10 characters.
shell-chip-speed-measuring = Velocidade …
# Context: Description of the Speed … chip. Room: one sentence.
shell-chip-speed-measuring-description = Medindo a velocidade.
# Context: Status line chip while no sound plays. Room: ~16 characters.
shell-chip-audio-muted = Áudio mudo
# Context: Description of Audio muted when sound playback is off. Room: one sentence.
shell-chip-audio-off-description = A reprodução de áudio está desligada.
# Context: Description of Audio muted under one of two machines that run side by side, while only the other one is heard. Room: one sentence.
shell-chip-audio-other-screen-description = Sem som: o áudio está na outra tela.
# Context: Description of Audio muted while rewinding. Room: one sentence.
shell-chip-audio-rewind-description = O áudio fica em silêncio ao retroceder.
# Context: Description of Audio muted while paused or starting. Room: one sentence.
shell-chip-audio-paused-description = O áudio fica em silêncio durante a pausa ou o início.
# Context: Status line chip while the sound is slowed to follow a slow game. Room: ~16 characters.
shell-chip-audio-slowed = Áudio lento
# Context: Description of Audio slowed. Room: one sentence.
shell-chip-audio-slowed-description = O áudio foi desacelerado para acompanhar, então soa mais grave.
# Context: Status line chip while the sound settles after the game is back to speed. Room: ~16 characters.
shell-chip-audio-recovering = Áudio normalizando
# Context: Description of Audio recovering. Room: one sentence.
shell-chip-audio-recovering-description = A velocidade do jogo voltou ao normal. O áudio está se ajustando.
# Context: Status line chip while the sound runs faster with a fast game. Room: ~16 characters.
shell-chip-audio-sped-up = Áudio acelerado
# Context: Description of Audio sped up. Room: one sentence.
shell-chip-audio-sped-up-description = O áudio roda mais rápido com o jogo, então soa mais agudo.
# Context: Status line chip, Developer view, while sound plays normally. Room: ~16 characters.
shell-chip-audio-on = Áudio ligado
# Context: Description of Audio on. Room: one sentence.
shell-chip-audio-on-description = O áudio está tocando.
# Context: Status line chip while the disc tray is open. Room: ~12 characters.
shell-chip-tray-open = Bandeja aberta
# Context: Status line chip while the Famicom Disk System disk is ejected. Room: ~16 characters.
shell-chip-disk-ejected = Disco ejetado
# Context: Status line chip when the LaserDisc picture cannot be decoded. Room: ~32 characters.
shell-chip-laserdisc-video = Vídeo do LaserDisc indisponível
# Context: Description of the LaserDisc video chip. Room: one sentence.
shell-chip-laserdisc-video-description = Não foi possível decodificar a imagem do LaserDisc solicitada.

## Where a cartridge board reading came from: the board chip's $source (UX-B1).

# Context: $source of the board chip: read from the cartridge's configuration files. Room: ~20 characters.
shell-board-source-cartridge-files = Arquivos do cartucho
# Context: $source of the board chip: a board with no mapper. Room: ~20 characters.
shell-board-source-linear = Linear simples
# Context: $source of the board chip: guessed from the cartridge's header. Room: ~20 characters.
shell-board-source-header = Deduzida do cabeçalho
# Context: $source of the board chip: an unverified board. Room: ~20 characters.
shell-board-source-unverified = Não verificada
# Context: $source of the board chip: the save hardware is unknown, so saves are off. Room: ~20 characters.
shell-board-source-save-disabled = Saves desativados
# Context: $source of the board chip: a known exception in the catalogue. Room: ~20 characters.
shell-board-source-exception = Exceção conhecida
# Context: $source of the board chip: a verified board revision. Room: ~20 characters.
shell-board-source-revision = Revisão verificada
# Context: $source of the board chip: chosen by the player in the game's settings. Room: ~20 characters.
shell-board-source-explicit = Explícita
# Context: $source of the scheme chip: named by the cartridge catalogue. Room: ~20 characters.
shell-board-source-catalogue = Catálogo
# Context: $source of the scheme chip: named by the file's name. Room: ~20 characters.
shell-board-source-file-name = Nome do arquivo
# Context: $source of the scheme chip: read from the cartridge image. Room: ~20 characters.
shell-board-source-detected = Detectado
# Context: $source of the board chip's description, lowercase, after "Cartridge board: <board>,". Room: one clause.
shell-board-source-cartridge-files-description = identificada pelos arquivos de configuração do cartucho
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-linear-description = placa linear simples
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-header-description = deduzida do cabeçalho do cartucho
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-unverified-description = placa não verificada, usando as regras comuns do cabeçalho
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-save-disabled-description = hardware de save desconhecido — saves desativados
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-exception-description = corresponde a uma exceção de placa conhecida
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-revision-description = corresponde a uma revisão de placa verificada
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-explicit-description = escolhida nas configurações deste jogo
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-catalogue-description = indicada pelo catálogo de cartuchos
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-file-name-description = indicada pelo nome do arquivo
# Context: $source of the board chip's description, lowercase. Room: one clause.
shell-board-source-detected-description = lida da imagem do jogo

## RetroAchievements status line pill (UX-B1). RA abbreviates RetroAchievements, a service's name.

# Context: Status line pill while signed out of RetroAchievements. Room: ~20 characters.
shell-ra-pill-signed-out = RA: Desconectado
# Context: Status line pill while connecting to RetroAchievements. Room: ~20 characters.
shell-ra-pill-connecting = RA: Conectando
# Context: Status line pill in Softcore mode (achievements with save states allowed). Room: ~20 characters.
shell-ra-pill-softcore = RA: Softcore
# Context: Status line pill in Hardcore mode (no save states or rewind). Room: ~20 characters.
shell-ra-pill-hardcore = RA: Hardcore
# Context: Status line pill when this session cannot earn Hardcore achievements. Room: ~20 characters.
shell-ra-pill-ineligible = RA: Inelegível
# Context: Status line pill while RetroAchievements cannot be reached. Room: ~20 characters.
shell-ra-pill-offline = RA: Offline
# Context: Status line pill with the game's Rich Presence line; $pill is one of the pills above, $presence the game's own text, never translated. Room: ~60 characters.
shell-ra-pill-presence = { $pill } · { $presence }
# Context: Tooltip of the RA: Signed out pill. Room: one line.
shell-ra-signed-out-description = Desconectado do RetroAchievements. Clique para abrir Conquistas.
# Context: Tooltip of the RA: Connecting pill. Room: one line.
shell-ra-connecting-description = Conectando ao RetroAchievements. Clique para abrir Conquistas.
# Context: Tooltip of the RA: Softcore pill. Room: one line.
shell-ra-softcore-description = O modo Softcore do RetroAchievements está ativo. Clique para abrir Conquistas.
# Context: Tooltip of the RA: Hardcore pill. Room: one line.
shell-ra-hardcore-description = O modo Hardcore do RetroAchievements está ativo. Clique para abrir Conquistas.
# Context: Tooltip of the RA: Ineligible pill. Room: one line.
shell-ra-ineligible-description = Esta sessão não é elegível para o modo Hardcore do RetroAchievements. Clique para abrir Conquistas.
# Context: Tooltip of the RA: Offline pill. Room: one line.
shell-ra-offline-description = O RetroAchievements está offline. Clique para abrir Conquistas.
# Context: Line of the RetroAchievements pill's tooltip; $presence is the game's own Rich Presence text, never translated. Room: one line.
shell-ra-rich-presence = Rich Presence: { $presence }

## Notices over the picture and the guest diagnostic toast (UX-B1).

# Context: Button of the notice after a screenshot: opens its folder. Room: ~16 characters.
shell-notice-show-in-folder = Mostrar na pasta
# Context: Button of the notice after a movie was saved: puts the path of the file on the clipboard. Room: ~16 characters.
shell-notice-copy-path = Copiar caminho
# Context: Line of the Developer view's guest diagnostic toast, before Copy prompt. The prompt itself stays in English on purpose. Room: one line.
shell-guest-prompt-offer = O { -product-name } pode escrever um prompt pedindo ao seu assistente de IA que corrija isso.
# Context: Button of the guest diagnostic toast: copies an English prompt for an AI assistant. Room: ~16 characters.
shell-guest-copy-prompt = Copiar prompt
# Context: Button of the guest diagnostic toast that hides it; the note stays in the game's Details. Room: ~10 characters.
shell-guest-close = Fechar
# Context: Chip of the guest diagnostic toast for two seconds after Copy prompt. Room: ~10 characters.
shell-guest-copied = Copiado

## State slots dialog (UX-B1).

# Context: State slots dialog line when no slot holds a save. Room: one line.
shell-slots-empty = Nenhum estado salvo ainda.
# Context: State slots dialog, quiet line under "No saved states yet.". Room: one line.
shell-slots-empty-help = Escolha um slot e salve o estado atual.
# Context: Row of the state slot list for a slot with a save; $slot is its number. Room: ~18 characters.
shell-slots-row-saved = Slot { $slot } · Salvo
# Context: Row of the state slot list for an empty slot; $slot is its number. Room: ~18 characters.
shell-slots-row-empty = Slot { $slot } · Vazio
# Context: State slots dialog button that loads the selected slot. Room: ~10 characters.
shell-slots-load = Carregar
# Context: State slots dialog button that saves to the selected slot. Room: ~10 characters.
shell-slots-save = Salvar
# Context: State slots dialog button that closes it. Room: ~10 characters.
shell-slots-close = Fechar
# Context: State slots dialog question before replacing a save; $slot is the slot's number. Room: one line.
shell-slots-replace-question = O slot { $slot } já tem um save. Substituir?
# Context: State slots dialog button that replaces the save after the question. Room: ~10 characters.
shell-slots-replace = Substituir
# Context: What a screen reader says for the picture of a saved state. Read by screen readers only.
shell-slots-thumbnail = Miniatura do jogo salvo
# Context: Placeholder in the picture frame of the State slots dialog for a slot without a picture. Room: ~16 characters.
shell-slots-no-preview = Sem prévia
# Context: State slots dialog: when the selected slot was saved; $saved is a date or "2 hours ago", already formatted. Room: one line.
shell-slots-saved-at = Salvo { $saved }
# Context: State slots dialog, quiet line: the frame the save was made at; $field is a count of fields (half frames). Room: one line.
shell-slots-field = Campo { $field }

## Compare view (UX-B1). Screen 1 is the running game, screen 2 the second game beside it.

# Context: What a screen reader says for the status bar under one of the two pictures; $screen is 1 or 2. Read by screen readers only.
shell-compare-status = Status da tela { $screen }
# Context: What a screen reader says for the compare view's middle column. Read by screen readers only.
shell-compare-region = Comandos de comparação
# Context: Name and tooltip of the screen button of the screen that has the controllers and audio; $screen is 1 or 2. Room: one line.
shell-compare-activate-active = Tela { $screen }: está com os controles e o áudio
# Context: Name and tooltip of the screen button that gives that screen the controllers and audio; $screen is 1 or 2. Room: one line.
shell-compare-activate = Tela { $screen }: dar a ela os controles e o áudio
# Context: Name and tooltip of a compare button; $screen is 1 or 2, $slot the selected slot's number. Room: one line.
shell-compare-load = Tela { $screen }: Carregar estado do slot { $slot }
# Context: Name and tooltip of a compare button; $screen is 1 or 2, $slot the selected slot's number. Room: one line.
shell-compare-save = Tela { $screen }: Salvar estado no slot { $slot }
# Context: Name and tooltip of a compare button held to rewind; $screen is 1 or 2. Room: one line.
shell-compare-rewind = Tela { $screen }: Retroceder (segurar)
# Context: Name and tooltip of a compare button that runs one frame; $screen is 1 or 2. Room: one line.
shell-compare-step = Tela { $screen }: Avançar um quadro
# Context: Name and tooltip of a compare button that lets a paused screen run; $screen is 1 or 2. Room: one line.
shell-compare-resume = Tela { $screen }: Continuar
# Context: Name and tooltip of a compare button that pauses a screen; $screen is 1 or 2. Room: one line.
shell-compare-pause = Tela { $screen }: Pausar
# Context: Name and tooltip of the Sync controllers button while it is on. Room: one line.
shell-compare-sync-on = Sincronizar controles: as duas telas recebem os controles
# Context: Name and tooltip of the Sync controllers button while it is off. Room: one line.
shell-compare-sync-off = Sincronizar controles: só a tela selecionada recebe os controles
# Context: Name and tooltip of the compare button that chooses another second game. Room: one line.
shell-compare-change-game = Escolher outro jogo para a tela 2…
# Context: Name and tooltip of the compare button that ends the comparison. Room: one line.
shell-compare-leave = Sair da comparação: fechar a tela 2
# Context: Tooltip of a disabled compare Rewind button. Room: one line.
shell-compare-no-rewind = Esta sessão ainda não tem histórico para retroceder.
# Context: Name and tooltip of the Lock time button while it is on. While locked, both games run on one shared timeline and pause, rewind and save together. Room: one line.
shell-compare-lock-on = Travar o tempo: os dois jogos seguem a mesma linha do tempo
# Context: Name and tooltip of the Lock time button while it is off. Room: one line.
shell-compare-lock-off = Travar o tempo: cada jogo corre por conta própria
# Context: Name and tooltip of the screen button of the screen that has the controllers, while time is locked; $screen is 1 or 2. Room: one line.
shell-compare-takes-pads = Tela { $screen }: está com os controles
# Context: Name and tooltip of the screen button that gives that screen the controllers, while time is locked; $screen is 1 or 2. Room: one line.
shell-compare-give-pads = Tela { $screen }: dar a ela os controles
# Context: Name and tooltip of the button that gives each screen a player of its own, while it is on. Room: one line.
shell-compare-each-on = Um controle para cada: jogador 1 na tela 1, jogador 2 na tela 2
# Context: Name and tooltip of the button that gives each screen a player of its own, while it is off. Room: one line.
shell-compare-each-off = Um controle para cada: dar a tela 2 ao jogador 2
# Context: Name and tooltip of the button that makes one screen wait while the other plays, to line both games up; $screen is 1 or 2. Room: one line.
shell-compare-hold = Tela { $screen }: esperar enquanto a outra joga
# Context: Name and tooltip of the same button while that screen waits; $screen is 1 or 2. Room: one line.
shell-compare-release = Tela { $screen }: esperando, deixar jogar de novo
# Context: Name and tooltip of the button that runs one frame of one screen while the other stands still; $screen is 1 or 2. Room: one line.
shell-compare-advance = Tela { $screen }: Avançar só esta por um quadro
# Context: Tooltip of a disabled button that only works while both games are paused. Room: one line.
shell-compare-needs-pause = Pause primeiro.
# Context: Tooltip of a disabled button, and a short notice, in the moment after time is locked while both games return to where they were. Room: one line.
shell-compare-rejoining = Os dois jogos ainda estão voltando para onde estavam.
# Context: Name and tooltip of the Same clock button while it is on. Both games have a clock of their own, as in a cartridge. Room: one line.
shell-compare-clock-on = Mesmo relógio: mudar o relógio de um jogo muda o dos dois
# Context: Name and tooltip of the Same clock button while it is off. Turning it on sets both clocks. Room: one line.
shell-compare-clock-off = Mesmo relógio: ajustar os relógios dos dois jogos para a hora deste computador
# Context: Tooltip of the disabled Same clock button, and a short notice when a clock could not be changed, while one screen waits. Room: one line.
shell-compare-clock-waits = Uma tela está esperando. Deixe-a jogar de novo primeiro, para que os dois relógios possam mudar.
# Context: Message while two games run beside each other with the Same clock button on: one game took a change of the clock and the other did not, so the button went off; $screen is 1 or 2. Room: a paragraph.
shell-compare-clock-apart = O relógio da tela { $screen } não aceitou a mudança, então os dois jogos não usam mais o mesmo relógio.
# Context: Name and tooltip of the pause button for both games while time is locked. Room: one line.
shell-compare-both-pause = As duas telas: Pausar
# Context: Name and tooltip of the pause button for both games while they are paused. Room: one line.
shell-compare-both-resume = As duas telas: Continuar
# Context: Name and tooltip of a button held to rewind both games together. Room: one line.
shell-compare-both-rewind = As duas telas: Retroceder (segurar)
# Context: Name and tooltip of the button that loads both games from one slot; $slot is its number. Room: one line.
shell-compare-both-load = As duas telas: Carregar estado do slot { $slot }
# Context: Name and tooltip of the button that saves both games to one slot; $slot is its number. Room: one line.
shell-compare-both-save = As duas telas: Salvar estado no slot { $slot }
# Context: Tooltip of the disabled load button: the two games have no save together in that slot. Room: one line.
shell-compare-slot-empty = Estes dois jogos ainda não têm um save juntos neste slot.
# Context: Label over the picture of a screen that waits while the other one plays. Room: ~12 characters.
shell-compare-waiting = Esperando
# Context: Label and accessible name of the slider that fades between the sound of the two screens. Room: ~20 characters.
shell-compare-balance = Equilíbrio do som
# Context: Label at the slider end where only screen 1 is heard. Room: ~12 characters.
shell-compare-balance-one = Tela 1
# Context: Label at the slider end where only screen 2 is heard. Room: ~12 characters.
shell-compare-balance-two = Tela 2
# Context: Button that puts the sound slider back in the middle: screen 1 in the left speaker, screen 2 in the right one. Room: ~12 characters.
shell-compare-balance-split = Dividir

## Performance panel, Developer view (UX-B1). Numbers arrive formatted.

# Context: Heading of the performance panel. Room: ~20 characters.
shell-performance-title = Desempenho
# Context: Performance panel: the emulation speed; $percent is a whole number. Room: ~16 characters.
shell-performance-speed = { $percent }% de velocidade
# Context: Performance panel: the time one field may take; $ms has two decimals. Room: ~20 characters.
shell-performance-budget = orçamento de { $ms } ms
# Context: Performance panel: audio buffer use; $queued and $capacity are sample counts, $underruns a count. Room: one line.
shell-performance-audio = Áudio   { $queued } / { $capacity } amostras · { $underruns } underruns
# Context: Performance panel, quiet line: CPU instructions per field from the Linux performance counters; $thousands is in thousands. Linux PMU is a technical name. Room: one line.
shell-performance-host-instructions = Linux PMU · { $thousands }k instr / campo simples
# Context: Performance panel, quiet line: timings are measured by the host's clock. Room: one line.
shell-performance-wall-time = Tempo real do host
# Context: Performance panel, Mega LD: core time per field. Room: ~16 characters.
shell-performance-mld-core = Núcleo / campo
# Context: Performance panel, Mega LD: the 95th percentile of the compositor's time. Room: ~16 characters.
shell-performance-mld-compositor = Compositor p95
# Context: Performance panel, Mega LD: video frames not decoded in time; $count is a count. Room: one line.
shell-performance-mld-decode-misses = Falhas de decodificação   { $count }
# Context: Performance panel, Mega LD: video frames ready ahead of time; $count is a count. Room: one line.
shell-performance-mld-prefetch-hits = Acertos de pré-busca   { $count }
# Context: Performance panel section heading: time per emulated chip. Room: one line.
shell-performance-components = Orçamento do quadro por componente
# Context: Performance panel line before the first measured field. Room: one line.
shell-performance-waiting = Aguardando um campo…
# Context: Performance panel, quiet line; $fields is how many fields were sampled. Room: one line.
shell-performance-mean = Média de { $fields } campos amostrados · thread do núcleo
# Context: Performance panel, quiet line: what the percentages are of. Room: one line.
shell-performance-percent-note = Percentual do campo medido + espera do núcleo
# Context: Performance panel, one chip's time; $ms has two decimals, $percent is padded to three places. Room: ~16 characters, monospaced.
shell-performance-row = { $ms } ms  { $percent }%
# Context: Performance panel, collapsible section: work counts per field. Room: one line.
shell-performance-work = Trabalho por campo amostrado
# Context: Performance panel section heading: the presenter thread's timings. Room: one line.
shell-performance-presenter = Thread do apresentador (sobrepõe a espera do núcleo)
# Context: Performance panel button that records 120 seconds of performance data. Room: ~16 characters.
shell-performance-record = Gravar
# Context: Performance panel button that stops the recording. Room: ~16 characters.
shell-performance-stop-recording = Parar gravação
# Context: Performance panel, quiet line: the latest frame interval; $ms has one decimal. Room: one line.
shell-performance-frame-interval = Intervalo entre quadros   { $ms } ms
# Context: Performance panel reading; $name is a measurement's name, $ms has two decimals. Room: one line.
shell-performance-reading = { $name }   { $ms } ms
# Context: Performance panel reading without a measurement; $name is the measurement's name. n/a means not available. Room: one line.
shell-performance-reading-na = { $name }   n/d

## Cheats panel (UX-B1).

# Context: Heading of the cheats panel. Room: ~20 characters.
shell-cheats-title = Trapaças
# Context: Cheats panel line for a system without a cheat engine. Room: two lines.
shell-cheats-unsupported = Ainda não há trapaças para este sistema.
# Context: Cheats panel line for a session without a cartridge. ROM and RAM codes are the two kinds of codes. Room: two lines.
shell-cheats-no-rom = Códigos de ROM não estão disponíveis nesta sessão (sem cartucho). Códigos de RAM continuam valendo.
# Context: Cheats panel heading of the form that adds a code. Room: ~20 characters.
shell-cheats-add-title = Adicionar código
# Context: Placeholder of the cheat name field. "Infinite rings" is an example cheat name. Room: ~36 characters.
shell-cheats-name-hint = Nome, por exemplo Anéis infinitos
# Context: Placeholder of the cheat code field. $code is an example code. Room: ~36 characters.
shell-cheats-code-hint = Código, por exemplo { $code }
# Context: Cheat code format: Game Genie, a product name, normally kept. Room: ~20 characters.
shell-cheats-kind-game-genie = Game Genie
# Context: Cheat code format: Pro Action Replay, a product name, normally kept. Room: ~20 characters.
shell-cheats-kind-par = Pro Action Replay
# Context: Cheat code format: a code that writes the console's RAM. Room: ~20 characters.
shell-cheats-kind-ram = Código de RAM
# Context: Cheats panel code format for Game Boy Advance: the device is detected from the code. Room: ~32 characters.
shell-cheats-kind-gba-auto = GameShark / CodeBreaker (auto)
# Context: Cheats panel code format; a product name. Room: ~32 characters.
shell-cheats-kind-code-breaker = CodeBreaker
# Context: Cheats panel code format; a product name. Room: ~32 characters.
shell-cheats-kind-action-replay-v1 = Action Replay v1/v2
# Context: Cheats panel code format; a product name. Room: ~32 characters.
shell-cheats-kind-action-replay-v3 = Action Replay v3
# Context: Cheats panel code format; a product name. Room: ~32 characters.
shell-cheats-kind-action-replay-v1-raw = Action Replay v1/v2 puro
# Context: Cheats panel code format; a product name. Room: ~32 characters.
shell-cheats-kind-action-replay-v3-raw = Action Replay v3 puro
# Context: Cheats panel code format: a raw cartridge patch. Room: ~24 characters.
shell-cheats-kind-rom = Patch de ROM
# Context: Placeholder of the multi-line code box for Game Boy Advance. Room: ~32 characters.
shell-cheats-list-hint = Um código por linha
# Context: Cheats panel button that adds the code typed above. Room: ~16 characters.
shell-cheats-add = Adicionar código
# Context: Cheats panel, quiet line at the bottom. SHA-1 is a checksum's name. Room: two lines.
shell-cheats-footer = Trapaças ativadas valem a partir do próximo campo. Seus códigos ficam salvos com este jogo, pelo SHA-1 da ROM.
# Context: Cheats panel line when no cheat is listed. Room: one line.
shell-cheats-empty = Ainda não há trapaças conhecidas para este jogo.
# Context: Cheats panel, quiet line under "No cheats are known for this game yet.". Room: two lines.
shell-cheats-empty-help = Os códigos do banco de dados de jogos aparecem aqui. Você também pode adicionar os seus abaixo.
# Context: Button beside a code the player added: deletes it. Room: ~10 characters.
shell-cheats-remove = Remover
# Context: Tooltip of Remove. Room: one line.
shell-cheats-remove-hint = Apagar este código deste jogo
# Context: Error under the add form when the name is empty. Room: one line.
shell-cheats-error-no-name = Dê um nome ao código.
# Context: Error under the add form for a ROM code in a session without a cartridge. Room: one line.
shell-cheats-error-no-rom = Códigos de ROM não estão disponíveis nesta sessão.
# Context: Error under the add form for a RAM code in a session that cannot apply one. Room: one line.
shell-cheats-error-no-ram = Códigos de RAM não estão disponíveis nesta sessão.

## Supercharger cassette deck (Atari 2600) (UX-B1).

# Context: What a screen reader says for the tape deck bar under the picture. Read by screen readers only.
shell-tape-region = Toca-fitas
# Context: Label at the start of the tape deck bar. Room: ~8 characters.
shell-tape-label = Fita
# Context: Tape deck button and Tape menu item: starts reading the tape. Room: ~10 characters.
shell-tape-play = Tocar
# Context: Tape deck button and Tape menu item: stops the tape. Room: ~10 characters.
shell-tape-stop = Parar
# Context: Tape deck button and Tape menu item: goes back to the tape's start. Room: ~10 characters.
shell-tape-rewind = Rebobinar
# Context: What a screen reader says for the tape deck's Play button, told apart from the toolbar's. Read by screen readers only.
shell-tape-play-name = Tocar fita
# Context: What a screen reader says for the tape deck's Stop button. Read by screen readers only.
shell-tape-stop-name = Parar fita
# Context: What a screen reader says for the tape deck's Rewind button. Read by screen readers only.
shell-tape-rewind-name = Rebobinar fita
# Context: Tooltip of the tape deck's Play button. Room: one line.
shell-tape-play-hint = Começa a ler a fita.
# Context: Tooltip of the tape deck's Stop button. Room: one line.
shell-tape-stop-hint = Para a fita onde ela está.
# Context: Tooltip of the tape deck's Rewind button. Room: one line.
shell-tape-rewind-hint = Para e volta ao início da fita.
# Context: Label before the numbered load buttons of a tape that holds several loads. Room: ~8 characters.
shell-tape-load-label = Carga
# Context: What a screen reader says for a numbered load button; $load is its number, $loads how many there are. Read by screen readers only.
shell-tape-load-name = Carga { $load } de { $loads }
# Context: Tooltip of a numbered load button; $load is its number, $loads how many there are. Room: one line.
shell-tape-load-hint = Carga { $load } de { $loads }. Vai para o início desta carga.
# Context: Tape deck: the head's position; $position and $length are minutes:seconds. Room: ~16 characters.
shell-tape-progress = { $position } de { $length }
# Context: Tape deck line while the game waits for any load. Room: one line.
shell-tape-waiting = O jogo está esperando uma carga. Escolha uma e pressione Tocar.
# Context: Tape deck line while the game waits for one load; $id is the load's number on the tape. Room: one line.
shell-tape-waiting-id = O jogo pediu a carga com ID { $id }. Escolha-a e pressione Tocar.
# Context: Console menu submenu with the tape deck's controls. Room: ~10 characters.
shell-menu-tape = Fita
# Context: Radio item of the Tape submenu; $load is the load's number. Room: ~10 characters.
shell-menu-tape-load = Carga { $load }

## Atari 2600 and 7800 console switches (UX-B1). Game Reset, Reset, Select and Pause are printed on the console; keep them as the console's own words where a translation exists.

# Context: What a screen reader says for the console switches bar under the picture. Read by screen readers only.
shell-console-region = Chaves do console
# Context: Label at the start of the console switches bar. Room: ~10 characters.
shell-console-label = Console
# Context: Tooltip of the console bar's Power button. Room: one line.
shell-console-power-hint = Desliga e liga o console de novo.
# Context: Tooltip of the momentary Game Reset and Select buttons. Room: one line.
shell-console-press-hint = Pressione e solte.
# Context: Tooltip of a switch the SECAM console does not wire. Room: one line.
shell-console-secam = Um console SECAM ignora esta chave.
# Context: Console switch name: the momentary Game Reset switch. Room: ~12 characters.
shell-console-game-reset = Game Reset
# Context: Console switch name: the Atari 7800's momentary Reset button. Room: ~12 characters.
shell-console-reset = Reset
# Context: Console switch name: the Atari 7800's momentary Pause button, read by the game. Room: ~12 characters.
shell-console-pause = Pause
# Context: Tooltip of the Atari 7800's Pause button. Room: one line.
shell-console-pause-hint = Pressione e solte. O jogo decide o que este botão faz.
# Context: Console switch name: the momentary Select switch. Room: ~12 characters.
shell-console-select = Select
# Context: Console switch name: TV type, Color or black and white. Room: ~16 characters.
shell-console-tv-type = Tipo de TV
# Context: Console switch name: the left player's difficulty. Room: ~16 characters.
shell-console-left-difficulty = Dificuldade esq.
# Context: Console switch name: the right player's difficulty. Room: ~16 characters.
shell-console-right-difficulty = Dificuldade dir.
# Context: Position of the TV type switch: colour picture. Room: ~6 characters on a button.
shell-console-color = Cor
# Context: Position of the TV type switch: black and white picture. Room: ~6 characters on a button.
shell-console-bw = P&B
# Context: Position A of a difficulty switch, as printed on the console. Room: ~3 characters on a button.
shell-console-a = A
# Context: Position B of a difficulty switch, as printed on the console. Room: ~3 characters on a button.
shell-console-b = B
# Context: Position A of a difficulty switch in a tooltip or menu: the harder setting. Room: ~16 characters.
shell-console-a-pro = A (Pro)
# Context: Position B of a difficulty switch in a tooltip or menu: the easier setting. Room: ~16 characters.
shell-console-b-amateur = B (Amador)
# Context: What a screen reader says for one position button; $switch is the switch's name, $position the position. Read by screen readers only.
shell-console-switch-position = { $switch } { $position }
# Context: Tooltip of a position button; $switch is the switch's name, $position the position's name. Room: one line.
shell-console-flip-hint = { $switch } { $position }. Vire a chave.
# Context: A console tooltip followed by its key; $what is the tooltip's sentence, $key the key, never translated. Room: one line.
shell-console-shortcut-hint = { $what } Atalho: { $key }.

## Who the interface is for (UX-B1).

# Context: Name of the Player view in the view selectors. Room: ~12 characters.
shell-audience-player = Jogador
# Context: Name of the Developer view in the view selectors. Room: ~12 characters.
shell-audience-developer = Desenvolvedor
# Context: First-run answer to "How will you use TopEmu?": the Player view. Room: ~24 characters.
shell-audience-play-games = Jogar
# Context: First-run answer to "How will you use TopEmu?": the Developer view. Room: ~24 characters.
shell-audience-make-games = Criar ou depurar jogos

## Hosted libretro cores: menu, command palette and status bar (E3.8-2).

# Context: Game menu item and command palette row: pick a ROM and open it with a hosted libretro core. Room: ~32 characters.
shell-menu-open-with-libretro = Abrir com núcleo libretro…
# Context: Settings menu item and command palette row: open Settings on the Libretro cores page. Room: ~24 characters.
shell-menu-libretro-cores = Núcleos Libretro…
# Context: Status line chip while a hosted libretro core is running without a version string; $name is the core's name. Room: ~28 characters.
shell-chip-hosted-core = Núcleo: { $name }
# Context: Status line chip while a hosted libretro core is running; $name is the core's name, $version its version. Room: ~36 characters.
shell-chip-hosted-core-version = Núcleo: { $name } { $version }
# Context: Tooltip and screen reader description of the hosted core chip without a version; $name is the core's name. Room: one sentence.
shell-chip-hosted-core-description = Executando no núcleo libretro { $name }.
# Context: Tooltip and screen reader description of the hosted core chip; $name is the core's name, $version its version. Room: one sentence.
shell-chip-hosted-core-version-description = Executando no núcleo libretro { $name } { $version }.
# Context: Hosted core chip tooltip appending a serialization note; $base is the description sentence above, $note is the host note. Room: two sentences.
shell-chip-hosted-core-serialization = { $base } { $note }

## PC-FX audio and CD debugger
# Context: Debugger panel name, in the panel menu and on its tab: the PC-FX sound chip. A hardware name. Room: ~16 characters.
shell-pcfx-audio = SoundBox
# Context: Debugger panel name, in the panel menu and on its tab: the PC-FX disc drive and its KING controller. Room: ~16 characters.
shell-pcfx-cd = CD do KING
# Context: KING CD debugger panel, value of the phase row: the SCSI data-out phase, host to drive. Also used by the PC Engine CD panel. Room: ~20 characters.
shell-pcfx-data-out = Saída de dados
# Context: KING CD debugger panel, value of the phase row: the SCSI message-out phase, host to drive. Also used by the PC Engine CD panel. Room: ~20 characters.
shell-pcfx-message-out = Saída de mensagens
# Context: KING CD debugger panel, value of the CD-DA row: audio playback is in fast scan. Also used by the PC Engine CD panel. Room: ~16 characters.
shell-pcfx-scanning = Em busca
# Context: SoundBox debugger panel, row label for two numbers: clocks to the next ADPCM nibble and the next tick of the base rate, both in half clocks. Room: ~48 characters.
shell-pcfx-adpcm-timing = Contagem regressiva do nibble / próximo pulso base (meios ciclos)
# Context: SoundBox debugger panel, row label for a running count of the ADPCM words read from memory. Room: ~28 characters.
shell-pcfx-adpcm-words = Palavras ADPCM lidas
# Context: SoundBox debugger panel, row label of one ADPCM channel: the word being decoded and which 4-bit part of it comes next. Room: ~32 characters.
shell-pcfx-adpcm-word-nibble = Palavra no buffer / próximo nibble
# Context: SoundBox debugger panel, row label of one ADPCM channel: the change still to be applied to the output and the base ticks left to apply it. Room: ~36 characters.
shell-pcfx-adpcm-step = Incremento pendente / pulsos base restantes
# Context: KING CD debugger panel, row label: the next audio sector to play, as a block number and as minutes, seconds and frames. Keep LBA and MSF. Room: ~36 characters.
shell-pcfx-next-audio = Próximo setor de áudio (LBA / MSF)
# Context: KING CD debugger panel, row label: the next data sector to read, as a block number, as a disc time, and the clocks until it arrives. Keep LBA and MSF. Room: ~48 characters.
shell-pcfx-next-read = Próximo setor de dados (LBA / MSF / ciclos restantes)
# Context: KING CD debugger panel, row label: the position of the current sample inside its audio sector. Room: ~28 characters.
shell-pcfx-cd-sample = Índice da amostra de CD-DA
# Context: KING CD debugger panel, heading above the bytes and name of the last SCSI command. Room: ~32 characters.
shell-pcfx-cdb = Bytes do comando SCSI
# Context: KING CD debugger panel, title of a collapsible section listing the SCSI registers of the KING chip. Room: ~32 characters.
shell-pcfx-king-registers = Registradores SCSI do KING
# Context: SoundBox debugger panel, row label for two running counts: stereo CD audio samples received, and those that were not silence. Also in the KING CD panel. Room: ~36 characters.
shell-pcfx-cdda-pairs = Pares de CD-DA / pares diferentes de zero
# Context: KING CD debugger panel, row label for the drive's status byte and its sense (error) bytes. Room: ~28 characters.
shell-pcfx-scsi-status = Status / informações de erro SCSI

# Context: Debugger tab: PC Engine sound generator and ADPCM state. Chip names stay as they are. Room: ~20 characters.
shell-pce-audio = PSG / ADPCM
# Context: Debugger tab: PC Engine CD drive state. Product name. Room: ~20 characters.
shell-pce-cd = CD-ROM²
# Context: Note beside the channel mute boxes: muting changes what is heard, not the emulation. Room: one line.
shell-pce-listening = O mudo afeta apenas a reprodução.
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-channel = Canal { $n }
# Context: Checkbox: silence one sound channel. Room: ~12 characters.
shell-pce-mute = Silenciar
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-off = Desativado
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-dda = DAC direto
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-noise = Ruído
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-wave = Onda
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-psg-counter = Contador { $counter } · Período { $period }
# Context: Debugger, PC Engine sound generator panel: channel state. Room: ~30 characters.
shell-pce-wave-position = RAM de ondas [{ $position }] · { $wave }
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-playing = Reproduzindo
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-stopped = Parado
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-paused = Pausado
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-inactive = Inativo
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-pointers = Endereço / leitura / escrita
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-length = Comprimento
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-decoder = Preditor / índice do passo
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-nibble = Meio byte
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-low = Baixo
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-high = Alto
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-buffers = Buffer de leitura / escrita
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-adpcm-timing = Ciclo de leitura / escrita / DMA / fase
# Context: Debugger, PC Engine CD ADPCM panel: state name or row label. Room: ~30 characters.
shell-pce-adpcm-phase = Fase do decodificador
# Context: Checkbox that starts recording CD bus phases and data sectors. Room: ~44 characters.
shell-pce-cd-trace = Registrar fases do CD e setores de dados
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-toc = Índice do disco
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-commands = Comandos recentes
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-unknown-command = Comando desconhecido
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-phases = Histórico de fases
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-sectors = Histórico de setores de dados
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-sector-columns = Ciclo de referência · LBA · MSF · Resultado
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-sector-read = Lido
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-sector-unreadable = Ilegível
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-port = Porta
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-base = Base
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-offset = Deslocamento
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-increment = Incremento
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-address = Endereço
# Context: Debugger, PC Engine CD panel: recorded command, phase and sector history. Room: ~44 characters.
shell-pce-tick = Ciclo de referência
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-phase = Fase do barramento
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-position = Posição (LBA / MSF)
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-cd-sample = Amostra CD-DA / símbolo de subcódigo
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-disc = Disco
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-tray-open = Bandeja aberta
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-no-disc = Sem disco
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-bram = BRAM
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-locked = Bloqueada
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-unlocked = Desbloqueada
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-next-sector = Próximo setor de dados (LBA / MSF / ciclo)
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-queue = Setores restantes / bytes na FIFO
# Context: Debugger, PC Engine CD panel: drive or backup memory state. Room: ~36 characters.
shell-pce-fader = Registro do fader / ciclos restantes
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-track = Faixa
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-kind = Tipo
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-data = Dados
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-audio-track = Áudio
# Context: Debugger, PC Engine CD panel: disc table of contents. Room: ~20 characters.
shell-pce-lead-out = Fim do disco
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-bus-free = Barramento livre
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-command = Comando
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-busy = Ocupado
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-data-in = Entrada de dados
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-status = Estado
# Context: Debugger, PC Engine CD panel: phase of the SCSI bus. Room: ~20 characters.
shell-pce-message-in = Entrada de mensagens
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-arcade = Arcade Card
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-arcade-ram = RAM da Arcade Card
# Context: Debugger, PC Engine Arcade Card panel: title or port register label. Room: ~24 characters.
shell-pce-arcade-ports = Portas da Arcade Card

## Atari chip debugger pages (GTIA and POKEY).

# Context: GTIA page when the registers cannot be read. Room: one line.
shell-gtia-unavailable = Os visualizadores do GTIA não estão disponíveis neste corte.
# Context: GTIA page heading over the colour register swatches. Room: ~24 characters.
shell-gtia-colours = Registradores de cor
# Context: GTIA page heading over the player and missile table. Room: ~30 characters.
shell-gtia-objects = Players e mísseis
# Context: Column heading: the player or missile. Room: ~10 characters.
shell-gtia-object = Objeto
# Context: Column heading: horizontal position. Room: ~10 characters.
shell-gtia-position = Posição
# Context: Column heading: size multiplier. Room: ~10 characters.
shell-gtia-width = Largura
# Context: Column heading: graphics bits. Room: ~10 characters.
shell-gtia-graphics = Gráficos
# Context: Shown when the four missiles act as a fifth player. Room: one line.
shell-gtia-fifth = Os mísseis formam um quinto player.
# Context: Shown when overlapping players mix their colours. Room: one line.
shell-gtia-multicolour = Players sobrepostos misturam as cores.
# Context: GTIA page heading over the collision matrix. Room: ~24 characters.
shell-gtia-collisions = Colisões
# Context: GTIA page heading of the debug render. Room: ~24 characters.
shell-gtia-render = Renderização de depuração
# Context: Checkbox that turns the debug render on. Room: ~40 characters.
shell-gtia-render-show = Mostrar a renderização de depuração
# Context: Note under the debug render checkbox. Room: a paragraph.
shell-gtia-render-note = Uma imagem paralela com cores fixas por objeto. Nunca altera a imagem do jogo nem a emulação.
# Context: Debug render view choice: visible area only. Room: ~20 characters.
shell-gtia-render-window = Área visível
# Context: Debug render view choice: whole raster. Room: ~24 characters.
shell-gtia-render-raw = Todos os ciclos de cor
# Context: Shown before the first frame exists. Room: one line.
shell-gtia-render-waiting = Execute um campo para ver o quadro.
# Context: Debug render layer toggle. Room: ~20 characters.
shell-gtia-layer-background = Fundo
# Context: Debug render layer toggle for data of GTIA modes 9 and 11. Room: ~24 characters.
shell-gtia-layer-mode-data = Dados de modo GTIA
# Context: Legend of the debug render: blanked area. Room: ~20 characters.
shell-gtia-render-blank = Apagamento
# Context: Legend of the debug render: priority conflict drawn black by the chip. Room: ~24 characters.
shell-gtia-render-conflict = Conflito de prioridade
# Context: POKEY page when the chip cannot be read. Room: one line.
shell-pokey-unavailable = Os visualizadores do POKEY não estão disponíveis neste corte.
# Context: Heading of one sound channel; $number is 1 to 4. Room: ~16 characters.
shell-pokey-channel = Canal { $number }
# Context: Checkbox that silences a channel. Room: ~10 characters.
shell-pokey-mute = Mudo
# Context: Checkbox that plays only the chosen channels. Room: ~10 characters.
shell-pokey-solo = Solo
# Context: Note above the channels. Room: one line.
shell-pokey-mix-note = Mudo e solo afetam apenas a reprodução. Solo prevalece sobre mudo.
# Context: Button that clears mute and solo. Room: ~30 characters.
shell-pokey-reset = Limpar mudo e solo
# Context: Channel waveform: a plain square wave. Room: ~24 characters.
shell-pokey-tone-pure = Tom puro
# Context: Channel waveform: a square wave with gaps. Room: ~24 characters.
shell-pokey-tone-gated = Tom com porta
# Context: Channel waveform: noise from the 9 or 17 bit generator. Room: ~30 characters.
shell-pokey-noise-long = Ruído de polinômio longo
# Context: Channel waveform: noise from the 4 bit generator. Room: ~24 characters.
shell-pokey-noise-poly4 = Ruído de 4 bits
# Context: Channel holds its level without a waveform. Room: ~24 characters.
shell-pokey-volume-only = Somente volume
# Context: Channel volume and current output level, both 0 to 15. Room: one line.
shell-pokey-volume = Volume { $volume } · Saída { $level }
# Context: Channel divider clock and current count. Room: one line.
shell-pokey-clock = Clock { $clock } · Contador { $counter }
# Context: Value of the divider clock: the chip's own clock. Room: ~20 characters.
shell-pokey-clock-input = entrada do chip
# Context: Value of the divider clock: the paired channel. Room: ~20 characters.
shell-pokey-clock-linked = canal pareado
# Context: Channel is the low byte of a 16-bit pair. Room: one line.
shell-pokey-low-of-pair = Metade baixa de um par encadeado
# Context: Input clocks between two pulses of a channel. Room: one line.
shell-pokey-period = Período { $clocks } ciclos
# Context: POKEY page heading over the interrupt table. Room: ~24 characters.
shell-pokey-irq = Interrupções
# Context: Column heading: interrupt enabled. Room: ~12 characters.
shell-pokey-enabled = Habilitada
# Context: Column heading: interrupt waiting. Room: ~12 characters.
shell-pokey-pending = Pendente
# Context: POKEY page heading over the paddle inputs. Room: ~24 characters.
shell-pokey-pots = Entradas de potenciômetro
# Context: A pot input is still being measured. Room: ~14 characters.
shell-pokey-pot-tracking = contando
# Context: A pot input has crossed its threshold. Room: ~20 characters.
shell-pokey-pot-above = acima do limiar
# Context: POKEY page heading over keyboard and serial status. Room: ~40 characters.
shell-pokey-keyboard = Estado do teclado e da serial
# Context: Status flag set. Room: one line.
shell-pokey-framing-error = Erro de enquadramento serial
# Context: Status flag set. Room: one line.
shell-pokey-key-overrun = Estouro do teclado
# Context: Status flag set. Room: one line.
shell-pokey-serial-overrun = Estouro da serial
# Context: The serial input pin reads high. Room: one line.
shell-pokey-serial-high = Entrada serial em nível alto
# Context: Status flag set. Room: one line.
shell-pokey-shift-down = Shift pressionado
# Context: Status flag set. Room: one line.
shell-pokey-key-down = Uma tecla está pressionada
# Context: Status flag set. Room: one line.
shell-pokey-serial-busy = Entrada serial ocupada


## PC Engine debugger symbols and guest output

# Context: Button: run to the next source line. Room: ~20 characters.
shell-debugger-pce-step-source = Avançar uma linha
# Context: Tooltip of the button that runs to the next source line. Room: one line.
shell-debugger-pce-step-source-help = Executar até a próxima linha do código-fonte, entrando nas chamadas
# Context: Window title: text printed by the running PC Engine program. Room: ~40 characters.
shell-debugger-pce-console = Console de depuração do PC Engine
# Context: Placeholder of the breakpoint field; the words show the accepted forms. Room: ~40 characters.
shell-debugger-pce-break-hint = arquivo:linha, rótulo ou banco:deslocamento
# Context: Window title: names from the program's symbol file. Room: ~20 characters.
shell-debugger-pce-symbols = Símbolos
# Context: Placeholder of the symbol search field. Room: ~30 characters.
shell-debugger-pce-symbol-search = Nome, endereço ou arquivo
# Context: Symbol list: the search found nothing. Room: one line.
shell-debugger-pce-symbol-empty = Nenhum símbolo correspondente.
# Context: Button in the PC Engine symbol list. Room: ~24 characters.
shell-debugger-pce-symbol-listing = Ir para a listagem
# Context: Button in the PC Engine symbol list. Room: ~24 characters.
shell-debugger-pce-symbol-break = Definir ponto de interrupção
# Context: Button in the PC Engine symbol list. Room: ~24 characters.
shell-debugger-pce-symbol-memory = Abrir na memória
# Context: Button in the PC Engine debug console. Room: ~24 characters.
shell-debugger-pce-copy = Copiar tudo
# Context: Button in the PC Engine debug console. Room: ~24 characters.
shell-debugger-pce-clear = Limpar
# Context: Debug console: how many old lines were removed. Room: ~40 characters.
shell-debugger-pce-dropped = { $count } linhas descartadas
# Context: Debug console: shown while nothing was printed. Room: one line.
shell-debugger-pce-waiting = Aguardando a saída de depuração do PC Engine.
# Context: Debug console field: CPU address whose writes are printed. Room: ~24 characters.
shell-debugger-pce-print-address = Endereço de escrita
# Context: Button in the PC Engine debug console. Room: ~24 characters.
shell-debugger-pce-print-enable = Ativar regra de saída
# Context: Button in the PC Engine debug console. Room: ~24 characters.
shell-debugger-pce-print-disable = Desativar
# Context: Debug console: which address is printed; $address is hexadecimal. Room: one line.
shell-debugger-pce-print-active = Exibindo escritas em { $address }
# Context: Debug console: the typed address was not understood. Room: one line.
shell-debugger-pce-print-invalid = Digite um endereço hexadecimal da CPU ou banco:deslocamento.
# Context: One line of the debug console; $edge is a time and $text comes from the program. Room: one line.
shell-debugger-pce-console-line = [{ $edge } ciclos do PCE] { $text }
## PC Engine bus and IRQ timing.

# Context: PC Engine debugger timing panel label.
shell-pce-timing = Barramento / IRQ
# Context: PC Engine debugger timing panel label.
shell-pce-timing-record = Registrar tempos
# Context: PC Engine debugger timing panel label.
shell-pce-timing-clear = Limpar histórico
# Context: PC Engine debugger timing panel label.
shell-pce-timing-counts = Lacunas { $gaps } · Linhas descartadas: { $waits } esperas, { $instructions } instruções, { $irqs } IRQs
# Context: PC Engine debugger timing panel label.
shell-pce-timing-unit = Tempos em ciclos do relógio mestre. Linhas mais recentes primeiro.
# Context: PC Engine debugger timing panel label.
shell-pce-timing-waits = Esperas de vídeo
# Context: PC Engine debugger timing panel label.
shell-pce-timing-instructions = Mudanças de velocidade e transferências em bloco
# Context: PC Engine debugger timing panel label.
shell-pce-timing-irqs = Latência de IRQ
# Context: PC Engine debugger timing panel label.
shell-pce-timing-access = Acesso
# Context: PC Engine debugger timing panel label.
shell-pce-timing-request = Solicitação
# Context: PC Engine debugger timing panel label.
shell-pce-timing-strobe = Pulso
# Context: PC Engine debugger timing panel label.
shell-pce-timing-end = Fim
# Context: PC Engine debugger timing panel label.
shell-pce-timing-fixed = Fixa
# Context: PC Engine debugger timing panel label.
shell-pce-timing-contention = Contenção
# Context: PC Engine debugger timing panel label.
shell-pce-timing-read = Leitura
# Context: PC Engine debugger timing panel label.
shell-pce-timing-write = Escrita
# Context: PC Engine debugger timing panel label.
shell-pce-timing-start = Início
# Context: PC Engine debugger timing panel label.
shell-pce-timing-duration = Duração
# Context: PC Engine debugger timing panel label.
shell-pce-timing-cycle = Ciclo inicial
# Context: PC Engine debugger timing panel label.
shell-pce-timing-block-bytes = Bytes lidos / gravados
# Context: PC Engine debugger timing panel label.
shell-pce-timing-source = Origem
# Context: PC Engine debugger timing panel label.
shell-pce-timing-asserted = Ativada
# Context: PC Engine debugger timing panel label.
shell-pce-timing-eligible = Habilitada
# Context: PC Engine debugger timing panel label.
shell-pce-timing-accepted = Aceita
# Context: PC Engine debugger timing panel label.
shell-pce-timing-handler = Rotina
# Context: PC Engine debugger timing panel label.
shell-pce-timing-timer = Temporizador

## PC Engine debugger diagnostics and coverage export.

# Context: PC Engine debugger panel that reports likely mistakes in the running program. Room: one line.
shell-pce-faults = Falhas do programa
# Context: PC Engine debugger panel that reports likely mistakes in the running program. Room: one line.
shell-pce-faults-record = Ativar detectores
# Context: PC Engine debugger panel that reports likely mistakes in the running program. Room: one line.
shell-pce-faults-empty = Nenhuma ocorrência encontrada.
# Context: PC Engine debugger panel that reports likely mistakes in the running program. Room: one line.
shell-pce-faults-pad = Leitura do controle { $clocks } ciclos do relógio mestre após a seleção. A espera habitual é de cerca de 27 ciclos. Ocorrências { $count }.
# Context: PC Engine debugger panel that reports likely mistakes in the running program. Room: one line.
shell-pce-faults-palette = Gravação na paleta durante a imagem ativa. Isso pode causar artefatos no hardware. Ocorrências { $count }.
# Context: PC Engine debugger panel that reports likely mistakes in the running program. Room: one line.
shell-pce-faults-block = { $irq } foi detectada e desativada durante uma transferência em bloco. Observada por { $clocks } ciclos do relógio mestre. Ocorrências { $count }.
# Context: PC Engine debugger diagnostic or coverage export control.
shell-pce-cdl-copy = Copiar código ca65
# Context: PC Engine debugger diagnostic or coverage export control.
shell-pce-cdl-copied = Cobertura por banco copiada como código ca65.
# Context: PC Engine debugger diagnostic or coverage export control.
shell-pce-cdl-export-error = Não foi possível exportar a cobertura.

## PC-FX debugger

# Context: Debugger panel name, in the panel menu and on its tab: the PC-FX video chips. Room: ~16 characters.
debug-fx-video = Vídeo
# Context: Debugger panel name, in the panel menu and on its tab: the PC-FX chip event history. Room: ~16 characters.
debug-fx-events = Eventos
# Context: PC-FX video debugger panel, VDC pages, page button that shows the background tiles in video memory. Room: ~10 characters.
debug-fx-tiles = Tiles
# Context: PC-FX video debugger panel, VDC pages, label of the number field that picks which group of 256 tiles to show. Room: ~14 characters.
debug-fx-tile-page = Página de tiles
# Context: PC-FX video debugger panel, VDC pages, label of the number field that picks the palette used to draw the tiles. Room: ~12 characters.
debug-fx-palette = Paleta
# Context: PC-FX video debugger panel, VDC pages, label of the number field that picks the sprite to show. Room: ~12 characters.
debug-fx-sprite = Sprite
# Context: PC-FX video debugger panel, position of the raster beam; $line is the raster line, $clock the clock inside that line. Room: ~28 characters.
debug-fx-beam = Linha { $line } · Ciclo { $clock }
# Context: PC-FX video debugger panel, title of the collapsible register list. Also a page button in the PC-FXGA Aurora panel. Room: ~14 characters.
debug-fx-registers = Registradores
# Context: PC-FX video debugger panel, HuC6261 page, column heading above the register names. Room: ~12 characters.
debug-fx-register = Registrador
# Context: PC-FX video debugger panel, button under a preview that saves it as a picture file; it opens a file picker. Room: ~16 characters.
debug-fx-save-png = Salvar PNG…
# Context: PC-FX video debugger panel, warning shown under a preview when its picture file could not be made. Room: one line.
debug-fx-png-error = Não foi possível codificar o PNG.
# Context: PC-FX debugger panels, placeholder while the panel waits for its first data from the running console. Room: ~28 characters.
debug-fx-reading = Lendo sessão…
# Context: PC-FX video debugger panel, KING page, row label: the color mode number of the background layer. Room: ~16 characters.
debug-fx-mode = Modo
# Context: PC-FX video debugger panel, KING and HuC6261 pages, label of a layer's drawing priority number. Room: ~14 characters.
debug-fx-priority = Prioridade
# Context: PC-FX video debugger panel, KING page, row label for the horizontal and vertical scroll of the layer. Room: ~18 characters.
debug-fx-scroll = Rolagem X / Y
# Context: PC-FX video debugger panel, KING page, row label: size and memory bases of the layer's main tile map. Room: ~18 characters.
debug-fx-main = Mapa principal
# Context: PC-FX video debugger panel, KING page, row label: size and memory bases of the layer's second tile map. Room: ~18 characters.
debug-fx-sub = Mapa secundário
# Context: PC-FX video debugger panel, KING page, row label, answered On or Off: whether the layer repeats past its edges. Room: ~22 characters.
debug-fx-wrap = Repetir coordenadas
# Context: PC-FX video debugger panel, KING page, row label of the rotation and scaling matrix; 8.8 is the fixed-point format, keep it. Room: ~24 characters.
debug-fx-matrix = Matriz afim (8.8)
# Context: PC-FX video debugger panel, KING page, row label: the point the layer rotates and scales around. Room: ~20 characters.
debug-fx-center = Centro afim
# Context: PC-FX video debugger panel, KING page, title of the collapsible list of memory-fetch instructions. Also a filter checkbox in the PC-FX events panel. Room: ~22 characters.
debug-fx-program = Microprograma do KING
# Context: PC-FX video debugger panel, KING page, hint above the layer preview: the picture uses present memory and scroll values, not those of each past line. Room: one line.
debug-fx-king-preview = Prévia usa a KRAM e as travas de linha atuais para todas as linhas.
# Context: PC-FX video debugger panel, KRAM page, label of the address field; addresses count 16-bit words. Room: ~18 characters.
debug-fx-word-address = Endereço da palavra
# Context: PC-FX video debugger panel, KRAM page, tooltip of the left arrow button. Room: ~20 characters.
debug-fx-previous = Página anterior
# Context: PC-FX video debugger panel, KRAM page, tooltip of the right arrow button. Room: ~20 characters.
debug-fx-next = Próxima página
# Context: PC-FX video debugger panel, KRAM page, line above the memory table; $page is a number, $bank is A or B. Room: ~28 characters.
debug-fx-kram-location = Página { $page } · Banco { $bank }
# Context: PC-FX debugger panels, value of a yes/no row: the feature is on. Room: ~8 characters.
debug-fx-on = Ativo
# Context: PC-FX debugger panels, value of a yes/no row: the feature is off. Also the Rainbow decoder's state when it is disabled. Room: ~8 characters.
debug-fx-off = Inativo
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder is waiting for work. Room: ~24 characters.
debug-fx-idle = Ocioso
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder is looking for the byte that starts a block. Room: ~24 characters.
debug-fx-search-marker = Buscando marcador
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder is reading the byte that tells the block's type. Also the row label for that byte. Room: ~24 characters.
debug-fx-marker = Marcador do bloco
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder is reading the block's length. Room: ~24 characters.
debug-fx-block-size = Lendo tamanho do bloco
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder is reading the quantization tables. Room: ~24 characters.
debug-fx-tables = Lendo tabelas
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the decoder finished the block. Room: ~24 characters.
debug-fx-complete = Concluído
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the block's data is invalid. Room: ~24 characters.
debug-fx-malformed = Bloco inválido
# Context: PC-FX video debugger panel, Rainbow page, decoder state: no valid block start was found. Also a row label answered On or Off. Room: ~24 characters.
debug-fx-no-header = Sem cabeçalho
# Context: PC-FX video debugger panel, Rainbow page, decoder state: the data did not arrive in time. Room: ~24 characters.
debug-fx-underrun = Dados insuficientes
# Context: PC-FX video debugger panel, Rainbow page, row label: what the picture decoder is doing. Room: ~20 characters.
debug-fx-phase = Fase do decodificador
# Context: PC-FX video debugger panel, Rainbow page, row label for two numbers: lines left in the display window and the row being shown. Room: ~36 characters.
debug-fx-window-row = Janela restante / Linha de saída
# Context: PC-FX video debugger panel, Rainbow page, row label for two numbers: bytes left in the block and bytes searched for its start. Room: ~32 characters.
debug-fx-bytes = Bytes restantes / Examinados
# Context: PC-FX video debugger panel, Rainbow page, row label: pixels decoded from run-length data. Keep RLE. Room: ~20 characters.
debug-fx-rle-pixels = Pixels RLE
# Context: PC-FX video debugger panel, Rainbow page, row label for three numbers: the JPEG decoder's column, block and bit position. Room: ~32 characters.
debug-fx-jpeg-position = Coluna JPEG / Bloco / Bits
# Context: PC-FX video debugger panel, Rainbow page, row label answered On or Off: the decoder started again at a marker. Room: ~22 characters.
debug-fx-marker-restart = Reinício por marcador
# Context: PC-FX video debugger panel, Rainbow page, shown instead of the preview before any picture strip was decoded. Room: ~40 characters.
debug-fx-no-strips = Nenhuma faixa decodificada ainda.
# Context: PC-FX video debugger panel, HuC6261 page, hint above the layer table: the rows follow the order in use, from the back layer to the front one. Room: one line.
debug-fx-mixer-order = Ordem de prioridade travada, do fundo para a frente.
# Context: PC-FX video debugger panel, HuC6261 page, column heading above the layer names. Room: ~12 characters.
debug-fx-plane = Plano
# Context: PC-FX video debugger panel, HuC6261 page, column heading answered On or Off: whether the layer is shown. Room: ~12 characters.
debug-fx-enabled = Ativo
# Context: PC-FX video debugger panel, HuC6261 page, column heading: which pair of blending factors the layer uses. Room: ~14 characters.
debug-fx-blend-pair = Par de mistura
# Context: PC-FX video debugger panel, HuC6261 page, column heading: the first palette entry of the layer. Room: ~18 characters.
debug-fx-palette-offset = Deslocamento da paleta
# Context: PC-FX video debugger panel, HuC6261 page, layer name: the background of the two VDC chips. Room: ~20 characters.
debug-fx-vdc-bg = Fundo do VDC
# Context: PC-FX video debugger panel, HuC6261 page, layer name: the sprites of the two VDC chips. Room: ~20 characters.
debug-fx-vdc-sprites = Sprites do VDC
# Context: PC-FX video debugger panel, HuC6261 page, column heading: the register value as last written. Room: ~12 characters.
debug-fx-live = Atual
# Context: PC-FX video debugger panel, HuC6261 page, column heading: the register value the chip is using now. Room: ~12 characters.
debug-fx-latched = Travado
# Context: PC-FX events debugger panel, button that starts recording events. Also in the PC-FXGA Aurora panel. Room: ~18 characters.
debug-fx-start = Iniciar captura
# Context: PC-FX events debugger panel, button that stops recording events. Also in the PC-FXGA Aurora panel. Room: ~18 characters.
debug-fx-stop = Parar captura
# Context: PC-FX events debugger panel, button that discards the recorded events. Also in the PC-FXGA Aurora panel. Room: ~18 characters.
debug-fx-clear = Limpar histórico
# Context: PC-FX events debugger panel, hint shown while recording is off. "Start capture" is the button above it. Room: one line.
debug-fx-capture-hint = Inicie a captura e execute ou avance passo a passo para coletar eventos.
# Context: PC-FX events debugger panel, shown while recording is on but nothing was recorded. Room: one line.
debug-fx-no-events = Nenhum evento capturado ainda.
# Context: PC-FX events debugger panel, first choice of the Field list: always follow the newest field. Room: ~18 characters.
debug-fx-latest = Campo mais recente
# Context: PC-FX events debugger panel, label of the list that picks the recorded video field (half of a frame). Room: ~10 characters.
debug-fx-field-picker = Campo
# Context: PC-FX events debugger panel, entry of the Field list; $field is its number, $tick the machine time it started at. Room: ~36 characters.
debug-fx-field = Campo { $field } · Tick { $tick }
# Context: PC-FX events debugger panel, warning when a field had more events than fit; $count is how many were lost. Room: ~32 characters.
debug-fx-dropped = Eventos descartados: { $count }
# Context: PC-FX events debugger panel, filter checkbox: writes to chip registers. Room: ~16 characters.
debug-fx-writes = Escritas nos chips
# Context: PC-FX events debugger panel, filter checkbox: disc sectors read. Room: ~16 characters.
debug-fx-sectors = Setores do CD
# Context: PC-FX events debugger panel, filter checkbox: picture blocks of the Rainbow chip. Room: ~18 characters.
debug-fx-rainbow-blocks = Blocos do Rainbow
# Context: PC-FX events debugger panel, filter checkbox and event text: the console was reset. A noun. Room: ~12 characters.
debug-fx-reset = Reinicialização
# Context: PC-FX events debugger panel, name of the picture that places the events of a field by line and dot. Room: ~18 characters.
debug-fx-map = Mapa do campo
# Context: PC-FX events debugger panel, note under the field map telling what its axes are. Keep the arrows. Room: ~48 characters.
debug-fx-axes = Linha ↓ · Ponto desde a borda da varredura →
# Context: PC-FX events debugger panel, line above the event list; $count is the number of events left by the filters. Room: ~28 characters.
debug-fx-event-count = Eventos exibidos: { $count }
# Context: PC-FX events debugger panel, event detail, who made the write when it was not the console's processor: the emulator or debugger. Fills $actor of the next message. Room: ~12 characters.
debug-fx-host = Host
# Context: PC-FX events debugger panel, event detail of a write; $address is the hexadecimal address, $actor is "Host" or a V810 program address. Room: one line.
debug-fx-writer = Endereço de barramento { $address } · Iniciado por { $actor }
# Context: PC-FX events debugger panel, event detail of a KING memory fetch; $word is the memory word address or a dash, $accepted is On or Off. Room: one line.
debug-fx-fetch-detail = Palavra KRAM { $word } · Banco coincide { $accepted }
# Context: PC-FX events debugger panel, event detail, button that shows the instruction in the disassembly. Room: ~22 characters.
debug-fx-listing = Mostrar na listagem
# Context: PC-FX events debugger panel, added after a field's name: recording started in the middle of it. Room: ~10 characters.
debug-fx-partial = Parcial
# Context: PC-FX events debugger panel, added after a field's name: the field has not ended yet. An adjective. Room: ~10 characters.
debug-fx-open = Aberto
# Context: PC-FX events debugger panel, event text: a register write; $chip is a chip name, $port and $value are hexadecimal. Room: ~48 characters.
debug-fx-write = Escrita em { $chip } { $port } ← { $value }
# Context: PC-FX events debugger panel, event text: the interrupt lines changed; $lines is hexadecimal, $level a number or a dash. Room: ~48 characters.
debug-fx-irq = Linhas de IRQ { $lines } · Nível do V810 { $level }
# Context: PC-FX events debugger panel, event text: the processor took an interrupt; $code is its hexadecimal exception code. Room: ~32 characters.
debug-fx-irq-accept = V810 aceitou IRQ { $code }
# Context: PC-FX events debugger panel, event text: a DMA byte was acknowledged; $initiator is a chip name, $lane the byte's number, $address and $value are hexadecimal. Room: ~48 characters.
debug-fx-ack = { $initiator } ACK byte { $lane } · { $address } ← { $value }
# Context: PC-FX events debugger panel, event text: added after a DMA event: no memory exists at the address written. Room: ~28 characters.
debug-fx-unmapped = Destino sem memória
# Context: PC-FX events debugger panel, event text: sector kind, fills $kind of the CD sector event: a data sector. Room: ~10 characters.
debug-fx-data = Dados
# Context: PC-FX events debugger panel, event text: sector kind, fills $kind of the CD sector event: only the sector's header was read. Room: ~10 characters.
debug-fx-header = Cabeçalho
# Context: PC-FX events debugger panel, event text: sector kind, fills $kind of the CD sector event: an audio sector. Room: ~10 characters.
debug-fx-audio = Áudio
# Context: PC-FX events debugger panel, event text: a disc sector was read; $lba is its block number, $kind is Data, Header or Audio. Room: ~32 characters.
debug-fx-sector = Setor do CD { $lba } · { $kind }
# Context: PC-FX events debugger panel, event text: the KING chip ran a fetch instruction; $slot is its number, $instruction is hexadecimal, $dot the position on the line. Room: ~52 characters.
debug-fx-slot = Slot do KING { $slot } · { $instruction } · Ponto de leitura { $dot }
# Context: PC-FX events debugger panel, event text: the Rainbow chip changed state on a picture block; $marker is hexadecimal, $state is a decoder state such as "Complete". Room: ~48 characters.
debug-fx-block = Bloco do Rainbow { $marker } · { $state }
# Context: PC-FX events debugger panel, event text: chip name, fills $chip of a write event: the gamepad ports. Room: ~20 characters.
debug-fx-input = Portas de controle
# Context: PC-FX events debugger panel, event text: chip name, fills $chip of a write event: the system control registers. Room: ~20 characters.
debug-fx-system = Controle do sistema
# Context: PC-FX events debugger panel, event text: chip name, fills $chip of a write event: the timer. Room: ~12 characters.
debug-fx-timer = Temporizador

## Atari 5200 video debugger

# Context: Atari 5200 debugger, Display list and ANTIC DMA panels before any video frame was captured. Room: one line.
debug-a5200-wait = Execute ou avance o Atari 5200 passo a passo para capturar a atividade de vídeo.
# Context: Atari 5200 display list debugger: collapsible heading over the bytes the selected line reads. LMS is the ANTIC "load memory scan" instruction flag. Room: ~30 characters.
debug-a5200-screen-memory = Memória de tela LMS
# Context: Atari 5200 display list debugger: collapsible heading over the pictures of the character sets. Room: ~24 characters.
debug-a5200-charset = Conjunto de caracteres
# Context: Atari 5200 debugger: heading over the player/missile graphics, and the ANTIC DMA map legend entry for their fetches. Room: ~24 characters.
debug-a5200-player-missile = Jogadores e mísseis
# Context: Atari 5200 display list debugger: player/missile graphics use one byte per scanline. Room: ~30 characters.
debug-a5200-single-line = Resolução de uma linha
# Context: Atari 5200 display list debugger: player/missile graphics use one byte per two scanlines. Room: ~30 characters.
debug-a5200-double-line = Resolução de duas linhas
# Context: Atari 5200 display list debugger: caption over the missile graphics column. Room: ~12 characters.
debug-a5200-missiles = Mísseis
# Context: Atari 5200 display list debugger: caption over one player graphics column; $number is 0 to 3. Room: ~12 characters.
debug-a5200-player = Jogador { $number }
# Context: Row of the Atari 5200 display list: a blank-line instruction; $count is the number of blank scanlines, 1 to 8. Room: ~16 characters.
debug-a5200-blank = Linhas em branco × { $count }
# Context: Row of the Atari 5200 display list: an ANTIC graphics or text mode; $mode is one hex digit. Room: ~12 characters.
debug-a5200-mode = Modo { $mode }
# Context: Atari 5200 ANTIC DMA map, legend and cell details: the CPU had this cycle. Also used by the Atari 7800 DMA budget. Room: ~28 characters.
debug-a5200-cpu = CPU
# Context: Atari 5200 ANTIC DMA map, legend and cell details: memory refresh had this cycle. Room: ~28 characters.
debug-a5200-refresh = Atualização da memória
# Context: Atari 5200 ANTIC DMA map, legend and cell details: display list fetch. Also the name of the display list debugger tab. Room: ~28 characters.
debug-a5200-dl = Lista de exibição
# Context: Atari 5200 ANTIC DMA map, legend and cell details: fetch of the address operand of a display list instruction. Room: ~28 characters.
debug-a5200-lms = LMS
# Context: Atari 5200 ANTIC DMA map, legend and cell details: fetch of a character code (which character to draw). Room: ~28 characters.
debug-a5200-name = Código de caractere
# Context: Atari 5200 ANTIC DMA map, legend and cell details: fetch of the pixel data of a character. Room: ~28 characters.
debug-a5200-data = Dados de caractere
# Context: Atari 5200 ANTIC DMA map, legend and cell details: one fetch serving as both character code and character data. Room: ~28 characters.
debug-a5200-name-data = Código e dados de caractere
# Context: Atari 5200 ANTIC DMA map, legend and cell details: fetch of bitmap screen data. Room: ~28 characters.
debug-a5200-playfield = Campo de jogo
# Context: Atari 5200 ANTIC DMA map, legend and cell details: the CPU was stopped by the WSYNC register. Also used by the Atari 7800 DMA budget. Room: ~28 characters.
debug-a5200-wsync = WSYNC
# Context: Atari 5200 ANTIC DMA map, legend and cell details: nobody used the cycle. Room: ~28 characters.
debug-a5200-idle = Ocioso
# Context: Atari 5200 ANTIC DMA map, legend and cell details: the capture has no information about this cycle. Room: ~28 characters.
debug-a5200-unobserved = Sem registro
# Context: Atari 5200 ANTIC DMA debugger: legend and event list entry for a CPU write to a hardware register. Room: ~24 characters.
debug-a5200-register-write = Escrita em registrador
# Context: Atari 5200 ANTIC DMA debugger: the non-maskable interrupt, in the legend and event list. A hardware signal name. Room: ~12 characters.
debug-a5200-nmi = NMI
# Context: Atari 5200 ANTIC DMA debugger: an interrupt request from the POKEY chip, in the legend and event list. Room: ~16 characters.
debug-a5200-irq = IRQ do POKEY
# Context: Atari 5200 ANTIC DMA debugger: selector for the page with the cycle-by-scanline map. Room: ~14 characters.
debug-a5200-grid = Mapa de DMA
# Context: Name of the Atari 5200 debugger tab about the cycles ANTIC takes from the CPU. Room: ~14 characters.
debug-a5200-dma = DMA do ANTIC
# Context: Atari 5200 ANTIC DMA debugger: selector for the page listing register writes and interrupts. Room: ~14 characters.
debug-a5200-events = Eventos
# Context: Atari 5200 ANTIC DMA debugger: selector for the page counting CPU cycles per scanline. Also used by the Atari 7800 DMA budget. Room: ~14 characters.
debug-a5200-budget = Orçamento de ciclos
# Context: Button in the Atari 5200 and 7800 DMA debuggers: jump to the selected instruction in the disassembly. Room: ~24 characters.
debug-a5200-listing = Mostrar na listagem
# Context: Atari 5200 ANTIC DMA debugger: the display list interrupt, in events and before its cycle count. A hardware name. Room: ~10 characters.
debug-a5200-dli = DLI
# Context: Atari 5200 ANTIC DMA debugger: the vertical blank interrupt, in events and before its cycle count. A hardware name. Room: ~10 characters.
debug-a5200-vbi = VBI
# Context: Atari 5200 ANTIC DMA debugger, event list: the moment the NMI line signals, followed by the interrupt name. Room: ~16 characters.
debug-a5200-edge = Borda de NMI
# Context: Atari 5200 ANTIC DMA debugger, event list: the CPU started an interrupt handler, followed by its name and address. Room: ~22 characters.
debug-a5200-entry = Entrada de interrupção
# Context: Atari 5200 ANTIC DMA cycle budget: label before the count for the whole screen. Room: ~12 characters.
debug-a5200-screen = Tela
# Context: Atari 5200 ANTIC DMA cycle budget: explains the "CPU/observed" number pairs below. Room: two lines.
debug-a5200-budget-description = Ciclos da CPU / ciclos registrados. As linhas de DLI também contam no orçamento da tela.
# Context: Atari 5200 ANTIC DMA debugger: empty state of the event list. Room: one line.
debug-a5200-no-events = Nenhuma escrita em registrador ou interrupção registrada.

## PC-FXGA debugger

# Context: PC-FXGA Aurora debugger panel, page button for one of the two picture buffers; $buffer is 0 or 1. Room: ~20 characters.
debug-fxga-buffer = Buffer de vídeo { $buffer }
# Context: PC-FXGA Aurora debugger panel, page button for the depth buffer of the 3D chip. Room: ~12 characters.
debug-fxga-depth = Buffer Z
# Context: PC-FXGA Aurora debugger panel, page button for the texture memory. Room: ~14 characters.
debug-fxga-texture = RAM de texturas
# Context: PC-FXGA Aurora debugger panel, label of the number field that picks the part of texture memory to show. Room: ~16 characters.
debug-fxga-bank = Banco de texturas
# Context: PC-FXGA Aurora debugger panel, position of the Aurora chip's raster beam; $line is the line, $dot the dot. Room: ~28 characters.
debug-fxga-beam = Linha Aurora { $line } · Ponto { $dot }
# Context: PC-FXGA Aurora debugger panel, which picture buffer is on screen; $buffer is 0 or 1. Room: ~20 characters.
debug-fxga-front = Buffer em exibição: { $buffer }
# Context: PC-FXGA Aurora debugger panel, hint above the depth buffer preview: brightness stands for the upper 8 bits of the depth. Room: one line.
debug-fxga-depth-preview = O tom de cinza mostra o byte alto de cada valor Z.
# Context: PC-FXGA Aurora debugger panel, hint above the texture preview: brightness stands for the stored value; $bits is the size of one texel in bits. Room: one line.
debug-fxga-texture-preview = O tom de cinza mostra os texels brutos de { $bits } bits.
# Context: PC-FXGA Aurora debugger panel, title of the collapsible list with the results of the last 3D vertex transform. Room: ~24 characters.
debug-fxga-results = Resultados da transformação
# Context: PC-FXGA Aurora debugger panel, FIFO page, how full the command queue is; $used is a number of words out of 32. Keep FIFO. Room: ~24 characters.
debug-fxga-fifo = FIFO: { $used } / 32 palavras
# Context: PC-FXGA Aurora debugger panel, FIFO page, the command being received; $header is hexadecimal, $received and $target count its words. Room: ~48 characters.
debug-fxga-packet = Pacote { $header } · Palavras de dados { $received } / { $target }
# Context: PC-FXGA Aurora debugger panel, FIFO page, heading above the list of the last commands. Room: ~20 characters.
debug-fxga-recent = Comandos recentes
# Context: PC-FXGA Aurora debugger panel, FIFO page, shown while recording is on but no command has completed. Room: one line.
debug-fxga-no-commands = Nenhum comando foi concluído durante a captura.
# Context: PC-FXGA Aurora debugger panel, FIFO page, hint shown while recording is off. Room: one line.
debug-fxga-capture-commands = Inicie a captura de eventos para registrar os comandos concluídos.
# Context: PC-FX events debugger panel, event text: the PC-FXGA Aurora chip changed the buffer on screen or its interrupts; $buffer is 0 or 1, $causes is hexadecimal. Room: ~40 characters.
debug-fxga-state = Buffer Aurora { $buffer } · Causas de IRQ { $causes }
# Context: PC-FX events debugger panel, event text: the PC-FXGA Aurora chip completed a command; $code is its hexadecimal number, $words the count of words after its header. Also in the Aurora panel. Room: ~36 characters.
debug-fxga-command = Comando Aurora { $code } · { $words } palavras de dados

## Atari 5200 guest diagnostics

# Context: Debugger tab that opens the panel listing likely bugs in the running game (the guest), not faults of the emulator. Room: ~24 characters.
debug-guest-faults = Falhas do jogo
# Context: Guest faults debugger panel: button that empties the list and lets every rule report again. Room: ~24 characters.
debug-guest-fault-again = Relatar novamente
# Context: Guest faults debugger panel: note above the findings, on systems where the detectors have no start button. Room: one or two lines.
debug-guest-fault-open = Os detectores funcionam enquanto esta página está aberta. Cada regra avisa uma vez.
# Context: Guest faults debugger panel: note when reads of memory the game never wrote cannot be detected. Room: one or two lines.
debug-guest-fault-no-ram = As verificações de memória não inicializada estão desligadas. Elas precisam dos detectores ativos desde a ligação do console.
# Context: Guest faults debugger panel: empty state while the detectors run. Room: one line.
debug-guest-fault-empty = Nenhuma ocorrência até agora.
# Context: Button in the Atari 5200 code and data coverage panel: copy the disassembly as source for the MADS assembler (a program name). Room: ~24 characters.
shell-a5200-cdl-copy-mads = Copiar código MADS
# Context: Note in the Atari 5200 code and data coverage panel after the assembler source was copied. Room: one line.
shell-a5200-cdl-copied = Código do cartucho copiado para a área de transferência.

# Context: Atari 5200 Guest faults panel: button that turns the fault detectors on. Room: ~24 characters.
debug-a5200-fault-start = Ativar detectores
# Context: Atari 5200 Guest faults panel: button that turns the fault detectors off. Room: ~24 characters.
debug-a5200-fault-stop = Parar detectores
# Context: Atari 5200 Guest faults panel: button that empties the list of findings. Room: ~24 characters.
debug-a5200-fault-clear = Limpar resultados
# Context: Atari 5200 Guest faults panel: hint shown when the detectors were started too late to check for reads of unwritten RAM. Room: one or two lines.
debug-a5200-fault-cold = Ative ao ligar o console para ver leituras de RAM antes da primeira escrita.
# Context: Atari 5200 Guest faults panel: empty state while the detectors run. Room: one line.
debug-a5200-fault-empty = Nenhum resultado ainda.
# Context: Atari 5200 Guest faults panel: title of a finding that may be intentional behaviour. Room: ~32 characters.
debug-a5200-observation = Observação
# Context: Atari 5200 Guest faults panel: title of a finding that is likely a bug in the game. Room: ~32 characters.
debug-a5200-fault = Possível falha do programa
# Context: Atari 5200 Guest faults panel: button under a finding that copies a question for an AI assistant. Room: ~24 characters.
debug-a5200-copy-prompt = Copiar prompt
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): the display list wrapped within its 1 KiB page. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-list = O ANTIC chegou ao fim de uma página de 1 KiB da lista de exibição e leu o próximo byte no início da mesma página. Isso pode ser intencional.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): screen data wrapped within its 4 KiB page. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-screen = O ANTIC chegou ao fim de uma página de 4 KiB de dados da tela e leu o próximo byte no início da mesma página. Isso pode ser intencional.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): a graphics base address has bits the hardware ignores. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-base = O valor escrito em PMBASE ou CHBASE ativa bits que o ANTIC ignora com esse alinhamento.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): a display list interrupt nested inside another. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-dli = Uma interrupção da lista de exibição chegou enquanto a anterior ainda estava em andamento. Verifique se a rotina retorna antes da próxima interrupção.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): the vertical blank handler overran. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-vbi = A rotina de intervalo vertical ainda estava em execução quando começou o intervalo seguinte. Verifique quanto trabalho ela faz antes de retornar.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): an interrupt vector was read before it was written. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-vector = A rotina de interrupção leu um byte do seu vetor na RAM antes que ele fosse escrito. Escreva os dois bytes antes de habilitar a interrupção.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): a POKEY interrupt was never acknowledged. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-irq = A mesma fonte de interrupção do POKEY permaneceu pendente por três entradas. Verifique onde a rotina confirma essa interrupção.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): an analog controller position was read too early. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-pot = O jogo leu um registrador POT durante a medição. Se precisar do valor final, espere o bit desse canal em ALLPOT passar para zero.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): RAM was read before it was written. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-ram = A CPU leu um byte da RAM antes que ele fosse escrito. Verifique onde o programa o inicializa.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): the stack overflowed. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-stack = Mais de 256 bytes da pilha ainda estavam em uso, e uma escrita sobrescreveu um deles. Procure operações de pilha sem par ou chamadas que não retornam.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): the CPU stopped on a JAM instruction. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-jam = O SALLY buscou uma instrução JAM e parou de executar. Verifique a instrução e como o programa chegou a ela.
# Context: Atari 5200 Guest faults panel, description of one finding (also in the copied prompt): a cartridge bank switch that looks accidental. Register and chip names stay as written. Room: a paragraph.
debug-a5200-fault-hotspot = Uma escrita atingiu um seletor de banco do cartucho por um endereço indexado a partir de fora da faixa do seletor ou por uma escrita auxiliar. Verifique o endereço e se a troca era intencional.
# Context: Atari 5200 Guest faults panel: where a finding happened. $address is a hex address, $frame and $line count the video frame and scanline, $slot is the machine cycle within the line. Room: one line.
debug-a5200-fault-facts = Endereço { $address } · Quadro { $frame } · Linha { $line } · Slot { $slot }
# Context: Atari 5200 Guest faults panel: the byte involved in a finding; $value is hex. Added after the location line. Room: ~20 characters.
debug-a5200-fault-value = Valor { $value }
# Context: Line of the copied Atari 5200 finding prompt: $pc is the address of the CPU instruction, maybe with a symbol name. Room: one line.
debug-a5200-fault-pc = Instrução da CPU { $pc }
# Context: Question ending the copied prompt for a finding that may be intentional; read by an AI assistant. Room: a paragraph.
debug-a5200-prompt-observation = Ajude-me a verificar se esse comportamento do Atari 5200 é intencional e explique o que o console faz.
# Context: Question ending the copied prompt for a likely fault; read by an AI assistant. Room: a paragraph.
debug-a5200-prompt-fault = Ajude-me a rastrear a causa desse resultado no Atari 5200 e sugira uma mudança se for necessário.
# Context: MARIA display list tab in the Atari 7800 debugger.
debug-a7800-dl = Lista de exibição da MARIA

# Context: Empty state of the MARIA display list debugger.
debug-a7800-dl-wait = Aguardando o DMA da MARIA…

# Context: Zone list heading in the MARIA display list debugger.
debug-a7800-zones = Zonas

# Context: Raster line selector in the MARIA display list debugger.
debug-a7800-lines = Linhas de varredura

# Context: Object list heading in the MARIA display list debugger.
debug-a7800-objects = Objetos

# Context: Heading above the indexed-colour object preview.
debug-a7800-object-preview = Prévia do objeto (índices da paleta)

# Context: Atari 7800 debugger toolbar: button that runs to the next line of the loaded source file.
shell-debugger-step-source = Passo no código-fonte
# Context: Atari 7800 debugger toolbar: tooltip of the "Step source" button. It follows calls into subroutines.
shell-debugger-step-source-help = Executar até a próxima linha do código, entrando nas chamadas

# Context: Atari 7800 debugger tab and headings above the recent opcode fetches.
debug-a7800-symbols = Símbolos e código-fonte
# Context: Atari 7800 debugger, Symbols and source panel: column header for the SALLY (6502) CPU address of each recently fetched opcode.
debug-a7800-fetch-address = Endereço SALLY
# Context: Atari 7800 debugger, Symbols and source panel: column header for the cartridge ROM offset each recently fetched opcode was read from.
debug-a7800-fetch-offset = Deslocamento na ROM
# Context: Atari 7800 debugger, Symbols and source panel: shown in place of the recent opcode fetches table when nothing was captured.
debug-a7800-fetch-empty = Nenhuma busca de opcode foi capturada neste campo.

## Atari 7800 graphics viewers

# Context: Debugger tab that opens the Atari 7800 graphics viewers (frame, character sheet, palettes, line buffers).
debug-a7800-gfx = Gráficos
# Context: Atari 7800 debugger, Graphics panel: shown when the emulator cannot provide the graphics view at the current stopping point.
debug-a7800-gfx-unavailable = Os visualizadores gráficos não estão disponíveis neste ponto.
# Context: Atari 7800 debugger, Graphics panel: tab showing the captured video frame.
debug-a7800-gfx-frame = Quadro
# Context: Atari 7800 debugger, Graphics panel: tab showing cartridge graphics decoded from a chosen address, as pixels or as characters.
debug-a7800-gfx-sheet = Gráficos e caracteres
# Context: Atari 7800 debugger, Graphics panel: tab showing the background colour and the eight MARIA palettes.
debug-a7800-gfx-palettes = Paletas
# Context: Atari 7800 debugger, Graphics panel: tab showing the contents of MARIA's two line RAM buffers.
debug-a7800-gfx-lines = Buffers de linha
# Context: Atari 7800 debugger, Graphics panel: warning that the capture buffer overflowed. { $count } is the number of records lost.
debug-a7800-gfx-dropped = { $count } registros não couberam na captura.
# Context: Atari 7800 debugger, Graphics panel: checkbox that draws an outline around each object on the captured frame.
debug-a7800-gfx-objects = Contornos de objetos
# Context: Atari 7800 debugger, Graphics panel: checkbox that draws an outline around each display zone on the captured frame.
debug-a7800-gfx-zones = Contornos de zonas
# Context: Atari 7800 debugger, Graphics panel: note explaining black lines, which were displayed by the TIA (2600 video chip) and are not captured.
debug-a7800-gfx-tia = Algumas linhas capturadas mostraram vídeo da TIA e aparecem em preto aqui.
# Context: Atari 7800 debugger, Graphics panel: shown instead of the frame before any frame has been captured.
debug-a7800-gfx-wait = Inicie a captura e execute ou avance para ver o quadro.
# Context: Atari 7800 debugger, Graphics panel: label above the checkboxes that hide palettes, zones or objects from the drawn image only, without changing the game.
debug-a7800-gfx-hide = Ocultar apenas nesta visualização
# Context: Atari 7800 debugger, Graphics panel: button that unhides every hidden palette, zone and object.
debug-a7800-gfx-show-all = Mostrar tudo
# Context: Atari 7800 debugger, Graphics panel: checkbox that hides one display zone. { $address } is the zone's hexadecimal address, such as $1F00.
debug-a7800-gfx-zone = Zona { $address }
# Context: Atari 7800 debugger, Graphics panel: checkbox that decodes the graphics as character (indirect) mode, where bytes are character codes.
debug-a7800-gfx-characters = Caracteres
# Context: Atari 7800 debugger, Graphics panel: label of the hexadecimal start address of the graphics being decoded.
debug-a7800-gfx-address = Endereço
# Context: Atari 7800 debugger, Graphics panel: label of the number input for how many bytes wide each decoded object is.
debug-a7800-gfx-bytes = Bytes de largura
# Context: Atari 7800 debugger, Graphics panel: label of the number input for how many scan lines tall each decoded object is.
debug-a7800-gfx-rows = Linhas
# Context: Atari 7800 debugger, Graphics panel: label of the number input choosing which palette (0 to 7) colours the decoded graphics.
debug-a7800-gfx-palette = Paleta
# Context: Atari 7800 debugger, Graphics panel: tag beside the line RAM buffer MARIA is currently displaying.
debug-a7800-gfx-shown = Na tela
# Context: Atari 7800 debugger, Graphics panel: tag beside the line RAM buffer MARIA is currently filling for a later line.
debug-a7800-gfx-building = Em construção
# Context: Debugger tab that opens the Atari 7800 memory, trace, code/data and profiler views.
debug-a7800-memory = Memória do Atari 7800
# Context: Atari 7800 debugger, memory panel: memory region choice for the console's work RAM, including its mirrored addresses.
debug-a7800-ram = RAM do console e espelhos
# Context: Atari 7800 debugger, memory panel: memory region choice for the RAM inside the RIOT (6532) chip.
debug-a7800-riot-ram = RAM do RIOT
# Context: Atari 7800 debugger, memory panel: memory region choice for the I/O and timer registers of the RIOT (6532) chip.
debug-a7800-riot-io = Registradores do RIOT
# Context: Atari 7800 debugger, memory panel: memory region choice for the registers of the MARIA video chip.
debug-a7800-maria = Registradores do MARIA
# Context: Atari 7800 debugger, memory panel: memory region choice for the recorded copy of values written to the write-only TIA registers.
debug-a7800-tia-shadow = Espelho de escrita do TIA
# Context: Atari 7800 debugger, memory panel: memory region choice for the cartridge's ROM.
debug-a7800-cart-rom = ROM do cartucho
# Context: Atari 7800 debugger, memory panel: memory region choice for RAM on the cartridge.
debug-a7800-cart-ram = RAM do cartucho
# Context: Atari 7800 debugger, memory panel: memory region choice for the console's BIOS ROM.
debug-a7800-bios = ROM da BIOS
# Context: Atari 7800 debugger, memory panel: memory region choice for the ROM of the High Score Cartridge (HSC).
debug-a7800-hsc-rom = ROM do HSC
# Context: Atari 7800 debugger, memory panel: memory region choice for the battery-backed save RAM of the High Score Cartridge (HSC).
debug-a7800-hsc-sram = SRAM do HSC
# Context: Atari 7800 debugger, memory panel: memory region choice for the RAM of the XM expansion module.
debug-a7800-xm-ram = RAM do XM
# Context: Atari 7800 debugger, memory panel: tab listing the captured execution and bus events.
debug-a7800-trace = Rastreamento
# Context: Atari 7800 debugger, memory panel: tab of the code/data log, which marks how each cartridge byte was used.
debug-a7800-cdl = Código / dados
# Context: Atari 7800 debugger, memory panel: legend of the code/data log; each two-digit hexadecimal value is a flag bit. DLL is display list list, DL is display list.
debug-a7800-cdl-key = 01 opcode da CPU · 02 operando da CPU · 04 dados da CPU · 08 DLL · 10 DL · 20 mapa do MARIA · 40 gráficos do MARIA
# Context: Atari 7800 debugger, memory panel: column headings above the profiler rows: program counter, storage location, instruction count, clock ticks spent.
debug-a7800-profile-columns = PC · Armazenamento · Instruções · Pulsos
# Context: Atari 7800 debugger, memory panel: placeholder in the search box for finding a byte value, typed in hexadecimal, in the memory view.
debug-a7800-find-byte = Buscar byte hexadecimal
# Context: Atari 7800 debugger, memory panel: heading above the last recorded SALLY CPU write to the selected byte.
debug-a7800-last-writer = Última escrita
# Context: Atari 7800 debugger, memory panel: shown when the captured history holds no write to the selected byte.
debug-a7800-no-writer = Nenhuma escrita no histórico capturado
# Context: Atari 7800 debugger, memory panel: label of the number input choosing which page of a long region or log is shown.
debug-a7800-bank = Banco
# Context: Atari 7800 debugger, memory panel: warning that trace records were lost; the number lost follows this text.
debug-a7800-dropped = Registros descartados
## Atari 7800 DMA budget and events
# Context: Debugger tab and heading for MARIA's DMA time per scan line and the DMA and register events.
debug-a7800-dma-budget = Orçamento de DMA e eventos
# Context: Atari 7800 debugger, DMA budget panel: shown before any DMA or register events have been captured.
debug-a7800-dma-wait = Execute ou avance o Atari 7800 passo a passo para capturar a atividade de DMA e dos registradores.
# Context: Atari 7800 debugger, DMA budget panel: warning that the capture does not cover the whole frame. { $lost } is the number of records lost.
debug-a7800-dma-partial = Captura parcial · { $lost } registros descartados
# Context: Atari 7800 debugger, DMA budget panel: toggle that selects the grid of events by scan line and position, instead of the budget view.
debug-a7800-dma-grid = Grade de eventos
# Context: Atari 7800 debugger, DMA budget panel: legend entry and event label for time the CPU is stopped by MARIA's HALT signal.
debug-a7800-dma-halt = HALT do MARIA
# Context: Atari 7800 debugger, DMA budget panel: legend entry for where MARIA ran out of DMA time on a line.
debug-a7800-dma-overrun = Limite do orçamento
# Context: Atari 7800 debugger, DMA budget panel: label of the slider choosing which scan line's figures are shown.
debug-a7800-dma-line = Linha
# Context: Atari 7800 debugger, DMA budget panel: figures for the chosen line. { $dma } is MARIA DMA time in dots, { $cpu } CPU cycles granted, { $slow } slow CPU cycles, { $seen } clock ticks captured.
debug-a7800-dma-line-budget = DMA { $dma } pontos · CPU { $cpu } ciclos concedidos · { $slow } ciclos lentos · { $seen } pulsos observados
# Context: Atari 7800 debugger, DMA budget panel: button that filters events to the line's display zone. { $address } is the hexadecimal DLL (display list list) entry address.
debug-a7800-dma-zone = Mostrar eventos da DLL { $address }
# Context: Atari 7800 debugger, DMA budget panel: checkbox that shows DMA passes and CPU cycle events alongside register accesses.
debug-a7800-dma-timing = Temporização de DMA e CPU
# Context: Atari 7800 debugger, DMA budget panel: button that removes the display zone filter. { $address } is the filtered hexadecimal DLL entry address.
debug-a7800-dma-clear-zone = Limpar filtro de DLL ({ $address })
# Context: Atari 7800 debugger, DMA budget panel: caption of the event grid: rows are scan lines, columns are clock ticks from the start of the line.
debug-a7800-dma-grid-axis = Linha × pulso de referência dentro da linha
# Context: Atari 7800 debugger, DMA budget panel: button that clears the grid cell filter. { $line } is the selected scan line, { $tick } the selected tick within it.
debug-a7800-dma-show-all = Mostrar todos os eventos (seleção { $line } × { $tick })
# Context: Atari 7800 debugger, DMA budget panel: checkbox filtering events of the MARIA video chip.
debug-a7800-dma-maria = MARIA
# Context: Atari 7800 debugger, DMA budget panel: checkbox filtering events of the TIA chip.
debug-a7800-dma-tia = TIA
# Context: Atari 7800 debugger, DMA budget panel: checkbox filtering events of the RIOT (6532) chip.
debug-a7800-dma-riot = RIOT
# Context: Atari 7800 debugger, DMA budget panel: checkbox filtering events of the POKEY sound chip.
debug-a7800-dma-pokey = POKEY
# Context: Atari 7800 debugger, DMA budget panel: checkbox filtering writes to the cartridge's bank switching registers.
debug-a7800-dma-bank = Registradores de banco
# Context: Atari 7800 debugger, DMA budget panel: why a DMA pass ended: it reached the end marker of the display list.
debug-a7800-dma-terminator = Terminador
# Context: Atari 7800 debugger, DMA budget panel: why a DMA pass ended: DMA time ran out before the next object header could be read.
debug-a7800-dma-header-cutoff = O orçamento acabou antes do próximo cabeçalho
# Context: Atari 7800 debugger, DMA budget panel: why a DMA pass ended: DMA time ran out partway through an object's graphics.
debug-a7800-dma-graphics-cutoff = Objeto atual truncado
# Context: Atari 7800 debugger, DMA budget panel: event row for one MARIA DMA pass. { $request } is when DMA was requested, { $dots } its duration in dots, { $release } when the CPU is due to be released, { $cutoff } the translated reason it ended.
debug-a7800-dma-pass = DMA solicitado em { $request } · { $dots } pontos · liberação prevista em { $release } · { $cutoff }
# Context: Atari 7800 debugger, DMA budget panel: event row for MARIA letting the CPU run again.
debug-a7800-dma-release = MARIA liberou HALT
# Context: Atari 7800 debugger, DMA budget panel: event row for MARIA raising a display list interrupt (DLI).
debug-a7800-dma-dli = DLI
# Context: Atari 7800 debugger, DMA budget panel: event label for a CPU cycle run at the slow clock speed.
debug-a7800-dma-slow = Ciclo lento de CPU

# Atari 7800 guest observations
# Context: Debugger tab listing likely programming faults found in the running game.
debug-a7800-guest = Falhas do programa
# Context: Atari 7800 debugger, Guest faults panel: button that clears what was already reported, so the faults can be reported again.
debug-a7800-guest-again = Relatar novamente
# Context: Atari 7800 debugger, Guest faults panel: hint that reads of uninitialised RAM are only tracked if the console is restarted while this panel is open.
debug-a7800-guest-ram = Desligue e ligue o console com este painel aberto para acompanhar a inicialização da RAM.
# Context: Atari 7800 debugger, Guest faults panel: shown when no faults have been found.
debug-a7800-guest-empty = Nenhuma observação até agora.
# Context: Atari 7800 debugger, Guest faults panel: button that copies a fault description as a prompt for an AI assistant.
debug-a7800-guest-copy = Copiar prompt
# Context: Debugger tab and heading showing the state of the Atari 7800 sound chips.
debug-a7800-audio = Áudio do 7800
# Context: Atari 7800 debugger, audio panel: column header for the sound channel number.
debug-a7800-channel = Canal
# Context: Atari 7800 debugger, audio panel: column header for a POKEY channel's counter, also the label before the two YM2151 timer values.
debug-a7800-timer = Temporizador
# Context: Atari 7800 debugger, audio panel: column header for the value a POKEY channel currently feeds to the digital-to-analog converter.
debug-a7800-dac = DAC
# Context: Atari 7800 debugger, audio panel: column header for the note and frequency a POKEY channel is playing.
debug-a7800-pitch = Altura
# Context: Atari 7800 debugger, audio panel: checkbox that silences one sound channel.
debug-a7800-mute = Silenciar
# Context: Atari 7800 debugger, audio panel: checkbox that plays only the checked sound channels.
debug-a7800-solo = Solo
# Context: Atari 7800 debugger, audio panel: footnote under the POKEY tables about the accuracy of the pitch column; Φ2 is the chip's clock.
debug-a7800-pitch-hint = As notas do POKEY usam o clock rápido Φ2 nominal. Ciclos lentos do barramento podem baixar a altura das notas.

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
keypad-port = Porta { $port }
# Context: Keypad window: tab for the keys on the console's own case, beside the tabs for its ports. Room: ~10 characters.
keypad-console = Console
# Context: Screen reader name of a keypad key: $key is the mark on the key, $name is what the game's manual calls it.
keypad-key-named = { $key }: { $name }
# Context: Screen reader name of the picture the player chose to show above the keypad.
keypad-picture-alt = Sua imagem para o teclado deste jogo
# Context: Keypad window button: opens joystick calibration. Room: ~28 characters.
keypad-calibrate = Calibrar joystick…
# Context: Keypad window button: picks a PNG file to show above the keys. Room: ~22 characters.
keypad-choose-picture = Escolher imagem…
# Context: Keypad window button: stops showing the chosen picture. Room: ~22 characters.
keypad-remove-picture = Remover imagem
# Context: Keypad window, help for players using a gamepad. South and East are button positions. Room: two lines.
keypad-pad-hint = Mova com o direcional. O botão de baixo aperta a tecla e fecha. O da direita só fecha.
# Context: Keypad window: the chosen picture file cannot be shown. Room: two lines.
keypad-picture-unreadable = Não é possível mostrar esta imagem. Escolha um arquivo PNG.
# Context: Shown when the chosen keypad picture has a file name that cannot be stored. Room: one or two sentences.
keypad-picture-name = Não é possível salvar este nome de arquivo. Renomeie o arquivo e escolha de novo.
# Context: Keypad window checkbox: puts key outlines directly on the chosen card picture instead of below it. Room: ~24 characters.
keypad-keys-on-picture = Teclas sobre a imagem
# Context: Keypad window button: shows or hides the four inset sliders for Keys on the picture. Room: ~16 characters.
keypad-key-area = Área das teclas
# Context: Keypad window slider: left inset of the key area on the card picture, in percent of width. Room: ~14 characters.
keypad-area-left = Esquerda
# Context: Keypad window slider: top inset of the key area on the card picture, in percent of height. Room: ~14 characters.
keypad-area-top = Topo
# Context: Keypad window slider: right inset of the key area on the card picture, in percent of width. Room: ~14 characters.
keypad-area-right = Direita
# Context: Keypad window slider: bottom inset of the key area on the card picture, in percent of height. Room: ~14 characters.
keypad-area-bottom = Base
# Context: Title of the window with the player's own image over the picture of the game. Room: ~24 characters.
screen-overlay-title = Película de tela
# Context: Screen overlay window: checkbox that shows the image over the picture. Room: ~16 characters.
screen-overlay-show = Mostrar
# Context: Screen overlay window: screen reader name of the list of the game's overlays.
screen-overlay-slot = Película
# Context: Screen overlay window: one row of the list of overlays; $slot is its number, 1 to 8, and $file the name of its file. Room: ~28 characters.
screen-overlay-named = { $slot }: { $file }
# Context: Screen overlay window: stands for the file name in a row that has no file. Room: ~16 characters.
screen-overlay-empty = vazia
# Context: Screen overlay window: help for a row that has no file. Room: three lines.
screen-overlay-empty-help = Escolha uma imagem PNG para colocar sobre a imagem do jogo, como uma película de plástico na TV. As áreas transparentes deixam o jogo aparecer.
# Context: Screen overlay window button: picks a PNG file. Room: ~22 characters.
screen-overlay-choose = Escolher imagem…
# Context: Screen overlay window button: takes the image out of this row. The file is kept. Room: ~22 characters.
screen-overlay-remove = Remover
# Context: Screen overlay window: the chosen file cannot be shown. Room: two lines.
screen-overlay-unreadable = Não é possível mostrar esta imagem. Escolha um arquivo PNG.
# Context: Shown when the chosen overlay has a file name that cannot be stored. Room: one or two sentences.
screen-overlay-name = Não é possível salvar este nome de arquivo. Renomeie o arquivo e escolha de novo.
# Context: Screen overlay window: slider for the left edge of the image, in percent of the picture's width. Room: ~16 characters.
screen-overlay-left = Esquerda
# Context: Screen overlay window: slider for the top edge of the image, in percent of the picture's height. Room: ~16 characters.
screen-overlay-top = Topo
# Context: Screen overlay window: slider for the width of the image, in percent of the picture's width. Room: ~16 characters.
screen-overlay-width = Largura
# Context: Screen overlay window: slider for the height of the image, in percent of the picture's height. Room: ~16 characters.
screen-overlay-height = Altura
# Context: Screen overlay window: slider for how opaque the image is. Room: ~16 characters.
screen-overlay-opacity = Opacidade
# Context: Screen overlay window: slider for the light of the room on the front of the image. Room: ~16 characters.
screen-overlay-room = Luz ambiente
# Context: Screen overlay window: help under the room light slider. Room: three lines.
screen-overlay-room-help = Quanto a película aparece onde a imagem é escura.
# Context: Screen overlay window button: puts the image back over the whole picture. Room: ~28 characters.
screen-overlay-reset = Cobrir a imagem inteira
# Context: Title of the joystick calibration dialog; $port is the console port, 1 to 4. Room: one line.
calibration-title = Calibrar joystick, porta { $port }
# Context: Title of the stick calibration dialog; $number is the player's controller, from 1. Room: one line.
calibration-title-left-stick = Calibrar controle { $number }, analógico esquerdo
# Context: Title of the stick calibration dialog; $number is the player's controller, from 1. Room: one line.
calibration-title-right-stick = Calibrar controle { $number }, analógico direito
# Context: Title of the dialog that adjusts one stick, trigger or knob. $control is the control and its port. Room: one line.
adjust-title = Ajustar { $control }
# Context: Adjust dialog, above a bar that follows the player's stick or trigger; also the bar's accessible name. Room: one line.
adjust-place = Posição atual
# Context: Adjust dialog, choice for a knob: it goes where the stick is. Room: ~26 characters.
adjust-follow = Seguir o analógico
# Context: Adjust dialog, choice for a knob: it turns for as long as the stick is held. Room: ~26 characters.
adjust-turn = Girar enquanto segura
# Context: Adjust dialog, slider in percent: how far or fast the control moves. Room: ~20 characters.
adjust-sensitivity = Sensibilidade
# Context: Adjust dialog, slider in percent: travel near the rest of a stick or trigger that does nothing. Room: ~20 characters.
adjust-dead-zone = Zona morta
# Context: Adjust dialog button: exchanges the control's two directions. Room: ~18 characters.
adjust-reverse = Inverter
# Context: Adjust dialog button: puts the knob of the running game in its middle. Room: ~18 characters.
adjust-center = Centralizar
# Context: Adjust dialog button: opens the calibration of the stick. Room: ~22 characters.
adjust-calibrate = Calibrar analógico…
# Context: Adjust dialog button that closes it. Every change is already in use. Room: ~16 characters.
adjust-done = Concluir
# Context: Game menu item, command palette row and quick menu item: shows the switches and knobs on the case of the emulated console. Room: ~24 characters.
shell-menu-console-panel = Controles do console
# Context: Title of the window with the switches and knobs on the case of the emulated console. Room: ~24 characters.
console-panel-title = Controles do console
# Context: Console controls window: a switch is on. Room: ~8 characters.
console-panel-on = Ligado
# Context: Console controls window: a switch is off. Room: ~8 characters.
console-panel-off = Desligado
# Context: Console controls window, button beside a knob: puts it in its middle. Room: ~12 characters.
console-panel-center = Centralizar
# Context: Console controls window, accessible name of "Center". $control is the knob. Read by screen readers only.
console-panel-center-for = Centralizar { $control }
# Context: One button in the list of shell-chip-start-buttons. $button is its name on the console, $key the key or controller button that presses it. Room: ~16 characters.
console-panel-button-key = { $button }: { $key }
# Context: Console controls window, help for players using a gamepad. South and East are button positions. Room: two lines.
console-panel-pad-hint = Cima e baixo escolhem, esquerda e direita mudam. O botão de baixo alterna ou centraliza. O da direita fecha.
# Context: Same help when the window has only buttons to press. Room: two lines.
console-panel-pad-hint-buttons = Cima e baixo escolhem. O botão de baixo aperta. O da direita fecha.
# Context: Console controls window, while a recorded movie plays. Room: one line.
console-panel-movie = A gravação move estes controles.
# Context: Joystick calibration, step 1. Room: two lines.
calibration-rest = Solte o analógico e escolha Avançar.
# Context: Joystick calibration, step 2. Room: two lines.
calibration-circle = Gire o analógico até o fim algumas vezes e escolha Salvar.
# Context: Joystick calibration, help for players using a gamepad. South and East are button positions. Room: two lines.
calibration-pad-hint = Botão de baixo: Avançar ou Salvar. Botão da direita: Cancelar.
# Context: Joystick calibration button: go to step 2. Room: ~16 characters.
calibration-next = Avançar
# Context: Joystick calibration button: keep what was measured. Room: ~16 characters.
calibration-save = Salvar
# Context: Joystick calibration button: go back to step 1. Room: ~18 characters.
calibration-restart = Recomeçar
# Context: Joystick calibration button: forget the measurements and use the standard range. Room: ~18 characters.
calibration-defaults = Usar o padrão
# Context: Screen reader name of the square that shows where the stick is.
calibration-plot = Posição do analógico

# Atari 5200 debugger
# Context: Atari 5200 memory viewer: name of the address space holding the last values written to the GTIA chip registers. Room: ~24 characters.
debug-a5200-gtia-shadow = Escritas do GTIA
# Context: Atari 5200 memory viewer: name of the address space holding the last values written to the ANTIC chip registers. Room: ~24 characters.
debug-a5200-antic-shadow = Escritas do ANTIC
# Context: Atari 5200 memory viewer: name of the address space holding the last values written to the POKEY chip registers. Room: ~24 characters.
debug-a5200-pokey-shadow = Escritas do POKEY
# Context: Atari 5200 profiler: collapsible heading over the execution cost of each cartridge bank. Room: ~30 characters.
debug-a5200-profile-banks = Totais por banco do cartucho
# Context: Atari 5200 profiler: name of the code that is in no cartridge bank. Room: ~16 characters.
debug-a5200-unbanked = Sem banco
# Context: Atari 5200 profiler: collapsible heading over the cost of each interrupt handler. Room: ~30 characters.
debug-a5200-profile-interrupts = Rotinas de interrupção
# Context: Atari 5200 profiler row: $name is a hex bank number or the unbanked label; $instructions counts executed instructions; $ticks counts master clock ticks. Room: one line.
debug-a5200-bank-cost = { $name } · { $instructions } instruções · { $ticks } ciclos do relógio mestre
# Context: Atari 5200 profiler row: $source is a hardware interrupt name, $address where the handler starts, $entries how often it ran, $ticks its master clock ticks including what it calls. Room: one line.
debug-a5200-handler-cost = { $source } em { $address } · { $entries } entradas · { $ticks } ciclos mestre, com sub-rotinas

## PC Engine video viewers (#597).

# Context: Video debugger tab of a PC Engine game. Room: ~10 characters.
shell-debugger-pce-tab = Vídeo
# Context: PC Engine video panel while the other video chip is being read. Room: one line.
shell-debugger-pce-reading = Lendo a sessão…
# Context: PC Engine video panel when the viewers cannot be read. Room: one line.
shell-debugger-pce-unavailable = Os visualizadores de vídeo não estão disponíveis neste ponto.
# Context: Button that picks one of the two video chips of a SuperGrafx; VDC is the chip name. Room: ~8 characters.
shell-debugger-pce-vdc = VDC { $number }
# Context: Page button in the PC Engine video panel: tile graphics. Room: ~12 characters.
shell-debugger-pce-tiles = Tiles
# Context: Page button and table column: color palette. Room: ~12 characters.
shell-debugger-pce-palette = Paleta
# Context: Page button: chip registers. Room: ~12 characters.
shell-debugger-pce-registers = Registradores
# Context: Page button: per-line raster information. Room: ~12 characters.
shell-debugger-pce-raster = Raster
# Context: Choice of which tiles to show: the background's. Room: ~24 characters.
shell-debugger-pce-background-tiles = Tiles de fundo
# Context: Choice of which tiles to show: the 16×16 sprite blocks. Room: ~24 characters.
shell-debugger-pce-sprite-cells = Blocos de sprites
# Context: Palette picker entry; $number is 0–15. Room: ~14 characters.
shell-debugger-pce-palette-number = Paleta { $number }
# Context: Checkbox: draw sprite cells from the second pair of bit planes. Room: ~28 characters.
shell-debugger-pce-plane-pair = Segundo par de planos
# Context: Tooltip of a sprite cell; $cell and $address are hexadecimal numbers. Room: one line.
shell-debugger-pce-cell-hover = Bloco { $cell } · palavra { $address } da VRAM
# Context: Tooltip of a background tile; $tile and $address are hexadecimal numbers. Room: one line.
shell-debugger-pce-tile-hover = Tile { $tile } · palavra { $address } da VRAM
# Context: Size of the background map (BAT) in tiles. Room: one line.
shell-debugger-pce-bat-size = BAT: { $width }×{ $height } tiles
# Context: Legend of the outline drawn on the map; BXR and BYR are register names. Room: one line.
shell-debugger-pce-bat-window = Contorno: janela da tela em BXR/BYR, dando a volta nas bordas do mapa
# Context: Tooltip of a map cell; $tile is a hexadecimal number. Room: one line.
shell-debugger-pce-bat-hover = Coluna { $column }, linha { $row } · tile { $tile } · paleta { $palette }
# Context: Sprite page: no screen line exceeds the sprite limit. Room: one line.
shell-debugger-pce-no-overflow = Nenhuma linha tem mais de 16 blocos de sprite.
# Context: Sprite page warning; $lines is a list such as 3–5, 9. Room: one line.
shell-debugger-pce-overflow-lines = Linhas acima do limite de sprites: { $lines }
# Context: Slider that picks the screen line to inspect. Room: ~20 characters.
shell-debugger-pce-display-line = Linha da tela
# Context: Sprite use of the chosen screen line. Room: one line.
shell-debugger-pce-line-load = Linha { $line }: { $cells } blocos pedidos, no máximo { $limit } exibidos
# Context: Note under the sprite counts; SATB is the sprite table. Room: two lines.
shell-debugger-pce-selection-note = Seleção na ordem da SATB. Um apagamento curto pode descartar mais blocos.
# Context: Sprite table column: the sprite picture. Room: ~10 characters.
shell-debugger-pce-image = Imagem
# Context: Sprite table column: width and height. Room: ~10 characters.
shell-debugger-pce-size = Tamanho
# Context: Sprite table column: pattern number. Room: ~10 characters.
shell-debugger-pce-pattern = Padrão
# Context: Sprite table column: priority over the background. Room: ~12 characters.
shell-debugger-pce-priority = Prioridade
# Context: Sprite table column: mirroring. Room: ~10 characters.
shell-debugger-pce-flip = Espelho
# Context: Sprite table column: state on the chosen screen line. Room: ~14 characters.
shell-debugger-pce-on-line = Nesta linha
# Context: Sprite priority value: drawn over the background. Room: ~10 characters.
shell-debugger-pce-front = Na frente
# Context: Sprite priority value: drawn behind the background. Room: ~10 characters.
shell-debugger-pce-behind = Atrás
# Context: Sprite state on the line: displayed. Room: ~12 characters.
shell-debugger-pce-shown = Exibido
# Context: Sprite state on the line: cut by the sprite limit. Room: ~12 characters.
shell-debugger-pce-sprite-dropped = Descartado
# Context: Sprite state on the line: half cut by the sprite limit. Room: ~16 characters.
shell-debugger-pce-partly-dropped = Metade cortada
# Context: Heading over the background colors. Room: ~28 characters.
shell-debugger-pce-background-palettes = Paletas de fundo
# Context: Heading over the sprite colors. Room: ~28 characters.
shell-debugger-pce-sprite-palettes = Paletas de sprites
# Context: Tooltip of a color; $index and $value are hexadecimal numbers. Room: one line.
shell-debugger-pce-entry = Entrada { $index } · valor { $value }
# Context: Raster page: where the beam stopped; clocks are master clocks. Room: one line.
shell-debugger-pce-beam = Linha { $line }, clock { $clocks }, contador de raster { $counter }
# Context: Programmed horizontal display window in dots. Room: one line.
shell-debugger-pce-horizontal = Horizontal: sinc. { $sync }, início { $start }, largura { $width }, fim { $end } pontos
# Context: Programmed vertical display window in lines. Room: one line.
shell-debugger-pce-vertical = Vertical: sinc. { $sync }, início { $start }, altura { $height }, fim { $end } linhas
# Context: Burst mode (display off for the whole field) is active. Room: one line.
shell-debugger-pce-burst-on = Modo burst: ligado
# Context: Burst mode is not active. Room: one line.
shell-debugger-pce-burst-off = Modo burst: desligado
# Context: Registers of the VRAM copy (DMA); values are hexadecimal. Room: one line.
shell-debugger-pce-vram-dma = DMA de VRAM: origem { $source }, destino { $destination }, tamanho { $length }
# Context: Sprite table copy that runs when requested. Room: one line.
shell-debugger-pce-satb-once = DMA da SATB: origem { $source }, sob pedido
# Context: Sprite table copy that runs every field. Room: one line.
shell-debugger-pce-satb-repeat = DMA da SATB: origem { $source }, a cada campo
# Context: Button that starts recording per-line information. Room: ~20 characters.
shell-debugger-pce-start-capture = Iniciar captura
# Context: Button that stops the recording. Room: ~20 characters.
shell-debugger-pce-stop-capture = Parar captura
# Context: Button that empties the recording. Room: ~20 characters.
shell-debugger-pce-clear-capture = Limpar histórico
# Context: Note under the recording buttons. Room: two lines.
shell-debugger-pce-capture-hint = Execute ou avance após iniciar. Parar ou carregar um estado descarta as linhas.
# Context: Checkbox: show the field before the one in progress. Room: ~28 characters.
shell-debugger-pce-previous-field = Mostrar campo anterior
# Context: Heading of the recorded lines; $field is the field number. Room: one line.
shell-debugger-pce-field = Campo { $field }
# Context: Raster table column: video line. Room: ~8 characters.
shell-debugger-pce-line = Linha
# Context: Raster table column: the chip's raster counter. Room: ~10 characters.
shell-debugger-pce-counter = Contador
# Context: Raster table column: display, blanking or burst. Room: ~10 characters.
shell-debugger-pce-state = Estado
# Context: Raster table column: clock of the line where the raster interrupt fired. Room: ~12 characters.
shell-debugger-pce-compare-clock = Clock do RCR
# Context: Raster table value: burst mode. Room: ~10 characters.
shell-debugger-pce-burst = Burst
# Context: Raster table value: picture lines. Room: ~10 characters.
shell-debugger-pce-display = Imagem
# Context: Raster table value: lines outside the picture. Room: ~10 characters.
shell-debugger-pce-blanking = Apagado
# Context: SuperGrafx priority chip: width of one of its two windows. Room: one line.
shell-debugger-pce-window = Largura da janela { $number }: { $width }
# Context: SuperGrafx: which video chip the ST0, ST1 and ST2 instructions write. Room: one line.
shell-debugger-pce-st-target = ST0–ST2 escrevem no VDC { $number }
# Context: Button that saves the shown graphics as a PNG file. Room: ~16 characters.
shell-debugger-pce-save-png = Salvar PNG…
# Context: Context menu item: copy the picture. Room: ~24 characters.
shell-debugger-pce-copy-image = Copiar imagem
# Context: Context menu item: save the picture. Room: ~24 characters.
shell-debugger-pce-save-image = Salvar imagem…

# Game Boy Advance debugger panels
# Context: GBA debugger, engine panels: state label of a channel, timer or DMA that is running now. Room: ~32 characters.
debug-gba-active = Ativo
# Context: GBA debugger: button that writes the edited value. Room: ~32 characters.
debug-gba-apply = Aplicar
# Context: Title of the GBA audio debugger panel. Room: ~32 characters.
debug-gba-audio = Áudio do GBA
# Context: GBA PPU panel: view of the two bitmap pages (modes 3 to 5). Room: ~32 characters.
debug-gba-bitmap = Páginas de bitmap
# Context: GBA PPU panel: label before the number of the 16 KiB tile data block. Room: ~32 characters.
debug-gba-charblock = Bloco de caracteres
# Context: GBA events panel: button that forgets the collected events. Room: ~32 characters.
debug-gba-clear = Limpar histórico
# Context: GBA debugger: the direct memory access engine. Keep the acronym. Room: ~32 characters.
debug-gba-dma = DMA
# Context: GBA events panel: label before the count of events that did not fit in the log. Room: ~32 characters.
debug-gba-dropped = Eventos descartados
# Context: GBA audio panel: volume envelope of a sound channel. Room: ~32 characters.
debug-gba-envelope = Envelope
# Context: Title of the GBA events debugger panel. Room: ~32 characters.
debug-gba-events = Eventos do GBA
# Context: GBA events panel: label before the number of the video field. Room: ~32 characters.
debug-gba-field = Campo
# Context: GBA events panel: event type, a Direct Sound FIFO asked for more data. Room: ~32 characters.
debug-gba-fifo-request = Solicitação de recarga do FIFO
# Context: GBA debugger: the horizontal blanking period. Keep the term. Room: ~32 characters.
debug-gba-hblank = HBlank
# Context: Title of the GBA I/O register panel. Room: ~32 characters.
debug-gba-io = E/S do GBA
# Context: GBA events panel: event type, the program wrote an I/O register. Room: ~32 characters.
debug-gba-io-write = Escrita de E/S
# Context: GBA events panel: event type, an interrupt was requested. Room: ~32 characters.
debug-gba-irq = Solicitação de IRQ
# Context: GBA events panel: button that shows the newest field. Room: ~32 characters.
debug-gba-latest = Campo mais recente
# Context: GBA PPU panel: view of the separate picture layers. Room: ~32 characters.
debug-gba-layers = Camadas
# Context: GBA debugger: label before a scanline number. Room: ~32 characters.
debug-gba-line = Linha
# Context: GBA PPU panel: checkbox that redraws the line being displayed from the current registers. Room: ~32 characters.
debug-gba-line-preview = Recompor a linha visível atual
# Context: GBA PPU panel: view of a background tile map. Room: ~32 characters.
debug-gba-map = Mapa de tiles
# Context: GBA audio panel: checkbox that silences one channel in the speakers only; the emulated sound is unchanged. Room: ~32 characters.
debug-gba-mute = Silenciar na reprodução
# Context: GBA events panel: shown while the log is empty. Room: ~32 characters.
debug-gba-no-events = Execute ou avance um passo para capturar eventos.
# Context: GBA PPU panel: shown when the current video mode has no such picture. Room: ~32 characters.
debug-gba-no-image = Esta imagem está indisponível no modo atual.
# Context: GBA PPU panel: view of the sprite list. Room: ~32 characters.
debug-gba-oam = Objetos
# Context: GBA PPU panel: sprite drawing cycles a line needs against the cycles it has. Room: ~32 characters.
debug-gba-obj-cost = Demanda / orçamento de OAM por linha (ciclos)
# Context: GBA events panel: button that opens the panel of the engine behind the event. Room: ~32 characters.
debug-gba-open-engine = Abrir unidade
# Context: GBA events panel: button that shows the instruction that caused the event. Room: ~32 characters.
debug-gba-open-instruction = Abrir instrução
# Context: GBA PPU panel: view of the color palette. Room: ~32 characters.
debug-gba-palette = Paleta
# Context: GBA PPU panel: note under the palette, background colors are above and sprite colors below. Room: ~32 characters.
debug-gba-palette-banks = BG acima, OBJ abaixo
# Context: GBA audio panel: period of a sound channel. Room: ~32 characters.
debug-gba-period = Período
# Context: GBA audio panel: follows a number, bytes of a FIFO sample word still to be played. Room: ~32 characters.
debug-gba-pipe-bytes = bytes no buffer de reprodução
# Context: Title of the GBA picture debugger panel. Room: ~32 characters.
debug-gba-ppu = PPU do GBA
# Context: GBA debugger: the cartridge prefetch buffer. Room: ~32 characters.
debug-gba-prefetch = Pré-busca do Game Pak
# Context: GBA events panel: legend of the raster chart, lines go down and dots go right; D+cycle is the notation used in the details. Room: ~32 characters.
debug-gba-raster-axis = Linha ↓ · Ponto → · D+ciclo nos detalhes
# Context: GBA debugger: label before the oscillator cycle at which an engine can run again. Room: ~32 characters.
debug-gba-ready = Disponível no ciclo do oscilador
# Context: GBA debugger: reload value of a timer or DMA counter. Room: ~32 characters.
debug-gba-reload = Recarga
# Context: GBA debugger: units a DMA channel still has to move. Room: ~32 characters.
debug-gba-remaining = Restante
# Context: GBA debugger: state label of a DMA channel that may take the bus. Room: ~32 characters.
debug-gba-runnable = Pronto para executar
# Context: GBA PPU panel: button that saves the picture shown, opens a file dialog. Room: ~32 characters.
debug-gba-save = Salvar PNG…
# Context: GBA audio panel: label before the step number of the sound sequencer. Room: ~32 characters.
debug-gba-sequencer = Passo do sequenciador
# Context: GBA audio panel: checkbox that plays only this channel in the speakers. Room: ~32 characters.
debug-gba-solo = Solo na reprodução
# Context: GBA events panel: button that starts collecting events. Room: ~32 characters.
debug-gba-start = Iniciar captura
# Context: GBA events panel: button that stops collecting events. Room: ~32 characters.
debug-gba-stop = Parar captura
# Context: GBA PPU panel: view of the tile data. Room: ~32 characters.
debug-gba-tiles = Tiles
# Context: GBA events panel: event type, a timer overflowed. Room: ~32 characters.
debug-gba-timer = Estouro do temporizador
# Context: GBA audio panel: sample memory of the wave channel. Keep the term. Room: ~32 characters.
debug-gba-wave = RAM de onda
# Context: GBA PPU panel: checkbox that outlines the windows on the picture. Room: ~32 characters.
debug-gba-window-preview = Retângulos das janelas e janela OBJ amostrada na linha atual
# Context: GBA PPU panel: heading of the window and blending registers. Room: ~32 characters.
debug-gba-windows = Janelas e mistura de cores
# Context: GBA debugger: label before the video mode number or the mode of an engine. Room: ~32 characters.
debug-gba-mode = Modo
# Context: GBA PPU panel: label before the bitmap page number. Room: ~32 characters.
debug-gba-page = Página
# Context: GBA PPU panel: DISPCNT bit that frees sprite memory during horizontal blanking. Room: ~32 characters.
debug-gba-hblank-obj = Acesso a OBJ durante HBlank
# Context: GBA PPU panel: DISPCNT bit, sprite tiles are laid out in one dimension. Room: ~32 characters.
debug-gba-obj-layout = OBJ 1D
# Context: GBA PPU panel: DISPCNT bit that turns the picture off. Room: ~32 characters.
debug-gba-blank = Branco forçado
# Context: GBA PPU panel: the current line equals the line chosen for the interrupt. Keep VCOUNT. Room: ~32 characters.
debug-gba-vcount-match = Coincidência de VCOUNT
# Context: GBA PPU panel: drawing priority of a layer or sprite. Room: ~32 characters.
debug-gba-priority = Prioridade
# Context: GBA PPU panel: the mosaic effect. Room: ~32 characters.
debug-gba-mosaic = Mosaico
# Context: GBA PPU panel: label before the number of the 2 KiB tile map block. Room: ~32 characters.
debug-gba-screenblock = Bloco de tela
# Context: GBA PPU panel: an affine background repeats beyond its edges. Room: ~32 characters.
debug-gba-wrap = Repetição
# Context: GBA PPU panel: size of a background or sprite. Room: ~32 characters.
debug-gba-size = Tamanho
# Context: GBA DMA registers: how the destination address changes. Room: ~32 characters.
debug-gba-dst-mode = Modo de destino
# Context: GBA DMA registers: how the source address changes. Room: ~32 characters.
debug-gba-src-mode = Modo de origem
# Context: GBA DMA registers: the channel starts again at the next trigger. Room: ~32 characters.
debug-gba-repeat = Repetição
# Context: GBA DMA registers: what triggers the transfer. Room: ~32 characters.
debug-gba-start-timing = Disparo
# Context: GBA registers: enable bit of a channel or timer. Room: ~32 characters.
debug-gba-enable = Habilitação
# Context: GBA timer registers: clock divider. Room: ~32 characters.
debug-gba-prescaler = Pré-escalador
# Context: GBA timer registers: the timer counts the overflows of the timer before it. Room: ~32 characters.
debug-gba-cascade = Cascata
# Context: GBA registers: WAITCNT bit that tells a Game Boy cartridge from a GBA one. Room: ~32 characters.
debug-gba-pak-type = Tipo de Game Pak
# Context: GBA events panel: event type, DMA refilled a Direct Sound FIFO. Room: ~32 characters.
debug-gba-fifo-refill = Recarga do FIFO por DMA
# Context: GBA PPU panel: blending register value, no effect. Room: ~32 characters.
debug-gba-blend-none = Sem efeito de cor
# Context: GBA PPU panel: blending register value, two layers are mixed. Room: ~32 characters.
debug-gba-blend-alpha = Mistura alfa
# Context: GBA PPU panel: blending register value, fade to white. Room: ~32 characters.
debug-gba-blend-light = Clarear
# Context: GBA PPU panel: blending register value, fade to black. Room: ~32 characters.
debug-gba-blend-dark = Escurecer
# Context: GBA debugger: button that starts editing a value. Room: ~32 characters.
debug-gba-edit = Editar
# Context: GBA debugger: input label, hexadecimal byte offset of the edit. Room: ~32 characters.
debug-gba-offset = Deslocamento em bytes (hex)
# Context: GBA debugger: input label, hexadecimal 16-bit value of the edit. Room: ~32 characters.
debug-gba-word = Meia palavra (hex)
## Atari 7800 CPU and bus

# Context: Debugger tab for the SALLY CPU's instructions and the bus events shared with MARIA.
debug-a7800-cpu-bus = CPU e barramento
# Context: Atari 7800 debugger, CPU and bus panel: button that runs until MARIA starts the next display zone.
debug-a7800-step-zone = Próxima zona
# Context: Atari 7800 debugger, CPU and bus panel: button that runs until the next display list interrupt (DLI).
debug-a7800-next-dli = Próxima DLI
# Context: Atari 7800 debugger, CPU and bus panel: choice that lists individual bus events.
debug-a7800-bus-events = Eventos do barramento
# Context: Atari 7800 debugger, CPU and bus panel: choice that lists executed instructions.
debug-a7800-instructions = Instruções
# Context: Atari 7800 debugger, CPU and bus panel: shown before any activity has been captured.
debug-a7800-cpu-bus-waiting = Retome a execução para capturar a atividade da CPU e do barramento.
# Context: Atari 7800 debugger, CPU and bus panel: describes the capture. { $since } is the clock tick it starts at, { $dropped } the number of records lost.
debug-a7800-bus-coverage = Captura a partir do tique { $since } · { $dropped } descartados
# Context: Atari 7800 debugger, CPU and bus panel: shown in an instruction row when the instruction's bytes could not be read, so it cannot be disassembled.
debug-a7800-bytes-unavailable = Bytes da instrução indisponíveis
# Context: Atari 7800 debugger, CPU and bus panel: tag on an event row where the CPU was given the bus for one access.
debug-a7800-grant = concessão
# Context: Atari 7800 debugger, CPU and bus panel: event row for the CPU being stopped. { $pin } is HALT or WSYNC, { $address } the hexadecimal address it was accessing, { $until } the tick it resumes.
debug-a7800-hold = { $pin } mantém ${ $address } até o tique { $until }
# Context: Atari 7800 debugger, CPU and bus panel: event row for MARIA giving the bus back to the CPU.
debug-a7800-bus-release = MARIA libera o barramento
# Context: Atari 7800 debugger, CPU and bus panel: event row for a display list interrupt (DLI) reaching the CPU.
debug-a7800-dli-delivered = DLI entregue
# Context: Atari 7800 debugger, CPU and bus panel: event row for the CPU entering an interrupt. { $pin } is NMI or IRQ, { $ticks } the delay in clock ticks.
debug-a7800-interrupt-latency = Entrada de { $pin } · { $ticks } tiques
# Context: Atari 7800 debugger, CPU and bus panel: event row for the CPU entering an interrupt whose delay is unknown. { $pin } is NMI or IRQ.
debug-a7800-interrupt-unavailable = Entrada de { $pin } · latência indisponível
# Context: Instruction in the Remote debugger section for an Atari 7800 game, above the server address.
debug-a7800-gdb-client = Conecte-se com um cliente GDB local compatível com MOS 6502.

# Context: Atari 7800 debugger, memory panel: button in the code/data tab that copies the disassembled cartridge as DASM assembler source.
debug-a7800-dasm-copy = Copiar código-fonte DASM
# Context: Atari 7800 debugger, memory panel: confirmation shown after the disassembly was copied to the clipboard.
debug-a7800-dasm-copied = A desmontagem do cartucho foi copiada para a área de transferência.
# Context: Atari 7800 debugger, memory panel: error shown when the disassembly could not be produced.
debug-a7800-dasm-error = Não foi possível exportar a desmontagem do cartucho.

# Context: Atari 7800 debugger, memory panel: heading shown when editing the High Score Cartridge save RAM.
debug-a7800-score-editor = Editor de recordes
# Context: Atari 7800 debugger, memory panel: warning under the high-score editor heading that all games use the same save and debugger edits are not kept afterwards.
debug-a7800-score-sram = Os jogos compartilham este salvamento. As alterações do depurador ficam nesta sessão.
# Context: Atari 7800 debugger, memory panel: hint shown while the game is running and bytes cannot be edited.
debug-a7800-pause-to-edit = Pause para editar ou congelar bytes.
# Context: Atari 7800 debugger, memory panel: hint shown when paused and no byte is selected.
debug-a7800-select-to-edit = Selecione um byte na grade para editar ou congelar um intervalo.
# Context: Atari 7800 debugger, memory panel: placeholder in the text box for the new byte values in hexadecimal.
debug-a7800-edit-bytes = Bytes hexadecimais
# Context: Atari 7800 debugger, memory panel: button that writes the typed bytes starting at the selected address.
debug-a7800-write-bytes = Gravar bytes
# Context: Atari 7800 debugger, memory panel: label of the number input for how many bytes to freeze from the selected address.
debug-a7800-freeze-length = Bytes a congelar
# Context: Atari 7800 debugger, memory panel: button that locks the selected bytes at their current values.
debug-a7800-freeze-bytes = Congelar bytes atuais
# Context: Atari 7800 debugger, memory panel: button beside a frozen address range that releases it.
debug-a7800-unfreeze = Descongelar

## Atari Jaguar video viewers

# Context: Title and menu item of the debugger panel for sound output.
debug-jag-audio = Áudio do Jaguar
# Context: Title and menu item of the debugger panel for the CD unit.
debug-jag-cd = Jaguar CD
# Context: Title and menu item of the debugger panel for the save memories.
debug-jag-saves = Dispositivos de salvamento
# Context: Title and menu item of the debugger panel for the controllers.
debug-jag-ports = Portas de controle
# Context: Device panels when the emulation stopped where the device cannot be read.
debug-jag-device-unavailable = Este dispositivo não está disponível neste ponto.
# Context: Audio panel label: the serial clock in use. SCLK is a register name.
debug-jag-sclk = SCLK efetivo
# Context: Audio panel, value of Effective SCLK: no clock is running.
debug-jag-sclk-idle = Inativo
# Context: Audio panel, value of Effective SCLK: the Jerry chip makes the clock.
debug-jag-sclk-internal = Clock do Jerry
# Context: Audio panel, value of Effective SCLK: the CD unit makes the clock.
debug-jag-sclk-external = Clock externo
# Context: Audio panel, title of the graph with the console's sound. I²S is the link's name.
debug-jag-i2s-output = Saída I²S
# Context: Audio panel, title of the graph with the disc's sound. CD-DA is the format's name.
debug-jag-cdda-input = Entrada CD-DA
# Context: Audio panel graphs before any sound was recorded.
debug-jag-no-audio = Aguardando amostras de áudio
# Context: CD and audio panels, note above a list whose oldest entries are gone.
debug-jag-history-cut = { $count } entradas antigas descartadas
# Context: CD panel label: the disc in the tray.
debug-jag-disc = Disco
# Context: CD panel, title of the list with waiting data. FIFO is the hardware's queue.
debug-jag-fifo = FIFO (palavras de 32 bits)
# Context: CD panel label: the half of a queue entry that is kept for the next read.
debug-jag-fifo-low = Palavra baixa retida
# Context: CD panel, title of one session's track list. TOC means table of contents.
debug-jag-toc-session = TOC da sessão { $session }
# Context: CD panel, title of the log of messages with the drive. DSA is the link's name.
debug-jag-dsa = Registro de comandos e respostas DSA
# Context: Drive log, kind of entry: sent to the drive.
debug-jag-dsa-command = Comando
# Context: Drive log, kind of entry: received from the drive.
debug-jag-dsa-response = Resposta
# Context: CD panel, disc number in the list of sectors read.
debug-jag-sector-disc = Disco { $disc }
# Context: Save devices panel, section title: the save memory in the cartridge.
debug-jag-cart-eeprom = EEPROM do cartucho
# Context: Save devices panel, section title: the save memory in the CD unit.
debug-jag-cd-eeprom = EEPROM do CD
# Context: Save devices panel, section title. The product name of a save cartridge.
debug-jag-memory-track = Memory Track
# Context: Save devices panel, when the machine does not have this device.
debug-jag-save-unfitted = Este dispositivo de salvamento não está instalado.
# Context: Save devices panel, size and number of the last change.
debug-jag-save-size = { $bytes } bytes · geração { $generation }
# Context: Save devices panel, label of the field to jump to a hexadecimal position.
debug-jag-save-offset = Deslocamento hex.
# Context: Controller ports panel label: the button row that the game selected.
debug-jag-port-latch = Latch de linha
# Context: Controller ports panel, title of one port.
debug-jag-port = Porta { $port }
# Context: Controller ports panel: nothing is connected.
debug-jag-port-empty = Vazio
# Context: Controller ports panel, device name: the console's own controller.
debug-jag-port-pad = Controle Jaguar
# Context: Controller ports panel, device name: an adapter for four controllers. A product name.
debug-jag-port-tap = Team Tap
# Context: Controller ports panel, device name: a controller with a turning knob.
debug-jag-port-rotary = Controle giratório
# Context: Controller ports panel, device name: the knob controller with an identification part.
debug-jag-port-rotary-id = Controle giratório com diodo de ID
# Context: Controller ports panel, device name: an Atari ST mouse.
debug-jag-port-mouse-st = Mouse ST
# Context: Controller ports panel, device name: a Commodore Amiga mouse.
debug-jag-port-mouse-amiga = Mouse Amiga
# Context: Controller ports panel, device name: an Amiga mouse on an adapter for the Atari ST.
debug-jag-port-mouse-amiga-st = Mouse Amiga com adaptador ST
# Context: Controller ports panel, state of a mouse or knob: position, movement left to report, buttons.
debug-jag-port-encoder = Fase X/Y { $x }/{ $y } · passos pendentes { $dx }/{ $dy } · botões { $buttons }
# Context: Controller ports panel, title of the button grid. Pro buttons are extra buttons of a later controller.
debug-jag-port-matrix = Linhas 0–3 da matriz · botões Pro
# Context: Controller ports panel, one socket of the Team Tap adapter.
debug-jag-port-socket = Conector { $socket }

# Context: Tab and title of the viewer for the picture's objects.
debug-jag-video-objects = Objetos
# Context: Tab and title of the viewer for the two buffers of one screen line.
debug-jag-video-line-buffers = Buffers de linha
# Context: Tab and title of the palette viewer. CLUT is the hardware's name.
debug-jag-video-clut = CLUT
# Context: Tab and title of the viewer for the beam position and video interrupts.
debug-jag-video-timing = Temporização de vídeo
# Context: Video viewers when the emulation stopped where they cannot be read.
debug-jag-video-unavailable = Os visualizadores de vídeo não estão disponíveis neste ponto.
# Context: Objects viewer status line. OLP and OBF are register names.
debug-jag-video-status = OLP ${ $olp } · OBF { $flag } · { $lines } linhas gravadas
# Context: Objects viewer before any line was recorded.
debug-jag-video-no-pass = Ainda não houve passagem de objetos. Execute o jogo ou avance passo a passo.
# Context: Objects viewer while recording is off.
debug-jag-video-start-frame = Inicie a captura e execute um quadro.
# Context: Objects viewer hint above the recorded picture.
debug-jag-video-click-pixel = Clique em um pixel para achar o objeto que o desenhou. Uma fileira por linha gravada.
# Context: Objects viewer button that saves the picture. The ellipsis means a file dialog follows.
debug-jag-video-save-png = Salvar PNG…
# Context: Objects viewer, title of the graph with the time spent on each line.
debug-jag-video-line-cost = Custo por linha (ticks do sistema)
# Context: Tooltip on one line of the cost graph. VC is the line counter, a phrase is eight bytes.
debug-jag-video-line-row = VC { $vc } · { $objects } objetos · { $phrases } frases · { $ticks } ticks
# Context: State of a recorded line: the object list is still being processed.
debug-jag-video-line-running = em andamento
# Context: State of a recorded line: the time ran out before the list ended.
debug-jag-video-line-cut-off = interrompida
# Context: Objects viewer, title of the list for the chosen line. VC is the line counter.
debug-jag-video-list-at = Lista de objetos em VC { $vc }
# Context: Objects viewer, note below a list that was shortened.
debug-jag-video-omitted = Mais { $count } objetos não listados.
# Context: Object list header: where the object is in memory. Room: ~10 characters.
debug-jag-video-col-address = Endereço
# Context: Object list header: kind of object. Room: ~10 characters.
debug-jag-video-col-type = Tipo
# Context: Object list header: remaining lines. Room: ~8 characters.
debug-jag-video-col-height = Altura
# Context: Object list header: bits per pixel. Room: ~8 characters.
debug-jag-video-col-depth = Profundidade
# Context: Object list header: zoom factors. Room: ~10 characters.
debug-jag-video-col-scale = Escala
# Context: Object list header: option bits. Room: ~8 characters.
debug-jag-video-col-flags = Flags
# Context: Object list header: pixels written to the line. Room: ~8 characters.
debug-jag-video-col-words = Palavras
# Context: Object list header: time spent. Room: ~8 characters.
debug-jag-video-col-ticks = Ticks
# Context: Object list header: result of a branch object. Room: ~12 characters.
debug-jag-video-col-branch = Desvio
# Context: Object list, condition of a branch object: the beam is in the second half of the line.
debug-jag-video-second-half = 2ª metade
# Context: Object list, condition of a branch object that is never true.
debug-jag-video-never = nunca
# Context: Object list, a branch object that was followed. $target is an address.
debug-jag-video-taken = { $condition } → ${ $target } tomado
# Context: Object list, a branch object that was not followed. $target is an address.
debug-jag-video-not-taken = { $condition } → ${ $target } não tomado
# Context: Details of the chosen object, first line. Header and link are its fields in memory.
debug-jag-video-object-head = { $kind } em ${ $address } · cabeçalho ${ $header } · link ${ $link }
# Context: Details of the chosen object, second line. pitch, dwidth, iwidth, index and firstpix are field names.
debug-jag-video-object-data = Dados ${ $data } · pitch { $pitch } · dwidth { $dwidth } · iwidth { $iwidth } · index { $index } · firstpix { $first }
# Context: Details of the chosen object when none of its lines were drawn. OP is the Object Processor.
debug-jag-video-no-rows = O OP não chegou às linhas deste objeto.
# Context: Details of the chosen object when it has no picture to show.
debug-jag-video-no-bitmap = Sem prévia do bitmap.
# Context: Title of the chosen object's picture, read from the current memory.
debug-jag-video-bitmap = Bitmap { $width }×{ $height } da memória atual
# Context: Result of a click on the picture: the object that drew that pixel. VC is the line counter.
debug-jag-video-pick-object = VC { $vc } palavra { $word }: objeto { $index }, { $kind } em ${ $address }
# Context: Result of a click on the picture: the object is not in the shortened list.
debug-jag-video-pick-past = VC { $vc } palavra { $word }: desenhada por um objeto além do limite da lista
# Context: Result of a click on the picture: only background is there.
debug-jag-video-pick-none = VC { $vc } palavra { $word }: nenhum objeto a gravou
# Context: Line buffers viewer hint. VMODE is a register name.
debug-jag-video-lines-help = 720 palavras cada, decodificadas pelo VMODE atual. Clique em uma palavra.
# Context: Line buffers viewer, title of the buffer that is on screen now.
debug-jag-video-buffer-scan = Buffer { $name } · em varredura
# Context: Line buffers viewer, title of the buffer being filled. OP is the Object Processor.
debug-jag-video-buffer-write = Buffer { $name } · buffer de escrita do OP
# Context: Line buffers viewer, the chosen word in buffers A and B.
debug-jag-video-word = Palavra { $word } · A ${ $a } · B ${ $b }
# Context: Palette viewer, number and value of the chosen colour.
debug-jag-video-entry = Entrada { $index } · ${ $value }
# Context: Video timing viewer: current beam position. HC and VC are counter names.
debug-jag-video-beam = Feixe: HC { $hc } (metade { $half }) · VC { $vc } (campo { $field })
# Context: Video timing viewer, beam position of one interrupt, after its sources. HC and VC are counter names.
debug-jag-video-irq-at = em: HC { $hc } (metade { $half }) · VC { $vc } (campo { $field })
# Context: Video timing viewer: interrupts the game turned on. INT1 is a register name.
debug-jag-video-int-enabled = INT1 habilitadas: { $sources }
# Context: Video timing viewer: interrupts that wait for the processor. INT1 is a register name.
debug-jag-video-int-pending = INT1 pendentes: { $sources }
# Context: Video timing viewer, interrupt source: the line counter.
debug-jag-video-source-video = Vídeo
# Context: Video timing viewer, interrupt source: a stop object of the Object Processor.
debug-jag-video-source-op-stop = Parada do OP
# Context: Video timing viewer: the list of interrupt sources is empty.
debug-jag-video-none = nenhuma
# Context: Video timing viewer, title of the interrupt log.
debug-jag-video-irqs = Interrupções geradas, mais recentes primeiro
# Context: Video timing viewer: recording is on and the interrupt log is empty.
debug-jag-video-irqs-empty = Nenhuma gravada.
# Context: Video timing viewer: recording is off, so there is no interrupt log.
debug-jag-video-irqs-start = Inicie a captura para gravá-las.
# Context: Tab and title of the viewer for blitter commands. The blitter copies and fills memory.
debug-jag-blit-log = Log do blitter
# Context: Blitter log choice: show the previous complete field.
debug-jag-blit-last-field = Último campo completo
# Context: Blitter log choice: show the field that is still being drawn.
debug-jag-blit-running-field = Campo em andamento
# Context: Blitter log status line: number of commands and their total time.
debug-jag-blit-status = Comandos: { $blits } · { $ticks } ticks
# Context: Blitter log warning when recording began in the middle of a field.
debug-jag-blit-partial = A captura começou no meio do campo; faltam os comandos anteriores.
# Context: Blitter log warning when there were too many commands to keep.
debug-jag-blit-omitted = Log cortado: { $count } comandos omitidos.
# Context: Blitter log when the chosen field has no commands.
debug-jag-blit-empty = Nenhum comando do blitter neste campo.
# Context: One row of the blitter log: number, line, size, source and destination address generators, time.
debug-jag-blit-row = #{ $index } · VC { $vc } · { $size } · A{ $source } → A{ $destination } · { $ticks } ticks
# Context: Blitter log, mark on a command that the game stopped.
debug-jag-blit-aborted = abortado
# Context: Details of the chosen blitter command. $bits lists hardware flag names.
debug-jag-blit-mode = Comando ${ $command } · { $bits }
# Context: Details of the chosen blitter command: colour shading and depth, each on or off.
debug-jag-blit-shading = Gouraud: { $gouraud } · Z: { $depth }
# Context: Value of Gouraud or Z in the blitter details.
debug-jag-blit-on = sim
# Context: Value of Gouraud or Z in the blitter details.
debug-jag-blit-off = não
# Context: Details of the chosen blitter command: where it reads. bpp means bits per pixel.
debug-jag-blit-source = Origem A{ $generator }: base ${ $base } · pixel ({ $x }, { $y }) · { $bpp } bpp · largura { $width } · passo X { $step }
# Context: Details of the chosen blitter command: where it writes. bpp means bits per pixel.
debug-jag-blit-destination = Destino A{ $generator }: base ${ $base } · pixel ({ $x }, { $y }) · { $bpp } bpp · largura { $width } · passo X { $step }
# Context: Value of X step in the blitter details: eight bytes at a time.
debug-jag-blit-step-phrase = frase
# Context: Value of X step in the blitter details: one pixel at a time.
debug-jag-blit-step-pixel = pixel
# Context: Value of X step in the blitter details: the position does not move.
debug-jag-blit-step-hold = parado
# Context: Value of X step in the blitter details: a fractional amount set by the game.
debug-jag-blit-step-increment = incremento
# Context: Details of the chosen blitter command: time, memory accesses and beam position at the start.
debug-jag-blit-cost = { $ticks } ticks do sistema · { $reads } leituras · { $writes } escritas · iniciado em HC { $hc } VC { $vc }
# Context: Blitter details, title of the register table.
debug-jag-blit-registers = Registradores no início
# Context: Blitter viewer hint above the picture that marks a command's pixels.
debug-jag-blit-overlay = Linhas de tela registradas. Os pixels marcados mostram bytes escritos por este comando; uma escrita de frase conta os oito bytes.
# Context: Blitter viewer when the command wrote nothing that is on screen.
debug-jag-blit-not-visible = Nenhuma linha de tela registrada mostra os bytes escritos.
# Context: Blitter viewer warning when a command wrote to too many places to record.
debug-jag-blit-spans-cut = As faixas escritas passaram do limite do registro; as marcas estão incompletas.

## PC Engine event viewer (#603).

# Context: Debugger tab: timeline of hardware events of the PC Engine. Room: ~14 characters.
shell-debugger-pce-events-tab = Eventos PCE
# Context: Button that begins recording events. Room: ~20 characters.
shell-debugger-pce-events-start = Iniciar captura
# Context: Button that stops recording events. Room: ~20 characters.
shell-debugger-pce-events-stop = Parar captura
# Context: Button that empties the recorded history. Room: ~20 characters.
shell-debugger-pce-events-clear = Limpar histórico
# Context: Shown while the event capture is off. Room: ~70 characters.
shell-debugger-pce-events-hint = Inicie a captura e rode ou avance o jogo para coletar eventos.
# Context: Shown while the recorded events are being fetched. Room: ~30 characters.
shell-debugger-pce-events-reading = Lendo a sessão…
# Context: Shown when the capture is on and nothing was recorded yet. Room: ~50 characters.
shell-debugger-pce-events-empty = Nenhum evento ainda. Rode ou avance o jogo.
# Context: List entry that always shows the newest video field. Room: ~30 characters.
shell-debugger-pce-events-latest = Último campo completo
# Context: Label of the list of video fields. Room: ~12 characters.
shell-debugger-pce-events-field-picker = Campo
# Context: One video field, numbered. Room: ~20 characters.
shell-debugger-pce-events-field = Campo { $field }
# Context: Mark on a video field recorded only in part. Room: ~12 characters.
shell-debugger-pce-events-partial = Parcial
# Context: Warning: events beyond the limit were not kept. Room: ~50 characters.
shell-debugger-pce-events-lost = { $count } eventos passaram do limite do campo
# Context: Number of events listed below. Room: ~30 characters.
shell-debugger-pce-events-count = { $count } eventos exibidos
# Context: Accessible name of the plot of events by scanline and position. Room: ~40 characters.
shell-debugger-pce-events-map = Grade de eventos do campo do PC Engine
# Context: Caption of the plot: rows are scanlines, columns are master clocks. Room: ~40 characters.
shell-debugger-pce-events-axes = Linha ↓ · Clock mestre →
# Context: Which CPU instruction was running when the event happened. Room: ~40 characters.
shell-debugger-pce-events-during = Durante a instrução em { $address }
# Context: Button that opens the disassembly at that instruction. Room: ~24 characters.
shell-debugger-pce-events-listing = Ver na listagem
# Context: Filter checkbox: CPU writes to the video display controller. Room: ~16 characters.
shell-debugger-pce-events-vdc = Escritas no VDC
# Context: Filter checkbox: CPU writes to the color encoder. Room: ~16 characters.
shell-debugger-pce-events-vce = Escritas no VCE
# Context: Filter checkbox: CPU writes to the sound generator. Room: ~16 characters.
shell-debugger-pce-events-psg = Escritas no PSG
# Context: Filter checkbox: interrupt activity. Room: ~16 characters.
shell-debugger-pce-events-irq = Interrupções
# Context: Filter checkbox: direct memory transfers. Room: ~16 characters.
shell-debugger-pce-events-dma = DMA
# Context: Filter checkbox: CD sectors delivered by the drive. Room: ~16 characters.
shell-debugger-pce-events-cd = Setores de CD
# Context: Filter checkbox: 4-bit samples of the ADPCM decoder. Room: ~16 characters.
shell-debugger-pce-events-adpcm = Nibbles ADPCM
# Context: Event: the video controller raised status bits. Room: ~30 characters.
shell-debugger-pce-events-status = Status do { $chip } { $bits }
# Context: Event: an interrupt input became active. Room: ~30 characters.
shell-debugger-pce-events-asserted = { $line } ativada
# Context: Event: an interrupt input became inactive. Room: ~30 characters.
shell-debugger-pce-events-released = { $line } liberada
# Context: Event: the timer asked for an interrupt. Room: ~30 characters.
shell-debugger-pce-events-timer-set = Pedido do timer ativado
# Context: Event: the timer interrupt request was cleared. Room: ~30 characters.
shell-debugger-pce-events-timer-clear = Pedido do timer limpo
# Context: Event: the CPU read an interrupt vector. Room: ~40 characters.
shell-debugger-pce-events-handler = Vetor de interrupção { $vector } → { $target }
# Context: Event: the drive delivered a data sector. Room: ~30 characters.
shell-debugger-pce-events-data-sector = Setor de dados { $lba }
# Context: Event: playback reached an audio sector. Room: ~30 characters.
shell-debugger-pce-events-audio-sector = Setor CD-DA { $lba }
# Context: Event: the ADPCM decoder read a 4-bit sample. Room: ~40 characters.
shell-debugger-pce-events-nibble = Nibble ADPCM { $value } de { $address }

# Context: Tab and title of the viewer that shows which chip used the main bus over time.
debug-jag-bus-timeline = Arbitragem do barramento
# Context: Bus timeline when the emulation stopped where it cannot be read.
debug-jag-bus-unavailable = A linha do tempo do barramento não está disponível neste ponto.
# Context: Bus timeline, the period on show.
debug-jag-bus-field = Campo · ciclos { $start }–{ $end }
# Context: Bus timeline warning when the field had too many entries. Occupancy is the summary table.
debug-jag-bus-truncated = A linha do tempo atingiu o limite de registro. A ocupação abrange todo o campo.
# Context: Bus timeline, bus owner: the memory refresh.
debug-jag-bus-refresh = Atualização da DRAM
# Context: Bus timeline table header with three columns.
debug-jag-bus-columns = Ciclos de referência · Dono do barramento · Mestres em espera
# Context: Bus timeline, bus owner: nobody.
debug-jag-bus-idle = Ocioso
# Context: Bus timeline entry: a memory bank opened another row.
debug-jag-bus-page = Banco de DRAM { $bank } · Abertura da linha { $row }
# Context: Bus timeline, label of the field for a memory address.
debug-jag-bus-address = Endereço da DRAM (hex)
# Context: Bus timeline error below the address field.
debug-jag-bus-invalid-address = Insira um endereço da DRAM entre $000000 e $1FFFFF.
# Context: Bus timeline button that shows the instruction that last wrote the address.
debug-jag-bus-writer-pc = Ir para a última instrução de escrita em { $pc }
# Context: Bus timeline result: a chip wrote the address without a processor. DMA is that kind of transfer.
debug-jag-bus-writer-dma = Última escrita: transferência DMA { $beat } no ciclo { $at }
# Context: Bus timeline result: a write is known but not where it came from.
debug-jag-bus-writer-unknown = A última escrita foi registrada, mas a instrução de origem é desconhecida.
# Context: Bus timeline result: no write since recording began.
debug-jag-bus-writer-missing = Nenhuma escrita registrada para este byte desde o ciclo { $from }.

# Context: Atari 7800 debugger, audio panel: label before the YM2151 status register value.
debug-a7800-ym-status = Estado
# Context: Atari 7800 debugger, audio panel: column header for which operators of a YM2151 channel are keyed on (playing).
debug-a7800-ym-key-on = Operadores com tecla ativa

# Context: Button that starts the search for programming mistakes in the running game.
debug-jag-fault-start = Iniciar detectores
# Context: Button that stops the search for programming mistakes.
debug-jag-fault-stop = Parar detectores
# Context: Button on a finding that lets its rule report once more.
debug-jag-fault-again = Relatar novamente
# Context: Note in the panel with programming mistakes.
debug-jag-fault-coverage = Até quatro avisos por regra. Parar os detectores limpa os resultados.
# Context: Panel with programming mistakes while its list is empty.
debug-jag-fault-empty = Nenhuma ocorrência até agora.
# Context: Finding, first line: which processor used which address.
debug-jag-fault-at = { $cpu } em { $address }.
# Context: Finding, second line: address of the instruction.
debug-jag-fault-pc = Instrução em { $pc }.
# Context: Finding with advice: a jump outside the chip's own memory (SRAM).
debug-jag-fault-jag-external-branch = Um salto a partir da memória externa pode corromper instruções pré-carregadas. Mova o salto para a SRAM local.
# Context: Finding with advice: a jump right after another jump. The delay slot is the instruction after a jump.
debug-jag-fault-jag-slot-branch = Um salto ocupou o slot de atraso de um salto tomado. Mova o segundo salto para fora do slot.
# Context: Finding with advice. MOVEI and MOVE PC are instruction names. The delay slot is the instruction after a jump.
debug-jag-fault-jag-slot-move = MOVEI ou MOVE PC ocupou o slot de atraso de um salto tomado. Mova a instrução para fora do slot.
# Context: Finding with advice for step-by-step execution. MOVEI is an instruction name.
debug-jag-fault-jag-step-movei = Executar um MOVEI externo passo a passo pode esvaziar a fila de pré-busca. Use uma cópia na SRAM local.
# Context: Finding with advice: an address that is not a multiple of the data size.
debug-jag-fault-jag-operand-alignment = Um operando RISC estava desalinhado. Use o alinhamento natural.
# Context: Finding with advice: a write used a value before it was ready.
debug-jag-fault-jag-indexed-store = Uma gravação indexada leu um resultado pendente. Force antes uma dependência de leitura.
# Context: Finding with advice: a late read replaces a newer value in the same register.
debug-jag-fault-jag-load-overwrite = Uma leitura externa pendente tinha o mesmo destino. Insira uma dependência de leitura antes de sobrescrever o registrador.
# Context: Finding with advice. DMAEN is the name of a control bit.
debug-jag-fault-jag-dsp-dma-store = O DSP gravou uma palavra longa na DRAM com DMAEN ativo. Desative DMAEN antes dos acessos externos.
# Context: Finding with advice: the blitter was still busy. IDLE is the name of a status bit.
debug-jag-fault-jag-active-blitter-write = Registradores do blitter mudaram durante uma operação. Aguarde IDLE antes de programá-los.
# Context: Finding with advice: a picture object at a wrong address.
debug-jag-fault-jag-object-alignment = O cabeçalho de um bitmap ativo estava desalinhado. Alinhe cabeçalhos fixos a 16 bytes e escalados a 32 bytes.
# Context: Finding with advice: a picture list without an end mark. STOP is an object name.
debug-jag-fault-jag-object-no-stop = A lista de objetos terminou sem STOP. Termine a lista percorrida com um objeto STOP do tipo 4.
# Context: Finding with advice: the save memory was locked. EWEN is a command name.
debug-jag-fault-jag-eeprom-protected = Um comando de programação chegou a uma EEPROM protegida. Envie EWEN antes de programá-la.

## Game Boy Advance link desk (ADR-0034 D14).

# Context: Heading of the Game Boy Advance link desk.
gba-link-title = Conexão Game Boy Advance
# Context: Button: leave the link desk.
gba-link-back = Voltar à biblioteca
# Context: Button: pause the linked consoles.
gba-link-pause = Pausar
# Context: Button: continue the paused consoles.
gba-link-resume = Continuar
# Context: Button: power off every linked console.
gba-link-end = Encerrar sessão
# Context: Label of the console count selector.
gba-link-consoles = Consoles
# Context: Name of one linked console; $number is 1 to 4.
gba-link-console = Console { $number }
# Context: Title over the screen of the focused console; $number is 1 to 4.
gba-link-console-focus = Console { $number } · foco
# Context: Label of the choice between one window and a window per console.
gba-link-screens = Telas
# Context: Choice: every console in one window.
gba-link-one-window = Uma janela
# Context: Choice: each console in a window of its own.
gba-link-windows = Uma janela por console
# Context: Checkbox: the console whose window is active is the one heard.
gba-link-follow-focus = O som segue a janela ativa
# Context: Checkbox: the gamepad or keys of console 1 drive whichever console has the focus.
gba-link-follow-controls = Os controles do console 1 seguem o foco
# Context: Label of the choice of the focused console, which is heard; F6 and Alt are key names.
gba-link-focus = Foco (F6 ou Alt+1–4)
# Context: Title of one console's window; $number is 1 to 4.
gba-link-window-title = Game Boy Advance — Console { $number }
# Context: Title of the window of the focused console.
gba-link-window-title-focus = Game Boy Advance — Console { $number } (foco)
# Context: Notice after the player closed one console's window.
gba-link-window-closed = Uma janela de console foi fechada. Todos os consoles voltaram para cá.
# Context: Error for a console window; $reason is English text from the system.
gba-link-window-failed = Não foi possível mostrar uma janela de console: { $reason }
# Context: Notice: the linked consoles stopped on an error.
gba-link-stopped = A sessão conectada parou.
# Context: Notice: a command was not accepted; $reason is English text from the program.
gba-link-refused = A sessão conectada recusou o comando: { $reason }
# Context: Notice: the session started without sound; $reason is English text from the system.
gba-link-no-audio = Sem dispositivo de áudio: { $reason }
# Context: Button: put the cartridge of the first console in every console.
gba-link-copy-cartridge = Usar o cartucho do console 1 em todos
# Context: Button on a console: opens the file picker.
gba-link-choose-cartridge = Escolher cartucho…
# Context: Button on a console: empty its cartridge slot.
gba-link-remove-cartridge = Remover
# Context: Under a console without a cartridge. Single-Pak is Nintendo's name for one-cartridge multiplayer.
gba-link-empty-slot = Slot vazio: espera um download Single-Pak.
# Context: Explains the empty cartridge slot, in the setup of the link.
gba-link-download-hint = Um console sem cartucho inicia pelo BIOS e pode receber um jogo de outro console.
# Context: Shown instead of the start button while every slot is empty.
gba-link-need-cartridge = Escolha um cartucho para pelo menos um console.
# Context: Error: a multiboot (.mb) program was chosen as a cartridge.
gba-link-multiboot = Um programa multiboot não é um cartucho. Abra-o pela biblioteca.
# Context: Button: power on every console on the cable.
gba-link-start = Iniciar sessão conectada
# Context: Shown until the first picture of the linked consoles.
gba-link-starting = Ligando os consoles…
# Context: Shown in the main window while each console has its own.
gba-link-windows-live = Cada console está na própria janela.
# Context: Label before the controller assigned to one console.
gba-link-controls = Controles:
# Context: Controller choice: a gamepad; $number is 1 to 4.
gba-link-pad = Controle { $number }
# Context: Controller choice: a keyboard layout; $number is 1 to 3.
gba-link-keys = Teclado { $number }
# Context: Controller choice: a gamepad and a keyboard layout together.
gba-link-pad-keys = Controle { $pad } + teclado { $keyboard }
# Context: Controller choice: nothing drives this console.
gba-link-unassigned = Sem controle
# Context: Keys of keyboard 1, in the order: directions, B A, L R, Select, Start.
gba-link-keys-hint-first = Setas · Z X · A S · Backspace · Enter
# Context: Keys of keyboard 2, in the order: directions, B A, L R, Select, Start.
gba-link-keys-hint-second = I J K L · N M · U O · H · P
# Context: Keys of keyboard 3 (numeric keypad), in the order: directions, B A, L R, Select, Start.
gba-link-keys-hint-third = Numérico 8 4 6 2 · 0 . · 7 9 · + · Enter

## Atari Jaguar and Jaguar CD (issue #718).

# Context: Performance panel heading: how the Jaguar processors share the memory bus. Room: ~32 characters.
shell-performance-jag-bus = Barramento por processador
# Context: Performance panel note under the Jaguar bus heading. Room: two lines.
shell-performance-jag-note = Parcela de um campo com o barramento ocupado. A contagem é feita em um campo a cada poucos segundos.
# Context: Performance panel line under one Jaguar processor; $percent of a field waiting for the bus, $transfers a count. Room: one line.
shell-performance-jag-wait = espera { $percent }% · { $transfers } transferências

## Atari Jaguar, strings from earlier issues of the epic.

# Context: Title and menu item of the debugger panel that measures where the processors spend time.
shell-debugger-profiler = Profiler
# Context: Debugger panels, button that starts recording. Room: ~20 characters.
shell-debugger-capture-start = Iniciar captura
# Context: Debugger panels, button that stops recording. Room: ~20 characters.
shell-debugger-capture-stop = Parar captura
# Context: Debugger panels, button that empties the record. Room: ~20 characters.
shell-debugger-capture-clear = Limpar histórico
# Context: Profiler summary line. Both values are counts.
shell-debugger-jag-profile-totals = { $instructions } instruções · { $ticks } ticks de referência
# Context: Profiler note that explains how a processor's time is counted.
shell-debugger-jag-profile-time = Conta o tempo do início da instrução até sua conclusão. Os tempos das instruções podem se sobrepor.
# Context: Profiler warning when the record has gaps. All values are counts.
shell-debugger-jag-profile-loss = Perfil parcial · { $omitted } execuções omitidas · { $unpaired } conclusões sem par · { $abandoned } inícios abandonados
# Context: Profiler table header with three columns. Keep the spacing between them.
shell-debugger-jag-profile-columns = Endereço   Execuções        Ticks
# Context: Title of the panel that shows how much each chip uses the main bus.
shell-debugger-jag-load = Carga do barramento
# Context: Bus load panel, the measured period. $ticks is its length.
shell-debugger-jag-load-field = Último campo de vídeo completo · { $ticks } ticks de referência
# Context: Bus load table header: the chip that uses the bus. Room: ~16 characters.
shell-debugger-jag-load-master = Mestre
# Context: Bus load table header: percentage of time on the bus. Room: ~16 characters.
shell-debugger-jag-load-busy = Uso do barramento
# Context: Bus load table header: how often the chip got the bus. Room: ~16 characters.
shell-debugger-jag-load-grants = Concessões
# Context: Bus load table header: time spent waiting for the bus. Room: ~16 characters.
shell-debugger-jag-load-wait = Ticks de espera
# Context: Bus load panel before the first measurement.
shell-debugger-jag-load-waiting = Avance um campo de vídeo completo para ver a carga do barramento.
# Context: Bus load table row: the chip that builds the picture. A hardware name.
shell-debugger-jag-object-processor = Object Processor
# Context: Bus load table row: the chip that copies and fills memory. A hardware name.
shell-debugger-jag-blitter = Blitter
