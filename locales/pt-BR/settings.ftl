# SPDX-License-Identifier: MPL-2.0
### Brazilian Portuguese (pt-BR) translation of locales/en-US/settings.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

## Footer row, under every page.

# Context: Settings footer and first-run screen, label beside the language picker. Room: ~12 characters.
settings-language-label = Idioma
    .tooltip = O idioma dos menus e das mensagens. Auto segue o idioma do sistema.
# Context: Language picker entry that follows the system; $language is the name of the language it resolved to, in that language (for example "English"). Room: ~24 characters.
settings-language-auto = Auto ({ $language })
# Context: Language picker, badge after a language whose translation is a preview (machine-assisted or incomplete). Room: ~10 characters.
settings-language-preview = Prévia
# Context: Language picker tooltip line, added while a preview translation is chosen: what a preview translation is. Room: ~90 characters.
settings-language-preview-note = Traduções em prévia são rascunhos feitos com ajuda de máquina que ainda não foram revisados por um falante fluente.
# Context: Settings footer, primary button that closes the window. Changes are already applied. Room: ~10 characters.
settings-done = Concluído

## Window title and scope chip. Migrated in UX-B1.

# Context: Settings window heading and accessible dialog name. Room: ~16 characters.
settings-title = Configurações
# Context: Chip beside the Settings heading when the window edits emulator-wide settings. Room: ~10 characters.
settings-scope-global = Global

## Controls tab: player cards (UX-A10). One card per console port.

# Context: Controls tab, heading of a player's card; $number is the console port, from 1. Room: ~12 characters.
controls-player-title = Jogador { $number }
# Context: Controls tab, player card: a physical controller by the host's number, from 1. Room: ~16 characters.
controls-pad-controller = Controle { $number }
# Context: Controls tab, player card: $controller is "Controller 2", $name the name the device reports. Room: ~48 characters.
controls-pad-named = { $controller } · { $name }
# Context: Controls tab, player card's controller line; $controller names the controller, $status is Connected or Disconnected. Room: ~64 characters.
controls-pad-line = { $controller } · { $status }
# Context: Controls tab, player card: the assigned controller is plugged in. Room: ~14 characters.
controls-pad-connected = Conectado
# Context: Controls tab, player card: the assigned controller is unplugged; also a warning chip. Room: ~14 characters.
controls-pad-disconnected = Desconectado
# Context: Controls tab, player card when no binding row names a controller. Room: ~28 characters.
controls-pad-none = Nenhum controle atribuído
# Context: Controls tab, player card chip: the pad wears A B X Y letters with A at the bottom. Brand-neutral wording. Room: ~20 characters.
controls-pad-family-xbox = Rótulos estilo Xbox
# Context: Controls tab, player card chip: the pad wears cross, circle, square and triangle. Room: ~20 characters.
controls-pad-family-playstation = Rótulos de formas
# Context: Controls tab, player card chip: the pad wears letters with A on the right and B at the bottom. Room: ~20 characters.
controls-pad-family-switch = Rótulos estilo Switch
# Context: Controls tab, player card chip: unknown labels, so buttons are named by position. Room: ~20 characters.
controls-pad-family-generic = Nomes por posição
# Context: Controls tab, player card button: the next controller button pressed plays for this player. Room: ~18 characters.
controls-assign = Atribuir ao pressionar
# Context: Controls tab, accessible name of the Assign by press button; $player is "Player 1". Not shown.
controls-assign-for = Atribuir um controle a { $player } pressionando um botão nele
# Context: Controls tab, live note while waiting for a controller press; $player is "Player 1". Room: one line.
controls-assign-listening = Pressione qualquer botão no controle de { $player }. Esc cancela.
# Context: Controls tab, note after Assign by press; $controller is "Controller 2", $player is "Player 1". Room: one line.
controls-assign-done = { $controller } agora joga como { $player }.
# Context: Controls tab, note after Escape during Assign by press; $player is "Player 1". Room: one line.
controls-assign-cancelled = Cancelado. { $player } mantém o controle.
# Context: Controls tab, note when the port has no controller rows to move; $player is "Player 1". Room: one line.
controls-assign-no-rows = { $player } ainda não tem botões de controle. Use Configurar todos os botões primeiro.
# Context: Controls tab, player card button; $other is "Player 2". Room: ~22 characters.
controls-swap = Trocar com { $other }
# Context: Controls tab, accessible name of the Swap button; $player and $other are "Player 1" and "Player 2". Not shown.
controls-swap-for = Trocar os controles de { $player } e { $other }
# Context: Controls tab, note after a swap; $first and $second are "Player 1" and "Player 2". Room: one line.
controls-swap-done = { $first } e { $second } trocaram de controle.
# Context: Controls tab, note when one of the two players has no controller rows, so a swap changes nothing. Room: one line.
controls-swap-nothing = Nada para trocar: os dois jogadores precisam de um controle.
# Context: Controls tab, player card button that starts a step-by-step capture of every button. Room: ~22 characters.
controls-guided-start = Configurar todos os botões
# Context: Controls tab, accessible name of Set up all buttons; $player is "Player 1". Not shown.
controls-guided-start-for = Configurar todos os botões de { $player }
# Context: Controls tab, guided setup prompt; $step and $total count the steps, $action is the pad button ("Start"). Room: one line.
controls-guided-step = Passo { $step } de { $total }: pressione a tecla ou o botão do controle para { $action }.
# Context: Controls tab, guided setup button: return to the previous button. Room: ~10 characters.
controls-guided-back = Voltar
# Context: Controls tab, guided setup button: leave this button as it is. Room: ~10 characters.
controls-guided-skip = Pular
# Context: Controls tab, guided setup button: stop the setup, keeping what was set. Room: ~10 characters.
controls-guided-cancel = Cancelar
# Context: Controls tab, note when the guided setup ends; $set and $skipped count buttons. Room: one line.
controls-guided-done = Configuração concluída: { $set } definidos, { $skipped } pulados.
# Context: Controls tab, note when the guided setup is cancelled. Room: one line.
controls-guided-cancelled = Configuração cancelada. Os botões definidos até agora foram mantidos.
# Context: Controls tab, toggle button that lights the row of each key or button pressed. Room: ~16 characters.
controls-test-mode = Modo de teste
# Context: Controls tab, the same toggle while test mode is on. Room: ~16 characters.
controls-test-mode-stop = Parar teste
# Context: Controls tab, live note while test mode is on. Room: one line.
controls-test-mode-hint = Pressione qualquer tecla ou botão do controle: a linha dele acende. Esc para.
# Context: Controls tab, live note when test mode ends. Room: one line.
controls-test-mode-off = O modo de teste está desligado.
# Context: Controls tab, player card chip while test mode sees a control of this player pressed. Room: ~10 characters.
controls-test-pressed = Pressionado
# Context: Controls tab, appended to a binding row's accessible description in test mode. Not shown.
controls-row-pressed = Pressionado agora.
# Context: Controls tab, label before the player card's peripheral picker. Room: ~12 characters.
controls-peripheral = Periférico
# Context: Controls tab, peripheral picker entry for the device chosen for the console port above. Room: ~24 characters.
controls-peripheral-port-device = O dispositivo da porta
# Context: Controls tab, accessible name of the peripheral picker; $player is "Player 1". Not shown.
controls-peripheral-for = Periférico de { $player }
# Context: Controls tab, heading of the How to use card; $device is the peripheral's name. Room: ~40 characters.
controls-howto-title = Como usar: { $device }
# Context: Controls tab, How to use card: two ways to press an action; $first is a key, $second a controller button. Room: ~40 characters.
controls-howto-or = { $first } ou { $second }
# Context: Controls tab, How to use card: nothing presses this action. Room: ~12 characters.
controls-howto-unbound = Sem atribuição
# Context: Controls tab, conflict card button: the other row takes the captured row's previous control. Room: ~10 characters.
controls-conflict-swap = Trocar
# Context: Controls tab, conflict card button: the control presses both rows. Room: ~12 characters.
controls-conflict-keep-both = Manter os dois
# Context: Controls tab, conflict card: $control was moved from $other to $row (row names such as "B on port 1"). Room: two lines.
controls-conflict-moved = { $control } agora pressiona { $row } e não pressiona mais { $other }. Trocar os controles das duas linhas ou manter { $control } nas duas?
# Context: Controls tab, note after choosing Swap; $row and $other are row names such as "B on port 1". Room: one line.
controls-conflict-swapped = { $row } e { $other } trocaram de controle.
# Context: Controls tab, note after choosing Keep both; $control is a key or button, $row and $other row names. Room: one line.
controls-conflict-kept = { $control } agora pressiona { $row } e { $other }.

## Global Audio page: output rows (UX-A9). A row with one possible choice is shown as plain text.

# Context: Audio settings page, small heading above the driver, device and latency rows. Room: ~16 characters.
settings-audio-output-heading = Saída
# Context: Audio settings page, caption of the audio driver choice (for example PulseAudio or WASAPI). Room: ~16 characters.
settings-audio-driver = Driver
# Context: Audio settings page, driver choice that lets SDL pick; $driver is the driver SDL runs now, such as "pipewire". Room: ~28 characters.
settings-audio-driver-automatic = Automático ({ $driver })
# Context: Audio settings page, caption of the output device choice (speakers, headphones). Room: ~16 characters.
settings-audio-device = Dispositivo de saída
# Context: Audio settings page, device choice that follows the operating system's default output. Room: ~24 characters.
settings-audio-device-default = Padrão do sistema
# Context: Audio settings page, the chosen device when it is not connected; $device is the device's name as the system reports it. Room: ~40 characters.
settings-audio-device-missing = { $device } (desconectado)
# Context: Audio settings page, caption of the output buffer length choice. Room: ~16 characters.
settings-audio-latency = Latência
# Context: Audio settings page, latency choice that keeps the driver's own buffer size. Room: ~16 characters.
settings-audio-latency-automatic = Automática
# Context: Audio settings page, one latency choice; $ms is a number of milliseconds. Room: ~10 characters.
settings-audio-latency-ms = { $ms } ms
# Context: Audio settings page, help line under the rows; $frames is the open device's buffer in sample frames. Room: one short line.
settings-audio-buffer = O buffer do dispositivo comporta { $frames } quadros de amostra.
# Context: Audio settings page, help line under the output rows. Room: one line.
settings-audio-output-help = As mudanças valem na hora. Um jogo em execução continua tocando. Latência menor reage mais rápido, mas pode estalar.

## Global Video page (UX-A9).

