# SPDX-License-Identifier: MPL-2.0
### Brazilian Portuguese (pt-BR) translation of locales/en-US/intv.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: BIOS page and launch-failure text: name of the system ROM (called the Executive) of the first Intellivision. Room: ~40 characters.
settings-bios-slot-intv-exec = ROM Executive do Intellivision
# Context: BIOS page and launch-failure text: name of the system ROM of the Intellivision that Sears sold. Room: ~40 characters.
settings-bios-slot-intv-exec-sears = ROM Executive do modelo da Sears
# Context: BIOS page and launch-failure text: name of the system ROM of the Intellivision II. Room: ~40 characters.
settings-bios-slot-intv-exec-2 = ROM Executive do Intellivision II
# Context: BIOS page and launch-failure text: name of the ROM that holds the Intellivision's letters and shapes. Room: ~40 characters.
settings-bios-slot-intv-grom = ROM de gráficos do Intellivision
# Context: BIOS page and launch error, resident speech ROM of the optional Intellivoice. Room for about 40 characters.
settings-bios-slot-intv-speech = ROM de voz do Intellivoice
# Context: BIOS page, description of the speech image. Room for one line.
settings-bios-detail-intv-speech = A ROM de 2.048 bytes do processador de voz SP0256-012.
# Context: One firmware image in error-intv-firmware-missing and error-intv-firmware-unusable; $slot is the slot's name, $size is a plain number, $sha1 is 40 characters. Room: a line.
error-intv-firmware-image = { $slot }, { $size } bytes, SHA-1 { $sha1 }
# Context: Launch-failure reason: one or both of the ROM images of the chosen Intellivision model were not found; $images lists them, each as error-intv-firmware-image. Room: a paragraph.
error-intv-firmware-missing = Os jogos de Intellivision precisam das imagens de ROM do console. Imagens não encontradas: { $images }. Adicione-as em Configurações → BIOS.
# Context: Launch-failure reason: the file chosen for an Intellivision ROM slot cannot be used; $image is error-intv-firmware-image and $detail a technical sentence. Room: a paragraph.
error-intv-firmware-unusable = O arquivo escolhido para esta imagem de ROM do Intellivision não pode ser usado: { $image }. Escolha o correto em Configurações → BIOS. { $detail }
# Context: Launch-failure reason: the file is empty, too large or an odd number of bytes; $size is the size in bytes as plain digits. Room: a paragraph.
error-intv-cart-size = Este arquivo tem { $size } bytes, que não é o tamanho de um cartucho de Intellivision.
# Context: Launch-failure reason: a cartridge file in the Intellicart container (.rom, or .bin) ends too early or fails its checksum. Room: a paragraph.
error-intv-cart-damaged = Este arquivo de cartucho está danificado ou incompleto.
# Context: Launch-failure reason: the .cfg text file next to the cartridge file, which says where its parts go in memory, has a mistake or asks for something unsupported. Room: a paragraph.
error-intv-cart-description = O arquivo .cfg ao lado deste cartucho não pode ser usado. Corrija-o ou mova-o para outro lugar para iniciar o jogo sem ele.
# Context: Launch-failure reason: the memory layout of the cartridge asks for more than the file has or uses addresses of the console. Room: a paragraph.
error-intv-cart-map = O mapa de memória deste cartucho não combina com o arquivo ou com o console.
# Context: Launch-failure reason: the cartridge is made for JLP, a modern cartridge board with extra memory. JLP is its name. Room: a paragraph.
# Context: Intellivision setting: which console runs the game. The Executive ROM is the console's system ROM. Room: ~28 characters.
option-intv-model = Console
    .help = O console em que o jogo roda. Cada um precisa da sua própria ROM Executive. Muda na próxima vez que o jogo começar.
# Context: Intellivision console choice: the first model. Its name. Room: ~28 characters.
option-intv-model-intellivision = Intellivision
# Context: Intellivision console choice: the model that Sears sold. Its name. Room: ~28 characters.
option-intv-model-sears = Sears Super Video Arcade
# Context: Intellivision console choice: the smaller, later model. Its name. Room: ~28 characters.
option-intv-model-intellivision-2 = Intellivision II
# Context: Console setting for the optional speech module. Intellivoice is the product name.
option-intv-voice = Intellivoice
    .help = Conecte o módulo de voz. Adicione a ROM de voz em Configurações → BIOS.
