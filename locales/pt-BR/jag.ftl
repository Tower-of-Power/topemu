# SPDX-License-Identifier: MPL-2.0

# Context: Launch-failure reason: a .jag, .abs or .cof file whose contents are not a Jaguar program. ABS, COFF and JagServer are file formats. Room: a paragraph.
error-not-jaguar = Este arquivo não é do Jaguar. O { -product-name } esperava uma imagem de cartucho (.j64, .jag ou .rom) ou um executável ABS, COFF ou JagServer. Se você sabe que é um cartucho de Jaguar, escolha o sistema do cartucho e abra-o de novo.
# Context: Game details and settings, cartridge line, for an image without its first 8 KiB; $size is in megabytes. Room: ~40 characters.
jaguar-headerless-size = Cartucho de { $size } MB sem cabeçalho
# Context: Library table, list, grid and details badge: a cartridge image without its first 8 KiB, beside a whole image with the same title. Room: ~16 characters.
library-badge-no-boot-header = Sem cabeçalho
# Context: Library row, a sentence for screen readers only.
library-row-no-boot-header = Sem cabeçalho de boot.
# Context: Game details and settings, cartridge line, for a program file; $format is ABS, COFF or JagServer. Room: ~32 characters.
jaguar-executable = Executável { $format }
# Context: Notice when a game starts, shown for a few seconds. Room: ~100 characters.
shell-notice-jag-open-boot = Este arquivo de cartucho não tem cabeçalho de boot, então a boot ROM do TopEmu o iniciou.
# Context: Notice when a game starts, shown for a few seconds. Room: ~100 characters.
shell-notice-jag-no-boot-rom = Nenhuma boot ROM do Jaguar foi encontrada, então a do TopEmu iniciou este cartucho.
# Context: Launch-failure reason: a program file (ABS, COFF or JagServer) without a development boot ROM. $newer and $older each name a boot ROM and the start of its SHA-1, $folder is a path. Room: a paragraph.
jaguar-need-development-boot = Este arquivo é um programa de Jaguar, não um cartucho. Ele só inicia com a boot ROM de um console de desenvolvimento, e nenhuma foi encontrada. Coloque { $newer } ou { $older } na pasta de BIOS: { $folder }. A boot ROM de um console normal não consegue iniciá-lo.
# Context: Launch-failure reason: the game's Boot ROM setting holds a name that this build does not have. $value is that name, not translated. Room: a paragraph.
jaguar-unknown-boot-rom = Esta versão do { -product-name } não reconhece o valor “{ $value }” da opção ROM de boot. Escolha outra ROM de boot nas configurações deste jogo.

# Context: Jaguar General tab (advanced), the execution profile. Room: ~24 characters.
option-jag-execution-profile = Perfil de execução
    .help = O perfil Mais rápido usa menos tempo de processamento. Preciso segue a temporização do hardware passo a passo, é bem mais lento e é necessário para o depurador de temporização e as validações de integridade. A escolha vale ao abrir o jogo.
# Context: Execution profile choice, also shown in the board's status detail.
option-jag-execution-profile-exact = Preciso
# Context: The native play schedule uses approximate timing. Use the Fastest label. Room: ~32 characters.
option-jag-execution-profile-play = Mais rápido

# Context: An integrity claim was attempted while running the Fastest profile.
jaguar-claim-play = As validações de integridade exigem o perfil Preciso do Jaguar.
# Context: A savestate needs a different execution profile. The slot is a number.
jaguar-state-requires-exact = O slot { $slot } exige o perfil Preciso do Jaguar. Selecione Preciso e abra o jogo novamente.
# Context: A savestate needs the Fastest schedule. The slot is a number.
jaguar-state-requires-play = O slot { $slot } exige o perfil Mais rápido do Jaguar. Abra o jogo novamente com esse perfil em uma versão compatível.