# Context: Video settings page, caption above the read-only renderer description. Room: ~16 characters.
settings-video-renderer-label = Renderizador
# Context: Video settings page, renderer description while a shader preset draws the picture. Room: ~40 characters.
settings-video-renderer-gl = OpenGL (um preset de shader está ativo)
# Context: Video settings page, renderer description without a shader preset; $renderer is SDL's renderer name, such as "metal" or "opengl". Room: ~56 characters.
settings-video-renderer-sdl = SDL ({ $renderer }); OpenGL quando um preset de shader está ativo
# Context: Video settings page, renderer description after a shader preset was turned off because OpenGL failed; $renderer is SDL's renderer name; $preset is the preset's name. Room: ~64 characters.
settings-video-renderer-fallback = SDL ({ $renderer }); o OpenGL não está disponível, então { $preset } está desligado
# Context: Video settings page, help line under the renderer. Room: one line.
settings-video-renderer-help = O TopEmu escolhe o renderizador: OpenGL quando um preset de shader está ativo, SDL nos outros casos.
# Context: Video settings page, toggle that locks the picture to the display's refresh. Room: ~16 characters.
settings-video-vsync = VSync
# Context: Video settings page, help line under the VSync toggle. Room: one line.
settings-video-vsync-help = Sincroniza a imagem com a atualização da tela para evitar cortes. Vale na hora.
# Context: Video settings page, note under VSync while compare mode paces the picture with a timer instead. Room: one line.
settings-video-vsync-timer = Um temporizador controla o ritmo da imagem enquanto a comparação está ativa.
# Context: Video settings page, note under VSync when the display driver refused it. Room: one line.
settings-video-vsync-unsupported = Este driver de tela não aceitou o VSync, então um temporizador controla o ritmo da imagem.
# Context: Video settings page, heading of the custom shader preset section. Room: ~32 characters.
settings-video-shader-file = Preset de shader personalizado
# Context: Video settings page, shown in place of the path when the custom shader preset has no file. Room: ~32 characters.
settings-video-shader-file-none = Nenhum arquivo
# Context: Video settings page, button that opens the file dialog for the custom shader preset. Room: ~20 characters.
settings-video-shader-file-choose = Escolher arquivo…
# Context: Video settings page, button that forgets the custom shader preset's file. Room: ~12 characters.
settings-video-shader-file-clear = Limpar
# Context: Video settings page, help line under the custom shader preset. Room: two lines.
settings-video-shader-file-help = Um arquivo .slangp. Para usá-lo, escolha Preset personalizado como Shader na página Vídeo de um sistema. Escolha o arquivo de novo para recarregá-lo.
# Context: Notice and status bar text when a game's shader is Custom preset and no file was chosen. Room: two sentences.
settings-video-shader-file-missing = O preset de shader personalizado não tem arquivo. Escolha um na página Vídeo das configurações. A imagem é desenhada sem efeito.

## Library page: the living room's preferences (UX-D5, ADR-0024 §10).

# Context: Heading of the Library page section about the living room, the full-screen interface for a TV and a controller. Room: ~24 characters.
settings-living-room-title = Sala de estar
# Context: Library page toggle: open the living room instead of the desktop when TopEmu starts. Room: ~32 characters.
settings-living-room-start = Iniciar na sala de estar
# Context: Help under "Start in living room". Room: ~160 characters.
settings-living-room-start-help = O TopEmu abre em tela cheia na sala de estar. O menu Início dela (botão Start) muda para o desktop.
# Context: Library page toggle: play short generated sounds when moving, selecting and going back in the living room. Room: ~32 characters.
settings-living-room-sounds = Sons de navegação
# Context: Help under "Navigation sounds". Room: ~160 characters.
settings-living-room-sounds-help = Tons curtos ao mover, selecionar, voltar e chegar ao fim, no volume principal.

## Per-system tabs (General, Video, Audio). Added in UX-A5.

# Context: Settings, per-system tab: fold header over purist and developer options (console board, firmware, DAC profile, per-channel mutes). Closed by default in both Player and Developer views. Room: ~28 characters.
settings-show-advanced = Mostrar opções avançadas

## Option rows (UX-B3). Labels and choices live in options.ftl.

# Context: Settings, quiet line under an option without help of its own: when a change takes effect. $timing is next-start, video-output or immediately. Room: one line.
settings-option-timing = { $timing ->
        [next-start] Vale no próximo início.
        [video-output] Atualiza a saída de vídeo.
       *[immediately] Vale na hora.
    }
# Context: Settings, quiet line under an option: $description says what it does (already translated, ends with a full stop), then when a change takes effect. $timing is next-start, video-output or immediately. Room: two lines.
settings-option-help = { $timing ->
        [next-start] { $description } Vale no próximo início.
        [video-output] { $description } Atualiza a saída de vídeo.
       *[immediately] { $description } Vale na hora.
    }
# Context: Settings, a game's option line when the game overrides it: $help is the line above, $value the global choice it replaces. Room: two lines.
settings-option-help-global = { $help } Global: { $value }.
# Context: Settings, note under an option whose saved value this build does not offer; $saved is the saved key as stored, $used the choice used instead. Room: one line.
settings-saved-value-unavailable-used = O valor salvo “{ $saved }” não está disponível, então { $used } é usado.
# Context: Settings, note under an option whose saved value this build does not offer and nothing replaces; $saved is the saved key as stored. Room: one line.
settings-saved-value-unavailable = O valor salvo “{ $saved }” não está disponível.
# Context: Settings, an option's menu or switch when none of its choices is current. Room: ~16 characters.
settings-value-unavailable = Indisponível
# Context: Settings, controller menu: heading over devices that need an adapter or are for homebrew. Room: ~24 characters.
settings-value-adapters = Homebrew / adaptadores

## A game's Cartridge section and the Audio tab's Enhancements (UX-B3).

# Context: Game settings, Cartridge section: label of the board menu. $kind is neogeo (an arcade board variant), a2600 (a bank-switching scheme) or cartridge. Room: ~20 characters.
settings-cartridge-board-heading = { $kind ->
        [neogeo] Placa
        [a2600] Esquema do cartucho
        [a5200] Tipo de cartucho
       *[cartridge] Placa do cartucho
    }
# Context: Game settings, Cartridge section: label of the menu that chooses which console a cartridge is for. Room: ~20 characters.
settings-cartridge-system = Sistema do cartucho
# Context: Audio tab, heading over enhancement options such as Enhanced PSG. Room: ~20 characters.
settings-enhancements-heading = Melhorias
# Context: Audio tab, a game's Enhanced PSG check box: the global choice overrides it; $state is on or off. Room: ~28 characters.
settings-enhanced-psg-global-override = { $state ->
        [on] Global substitui: Ligado
       *[off] Global substitui: Desligado
    }
# Context: Audio tab, what the running game uses for Enhanced PSG; $state is on or off. Room: ~28 characters.
settings-enhanced-psg-running = { $state ->
        [on] Jogo atual: Ligado
       *[off] Jogo atual: Desligado
    }
# Context: Audio tab, global Enhanced PSG menu: each game keeps its own choice. Room: ~24 characters.
settings-enhanced-psg-choice-game = Usar config. do jogo
# Context: Audio tab, global Enhanced PSG menu: on for every game, whatever each one saved. Room: ~24 characters.
settings-enhanced-psg-choice-on = Ligado em todos os jogos
# Context: Audio tab, global Enhanced PSG menu: off for every game, whatever each one saved. Room: ~24 characters.
settings-enhanced-psg-choice-off = Desligado em todos os jogos
# Context: Audio tab, help under Enhanced PSG. "Enhanced PSG" is a feature name. Room: two lines.
settings-enhanced-psg-help = Dá vozes de sintetizador e um eco curto a dois canais de tom. Este som não é fiel ao hardware. Vale no próximo início de jogo.

## BIOS rows (UX-B3). Rows not listed here keep their English names.

# Context: BIOS settings, quiet line under the heading. Room: one line.
settings-bios-applies = As mudanças valem no próximo início.
# Context: BIOS settings row and launch-failure text: the Mega Drive TMSS boot ROM file. Room: ~32 characters.
settings-bios-slot-tmss = ROM de boot TMSS do Mega Drive
# Context: BIOS settings row and launch-failure text: the 32X 68000 BIOS file. Room: ~32 characters.
settings-bios-slot-32x-68000 = BIOS 68000 do 32X
# Context: BIOS settings row and launch-failure text: the 32X master SH-2 BIOS file. Room: ~32 characters.
settings-bios-slot-32x-master = SH-2 mestre do 32X
# Context: BIOS settings row and launch-failure text: the 32X slave SH-2 BIOS file. Room: ~32 characters.
settings-bios-slot-32x-slave = SH-2 escravo do 32X
# Context: BIOS settings row and launch-failure text: the Mega CD BIOS for USA consoles. Room: ~32 characters.
settings-bios-slot-mega-cd-usa = BIOS do Mega CD · EUA
# Context: BIOS settings row and launch-failure text: the Mega CD BIOS for European consoles. Room: ~32 characters.
settings-bios-slot-mega-cd-europe = BIOS do Mega CD · Europa
# Context: BIOS settings row and launch-failure text: the Mega CD BIOS for Japanese consoles. Room: ~32 characters.
settings-bios-slot-mega-cd-japan = BIOS do Mega CD · Japão
# Context: BIOS settings row and launch-failure text: Virtua Racing's SVP internal ROM file. Room: ~32 characters.
settings-bios-slot-svp = ROM interna do SVP

## Window, page list and footer. Migrated in UX-B2.

