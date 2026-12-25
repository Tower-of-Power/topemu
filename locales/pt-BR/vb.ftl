# SPDX-License-Identifier: MPL-2.0
### Brazilian Portuguese (pt-BR) translation of locales/en-US/vb.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: Launch-failure reason: no Virtual Boy cartridge has this size; $size is the size in bytes as plain digits. Room: a paragraph.
error-vb-cart-size = Este arquivo tem { $size } bytes, que não é o tamanho de um cartucho de Virtual Boy.
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the left pad, pressed up. Room: ~28 characters.
control-vb-pad-left-up = Direcional esquerdo: cima
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the left pad, pressed down. Room: ~28 characters.
control-vb-pad-left-down = Direcional esquerdo: baixo
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the left pad, pressed left. Room: ~28 characters.
control-vb-pad-left-left = Direcional esquerdo: esquerda
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the left pad, pressed right. Room: ~28 characters.
control-vb-pad-left-right = Direcional esquerdo: direita
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the right pad, pressed up. Room: ~28 characters.
control-vb-pad-right-up = Direcional direito: cima
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the right pad, pressed down. Room: ~28 characters.
control-vb-pad-right-down = Direcional direito: baixo
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the right pad, pressed left. Room: ~28 characters.
control-vb-pad-right-left = Direcional direito: esquerda
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the right pad, pressed right. Room: ~28 characters.
control-vb-pad-right-right = Direcional direito: direita
# Context: Virtual Boy setting: how the two pictures of the console, one for each eye, are shown. Room: ~28 characters.
option-vb-3d = Imagem 3-D
    .help = Como a imagem de cada olho é mostrada. Nos óculos, a lente vermelha ou verde fica no olho esquerdo.
# Context: Virtual Boy 3-D picture choice: only the picture for the left eye. Room: ~28 characters.
option-vb-3d-left = Só o olho esquerdo
# Context: Virtual Boy 3-D picture choice: only the picture for the right eye. Room: ~28 characters.
option-vb-3d-right = Só o olho direito
# Context: Virtual Boy 3-D picture choice: both pictures next to each other. Room: ~28 characters.
option-vb-3d-side-by-side = Lado a lado
# Context: Virtual Boy 3-D picture choice: for glasses with a red and a blue lens. Room: ~28 characters.
option-vb-3d-anaglyph-red-blue = Óculos vermelho/azul
# Context: Virtual Boy 3-D picture choice: for glasses with a red and a cyan lens. Room: ~28 characters.
option-vb-3d-anaglyph-red-cyan = Óculos vermelho/ciano
# Context: Virtual Boy 3-D picture choice: for glasses with a green and a magenta lens. Room: ~28 characters.
option-vb-3d-anaglyph-green-magenta = Óculos verde/magenta
# Context: Virtual Boy setting, on or off: exchange the pictures of the two eyes. Room: ~28 characters.
option-vb-swap-eyes = Trocar olhos
    .help = Mostra a imagem do olho esquerdo ao direito e vice-versa.
# Context: Virtual Boy setting: the colors the picture is shown in. Room: ~28 characters.
option-vb-tint = Cor da imagem
    .help = As cores da imagem. As imagens para óculos coloridos não usam o vermelho e o branco.