# Context: Board status when the speech module is attached.
intv-voice-connected = Intellivoice conectado.
# Context: Board status when the cartridge supports speech but the module is unplugged.
intv-voice-disconnected = Este cartucho usa voz. Ative o Intellivoice nas configurações do console para ouvi-la.
# Context: Intellivision setting: which boot firmware starts the console, the original ROMs or the free replacement that comes with TopEmu. Hardcore, Ranked and Verify are mode names. Room: ~28 characters.
option-intv-firmware = Firmware de inicialização
    .help = Jogos homebrew que não usam as ROMs originais podem iniciar com o firmware de inicialização aberto do TopEmu. Por padrão, ele só entra quando elas faltam. Os jogos da época precisam delas. Com o firmware aberto, Hardcore, Ranked e Verify não ficam disponíveis. A mudança vale na próxima vez que o jogo iniciar.
# Context: Intellivision boot firmware choice, the default: the original ROMs, and the open firmware only if they are missing and the game can run without them. Room: ~28 characters.
option-intv-firmware-auto = ROMs originais, se houver
# Context: Intellivision boot firmware choice: use the open firmware even if the original ROMs are there. Room: ~28 characters.
option-intv-firmware-open = Sempre aberto
# Context: Board status when the console runs on the open boot firmware that comes with TopEmu. Room: a line or two.
intv-open-firmware = Rodando com o firmware de inicialização aberto do TopEmu no lugar das ROMs originais. Hardcore, Ranked e Verify não estão disponíveis.
# Context: Controls page: horizontal axis of the Intellivision hand controller's 16-direction disc. Room: ~28 characters.
control-intv-hand-disc-x = Disco, esquerda e direita
# Context: Controls page: vertical axis of the Intellivision hand controller's 16-direction disc. Room: ~28 characters.
control-intv-hand-disc-y = Disco, cima e baixo
# Context: Intellivision status chip. $keys names bound keys and $panel the keypad panel. Some games also start with the controller disc. Room: ~55 characters.
shell-chip-start-keys-intv-hand = Inicie com { $keys } ou com o disco · { $panel }
# Context: Controls page: the two upper side action buttons on the Intellivision hand controller (wired as one contact). Room: ~28 characters.
control-intv-hand-top = Botões superiores
# Context: Controls page: the lower left side action button on the Intellivision hand controller. Room: ~28 characters.
control-intv-hand-bottom-left = Botão inferior esquerdo
# Context: Controls page: the lower right side action button on the Intellivision hand controller. Room: ~28 characters.
control-intv-hand-bottom-right = Botão inferior direito

## The debugger.