# Context: Settings window, game scope: button at the heading's right that opens the system's emulator-wide settings. $system is a system name (not translated). Room: ~32 characters.
settings-edit-system-defaults = Editar padrões do { $system }…
# Context: Settings window, shown when there is nothing to configure. Room: one line.
settings-none = Nenhuma configuração disponível.
# Context: Settings window, help under "No settings available." The core is the emulation engine. Room: one line.
settings-none-help = As configurações aparecem quando o núcleo oferece opções.
# Context: Settings page list (left rail, ~196 pt wide, may truncate) and page heading: the library page. Room: ~18 characters.
settings-page-library = Biblioteca
# Context: Settings page list and page heading: where TopEmu keeps its files. Room: ~18 characters.
settings-page-folders = Pastas
# Context: Settings page list and page heading: keyboard shortcuts. Room: ~18 characters.
settings-page-hotkeys = Atalhos
# Context: Settings page list and page heading: sound for every system. Room: ~18 characters.
settings-page-audio = Áudio
# Context: Settings page list and page heading: picture for every system. Room: ~18 characters.
settings-page-video = Vídeo
# Context: Settings page list: the RetroAchievements service's page. A service name: keep it unless the service uses another name in this language. Room: ~18 characters.
settings-page-achievements = RetroAchievements
# Context: Settings, per-system page: accessible name of the General, Controls, Video and Audio tab row. $system is a system name (not translated). Read by screen readers only.
settings-system-tabs = Configurações do { $system }
# Context: Settings, a page or tab with no option to show. Room: one line.
settings-page-empty = Nenhuma configuração nesta página.
# Context: Settings, game scope: the game has no setting of its own yet. Room: one line.
settings-game-uses-global = Este jogo usa as configurações globais.
# Context: Settings, General tab: heading over the console options (board, region, firmware). Room: ~20 characters.
settings-console-heading = Console
# Context: Settings, note above options that integrity mode locks (a mode for verified play, such as speedruns). Room: two lines.
settings-integrity-note = O modo de integridade está ligado, então as configurações que mudam como a máquina é emulada estão bloqueadas.
# Context: Settings, under a locked option. Room: one line.
settings-locked = Bloqueado pelo modo de integridade.
# Context: Settings, accessible description of a locked option. Read by screen readers only.
settings-locked-why = Bloqueado pelo modo de integridade, que não permite mudanças na forma como a máquina é emulada.
# Context: Settings, under an option whose menu has no choice. Room: one line.
settings-no-choices = Nenhuma opção disponível.
# Context: Settings, under an option whose menu has a single choice. Room: one line.
settings-one-choice = Só uma opção está disponível.
# Context: Settings, game scope: check box beside an option that follows the global setting. Room: ~12 characters.
settings-use-global = Usar global
# Context: Settings, accessible name of "Use global"; $option is the option's (translated) name. Read by screen readers only.
settings-use-global-for = Usar global para { $option }
# Context: Settings footer, label before the View picker (Player or Developer). Room: ~10 characters.
settings-view-label = Exibição
# Context: Settings footer, View picker: the Player view, for playing games. Room: ~14 characters.
settings-view-player = Jogador
# Context: Settings footer, View picker: the Developer view, with debugging tools. Room: ~14 characters.
settings-view-developer = Desenvolvedor
# Context: Settings footer, accessible description of the View picker. Read by screen readers only.
settings-view-help = Desenvolvedor adiciona o depurador, o avanço quadro a quadro e as ferramentas de desenvolvedor.

## Folders page.

# Context: Folders page, the top folder that holds TopEmu's files. Room: ~24 characters.
settings-folder-root = Pasta do usuário
# Context: Folders page, the folder of configuration files. Room: ~24 characters.
settings-folder-config = Configuração
# Context: Folders page, the folder of battery saves. Room: ~24 characters.
settings-folder-saves = Saves
# Context: Folders page, the folder of save states. Room: ~24 characters.
settings-folder-states = Estados
# Context: Folders page, the folder of screenshots. Room: ~24 characters.
settings-folder-screenshots = Capturas de tela
# Context: Folders page, the folder of diagnostic logs. Room: ~24 characters.
settings-folder-logs = Logs
# Context: Folders page, the folder of performance captures. Room: ~24 characters.
settings-folder-performance = Desempenho
# Context: Folders page, the folder of BIOS files. BIOS is a hardware term. Room: ~24 characters.
settings-folder-bios = BIOS
# Context: Folders page, the folder of packs: replacement graphics and changes to a game. Room: ~24 characters.
settings-folder-packs = Pacotes
# Context: Folders page, the folder the file picker opens for games. Room: ~24 characters.
settings-folder-roms = Pasta padrão de ROMs
# Context: Folders page, button under a folder's path: pick another folder. Room: ~18 characters.
settings-folder-choose = Escolher pasta…
# Context: Folders page, accessible name of "Choose folder…". $folder is the folder's name above. Read by screen readers only.
settings-folder-choose-for = Escolher { $folder }
# Context: Folders page, button under a folder's path: go back to the default folder. Room: ~18 characters.
settings-folder-reset = Restaurar padrão
# Context: Folders page, accessible name of "Reset to default". $folder is the folder's name above. Read by screen readers only.
settings-folder-reset-for = Restaurar { $folder } ao padrão
# Context: Folders page, heading of the diagnostics section. Room: ~20 characters.
settings-diagnostics = Diagnóstico
# Context: Folders page, Diagnostics: check box that keeps a log file of each game run. Room: ~28 characters.
settings-diagnostic-logs = Salvar logs de diagnóstico
# Context: Folders page, help under "Save diagnostic logs". ~ stands for the home folder. Room: two lines.
settings-diagnostic-logs-help = Salva um log por execução de jogo na pasta Logs. Caminhos na sua pasta pessoal aparecem como ~. Anexe um log ao relatar um problema.
# Context: Folders page, Diagnostics: check box that opens a second window, like a terminal, which lists what the program does. Room: ~28 characters.
settings-console-window = Abrir a janela do console
# Context: Folders page, help under "Open the console window". Room: two lines.
settings-console-window-help = Uma janela separada lista tudo o que o { -product-name } faz, e por quanto tempo, desde o momento em que abre. Use-a para descobrir o que está lento ou o que falhou.

## Hotkeys page.

# Context: Hotkeys page, heading of the rewind and fast-forward controls. Room: ~28 characters.
settings-playback-heading = Retroceder e avanço rápido
# Context: Hotkeys page, switch that keeps a rewind history. Room: ~20 characters.
settings-rewind-enable = Ativar retroceder
# Context: Hotkeys page, slider of the rewind history length in seconds. Room: ~16 characters.
settings-rewind-length = Duração do retrocesso
# Context: Hotkeys page, choice of the most memory that the rewind history may take. Also named inside the messages below. Room: ~16 characters.
settings-rewind-memory = Memória para retroceder
# Context: Hotkeys page, a value of "Rewind memory". $size is a number of MiB. Room: ~8 characters.
settings-rewind-memory-mib = { $size } MiB
# Context: Hotkeys page, a value of "Rewind memory". $size is a number of GiB. Room: ~8 characters.
settings-rewind-memory-gib = { $size } GiB
# Context: Hotkeys page, help under "Rewind memory". Room: two lines.
settings-rewind-memory-help = O máximo de memória que o retrocesso pode usar. Jogos com muita memória precisam de mais para manter a duração completa.
# Context: Hotkeys page, about the running game. $seconds is the history length, $used and $limit are memory sizes in MiB. Room: one line.
settings-rewind-full = O retrocesso guarda { $seconds ->
        [one] o último segundo
       *[other] os últimos { $seconds } segundos
    } deste jogo ({ $used } de { $limit } MiB).
# Context: Hotkeys page, warning about the running game: the memory holds $kept of the $seconds that were asked for. Room: two lines.
settings-rewind-short = O retrocesso guarda só os últimos { $kept } de { $seconds } segundos deste jogo. Aumente “{ settings-rewind-memory }” para guardar mais.
# Context: Hotkeys page, the same warning when "Rewind memory" already has its largest value. Room: two lines.
settings-rewind-short-largest = O retrocesso guarda só os últimos { $kept } de { $seconds } segundos deste jogo: o limite de memória foi atingido.
# Context: Hotkeys page, about the running game, when its console starts without rewind. Room: two lines.
settings-rewind-off-by-default = O retrocesso fica desligado neste console até você ligar: ele pode deixar o jogo mais lento.
# Context: Hotkeys page, warning about the running game: the memory does not hold one second. Room: two lines.
settings-rewind-stopped-memory = O retrocesso parou: este jogo precisa de mais memória do que “{ settings-rewind-memory }” permite. Aumente o valor para tentar de novo.
# Context: Hotkeys page, the same warning when "Rewind memory" already has its largest value. Room: two lines.
settings-rewind-stopped-memory-largest = O retrocesso parou: este jogo precisa de mais memória do que o retrocesso pode usar.
# Context: Hotkeys page, warning about the running game: keeping the history took too much time. Room: two lines.
settings-rewind-stopped-time = O retrocesso parou: ele estava deixando este jogo lento. Mude um ajuste do retrocesso para tentar de novo.
# Context: Hotkeys page, under the rewind slider while integrity mode is on. Room: one line.
settings-rewind-locked = Retroceder está bloqueado pelo modo de integridade.
# Context: Hotkeys page, menu of the fast-forward speed cap. Room: ~20 characters.
settings-fast-forward-speed = Velocidade do avanço rápido
# Context: Hotkeys page, fast-forward speed choice with no cap. Room: ~12 characters.
settings-fast-forward-unlimited = Ilimitada
# Context: Hotkeys page, help above the shortcut rows. Room: two lines.
settings-hotkeys-help = Os atalhos agem no jogo em execução e são os mesmos para todos os jogos. Escolha uma linha e pressione o novo atalho.
# Context: Hotkeys page, the action name used in the notes below when a row has none. Room: ~16 characters.
settings-hotkey-fallback = O atalho
# Context: Hotkeys page, note after Escape during a shortcut capture. $action is the hotkey's name. Room: one line.
settings-hotkey-cancelled = Cancelado. { $action } não mudou.
# Context: Hotkeys page, note when Tab is pressed during a shortcut capture. $action is the hotkey's name. Room: one line.
settings-hotkey-tab-refused = Tab move entre os controles, então não pode ser um atalho. { $action } não mudou.

## Audio page: master volume.

# Context: Audio page, heading of the volume for every system. Room: ~20 characters.
settings-master-volume = Volume principal
# Context: Audio page, accessible name of the master volume slider. Room: ~12 characters.
settings-master-volume-slider = Volume
# Context: Audio page, switch that silences every game. Room: ~10 characters.
settings-master-mute = Mudo
# Context: Audio page, help under the master volume. Room: two lines.
settings-master-volume-help = 100% usa o nível padrão de cada sistema. Picos altos são suavizados para reduzir a distorção.
# Context: Controls page, label of the solar sensor slider of a game. Room: ~20 characters.
settings-solar-light-slider = Luz do sol
# Context: Controls page, help under the solar sensor slider. Room: two lines.
settings-solar-light-help = Luz que chega ao sensor solar do jogo em execução, do escuro ao sol pleno.

## Controls tab: help, reset and the How to use card's notes.