# Context: Virtual Boy picture color: red, as on the console. Room: ~28 characters.
option-vb-tint-red = Vermelho
# Context: Virtual Boy picture color: white and grays. Room: ~28 characters.
option-vb-tint-white = Branco
# Context: Virtual Boy picture color: three colors on dark blue, one for each brightness level. Room: ~28 characters.
option-vb-tint-blue-pink-yellow = Azul, rosa e amarelo
# Context: Virtual Boy picture color: three colors on dark green, one for each brightness level. Room: ~28 characters.
option-vb-tint-green-orange-cream = Verde, laranja e creme
# Context: Virtual Boy picture color: three colors on dark purple, one for each brightness level. Room: ~28 characters.
option-vb-tint-purple-teal-gold = Roxo, turquesa e dourado
# Context: Virtual Boy picture color: from dark to light blue, by brightness. Room: ~28 characters.
option-vb-tint-shades-blue = Tons de azul
# Context: Virtual Boy picture color: from dark to light green, by brightness. Room: ~28 characters.
option-vb-tint-shades-green = Tons de verde
# Context: Virtual Boy picture color: from dark to light amber, by brightness. Room: ~28 characters.
option-vb-tint-shades-amber = Tons de âmbar
# Context: Virtual Boy setting, on or off: the emulator colors the parts of the picture; the console itself shows one color. Room: ~28 characters.
option-vb-auto-colour = Cores automáticas
    .help = Colore a imagem por partes: os fundos pela distância e os personagens pela paleta que o jogo dá a eles. O console em si só mostra uma cor.
# Context: Virtual Boy setting, on or off: use the player's color pack file, made for the VBoyColor project, for the running game. Room: ~28 characters.
option-vb-packs = Pacote de cores
    .help = Colore o jogo com o seu pacote do VBoyColor (.vbcp). Coloque o arquivo na pasta de pacotes ou ao lado do jogo, com o mesmo nome. As partes sem cor no pacote mantêm a paleta escolhida ou recebem cores automáticas.
# Context: Notice when a Virtual Boy game starts: its color pack is not used because the file is not a pack of a known version; $file is the file name. The game runs without it. Room: a line.
notice-vb-pack-unknown = Pacote de cores { $file } não usado: esta versão não consegue ler esse arquivo.
# Context: Notice when a Virtual Boy game starts: its color pack is not used because the file is too large; $file is the file name. The game runs without it. Room: a line.
notice-vb-pack-too-large = Pacote de cores { $file } não usado: o arquivo é grande demais.
# Context: Notice when a Virtual Boy game starts: its color pack is not used because the file is damaged; $file is the file name. The game runs without it. Room: a line.
notice-vb-pack-damaged = Pacote de cores { $file } não usado: o arquivo está danificado.
# Context: Notice when a Virtual Boy game starts: its color pack is not used because it was made for another game; $file is the file name. The game runs without it. Room: a line.
notice-vb-pack-other-game = Pacote de cores { $file } não usado: ele é de outro jogo.
# Context: Notice when a Virtual Boy game starts: its color pack is not used because the file cannot be read, and $reason says why; $file is the file name. The game runs without it. Room: a line.
notice-vb-pack-unreadable = Pacote de cores { $file } não usado: { $reason }

## The debugger.