# Context: Intellivision debugger, video chip pages, shown when there is no data yet. Room: a line.
debug-intv-none = O chip de vídeo não está disponível neste ponto.
# Context: Intellivision debugger, tab with the picture made of cards behind the objects; also the name of that picture in a list of what an object touched. Room: ~16 characters.
debug-intv-background = Fundo
# Context: Intellivision debugger, tab with every card. A card is a picture of 8 by 8 pixels, the console's word for a tile. Room: ~16 characters.
debug-intv-cards = Cards
# Context: Intellivision debugger, tab with the eight moving objects (sprites). Room: ~16 characters.
debug-intv-objects = Objetos
# Context: Intellivision debugger, tab that shows how far the video chip is in the present frame. Room: ~16 characters.
debug-intv-frame = Tempo do quadro
# Context: Intellivision debugger, video chip pages, value of a state. Room: ~8 characters.
debug-intv-yes = Sim
# Context: Intellivision debugger, video chip pages, value of a state. Room: ~8 characters.
debug-intv-no = Não
# Context: Intellivision debugger, background page: the mode in which the background colours come from a stack of four colours. Room: a line.
debug-intv-colour-stack = Modo de pilha de cores
# Context: Intellivision debugger, background page: the mode in which each card has its own foreground and background colour. Room: a line.
debug-intv-two-colours = Modo de frente e fundo
# Context: Intellivision debugger, background page, name before the four colours of the stack. Room: ~16 characters.
debug-intv-stack = Pilha de cores
# Context: Intellivision debugger, name before the border's colour; also the border in a list of what an object touched. Room: ~16 characters.
debug-intv-border = Borda
# Context: Intellivision debugger, background page: how many pixels the picture moves, and whether the border hides the first column and row of cards. $column and $row are Yes or No. Room: a line.
debug-intv-scroll = Deslocada à direita: { $right } · Deslocada para baixo: { $down } · Primeira coluna oculta: { $column } · Primeira linha oculta: { $row }
# Context: Intellivision debugger, background and card pages: hint under the picture. Room: a line.
debug-intv-point = Aponte para um card para ver os detalhes.
# Context: Intellivision debugger, background page, the place under the pointer: its column and row, the address of its word and the word, both hexadecimal. Room: a line.
debug-intv-cell = Coluna { $column }, linha { $row } · Endereço { $address } · Palavra { $word }
# Context: Intellivision debugger, background page, the card under the pointer with the numbers of its two colours. Room: a line.
debug-intv-cell-card = Card { $card } · Cor da frente { $foreground } · Cor do fundo { $background }
# Context: Intellivision debugger, background page, note on the card under the pointer: from here on the next colour of the stack is the background colour. Room: a line.
debug-intv-cell-advances = A pilha de cores passa para a próxima cor aqui.
# Context: Intellivision debugger, background page, a place with four coloured squares instead of a card; $colours are four colour numbers. Room: a line.
debug-intv-cell-squares = Quadrados com as cores { $colours } · Cor do fundo { $background }
# Context: Intellivision debugger, card page, heading over the cards of the graphics ROM. Room: ~24 characters.
debug-intv-graphics-rom = ROM gráfica
# Context: Intellivision debugger, card page, heading over the cards of the graphics RAM. Room: ~24 characters.
debug-intv-graphics-ram = RAM gráfica
# Context: Intellivision debugger, card page, the card under the pointer and its hexadecimal address. Room: a line.
debug-intv-card = Card { $card } · Endereço { $address }
# Context: Intellivision debugger, object page, one of the eight objects in a list of what an object touched. Room: ~12 characters.
debug-intv-object = Objeto { $number }
# Context: Intellivision debugger, object page, number of the object's card and of its colour. Room: ~24 characters.
debug-intv-object-card = Card { $card } · Cor { $colour }
# Context: Intellivision debugger, object page, what the object has touched since the program cleared the list. Room: a line.
debug-intv-touched = Tocou: { $objects }
# Context: Intellivision debugger, object page, note on an object that is switched off. Room: ~24 characters.
debug-intv-object-off = Desligado
# Context: Intellivision debugger, object page, note on an object that is on but not drawn. Room: ~24 characters.
debug-intv-object-hidden = Não desenhado
# Context: Intellivision debugger, object page, note on an object that takes no part in collisions. Room: ~24 characters.
debug-intv-object-passes = Sem colisões
# Context: Intellivision debugger, object page, note on an object that the background covers. Room: ~24 characters.
debug-intv-object-behind = Atrás do fundo
# Context: Intellivision debugger, object page, note on an object drawn with left and right swapped. Room: ~24 characters.
debug-intv-mirror-x = Espelhado na horizontal
# Context: Intellivision debugger, object page, note on an object drawn upside down. Room: ~24 characters.
debug-intv-mirror-y = Espelhado na vertical
# Context: Intellivision debugger, frame page: machine cycles and scan lines since the video chip asked for its interrupt. Room: a line.
debug-intv-position = Ciclo { $cycle } de { $cycles } · Linha { $line } após o pedido de interrupção
# Context: Intellivision debugger, frame page: what the processor can use now; $parts is a dash or a list of debug-intv-registers and debug-intv-graphics. Room: a line.
debug-intv-reach = O processador alcança: { $parts }
# Context: Intellivision debugger, frame page: the registers of the video chip, in a list and in the legend of the frame bar. Room: ~24 characters.
debug-intv-registers = Registradores
# Context: Intellivision debugger, frame page: the graphics ROM and RAM, in a list and in the legend of the frame bar. Room: ~24 characters.
debug-intv-graphics = Memória gráfica
# Context: Intellivision debugger, frame page, legend of the frame bar: the times when the video chip stops the processor to read a row of cards. Room: ~32 characters.
debug-intv-row-requests = Pedidos de barramento das linhas
# Context: Intellivision debugger, frame page: whether the program asked for a picture, whether the frame has one, and whether the interrupt request is on. Each value is Yes or No. Room: a line.
debug-intv-picture = Imagem pedida: { $requested } · Imagem exibida: { $picture } · Pedido de interrupção: { $interrupt }
# Context: Intellivision debugger, frame page: the video chip is not asking for the bus now. Room: a line.
debug-intv-bus-none = Nenhum pedido de barramento
# Context: Intellivision debugger, frame page: the video chip asks the processor for the bus; $cycles is what is left of the request and $granted is Yes or No. Room: a line.
debug-intv-bus = Pedido de barramento, ciclos restantes: { $cycles } · Atendido a tempo: { $granted }
# Context: Intellivision debugger, frame page: the row of cards drawn last, the row of the background table that is read next and the present entry of the colour stack, all counted from 0. Room: a line.
debug-intv-rows = Última linha desenhada: { $row } · Próxima linha da tabela: { $table } · Posição na pilha de cores: { $entry }
# Context: Intellivision debugger, frame page: how many rows of cards the picture moved down in this frame because the processor gave the bus too late. Room: a line.
debug-intv-late = Linhas que a imagem desceu porque o barramento chegou tarde: { $rows }
# Context: Intellivision debugger, frame page, heading over the background words of the row of cards drawn last. Room: ~32 characters.
debug-intv-words = Palavras da última linha
# Context: Intellivision debugger, tab with the AY-3-8914 sound chip. Room: ~16 characters.
debug-intv-sound = Som
# Context: Intellivision debugger, sound page, shown when there is no data yet. Room: a line.
debug-intv-sound-none = O chip de som não está disponível neste ponto.
# Context: Intellivision debugger, sound page, heading for the main console sound chip. Room: ~28 characters.
debug-intv-sound-main = AY-3-8914 do console
# Context: Intellivision debugger, sound page, input clock in Hz and combined channel sum. Room: a line.
debug-intv-sound-clock = Clock: { $clock } Hz · Soma da mixagem: { $mix }
# Context: Intellivision debugger, sound page, table column header for channels A, B, C. Room: ~12 characters.
debug-intv-sound-channel = Canal
# Context: Intellivision debugger, sound page, table column header for raw and effective tone period. Room: ~16 characters.
debug-intv-sound-period = Período
# Context: Intellivision debugger, sound page, table column header for frequency and note name. Room: ~16 characters.
debug-intv-sound-pitch = Tom
# Context: Intellivision debugger, sound page, table column header for tone and noise mixer gates. Room: ~16 characters.
debug-intv-sound-gates = Portas
# Context: Intellivision debugger, sound page, table column header for volume or envelope mode. Room: ~16 characters.
debug-intv-sound-level = Nível
# Context: Intellivision debugger, sound page, table column header for current DAC output. Room: ~12 characters.
debug-intv-sound-output = Saída
# Context: Intellivision debugger, sound page, tone mixer gate enabled with square wave high. Room: ~12 characters.
debug-intv-sound-tone-high = Tom (alto)
# Context: Intellivision debugger, sound page, tone mixer gate enabled with square wave low. Room: ~12 characters.
debug-intv-sound-tone-low = Tom (baixo)
# Context: Intellivision debugger, sound page, noise mixer gate enabled. Room: ~12 characters.
debug-intv-sound-noise-gate = Ruído
# Context: Intellivision debugger, sound page, channel using a fixed volume level (0 to 15) and its raw hex register. Room: ~20 characters.
debug-intv-sound-level-fixed = Fixo { $level } ({ $raw })
# Context: Intellivision debugger, sound page, channel driven by the envelope at full scale and its raw hex register. Room: ~20 characters.
debug-intv-sound-level-env = Env ({ $raw })
# Context: Intellivision debugger, sound page, channel driven by an attenuated envelope (divided by 2 or 4) and its raw hex register. Room: ~20 characters.
debug-intv-sound-level-env-shift = Env ÷{ $divisor } ({ $raw })
# Context: Intellivision debugger, sound page, section heading for the noise generator. Room: ~20 characters.
debug-intv-sound-noise = Gerador de ruído
# Context: Intellivision debugger, sound page, noise generator raw period, effective period and LFSR hex value. Room: a line.
debug-intv-sound-noise-state = Período: { $raw } (efetivo { $period }) · LFSR: { $lfsr }
# Context: Intellivision debugger, sound page, section heading for the envelope generator. Room: ~20 characters.
debug-intv-sound-envelope = Gerador de envelope
# Context: Intellivision debugger, sound page, envelope period, shape flags, current level and state. Room: a line.
debug-intv-sound-envelope-state = Período: { $period } · Forma: { $shape } · Nível: { $level } · { $state }
# Context: Intellivision debugger, sound page, envelope generator is ascending. Room: ~12 characters.
debug-intv-sound-env-rising = Subindo
# Context: Intellivision debugger, sound page, envelope generator is descending. Room: ~12 characters.
debug-intv-sound-env-falling = Descendo
# Context: Intellivision debugger, sound page, envelope generator is held. Room: ~12 characters.
debug-intv-sound-env-held = Mantido
# Context: Intellivision debugger, sound page, section heading for the two controller I/O ports. Room: ~20 characters.
debug-intv-sound-ports = Portas de E/S
# Context: Intellivision debugger, sound page, I/O port configured as input. Room: ~10 characters.
debug-intv-sound-port-in = Entrada
# Context: Intellivision debugger, sound page, I/O port configured as output. Room: ~10 characters.
debug-intv-sound-port-out = Saída
# Context: Intellivision debugger, sound page, one I/O port line with port letter, bus address, direction and hex byte. Room: a line.
debug-intv-sound-port-row = Porta { $port } ({ $address }): { $direction } · { $value }
# Context: Intellivision debugger, sound page, section heading for raw registers in machine bus address order. Room: ~32 characters.
debug-intv-sound-registers = Registradores (ordem de barramento)