# Context: Controls tab, game scope: help above the rows. Room: two lines.
settings-controls-help-game = Este jogo usa os controles globais, exceto onde uma linha indica o contrário. Escolha uma linha e pressione a tecla ou o botão do controle para ela.
# Context: Controls tab: help above the rows. Room: two lines.
settings-controls-help = Escolha uma linha e pressione a tecla ou o botão do controle para ela. As mudanças valem na hora.
# Context: Controls tab, game scope: button that drops the game's own controls. Room: ~28 characters.
settings-controls-reset-game = Voltar este jogo ao global
# Context: How to use card for the Sega Mouse. Ctrl+Shift+M is a shortcut. Room: two lines.
settings-howto-sega-mouse = Ctrl+Shift+M captura ou libera o mouse. Use os botões esquerdo e direito para jogar.
# Context: How to use card for the Mega Mouse. Ctrl+Shift+M is a shortcut; Start is a pad button. Room: two lines.
settings-howto-mega-mouse = Ctrl+Shift+M captura ou libera o mouse. Use os botões esquerdo, direito e do meio; Enter pressiona Start quando nenhum controle usa essa tecla.
# Context: How to use card for keyboards. "Keyboard → Type in the game" is a menu path; Ctrl+Alt+Esc a shortcut. Room: two lines.
settings-howto-keyboard = Teclado → Digitar no jogo envia as teclas atribuídas ao jogo. Ctrl+Alt+Esc encerra. Atalhos livres do app continuam ativos.
# Context: How to use card for light guns. Room: one line.
settings-howto-gun-aim = Mire com o mouse.
# Context: How to use card for the Menacer light gun. A, B, C and Start are gun buttons. Room: two lines.
settings-howto-menacer = Clique esquerdo = gatilho/A; clique direito = A; clique do meio = B; Enter = Start; C = C.
# Context: How to use card for the Justifier light gun. Start is a gun button. Room: one line.
settings-howto-justifier = Clique esquerdo = gatilho; Enter ou clique direito = Start.
# Context: How to use card, the reload shortcut when no key is bound to it. Room: ~10 characters.
settings-howto-unbound = Sem atalho
# Context: How to use card for the Justifier. $key is the reload shortcut or "Unbound"; "Justifier reload" is a Hotkeys row. Room: two lines.
settings-howto-justifier-reload = Recarregar: { $key } (gatilho + fora da tela). Mude Recarregar Justifier em Atalhos.
# Context: How to use card for light guns. Start and C are gun buttons; Menacer is a product name. Room: one line.
settings-howto-gun-fixed = Os botões do mouse são fixos. Start do teclado e C do Menacer dão lugar aos atalhos.
# Context: How to use card for two Justifiers. Room: two lines.
settings-howto-justifiers = O mouse controla a pistola 1. A pistola 2 fica fora da tela até haver suporte a uma segunda entrada.
# Context: How to use card for the Light Phaser. Room: one line.
settings-howto-phaser = Mire com o mouse ou o toque. Clique ou toque para puxar o gatilho.
# Context: How to use card for the Sports Pad. Room: one line.
settings-howto-sports-pad = Mova o mouse sobre o jogo. Use os botões esquerdo e direito para jogar.
# Context: How to use card for the paddle controller. Room: one line.
settings-howto-paddle = Mova sobre a imagem para girar o paddle. Clique ou toque para atirar.

## A game's Cartridge section.

# Context: Game settings, heading of the Cartridge section. Room: ~20 characters.
settings-cartridge-heading = Cartucho
# Context: Cartridge section, Neo Geo games: help above the board menu. MVS MV-1 and AES are hardware names. Room: two lines.
settings-cartridge-help-neogeo = Auto usa a BIOS mundial MVS MV-1 (ou AES para conjuntos só AES). Variantes de placa indisponíveis explicam por que ainda não iniciam.
# Context: Cartridge section, Atari 2600 games: help above the bank-switching scheme menu. Room: two lines.
settings-cartridge-help-a2600 = Auto lê o esquema do catálogo de cartuchos, depois do nome do arquivo e da própria imagem. Escolha um esquema quando o jogo não iniciar ou a imagem quebrar.
# Context: Cartridge section: the board menu choice that detects the board. Room: ~36 characters.
settings-cartridge-auto = Auto
# Context: Cartridge section, Atari 7800 games: help above the board and sound chip menus. POKEY is a chip name. Room: two lines.
settings-cartridge-help-a7800 = Auto lê a placa do cabeçalho do arquivo ou do banco de dados de cartuchos. Escolha uma placa quando nenhum dos dois a descreve. Chip de som diz qual POKEY o cartucho tem.
# Context: Cartridge section, Master System family games: help above the board menu. Room: one line.
settings-cartridge-help-sms = Escolha uma placa de cartucho se você souber qual o jogo usa.
# Context: Cartridge section: help above the board menu. Room: two lines.
settings-cartridge-help = Auto lê a placa do cabeçalho do cartucho. Escolha uma placa quando o cabeçalho não a descreve: o jogo é recusado ou os saves não são mantidos.
# Context: Cartridge section, MD+ music packs. $device is a flash cartridge's product name (not translated). Room: ~40 characters.
settings-mdplus-title = Música MD+ ({ $device })
# Context: Cartridge section, MD+ music: button that picks a music pack. Room: ~18 characters.
settings-mdplus-choose = Escolher pacote…
# Context: Cartridge section, MD+ music: button that turns MD+ music off. Room: ~22 characters.
settings-mdplus-off = Desligar música MD+
# Context: Cartridge section, MD+ music: ask again at the next start. Room: ~18 characters.
settings-mdplus-ask = Perguntar da próxima vez
# Context: Cartridge section, MD+ music: label before the MegaSD firmware versions. MegaSD is a product name. Room: ~20 characters.
settings-mdplus-firmware = Firmware MegaSD
# Context: Cartridge section, accessible name of one firmware version button. $version is such as 1.04. Read by screen readers only.
settings-mdplus-firmware-version = Firmware MegaSD { $version }
# Context: Cartridge section, XBAND: the modem cartridge's name. $modem is data. Room: one line.
settings-xband-modem = Modem: { $modem }
# Context: Cartridge section, XBAND: the game in the modem's pass-through slot. $game is a game title. Room: one line.
settings-xband-inserted = Jogo inserido: { $game }
# Context: Cartridge section, XBAND: button that picks another game for the modem. Room: ~18 characters.
settings-xband-change-game = Trocar jogo…
# Context: Cartridge section, 32X CD games: button that goes back to the plain cartridge slot. Room: ~32 characters.
settings-cartridge-standard-slot = Usar o slot de cartucho padrão
# Context: Cartridge section, 32X CD games: button that uses a Mega EverDrive PRO. A product name. Room: ~32 characters.
settings-cartridge-everdrive-pro = Usar Mega EverDrive PRO
# Context: Cartridge section, the paged RAM cartridge's name. 16MB-PCB-CD32X is a board name. Room: ~32 characters.
settings-pcb-title = 16MB-PCB-CD32X (só no emulador)
# Context: Cartridge section, help under the paged RAM cartridge. Room: one line.
settings-pcb-help = Cartucho de RAM de 16 MiB não inicializável para pilhas de boot de homebrew.
# Context: Cartridge section, paged RAM cartridge menu: none inserted. Room: ~16 characters.
settings-pcb-none = Sem cartucho
# Context: Cartridge section, paged RAM cartridge menu: one of nine battery files. $number is 1 to 9. Room: ~12 characters.
settings-pcb-battery = Bateria { $number }
# Context: Cartridge section, check box that keeps the battery file read-only. Room: ~16 characters.
settings-pcb-write-protect = Proteger gravação
# Context: Cartridge section, the chosen battery file exists. Room: ~20 characters.
settings-pcb-ready = Bateria pronta
# Context: Cartridge section, the chosen battery file does not exist yet. Room: ~24 characters.
settings-pcb-empty = Vazia — começa apagada
# Context: Cartridge section, menu that erases the battery file. Room: ~20 characters.
settings-pcb-clear = Limpar arquivo de bateria…
# Context: Cartridge section, warning inside "Clear battery file…". $number is 1 to 9. Room: one line.
settings-pcb-clear-shared = A bateria { $number } é compartilhada por todos os jogos que a usam.
# Context: Cartridge section, confirm button inside "Clear battery file…". $number is 1 to 9. Room: ~28 characters.
settings-pcb-clear-confirm = Apagar todos os dados da bateria { $number }
# Context: Cartridge section, button that creates the battery file. Room: ~20 characters.
settings-pcb-create = Criar arquivo de bateria
# Context: Cartridge section, note at its bottom. Room: one line.
settings-pcb-applies = O cartucho e a proteção de gravação valem no próximo início.
# Context: Cartridge section, accessible name of the board menu itself (its visible label is the heading beside it). Read by screen readers only.
settings-cartridge-board = Placa do cartucho

## RetroAchievements page. RetroAchievements, Hardcore, Softcore and Rich Presence are the service's names.

# Context: RetroAchievements page, intro under the heading. Room: one line.
settings-ra-intro = Acompanhe conquistas, placares e Rich Presence nos jogos suportados.
# Context: RetroAchievements page, main switch. Room: ~28 characters.
settings-ra-enable = Ativar RetroAchievements
# Context: RetroAchievements page, heading of the sign-in card. Room: ~16 characters.
settings-ra-sign-in-heading = Entrar
# Context: RetroAchievements sign-in card, label of the user name field. Room: ~16 characters.
settings-ra-username = Usuário
# Context: RetroAchievements sign-in card, placeholder in the empty user name field. Room: ~28 characters.
settings-ra-username-hint = Usuário do RetroAchievements
# Context: RetroAchievements sign-in card, label of the password field. Room: ~16 characters.
settings-ra-password = Senha
# Context: RetroAchievements sign-in card, placeholder in the empty password field. Room: ~28 characters.
settings-ra-password-hint = Senha (nunca guardada)
# Context: RetroAchievements sign-in card, primary button. Room: ~14 characters.
settings-ra-sign-in = Entrar
# Context: RetroAchievements sign-in card, the button while signing in. Room: ~14 characters.
settings-ra-connecting = Conectando…
# Context: RetroAchievements sign-in card, help under the button. Room: one line.
settings-ra-password-help = Sua senha é apagada assim que você entra e nunca é salva.
# Context: RetroAchievements page, chip beside the user name once signed in. Room: ~12 characters.
settings-ra-signed-in = Conectado
# Context: RetroAchievements page, the Hardcore score. $points is a number with thousands separators. Room: ~24 characters.
settings-ra-hardcore-points = Hardcore: { $points } pts
# Context: RetroAchievements page, the Softcore score. $points is a number with thousands separators. Room: ~24 characters.
settings-ra-softcore-points = Softcore: { $points } pts
# Context: RetroAchievements page, button that signs out. Room: ~14 characters.
settings-ra-sign-out = Sair
# Context: RetroAchievements page, heading of the mode switches. Room: ~16 characters.
settings-ra-mode = Modo
# Context: RetroAchievements page, switch. Room: ~24 characters.
settings-ra-hardcore = Modo Hardcore
# Context: RetroAchievements page, help under "Hardcore mode". Room: one line.
settings-ra-hardcore-help = Desativa o carregamento de estados salvos, retroceder, trapaças e os recursos do depurador.
# Context: RetroAchievements page, warning while a game runs and Hardcore is off. Room: two lines.
settings-ra-hardcore-running = Ativar o modo Hardcore com um jogo em execução exige uma reinicialização completa.
# Context: RetroAchievements page, note while a game runs and Hardcore is on. Room: two lines.
settings-ra-hardcore-reenable = Reativar o modo Hardcore depois de desligá-lo no meio do jogo exige uma reinicialização completa.
# Context: RetroAchievements page, switch. Room: ~28 characters.
settings-ra-unofficial = Conquistas não oficiais
# Context: RetroAchievements page, help under "Unofficial achievements". Room: one line.
settings-ra-unofficial-help = Inclui conjuntos não oficiais para testes e desenvolvimento.
# Context: RetroAchievements page, switch. Room: ~24 characters.
settings-ra-encore = Modo Encore
# Context: RetroAchievements page, help under "Encore mode". Room: one line.
settings-ra-encore-help = Permite que conquistas já desbloqueadas disparem de novo localmente.
# Context: RetroAchievements page, switch. Room: ~24 characters.
settings-ra-spectator = Modo espectador
# Context: RetroAchievements page, help under "Spectator mode". Room: one line.
settings-ra-spectator-help = Avalia as conquistas sem enviar desbloqueios nem pontuações.
# Context: RetroAchievements page, heading of the on-screen overlay switches. HUD is the heads-up display. Room: ~20 characters.
settings-ra-hud = Sobreposições do HUD
# Context: RetroAchievements page, help under "HUD overlays". Room: one line.
settings-ra-hud-help = As sobreposições ficam ocultas automaticamente enquanto a interface está oculta para captura.
# Context: RetroAchievements page, overlay switch. Room: ~28 characters.
settings-ra-notifications = Avisos de desbloqueio
# Context: RetroAchievements page, overlay switch. Room: ~28 characters.
settings-ra-challenge-indicators = Indicadores de desafio
# Context: RetroAchievements page, overlay switch. Room: ~28 characters.
settings-ra-progress-indicators = Indicadores de progresso
# Context: RetroAchievements page, overlay switch. Room: ~28 characters.
settings-ra-leaderboard-trackers = Acompanhamento de placares
# Context: RetroAchievements page, overlay switch: shows what the player is doing on their profile. The service's name. Room: ~28 characters.
settings-ra-rich-presence = Rich Presence