# Context: A timing debugger command requires the reference model.
jaguar-debugger-requires-exact = Selecione Preciso e abra o jogo novamente para usar o depurador de temporização do Jaguar.

# Context: A savestate requires the older build that created it. The slot is a number.
jaguar-state-requires-older-play = O slot { $slot } exige a versão anterior do Jaguar que o criou.

## CD BIOS call trace

# Context: CD BIOS debugger heading for the current hardware used by the CD player and Virtual Light Machine.
debug-jag-player-live = Reprodutor de CD e VLM · hardware ao vivo
# Context: CD BIOS debugger heading for a snapshot taken when the named function began. $call is its name.
debug-jag-player-entry = Hardware na entrada de { $call }
# Context: The CD mechanism reset line is asserted while the console continues to run.
debug-jag-player-reset = Unidade em reset
# Context: The CD drive is starting the disc motor.
debug-jag-player-spin-up = Acelerando
# Context: The CD drive is moving to a requested position.
debug-jag-player-seeking = Buscando posição
# Context: CD drive volume. $volume is the raw level, from 0 to 255.
debug-jag-player-volume = Volume { $volume }/255
# Context: Position from CD subchannel Q. $track and $index are numbers, $kind is audio or data, $relative and $absolute are times in minutes, seconds and frames.
debug-jag-player-position = Q · Faixa { $track } ({ $kind }) · Índice { $index } · Tempo da faixa { $relative } · Tempo do disco { $absolute }
# Context: No trustworthy position frame in the staged Q subchannel during playback or pause.
debug-jag-player-no-position = Sem posição Q válida

# Context: Title and menu item of the debugger panel that lists CD BIOS calls.
debug-jag-bios = Chamadas do BIOS do CD
# Context: CD BIOS calls panel, explanation above the list. $3000 is a memory address.
debug-jag-bios-note = Chamadas que entram na tabela de saltos em $3000. Os nomes seguem a documentação de desenvolvimento; um programa que coloca código próprio ali também aparece.
# Context: CD BIOS calls panel when nothing was recorded.
debug-jag-bios-empty = Nenhuma chamada registrada ainda. Execute o jogo com esta página aberta.
# Context: CD BIOS calls panel: names of the six list columns, in order. Ticks are time units.
debug-jag-bios-columns = Tick inicial · Retorna para · Chamada · Argumentos · Resultado · Duração em ticks
# Context: CD BIOS calls panel, duration column: the call has not returned.
debug-jag-bios-running = em execução
# Context: CD BIOS calls panel, duration column: a console reset ended the call.
debug-jag-bios-reset = reset
# Context: CD BIOS calls panel, duration column: the program left the call without returning from it.
debug-jag-bios-abandoned = não retornou
# Context: CD BIOS calls panel: heading above the drive commands and sectors seen during the selected call. $call is a function name.
debug-jag-bios-traffic = Tráfego do drive durante { $call }
# Context: CD BIOS calls panel, selected call: the raw version value found in memory at $3004. $word is a hexadecimal number.
debug-jag-bios-version = Palavra de versão em $3004: { $word }
# Context: CD BIOS calls panel, selected call: the drive did nothing in that time.
debug-jag-bios-no-traffic = Nenhum comando, resposta ou setor do drive foi registrado.
# Context: CD BIOS call argument: the drive speed.
debug-jag-bios-single = velocidade simples
# Context: CD BIOS call argument: the drive speed.
debug-jag-bios-double = velocidade dupla
# Context: CD BIOS call argument: the drive reads audio, not data.
debug-jag-bios-audio = áudio
# Context: CD BIOS call argument: the drive reads data, not audio.
debug-jag-bios-data = dados
# Context: CD BIOS call argument: CD data is sent to Jerry, a chip.
debug-jag-bios-jerry-on = para o Jerry
# Context: CD BIOS call argument: CD data is not sent to Jerry, a chip.
debug-jag-bios-jerry-off = sem envio ao Jerry
# Context: CD BIOS call argument: the call returns before the drive finishes.
debug-jag-bios-at-once = retorna logo
# Context: CD BIOS call argument: the call waits for the drive.
debug-jag-bios-wait = espera
# Context: CD BIOS call argument: move to the position without storing data.
debug-jag-bios-seek = só busca

