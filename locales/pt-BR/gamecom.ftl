# SPDX-License-Identifier: MPL-2.0
### Brazilian Portuguese (pt-BR) translation of locales/en-US/gamecom.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: BIOS page and launch-failure text: name of the ROM inside the Game.com's processor. Room: ~40 characters.
settings-bios-slot-gamecom-internal = ROM interna do Game.com
# Context: BIOS page and launch-failure text: name of the Game.com's second ROM, the one with its built-in programs. Room: ~40 characters.
settings-bios-slot-gamecom-system = ROM de sistema do Game.com
# Context: One firmware image in error-gamecom-firmware-missing and error-gamecom-firmware-unusable; $slot is the slot's name, $size is a plain number, $sha1 is 40 characters. Room: a line.
error-gamecom-firmware-image = { $slot }, { $size } bytes, SHA-1 { $sha1 }
# Context: Launch-failure reason: one or both of the Game.com's own ROM images were not found; $images lists them, each as error-gamecom-firmware-image. Room: a paragraph.
error-gamecom-firmware-missing = Os jogos de Game.com precisam das imagens de ROM do console. Imagens não encontradas: { $images }. Adicione-as em Configurações → BIOS.
# Context: Launch-failure reason: the file chosen for a Game.com ROM slot cannot be used; $image is error-gamecom-firmware-image and $detail a technical sentence. Room: a paragraph.
error-gamecom-firmware-unusable = O arquivo escolhido para esta imagem de ROM do Game.com não pode ser usado: { $image }. Escolha o correto em Configurações → BIOS. { $detail }
# Context: Launch-failure reason: a Game.com cartridge file has no contents. Room: a paragraph.
error-gamecom-cart-empty = Este arquivo de cartucho está vazio.
# Context: Launch-failure reason: the file is not the size of any Game.com cartridge; $size is the size in bytes as plain digits. Room: a paragraph.
error-gamecom-cart-size = Este arquivo tem { $size } bytes, que não é o tamanho de um cartucho de Game.com.
# Context: Game.com setting: which of the two consoles runs the game. Room: ~28 characters.
option-gamecom-model = Console
    .help = O console em que o jogo roda. Muda na próxima vez que o jogo começar.
# Context: Game.com console choice: the first console. Its name. Room: ~28 characters.
option-gamecom-model-original = Game.com
# Context: Game.com console choice: the smaller second console. Its name. Room: ~28 characters.
option-gamecom-model-pocket-pro = Game.com Pocket Pro
# Context: Game.com setting: the colors of the screen's five shades. Room: ~28 characters.
option-gamecom-palette = Cores da tela
    .help = As cores dos cinco tons da tela.
# Context: Game.com screen colors: the tint of the real LCD. Room: ~28 characters.
option-gamecom-palette-lcd = Como a tela real
# Context: Game.com screen colors: plain grays without a tint. Room: ~28 characters.
option-gamecom-palette-grey = Cinza
# Context: Name of a control of the Game.com: the direction pad, up. Room: ~28 characters.
control-gamecom-up = Cima
# Context: Name of a control of the Game.com: the direction pad, down. Room: ~28 characters.
control-gamecom-down = Baixo
# Context: Name of a control of the Game.com: the direction pad, left. Room: ~28 characters.
control-gamecom-left = Esquerda
# Context: Name of a control of the Game.com: the direction pad, right. Room: ~28 characters.
control-gamecom-right = Direita
# Context: Name of a control of the Game.com: the A button; keep the letter. Room: ~28 characters.
control-gamecom-a = A
# Context: Name of a control of the Game.com: the B button; keep the letter. Room: ~28 characters.
control-gamecom-b = B
# Context: Name of a control of the Game.com: the C button; keep the letter. Room: ~28 characters.
control-gamecom-c = C
# Context: Name of a control of the Game.com: the D button; keep the letter. Room: ~28 characters.
control-gamecom-d = D
# Context: Name of a control of the Game.com: the key printed Menu. Room: ~28 characters.
control-gamecom-menu = Menu
# Context: Name of a control of the Game.com: the key printed Pause. Room: ~28 characters.
control-gamecom-pause = Pausa
# Context: Name of a control of the Game.com: the key printed Sound, which sets the volume. Room: ~28 characters.
control-gamecom-sound = Som
# Context: Name of a control of the Game.com: the key printed Power. Room: ~28 characters.
control-gamecom-power = Liga/desliga

## Second cartridge slot.

# Context: Name of the Game.com's second cartridge slot, on the game's page (group library-attached) and inside launch-failure text. Room: ~24 characters.
library-slot-gamecom-second = Segundo slot de cartucho
# Context: Launch-failure reason: the game was set up with a second cartridge, but the Pocket Pro has only one slot; $slot is library-slot-gamecom-second. Room: a paragraph.
error-gamecom-no-slot = O Game.com Pocket Pro tem um só slot de cartucho. Tire o cartucho de “{ $slot }” na página do jogo ou escolha o Game.com como console.
# Context: Saves tab of a Game.com game: name of the memory inside the console, with scores, the phone book and the calendar. Room: ~28 characters.
console-memory-gamecom-extended-ram = Memória do console