## BIOS folder and rows (UX-B2).

# Context: Folders page and per-system General tab: heading of the BIOS section. BIOS is a hardware term. Room: ~16 characters.
settings-bios-heading = BIOS
# Context: BIOS section, button that picks the BIOS folder. Room: ~14 characters.
settings-bios-browse = Procurar…
# Context: BIOS section, accessible name of "Browse…". Read by screen readers only.
settings-bios-browse-name = Escolher pasta de BIOS
# Context: BIOS section, accessible name of "Reset to default". Read by screen readers only.
settings-bios-reset-name = Restaurar a pasta de BIOS ao padrão
# Context: BIOS section, button that looks for BIOS files again. Room: ~12 characters.
settings-bios-rescan = Escanear
# Context: BIOS section, accessible name of "Rescan". Read by screen readers only.
settings-bios-rescan-name = Escanear arquivos de BIOS de novo
# Context: BIOS section, shown while the files of the BIOS folder are looked up, before their number is known. Room: one line.
settings-bios-checking = Verificando os arquivos de BIOS…
# Context: BIOS section, shown while the files of the BIOS folder are read. $done of $total files are read. Room: one line.
settings-bios-checking-count = Verificando os arquivos de BIOS: { $done } de { $total }
# Context: BIOS section, while the files are read. $count files are in a cloud folder (such as iCloud Drive) and not on this computer, so they must be downloaded. $names lists up to three of them. Room: two lines.
settings-bios-cloud =
    { $count ->
        [one] { $count } arquivo está só na nuvem e é lido por último: { $names }
       *[other] { $count } arquivos estão só na nuvem e são lidos por último: { $names }
    }
# Context: BIOS row, in place of the status of a chosen file that is in a cloud folder and not on this computer yet. $file is its name. Room: ~60 characters.
settings-bios-row-cloud = { $file } · Só na nuvem. É lido por último.
# Context: BIOS row, in place of the status until the files of the folder are read. Room: ~30 characters.
settings-bios-row-checking = Verificando…
# Context: BIOS row, in place of the status when the check stopped before the file was read. Room: ~30 characters.
settings-bios-row-unchecked = Não verificado
# Context: BIOS section, in place of the progress when the check of the BIOS files stopped. "Rescan" is settings-bios-rescan. Room: two lines.
settings-bios-check-failed = A verificação dos arquivos de BIOS não terminou. Escolha “{ settings-bios-rescan }” para tentar de novo.
# Context: BIOS row button: take the file from the BIOS folder again. Room: ~14 characters; two buttons share 180 pt.
settings-bios-use-folder = Usar pasta
# Context: BIOS row, accessible name of "Use folder". $slot is the row's name, such as Mega Drive TMSS boot ROM. Read by screen readers only.
settings-bios-use-folder-for = Usar a pasta de BIOS para { $slot }
# Context: BIOS row button: pick the file by hand. Room: ~14 characters; two buttons share 180 pt.
settings-bios-choose-file = Escolher arquivo…
# Context: BIOS row, accessible name of "Choose file…". $slot is the row's name. Read by screen readers only.
settings-bios-choose-file-for = Escolher arquivo para { $slot }
# Context: BIOS row, menu of files that match the slot's size. Room: ~24 characters.
settings-bios-candidate = Escolher candidato…
# Context: BIOS row, accessible name of the candidate menu. $slot is the row's name. Read by screen readers only.
settings-bios-candidate-for = Escolher BIOS candidata para { $slot }
# Context: TMSS BIOS row button: boot with the emulator's own open boot ROM. Room: ~16 characters.
settings-bios-builtin = Usar embutida
# Context: Accessible name of "Use built-in". Read by screen readers only.
settings-bios-builtin-name = Usar a ROM de boot aberta embutida
# Context: BIOS row button: start the game without a BIOS. Room: ~18 characters.
settings-bios-direct = Usar boot direto
# Context: Accessible name of "Use direct boot". $slot is the row's name. Read by screen readers only.
settings-bios-direct-for = Usar boot direto para { $slot }

## Library page: folders, game database and pictures (UX-B2).

# Context: Library page, help under the heading. Room: one line.
settings-library-help = A biblioteca lista os cartuchos destas pastas e das subpastas delas.
# Context: Library page, when no library folder is set. Room: one line.
settings-library-no-folders = Nenhuma pasta ainda.
# Context: Library page, button beside a folder that removes it from the library (files stay). Room: ~10 characters; the button is 80 pt wide.
settings-library-remove = Remover
# Context: Library page, accessible name of "Remove". $path is the folder's path. Read by screen readers only.
settings-library-remove-for = Remover { $path }
# Context: Library page, button that opens the folder picker. Room: ~16 characters.
settings-library-add-folder = Adicionar pasta…
# Context: Library page, button that scans the folders again. Room: ~12 characters.
settings-library-rescan = Escanear
# Context: Library page, the Rescan button while a scan runs. Room: ~12 characters.
settings-library-scanning = Escaneando…
# Context: Library page, accessible name of the Rescan button while a scan runs. Read by screen readers only.
settings-library-rescan-scanning = Escanear, escaneando agora
# Context: Library page, check box: look games up in the online games repository. Room: ~28 characters.
settings-library-online-database = Banco de dados on-line
# Context: Library page, check box: show the name from the game database for the console's region instead of the file name. Room: ~28 characters.
settings-library-database-names = Usar nomes do banco de dados
# Context: Library page, tooltip of Use database names.
settings-library-database-names-help = Mostra o nome que o jogo teve na região do console escolhido. Desligado: o nome do arquivo.
# Context: Library page, label of the field where a folder path can be typed. Room: ~28 characters.
settings-library-typed = Ou digite o caminho de uma pasta
# Context: Library page, placeholder of the path field: an example path. Room: ~20 characters.
settings-library-typed-hint = /caminho/dos/jogos
# Context: Library page, button that adds the typed path. Room: ~8 characters.
settings-library-typed-add = Adicionar
# Context: Library page, accessible name of "Add". Read by screen readers only.
settings-library-typed-add-name = Adicionar a pasta digitada
# Context: Library page, check box: download box art and screenshots for the library. Room: ~36 characters.
settings-library-download-pictures = Baixar capas e capturas de tela
# Context: Library page, label of the picture cache size menu. Room: ~24 characters.
settings-library-cache-limit = Limite do cache de imagens
# Context: Library page, button that empties the picture cache. Room: ~10 characters.
settings-library-cache-clear = Limpar
# Context: Library page, accessible name of "Clear". Read by screen readers only.
settings-library-cache-clear-name = Limpar o cache de imagens
# Context: Library page, picture cache use. $size is such as 12.50 MiB. Room: one line.
settings-library-cache-used = { $size } guardados
# Context: Library page, picture cache use when the cache is full. $size is such as 512.00 MiB. Room: one line.
settings-library-cache-full = Cache cheio · { $size } guardados

## Controls tab: binding rows, captures and the Hotkeys rows (UX-B2).