# Context: Jaguar General tab, the circuit board the cartridge image is put on. Room: ~24 characters.
option-jag-cartridge-board = Placa do cartucho
    .help = O Skunkboard precisa do firmware em Configurações → BIOS. Na tela verde, aperte Cima, ou A e Cima se o jogo passar de 4 MB. O GameDrive aceita imagens de até 16 MB. As duas placas podem exibir texto no console do depurador. As opções com arquivos ou cartão carregam um .jag.zip opcional com o nome do arquivo salvo do jogo na pasta de jogos salvos. Use o console para exportar alterações ou enviar texto ao Skunkboard. Indisponível no modo Hardcore.
# Context: Cartridge board choice: the board games were sold on.
option-jag-cartridge-board-standard = Padrão
# Context: Cartridge board choice: Skunkboard is a product name.
option-jag-cartridge-board-skunkboard = Skunkboard
# Context: Cartridge board choice: the Skunkboard, connected to a computer that shows the program's text. Room: ~32 characters.
option-jag-cartridge-board-skunkboard-console = Skunkboard com console de texto
# Context: Cartridge board choice: GameDrive is a product name.
option-jag-cartridge-board-gamedrive = GameDrive
# Context: Cartridge board choice with file and keyboard services enabled.
option-jag-cartridge-board-skunkboard-files = Skunkboard com arquivos e entrada
# Context: Cartridge board choice with a virtual memory card inserted.
option-jag-cartridge-board-gamedrive-card = GameDrive com cartão de memória
# Context: Text console button that saves a snapshot of all virtual files.
debug-jag-export = Exportar arquivos em ZIP…
# Context: Skunkboard text field label with maximum line length.
debug-jag-input = Entrada (255 bytes)
# Context: Button to queue one line for the next Skunkboard input request.
debug-jag-send = Enviar linha
# Context: Launch error for an invalid development cartridge ZIP at $path.
jaguar-host-invalid = Não foi possível carregar { $path }. Use um ZIP com até 32 arquivos e 512 KiB de dados. Os nomes devem ser caminhos relativos de até 64 bytes.
# Context: Debugger button and window title: text a program sends through its development cartridge. Room: ~24 characters.
debug-jag-console = Console de texto
# Context: Debugger text console, checkbox that turns the console on.
debug-jag-console-capture = Capturar o texto do programa
# Context: Debugger text console with no text yet.
debug-jag-console-waiting = Aguardando texto do programa.
# Context: Launch-failure reason: a development board is chosen and Hardcore is on. $board is Skunkboard or GameDrive. Room: a paragraph.
jaguar-board-hardcore = Um cartucho { $board } não pode rodar no modo Hardcore do RetroAchievements. Desligue o Hardcore ou escolha a placa de cartucho Padrão.
# Context: BIOS settings row and launch-failure text: the Skunkboard development cartridge's own program. Room: ~32 characters.
settings-bios-slot-jag-skunkboard = Firmware do Skunkboard
# Context: BIOS settings row, description of the Skunkboard firmware. Room: one line.
jaguar-bios-skunkboard-detail = Programa na flash do Skunkboard. Opcional, usado pelos jogos configurados para essa placa.
# Context: Launch-failure reason: the Skunkboard is chosen without its firmware. $folder is a path. Room: a paragraph.
jaguar-need-skunkboard = Este jogo está configurado para o Skunkboard, e nenhum firmware do Skunkboard foi encontrado. Escolha-o em Configurações → BIOS ou coloque-o na pasta de BIOS: { $folder }. Você também pode escolher a placa de cartucho Padrão.