# Context: Virtual Boy debugger, tab for the video chip. Room: ~16 characters.
debug-vb-video = Chip de vídeo
# Context: Virtual Boy debugger, video chip page, shown when there is no data yet. Room: a line.
debug-vb-video-none = O chip de vídeo não está disponível neste ponto.
# Context: Virtual Boy debugger, video chip page, choice of the picture on the page: the one for the left eye. Room: ~16 characters.
debug-vb-eye-left = Olho esquerdo
# Context: Virtual Boy debugger, video chip page, choice of the picture on the page: the one for the right eye. Room: ~16 characters.
debug-vb-eye-right = Olho direito
# Context: Virtual Boy debugger, video chip page, choice between the two pictures the chip keeps for an eye: the one on the display now. Room: ~20 characters.
debug-vb-buffer-shown = Em exibição
# Context: Virtual Boy debugger, video chip page, choice between the two pictures the chip keeps for an eye: the one it draws now, to show it next. Room: ~20 characters.
debug-vb-buffer-drawn = Próxima imagem
# Context: Virtual Boy debugger, video chip page, spoken name of the picture for one eye. Room: a line.
debug-vb-picture = Imagem para um olho
# Context: Virtual Boy debugger, video chip page, heading over the color tables. Room: ~24 characters.
debug-vb-palettes = Paletas
# Context: Virtual Boy debugger, video chip page, heading over the list of the chip's registers. Room: ~24 characters.
debug-vb-registers = Registradores
# Context: Virtual Boy debugger, video chip page, heading over the table of worlds, the console's name for the 32 layers of the picture. Room: ~24 characters.
debug-vb-worlds = Mundos (camadas)
# Context: Virtual Boy debugger, video chip page, heading over the list of objects, which are small movable pictures. The list has only those switched on; $count is how many. The chip has 1,024. Room: a line.
debug-vb-objects = Objetos ligados: { $count } de 1024
# Context: Virtual Boy debugger, video chip page, one of the four groups of objects, $number is 0 to 3. The chip draws the objects of the group from number $first down to number $last. Room: a line.
debug-vb-group = Grupo { $number }: objetos { $first } a { $last }
# Context: Virtual Boy debugger, video chip page, kind of a layer: a plain background. Room: ~16 characters.
debug-vb-mode-normal = Normal
# Context: Virtual Boy debugger, video chip page, kind of a layer: a background whose lines are each moved sideways. Room: ~16 characters.
debug-vb-mode-h-bias = Linhas movidas
# Context: Virtual Boy debugger, video chip page, kind of a layer: a background that is turned, scaled or tilted. Room: ~16 characters.
debug-vb-mode-affine = Afim
# Context: Virtual Boy debugger, video chip page, kind of a layer: group $number of the objects, 0 to 3. Room: ~16 characters.
debug-vb-mode-group = Objetos { $number }
# Context: Virtual Boy debugger, tab for the sound chip (VSU). Room: ~16 characters.
debug-vb-sound = Chip de som
# Context: Virtual Boy debugger, sound chip page, shown when there is no data yet. Room: a line.
debug-vb-sound-none = O chip de som não está disponível neste ponto.
# Context: Virtual Boy debugger, sound chip page, heading over the six channels table. Room: ~24 characters.
debug-vb-sound-channels = Canais
# Context: Virtual Boy debugger, sound chip page, heading over channel 5 sweep and modulation. Room: ~28 characters.
debug-vb-sound-sweep = Varredura e modulação (S5)
# Context: Virtual Boy debugger, sound chip page, heading over channel 6 noise generator. Room: ~24 characters.
debug-vb-sound-noise = Ruído (S6)
# Context: Virtual Boy debugger, sound chip page, heading over the five wave tables. Room: ~24 characters.
debug-vb-sound-waves = Tabelas de onda
# Context: Virtual Boy debugger, sound chip page, heading over the modulation table. Room: ~24 characters.
debug-vb-sound-modulation = Tabela de modulação
# Context: Virtual Boy debugger, tab for the board hardware (timer, controller port, link port). Room: ~16 characters.
debug-vb-hardware = Hardware
# Context: Virtual Boy debugger, hardware page, shown when there is no data yet. Room: a line.
debug-vb-hardware-none = O hardware da placa não está disponível neste ponto.
# Context: Virtual Boy debugger, hardware page, heading over interrupt request lines. Room: ~24 characters.
debug-vb-hw-interrupts = Interrupções
# Context: Virtual Boy debugger, hardware page, heading over the hardware timer. Room: ~24 characters.
debug-vb-hw-timer = Temporizador
# Context: Virtual Boy debugger, hardware page, heading over the game pad port. Room: ~24 characters.
debug-vb-hw-pad = Controle
# Context: Virtual Boy debugger, hardware page, checkbox toggling the controller low-battery flag. Room: ~32 characters.
debug-vb-low-battery = Sinal de bateria fraca
# Context: Virtual Boy debugger, hardware page, heading over the link port. Room: ~24 characters.
debug-vb-hw-link = Porta de conexão
# Context: Virtual Boy debugger, hardware page, heading over cartridge wait control. Room: ~24 characters.
debug-vb-hw-wait = Controle de espera