# Context: Controls tab, column title painted over the binding rows: the pad button. Room: ~10 characters; the column is 60 to 100 pt wide.
controls-column-button = Botão
# Context: Controls tab, column title over the keys. Room: ~14 characters.
controls-column-keyboard = Teclado
# Context: Controls tab, column title over the controller buttons. Room: ~14 characters.
controls-column-controller = Controle
# Context: Controls tab, game scope: column title over where a row comes from (Global or the game). Room: ~10 characters; the column is 110 pt wide.
controls-column-from = Origem
# Context: Controls tab, a binding row's accessible name. $action is the pad button (host data), $port the port's name in lower case, such as "port 1". Read by screen readers only.
controls-row-name = { $action } em { $port }
# Context: Controls tab, accessible name of a cap on a device's clickable key panel. $key is the key legend, $port the port's name in lower case. Read by screen readers only.
controls-key-cap = Tecla { $key } em { $port }
# Context: Checkbox on the Controls page for a declared keyboard (ADR-0067 H11). Room: ~32 characters.
controls-type-on-start = Digitar ao iniciar o jogo
# Context: Label for the keyboard layout selector on the Controls page (ADR-0067 H12–H13). Room: ~20 characters.
controls-key-layout = Layout do teclado
# Context: Choice in the keyboard layout selector: physical key position (ADR-0067 H12). Room: ~18 characters.
controls-key-layout-position = Por posição
# Context: Choice in the keyboard layout selector: character produced by host layout (ADR-0067 H13). Room: ~18 characters.
controls-key-layout-character = Por caractere
# Context: Controls tab, binding row name for holding a button to open the in-play key picker (ADR-0067 §5.3). Room: ~16 characters.
controls-key-picker = Seletor de teclas
# Context: Controls tab and Hotkeys page: no key or button is bound. Room: ~10 characters.
controls-binding-none = Nenhum
# Context: Controls tab, a binding row's accessible description. $keyboard and $controller are bindings or "None". Read by screen readers only.
controls-row-description = Teclado: { $keyboard }. Controle: { $controller }.
# Context: Controls tab, added to the description of a button only the 6-button pad has. Read by screen readers only.
controls-row-six-button = Só o controle de 6 botões.
# Context: Controls tab, game scope: added to the description of a row the game overrides. $global is the global binding. Read by screen readers only.
controls-row-game-own = Próprio deste jogo. Global: { $global }.
# Context: Controls tab, game scope: added to the description of a row that follows the global settings. Read by screen readers only.
controls-row-from-global = Das configurações globais.
# Context: Controls tab, painted across a row while it waits for its control. Room: ~40 characters, truncated.
controls-row-waiting = Pressione uma tecla ou um botão do controle…
# Context: Controls tab, game scope: source column of a row that follows the global settings. Room: ~10 characters.
controls-source-global = Global
# Context: Controls tab, game scope: accessible description of "Use global". $value is the global binding. Read by screen readers only.
controls-global-value = Global: { $value }.
# Context: Controls tab, note while a row waits for its control. Room: one line.
controls-capture-prompt = Pressione uma tecla ou um botão do controle. Esc cancela, Delete limpa.
# Context: Controls tab, note while the SC-3000 keyboard's Reset row waits. SC Reset is a key's name. Room: one line.
controls-capture-prompt-sc3000 = Pressione uma tecla ou um botão do controle. Delete atribui SC Reset, Backspace limpa, Esc cancela.
# Context: Controls tab, after the capture prompt: which row waits. $action is the pad button, $port the port's name in lower case. Room: one line.
controls-capture-binding = Atribuindo { $action } em { $port }.
# Context: Controls tab, note while a row that also takes a stick or a trigger waits. Room: one line.
controls-capture-prompt-analog = Pressione uma tecla ou um botão do controle, ou mova um analógico ou um gatilho. Esc cancela, Delete limpa.
# Context: Controls tab, painted across a row that also takes a stick or a trigger while it waits. Room: ~48 characters, truncated.
controls-row-waiting-analog = Pressione uma tecla ou mova um analógico…
# Context: Controls tab, name of a row for one direction of a stick, a knob or a pedal. $control is its name, $way the direction. Room: ~24 characters.
controls-way-row = { $control }: { $way }
# Context: Controls tab, direction of a stick or the mouse, after its name. Room: ~10 characters.
controls-way-left = esquerda
# Context: Controls tab, direction of a stick or the mouse, after its name. Room: ~10 characters.
controls-way-right = direita
# Context: Controls tab, direction of a stick or the mouse, after its name. Room: ~10 characters.
controls-way-up = cima
# Context: Controls tab, direction of a stick or the mouse, after its name. Room: ~10 characters.
controls-way-down = baixo
# Context: Controls tab, a lever or slider moved towards its low end, after its name. Room: ~10 characters.
controls-way-lower = mais baixo
# Context: Controls tab, a lever or slider moved towards its high end, after its name. Room: ~10 characters.
controls-way-higher = mais alto
# Context: Controls tab, a knob or wheel turned to the right, after its name. Room: ~16 characters.
controls-way-clockwise = sentido horário
# Context: Controls tab, a knob or wheel turned to the left, after its name. Room: ~18 characters.
controls-way-counterclockwise = sentido anti-horário
# Context: Controls tab, a controller's left stick in one direction. $number is the controller, from 1, $way the direction. Room: ~36 characters.
controls-source-left-stick = Controle { $number }, analógico esquerdo: { $way }
# Context: Controls tab, a controller's right stick in one direction. $number is the controller, from 1, $way the direction. Room: ~36 characters.
controls-source-right-stick = Controle { $number }, analógico direito: { $way }
# Context: Controls tab, a controller's left analog trigger. $number is the controller, from 1. Room: ~28 characters.
controls-source-left-trigger = Controle { $number }, gatilho esquerdo
# Context: Controls tab, a controller's right analog trigger. $number is the controller, from 1. Room: ~28 characters.
controls-source-right-trigger = Controle { $number }, gatilho direito
# Context: Controls tab, the mouse moved in one direction. $way is the direction. Room: ~20 characters.
controls-source-mouse = Mouse: { $way }
# Context: Controls tab, what drives a control: how bright the game's picture is where the mouse pointer aims. Room: ~28 characters.
controls-source-pointer-light = Luz sob o ponteiro
# Context: Controls tab, what drives a control: a click with the main mouse button on the game. Room: ~28 characters.
controls-source-pointer-press = Botão principal do mouse
# Context: Controls tab, warning under a row: its key is a hotkey too. $control is the key, $hotkey the action. Room: one line.
controls-also-hotkey = { $control } também é o atalho de { $hotkey }.
# Context: Controls tab, warning under a row: its key or button is on another row too. $control is the key or button, $row the other row. Room: one line.
controls-also-row = { $control } também está em { $row }.
# Context: Controls tab, note when the waiting row is no longer on the page. Room: one line.
controls-row-gone = Nada mudou.
# Context: Controls tab, note after Escape while a row waited. $row is the row's name. Room: one line.
controls-row-cancelled = Cancelado. { $row } não mudou.
# Context: Controls tab, note after Tab while a row waited. $row is the row's name. Room: one line.
controls-row-tab = Tab move entre os controles, então não pode ser atribuído. { $row } não mudou.
# Context: Controls tab, note after Delete cleared a row. $row is the row's name. Room: one line.
controls-row-unbound = { $row } está sem atribuição.
# Context: Controls tab, note after a row got its control. $control is the key, button or stick, $row the row's name. Room: one line.
controls-row-bound = { $control } agora está em { $row }.
# Context: Controls tab, button on the row of a stick, trigger or knob: opens its sensitivity, dead zone and direction. Room: ~10 characters.
controls-adjust = Ajustar
# Context: Controls tab, accessible name of "Adjust". $row is the row's name. Read by screen readers only.
controls-adjust-for = Ajustar { $row }
# Context: Controls tab, slider in percent: how strongly a controller vibrates for the device in the port. Room: ~20 characters.
controls-vibration = Vibração
# Context: Controls tab, slider in percent: how strongly a controller vibrates for a unit plugged into the device. $unit is the unit's name. Room: ~32 characters.
controls-vibration-unit = Vibração, { $unit }
# Context: Controls tab, button beside the vibration slider: the player's controller vibrates for a moment. Room: ~12 characters.
controls-vibration-test = Testar
# Context: Controls tab, accessible name of "Test". $row is the name of the slider and its port. Read by screen readers only.
controls-vibration-test-for = Testar { $row }
# Context: Controls tab, button that restores a port's default bindings. Room: ~20 characters.
controls-reset = Restaurar padrões
# Context: Controls tab, accessible name of "Reset to defaults". $port is the port's name. Read by screen readers only.
controls-reset-for = Restaurar { $port } aos padrões
# Context: Controls tab, note after "Reset to defaults". $port is the port's name. Room: one line.
controls-reset-done = { $port } usa as atribuições padrão.
# Context: Hotkeys page, the rewind button's row: name and accessible name. Room: ~24 characters.
controls-rewind-controller = Retroceder (controle)
# Context: Hotkeys page, the rewind button's row while it waits. Room: ~28 characters.
controls-rewind-waiting = Pressione um botão do controle…
# Context: Hotkeys page, accessible description of the rewind button's row. $binding is the button or "None". Read by screen readers only.
controls-binding-is = A atribuição é { $binding }.
# Context: Hotkeys page, note while the rewind button's row waits. Room: one line.
controls-rewind-prompt = Pressione um botão do controle. Esc cancela, Delete limpa.
# Context: Hotkeys page, a shortcut row while it waits. Room: ~24 characters.
controls-hotkey-waiting = Pressione o novo atalho…
# Context: Hotkeys page, a shortcut row's accessible description. $key is the shortcut. Read by screen readers only.
controls-hotkey-description = Atalho: { $key }.
# Context: Hotkeys page, a shortcut row's accessible description when it has no shortcut. Read by screen readers only.
controls-hotkey-description-none = Atalho: nenhum.
# Context: Hotkeys page, note while a shortcut row waits. $action is the hotkey's name. Room: one line.
controls-hotkey-prompt = Pressione o novo atalho para { $action }. Esc cancela, Delete limpa.

## Game Boy / Game Boy Color boot ROM roles.

# Context: BIOS settings button on a Game Boy boot ROM row to switch back to the open boot ROM. Room: ~24 characters.
settings-bios-open-gb = Usar ROM de boot aberta
# Context: Accessible name of "Use open boot ROM"; $slot is the BIOS row's name. Read by screen readers only.
settings-bios-open-gb-for = Usar ROM de boot aberta para { $slot }
# Context: BIOS settings row and launch-failure text: early DMG-CPU 0 boot ROM. Room: ~32 characters.
settings-bios-slot-gb-dmg0 = ROM de boot Game Boy (DMG-0)
# Context: BIOS settings row and launch-failure text: mainline DMG boot ROM. Room: ~32 characters.
settings-bios-slot-gb-dmg = ROM de boot Game Boy (DMG)
# Context: BIOS settings row and launch-failure text: Game Boy Pocket boot ROM. Room: ~32 characters.
settings-bios-slot-gb-mgb = ROM de boot Game Boy Pocket (MGB)
# Context: BIOS settings row and launch-failure text: Super Game Boy boot ROM. Room: ~32 characters.
settings-bios-slot-gb-sgb = ROM de boot Super Game Boy (SGB)
# Context: BIOS settings row and launch-failure text: Super Game Boy 2 boot ROM. Room: ~32 characters.
settings-bios-slot-gb-sgb2 = ROM de boot Super Game Boy 2 (SGB2)
# Context: BIOS settings row and launch-failure text: Super Game Boy SNES program BIOS. Room: ~40 characters.
settings-bios-slot-snes-sgb-bios = BIOS de programa SNES do Super Game Boy (SGB)
# Context: BIOS settings row and launch-failure text: Super Game Boy 2 SNES program BIOS. Room: ~40 characters.
settings-bios-slot-snes-sgb2-bios = BIOS de programa SNES do Super Game Boy 2 (SGB2)
# Context: BIOS settings row and launch-failure text: early CGB-0 boot ROM. Room: ~32 characters.
settings-bios-slot-gb-cgb0 = ROM de boot Game Boy Color (CGB-0)
# Context: BIOS settings row and launch-failure text: mainline Game Boy Color boot ROM. Room: ~32 characters.
settings-bios-slot-gb-cgb = ROM de boot Game Boy Color (CGB)
# Context: BIOS settings row and launch-failure text: Game Boy Advance compatibility boot ROM. Room: ~32 characters.
settings-bios-slot-gb-agb = ROM de boot Game Boy Advance (AGB)

## Audio buffer target (M-NGCD / #1018).

# Context: Audio settings page, caption of the ring buffer target selector. Room: ~20 characters.
settings-audio-buffer-target = Meta do buffer
# Context: Audio settings page, default ring buffer target choice; $ms is a number of milliseconds. Room: ~22 characters.
settings-audio-buffer-target-default = { $ms } ms (padrão)
# Context: Audio settings page, status line showing the active target; $ms is a number of milliseconds. Room: ~28 characters.
settings-audio-buffer-target-active = Meta ativa: { $ms } ms
# Context: Audio settings page, warning when the audio device buffer forces a larger target. Room: one line.
settings-audio-buffer-target-fallback-device = O dispositivo de áudio exige um buffer maior.
# Context: Audio settings page, warning after repeated underruns raise the active target. Room: one line.
settings-audio-buffer-target-fallback-underruns = A meta subiu após falhas repetidas de áudio.
# Context: Audio settings page, help text under the buffer target selector. Room: two lines.
settings-audio-buffer-target-help = Metas menores reduzem a latência na fila. O sistema e o dispositivo adicionam seu próprio buffer. A meta sobe automaticamente se precisar de mais quadros ou houver falhas repetidas.

## Neo Geo CD Universe BIOS card preparation (#272).

# Context: Neo Geo CD settings page, button label for the opt-in card setup action. Room: ~44 characters.
settings-ngcd-prepare-card = Preparar cartão para Universe BIOS no CDZ
# Context: Neo Geo CD settings page, help text while card preparation is running. Room: one line.
settings-ngcd-prepare-card-busy = Preparando cartão de memória…
# Context: Neo Geo CD settings page, help text when disabled because a Neo Geo CD game is running. Room: one line.
settings-ngcd-prepare-card-blocked = Feche o jogo de Neo Geo CD antes de preparar este cartão.
# Context: Neo Geo CD settings page, help text under the opt-in card setup button. Room: two lines.
settings-ngcd-prepare-card-help = Inicia o Universe BIOS em segundo plano para selecionar CDZ e salvar o cartão vazio. Dados existentes nunca são sobrescritos.

## Atari Lynx boot ROM (Settings → BIOS).

# Context: BIOS settings row and launch-failure text: 512-byte stock Atari Lynx boot ROM. Room: ~28 characters.
settings-bios-slot-lynx-boot = ROM de inicialização do Atari Lynx
# Context: BIOS page: name of the Atari 7800 NTSC BIOS slot. Room: ~40 characters.
settings-bios-slot-a7800-ntsc-bios = BIOS NTSC do Atari 7800
# Context: BIOS page: name of the Atari 7800 PAL BIOS slot. Room: ~40 characters.
settings-bios-slot-a7800-pal-bios = BIOS PAL do Atari 7800
# Context: BIOS page: name of the ROM slot of the Atari 7800 High Score Cartridge, a product name. Room: ~40 characters.
settings-bios-slot-a7800-hsc-rom = ROM do cartucho High Score do Atari 7800

## Famicom Disk System BIOS (Settings → BIOS).

# Context: BIOS settings row and launch-failure text: 8,192-byte Famicom Disk System BIOS ROM. Room: ~28 characters.
settings-bios-slot-fds-bios = BIOS do Famicom Disk System

## Libretro cores page and hosted core options (E3.8-2).

# Context: Settings page list and page heading: external libretro cores. Room: ~18 characters.
settings-page-libretro = Núcleos Libretro
# Context: Libretro cores page, intro under the heading. Room: one line.
settings-libretro-intro = Gerencie núcleos libretro externos, pastas de núcleos e associações de extensões.
# Context: Libretro cores page, heading of the core folders section. Room: ~20 characters.
settings-libretro-folders-heading = Pastas de núcleos
# Context: Libretro cores page, quiet note showing the built-in default core folder; $path is a filesystem path. Room: one line.
settings-libretro-default-dir = Pasta padrão: { $path }
# Context: Libretro cores page, shown when no extra core folders have been added. Room: one line.
settings-libretro-no-folders = Nenhuma pasta extra adicionada.
# Context: Libretro cores page, button beside a core folder that removes it from the search list. Room: ~10 characters.
settings-libretro-remove-folder = Remover
# Context: Libretro cores page, accessible name of Remove beside a core folder; $path is the folder path. Read by screen readers only.
settings-libretro-remove-folder-for = Remover { $path }
# Context: Libretro cores page, button that opens the folder picker to add a cores folder. Room: ~16 characters.
settings-libretro-add-folder = Adicionar pasta…
# Context: Libretro cores page, button that rescans core folders for libretro cores. Room: ~12 characters.
settings-libretro-rescan = Reexaminar
# Context: Libretro cores page, Rescan button label and live status note while a scan runs. Room: ~12 characters.
settings-libretro-scanning = Examinando…
# Context: Libretro cores page, accessible name of Rescan while scanning. Read by screen readers only.
settings-libretro-rescan-scanning = Reexaminar, examinando agora
# Context: Libretro cores page, heading of the discovered cores list. Room: ~20 characters.
settings-libretro-cores-heading = Núcleos instalados
# Context: Libretro cores page, empty state when no cores were found. Room: two lines.
settings-libretro-no-cores = Nenhum núcleo libretro encontrado. Adicione uma pasta ou coloque núcleos na pasta padrão e escolha Reexaminar.
# Context: Libretro cores page, small chip on a core card when a matching .info file was loaded. Room: ~8 characters.
settings-libretro-info-badge = Info
# Context: Libretro cores page, small warning chip on a core card when no .info file was found. Room: ~12 characters.
settings-libretro-no-info-badge = Sem .info
# Context: Libretro cores page, line listing supported ROM file extensions; $extensions is a comma-separated list like ".nes, .unf". Room: one line.
settings-libretro-extensions = Extensões: { $extensions }
# Context: Libretro cores page, line summarizing required firmware for a core; $summary is host-provided text. Room: one line.
settings-libretro-firmware = Firmware: { $summary }
# Context: Libretro cores page, button that starts a core without a ROM (when the core supports contentless launch). Room: ~10 characters.
settings-libretro-launch = Iniciar
# Context: Libretro cores page, accessible name of Launch; $core is the core's display name. Read by screen readers only.
settings-libretro-launch-for = Iniciar { $core } sem um jogo
# Context: Libretro cores page, button that picks a ROM file to open with this core. Room: ~14 characters.
settings-libretro-open-rom = Abrir ROM…
# Context: Libretro cores page, accessible name of Open ROM…; $core is the core's display name. Read by screen readers only.
settings-libretro-open-rom-for = Abrir ROM com { $core }
# Context: Libretro cores page, heading of the file extension associations table. Room: ~28 characters.
settings-libretro-assoc-heading = Associações de extensão
# Context: Libretro cores page, help line under Extension associations. Room: one line.
settings-libretro-assoc-help = Escolha o núcleo libretro padrão para cada extensão, ou deixe em Auto / Perguntar.
# Context: Libretro cores page, empty state when no extension associations exist. Room: one line.
settings-libretro-no-assoc = Nenhuma associação de extensão configurada.
# Context: Libretro cores page, dropdown choice meaning no fixed core is pinned for an extension. Room: ~14 characters.
settings-libretro-assoc-auto = Auto / Perguntar
# Context: Libretro cores page, accessible name of an extension's core dropdown; $extension is such as ".nes". Read by screen readers only.
settings-libretro-assoc-for = Núcleo libretro padrão para arquivos { $extension }
# Context: Game settings window for a hosted libretro core: page heading. Room: ~20 characters.
settings-libretro-options-heading = Opções do núcleo
# Context: Game settings window for a hosted libretro core: heading for uncategorized options. Room: ~16 characters.
settings-libretro-options-general = Geral
# Context: Game settings window for a hosted libretro core: quiet line showing an option's default choice; $value is the choice label. Room: one line.
settings-libretro-option-default = Padrão: { $value }
# Context: Game settings window for a hosted libretro core: button that clears a per-game override back to the default. Room: ~10 characters.
settings-libretro-option-reset = Redefinir
# Context: Game settings window for a hosted libretro core: accessible name of Reset; $option is the option's label. Read by screen readers only.
settings-libretro-option-reset-for = Redefinir { $option } para o padrão

# 3DO desktop settings and profile saves.
# Context: 3DO system settings section heading.
tdo-console = Console 3DO
# Context: 3DO system settings help text under the console heading.
tdo-console-help = O modelo determina a região e o padrão de vídeo. A unidade opera à velocidade nativa (até 2×).
# Context: 3DO system settings label for the console model selector.
tdo-model = Modelo do console
# Context: 3DO system settings help text for the console model selector.
tdo-model-help = Escolha um modelo ou deixe a ROM de sistema 1 identificá-lo. O padrão é Panasonic FZ-1 dos EUA.
# Context: 3DO system settings choice that detects the console model automatically.
tdo-auto = Automático
# Context: 3DO system settings label for the ARM CPU clock multiplier selector.
tdo-clock = Multiplicador do clock ARM
# Context: 3DO system settings warning under the ARM clock multiplier selector.
tdo-clock-help = Multiplicadores acima de 1× alteram a temporização emulada e desativam Hardcore, Classificação e Verificação.
# Context: 3DO system settings label for choosing where BIOS firmware is loaded from.
tdo-firmware-source = Origem do firmware
# Context: 3DO system settings help text for the firmware source selector.
tdo-firmware-source-help = Use o firmware configurado em Configurações de BIOS ou procure os arquivos originais do modelo na pasta de BIOS. Os arquivos são identificados pelo conteúdo.
# Context: 3DO firmware source option that uses the files chosen in BIOS settings.
tdo-firmware-configured = Configurações de BIOS
# Context: 3DO firmware source option that scans the BIOS folder and identifies files by content.
tdo-firmware-folder = Pasta de BIOS
# Context: 3DO BIOS settings validation error when an unsupported file is chosen; $role is the firmware slot name.
tdo-firmware-invalid = Escolha um arquivo original compatível com { $role }.
# Context: 3DO BIOS settings status label when a required firmware file has not been provided.
tdo-firmware-missing = Arquivo necessário
# Context: 3DO BIOS settings note for firmware only needed by Japanese models.
tdo-firmware-optional = Usado pelos modelos japoneses
# Context: 3DO refusal message pointing the user to Settings → BIOS.
tdo-firmware-setup = Confira o firmware do 3DO em Configurações → BIOS.
# Context: 3DO refusal detail for missing firmware; $role is the firmware slot and $model is the console model.
tdo-firmware-required = Escolha { $role } do { $model } em Configurações → BIOS ou coloque o arquivo na pasta de BIOS. O arquivo pode ter qualquer nome.
# Context: 3DO refusal detail when no compatible stock firmware is known; $model is the selected console model.
tdo-firmware-unqualified = Escolha outro modelo de console. Não há firmware original compatível catalogado para { $model }.
# Context: 3DO controls page heading for a physical daisy-chained control port; $number is the port number.
tdo-port = Porta de controle { $number }
# Context: 3DO controls page help text explaining mouse, light gun, Flightstick, and Arcade Pod mappings.
tdo-port-help = Altere os comandos em Controles. O mouse e a pistola seguem o ponteiro. No Flightstick, X dispara e Select + X alterna dos eixos para o seletor de visão e o acelerador. No módulo arcade, X insere uma ficha e Select passa a ficha e o início para o jogador 2.
# Context: 3DO control port device choice for an empty port.
tdo-device-none = Desconectado
# Context: 3DO control port device choice for the standard controller.
tdo-device-pad = Controle padrão
# Context: 3DO control port device choice for the 3DO mouse.
tdo-device-mouse = Mouse
# Context: 3DO control port device choice for the light gun.
tdo-device-gun = Pistola de luz
# Context: 3DO control port device choice for the Flightstick.
tdo-device-flightstick = Controle de voo
# Context: 3DO control port device choice for the Arcade Stick.
tdo-device-arcade-stick = Controle arcade
# Context: 3DO control port device choice for the Extended Arcade Pod.
tdo-device-arcade-pod = Módulo arcade estendido
# Context: Game menu item that boots a 3DO console without a disc inserted.
tdo-start-console = 3DO (sem disco)
# Context: Dialog and button title for managing saved files inside a 3DO NVRAM volume.
tdo-nvram = Gerenciar saves do 3DO
# Context: Button in the 3DO save manager that reloads the NVRAM directory.
tdo-nvram-reload = Atualizar saves
# Context: Notice in the 3DO save manager when the console profile is running and cannot delete saves.
tdo-nvram-in-use = Feche o jogo que usa este perfil de console antes de excluir saves.
# Context: Empty-state text in the 3DO save manager when no NVRAM volume exists yet.
tdo-nvram-empty = Este perfil de console ainda não tem um volume salvo.
# Context: Error text in the 3DO save manager when the NVRAM volume cannot be parsed.
tdo-nvram-invalid = O volume salvo está sem formatação ou danificado.
# Context: Free-space readout in the 3DO save manager; $bytes is the free byte count.
tdo-nvram-free = { $bytes } bytes livres
# Context: Row label for one file inside 3DO NVRAM; $name is the save name and $bytes is its size in bytes.
tdo-nvram-file = { $name } · { $bytes } bytes
# Context: Button in the 3DO save manager to export one save file.
tdo-nvram-export = Exportar save
# Context: Button in the 3DO save manager to delete one save file.
tdo-nvram-delete = Excluir save
# Context: Confirmation button in the 3DO save manager before permanently deleting a save.
tdo-nvram-confirm = Confirmar exclusão
# Context: Button that exports the running session's working 3DO NVRAM image.
tdo-nvram-working-export = Exportar NVRAM atual do 3DO
# Context: Confirmation message after exporting 3DO NVRAM.
tdo-nvram-exported = NVRAM do 3DO exportada.
# Context: Validation error when the chosen NVRAM export path overwrites the console profile file.
tdo-nvram-export-profile = Escolha outro destino para a cópia de trabalho. Este caminho pertence ao perfil do console.
# Context: Control binding label for the 3DO Fire action (light gun / Flightstick).
tdo-control-fire = Disparo
# Context: Control binding label for the 3DO Arcade Pod coin action.
tdo-control-coin = Ficha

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
settings-bios-slot-pce-gecard-blue = Cartão azul da Games Express
# Context: BIOS settings row and launch-failure text: a PC Engine CD boot card. Room: ~44 characters.
settings-bios-slot-pce-gecard-green = Cartão verde da Games Express
# Context: BIOS list status of a PC Engine CD boot card with no file. Room: ~16 characters.
pce-bios-missing = Não encontrado
# Context: BIOS list status: the file has the wrong size; $expected is in KiB, $actual in bytes. Room: one line.
pce-bios-size = Tamanho errado: { $actual } bytes em vez de { $expected } KiB
# Context: BIOS list status: the file is no known boot card. Room: one line.
pce-bios-unknown = Dump desconhecido
# Context: BIOS list status: the file is another card; $found is that card's name. Room: one line.
pce-bios-mismatch = Este é { $found }

# Context: BIOS settings row: firmware of the NEC module for the Pioneer LaserActive. Product name. Room: ~44 characters.
settings-bios-slot-pce-nec-pac = NEC PAC do LaserActive
# Context: BIOS settings row and launch-failure text: LaserActive NEC PAC firmware. Room: one line.
pce-ld-bios-missing = Nenhum firmware do NEC PAC foi encontrado.
# Context: BIOS settings row and launch-failure text: LaserActive NEC PAC firmware. Room: one line.
pce-ld-bios-invalid = Escolha uma imagem verificada de 512 KiB do firmware do NEC PAC.
# Context: BIOS settings row and launch-failure text: LaserActive NEC PAC firmware. Room: one line.
pce-ld-bios-region = O firmware selecionado ({ $found }) é de outra região.
# Context: BIOS settings row and launch-failure text: LaserActive NEC PAC firmware. Room: one line.
pce-ld-bios-required = O LD-ROM² precisa do firmware do NEC PAC desta região.
# Context: Launch failure: the LaserDisc image cannot be used. Room: one line.
pce-ld-media-invalid = Não foi possível abrir a imagem do LD-ROM².

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Cartridge section, Atari 5200 games: help above the cartridge type menu. Auto is the menu choice. Room: two lines.
settings-cartridge-help-a5200 = Automático usa o que se sabe sobre o arquivo. Escolha um tipo se o jogo não iniciar ou ficar estranho.
# Context: BIOS settings row and launch-failure text: the Atari 5200 BIOS file. Room: ~32 characters.
settings-bios-slot-a5200-stock-bios = BIOS original do Atari 5200
# Context: BIOS settings, detail text of the Atari 5200 stock BIOS row. "Stock BIOS" is the choice of the Boot BIOS option. Room: one or two lines.
settings-bios-detail-a5200-stock-bios = Necessária para o modo BIOS original e os modos de integridade.

## Game Boy Advance BIOS (Settings → BIOS).

# Context: BIOS settings row and launch-failure text: the Game Boy Advance BIOS. Room: ~32 characters.
settings-bios-slot-gba-bios = BIOS do Game Boy Advance

## Atari Jaguar and Jaguar CD (issue #718).

# Context: BIOS settings row and launch-failure text: the Jaguar console boot ROM. Room: ~32 characters.
settings-bios-slot-jag-boot = Boot ROM do Jaguar
# Context: BIOS settings row and launch-failure text: the Jaguar DSP wave table ROM. Room: ~32 characters.
settings-bios-slot-jag-wave = ROM de ondas do DSP do Jaguar
# Context: BIOS settings row and launch-failure text: the retail Jaguar CD BIOS. Room: ~32 characters.
settings-bios-slot-jag-cd-bios = BIOS do Jaguar CD · Varejo
# Context: BIOS settings row and launch-failure text: the developer Jaguar CD BIOS. Room: ~32 characters.
settings-bios-slot-jag-cd-bios-developer = BIOS do Jaguar CD · Desenvolvimento
# Context: BIOS settings row and launch-failure text: the Memory Track save cartridge image. Room: ~32 characters.
settings-bios-slot-jag-memory-track = Cartucho Memory Track
# Context: Title of the Jaguar save manager window. Room: ~28 characters.
jag-saves-title = Saves do Jaguar
# Context: Settings button that opens the Jaguar save manager. Room: ~32 characters.
jag-saves-open = Gerenciar saves do Jaguar
# Context: Button in the Jaguar save manager that reads the files again. Room: ~24 characters.
jag-saves-reload = Atualizar saves
# Context: Help line under the Jaguar save images. Room: two lines.
jag-saves-backup-note = Ao importar ou excluir, o arquivo anterior é mantido ao lado, com .bak no fim do nome.
# Context: Jaguar save manager: this save has no file yet. Room: ~40 characters.
jag-saves-empty = Nada salvo ainda.
# Context: Jaguar save manager: file size; $bytes is a byte count. Room: ~24 characters.
jag-saves-size = { $bytes } bytes
# Context: Jaguar save manager: a running game holds this save. Room: two lines.
jag-saves-in-use = Feche o jogo em execução antes de importar ou excluir este save.
# Context: Button: copy one Jaguar save to a chosen file. Room: ~20 characters.
jag-saves-export = Exportar save
# Context: Button: replace one Jaguar save with a chosen file. Room: ~20 characters.
jag-saves-import = Importar save
# Context: Button: delete one Jaguar save. Room: ~20 characters.
jag-saves-delete = Excluir save
# Context: Second press that confirms deleting a Jaguar save. Room: ~24 characters.
jag-saves-confirm-delete = Confirmar exclusão
# Context: Name of the save memory inside the Jaguar CD unit. Room: one line.
jag-saves-cd-eeprom = EEPROM da unidade de CD (compartilhada)
# Context: Name of the Memory Track save cartridge memory. Room: one line.
jag-saves-memory-track = Memory Track (todos os discos)
# Context: Name of the save memory on a Jaguar cartridge. Room: one line.
jag-saves-cartridge = EEPROM do cartucho
# Context: Jaguar save manager: the cartridge has no save memory. Room: one line.
jag-saves-none = Este cartucho não tem memória de save.
# Context: Jaguar save manager for a disc game without the Memory Track save cartridge. Room: two lines.
jag-saves-no-memory-track = Nenhum Memory Track está instalado. Escolha a imagem do cartucho em Configurações → BIOS e confira a opção Memory Track.
# Context: Jaguar save manager opened without a game. Room: two lines.
jag-saves-choose-game = Abra as configurações de um jogo para gerenciar o save do cartucho.
# Context: Import error: the chosen file has the wrong size; $expected and $found are byte counts. Room: two lines.
jag-saves-wrong-size = O arquivo tem { $found } bytes, mas este save precisa de { $expected }.
# Context: Confirmation after exporting a Jaguar save. Room: one line.
jag-saves-exported = Save exportado.
# Context: Confirmation after importing a Jaguar save. Room: one line.
jag-saves-imported = Save importado.
# Context: Confirmation after deleting a Jaguar save. Room: one line.
jag-saves-deleted = Save excluído.

# Context: Global General settings toggle for loading game media into host memory.
settings-preload-game = Pré-carregar o jogo na RAM

# Context: Help below the game preload toggle. The budget is shared across discs.
settings-preload-game-help = A partir da próxima inicialização, carrega o jogo inteiro na RAM para evitar pausas em redes ou discos rígidos lentos. O carregamento pode demorar mais. Os dados que excederem 2 GiB serão lidos durante a partida.

# Context: Game data notice when the preload budget runs out.
settings-preload-limit = Este jogo excede o limite de pré-carregamento de 2 GiB. Parte dos dados será lida durante a partida.

# Context: Game data notice after a preload read or allocation failure.
settings-preload-unavailable = O TopEmu não conseguiu ler o jogo inteiro ou reservar memória para ele. Parte dos dados será lida durante a partida.
