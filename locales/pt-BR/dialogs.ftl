# SPDX-License-Identifier: MPL-2.0
### Brazilian Portuguese (pt-BR) translation of locales/en-US/dialogs.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: Title of the About dialog. Room: one line.
dialog-about-title = Sobre o { -product-name }
# Context: Default button that dismisses a message dialog. Room: ~10 characters.
dialog-ok = OK
# Context: Button that dismisses a dialog without acting. Room: ~10 characters.
dialog-cancel = Cancelar

## Launch-failure dialog for a file that is gone. Added in UX-A5.

# Context: Launch-failure dialog, primary button when the game's file is missing: opens a file picker to find where it is now. Room: ~20 characters.
dialog-locate-file = Localizar arquivo…
# Context: Launch-failure dialog, secondary button when the game's file is missing: drops the entry from the library or Recently played. Room: ~24 characters.
dialog-remove-from-library = Remover da biblioteca
# Context: Default button that closes a notice or error dialog. Room: ~10 characters.
dialog-done = Concluído
# Context: Error dialogs, quiet line under the reason; $detail is the error as the program reports it, never translated. Room: a paragraph.
dialog-technical-detail = Detalhe técnico: { $detail }

## Shell dialogs. Migrated in UX-B1.

# Context: About dialog line under the version: what the product name means. "Tower of Power" is the nickname, kept in English inside the quotes. Room: a paragraph.
dialog-about-name = { -product-name } significa Tower of Power Emulator, em referência ao apelido “Tower of Power” dado ao Mega Drive, Mega CD e 32X empilhados.
# Context: Title of the dialog shown while a companion disc is prepared before a game starts. Room: one line.
dialog-preparing-companion-disc = Preparando o disco complementar
# Context: Title of the dialog shown while an MD+ music pack is prepared. MD+ is a product name. Room: one line.
dialog-preparing-mdplus = Preparando a música MD+
# Context: Button of the preparing dialogs: stops the launch and keeps the current game. Room: ~16 characters.
dialog-cancel-launch = Cancelar início
# Context: Title of the dialog that links two Game Gears. Room: one line.
dialog-link-game-gears-title = Conectar dois Game Gears
# Context: Line of the link dialog; $title is the first Game Gear's game. Room: one line.
dialog-link-game-gears-first = Game Gear A · { $title }
# Context: Line of the link dialog under the first game. Room: one line.
dialog-link-game-gears-choose = Escolha um cartucho para o Game Gear B.
# Context: Link dialog button: the second Game Gear plays the same cartridge. Room: ~24 characters.
dialog-link-game-gears-same = Usar o mesmo cartucho
# Context: Link dialog button: opens a file picker for the second cartridge. Room: ~24 characters.
dialog-link-game-gears-other = Escolher cartucho…
# Context: Title of the MD+ consent dialog; $game is the game's title. MD+ is a product name. Room: one line.
dialog-mdplus-title = Jogar { $game } com música MD+?
# Context: Body of the MD+ consent dialog; $cue is the music pack's file name. MegaSD is a product name; Game settings → Cartridge names the settings page. Room: a paragraph.
dialog-mdplus-body = { $cue } está ao lado do jogo. As faixas tocam por um cartucho MegaSD emulado. Você pode mudar isso depois em Configurações do jogo → Cartucho.
# Context: MD+ consent dialog, primary button. Room: ~24 characters.
dialog-mdplus-yes = Jogar com música MD+
# Context: MD+ consent dialog, secondary button: plays the game without the pack. Room: ~16 characters.
dialog-mdplus-no = Jogar sem
# Context: MD+ consent dialog button: opens a picker for another pack. Room: ~24 characters.
dialog-mdplus-choose = Escolher outro pacote…
# Context: Title of the dialog asking which console a disc belongs to; $title is the disc's title. Room: one line.
dialog-choose-system-title = Escolha um sistema para { $title }

# Context: Title of the dialog asking which bank layout an unlisted raw Atari Lynx .lyx file uses; $title is the game's title. Room: one line.
dialog-lynx-geometry-title = Escolher geometria de cartucho para { $title }
# Context: Body of the Atari Lynx raw geometry dialog; $bytes is the file size in bytes as plain digits. Room: two lines.
dialog-lynx-geometry-body = Esta imagem .lyx bruta de { $bytes } bytes corresponde a mais de um layout de cartucho. Escolha o layout para iniciá-la.

## Hosted libretro core picker dialog (E3.8-2).

# Context: Title of the modal dialog asking which libretro core to launch a ROM with; $title is the ROM title. Room: one line.
dialog-libretro-picker-title = Escolher núcleo libretro para { $title }
# Context: Subtitle under the picker title when the file has an extension; $extension is without leading dot (e.g. "nes"). Room: one line.
dialog-libretro-picker-subtitle = Selecione um núcleo libretro para abrir este arquivo .{ $extension }.
# Context: Subtitle under the picker title when the file has no extension. Room: one line.
dialog-libretro-picker-subtitle-generic = Selecione um núcleo libretro para abrir este arquivo.
# Context: Empty state in the core picker when no installed core matches the file. Room: two lines.
dialog-libretro-picker-empty = Nenhum núcleo libretro compatível encontrado. Escolha Procurar núcleo… para selecionar um arquivo de núcleo.
# Context: Checkbox in the core picker to save the selected core as default for this extension; $extension is without leading dot. Room: one line.
dialog-libretro-picker-remember = Lembrar este núcleo para arquivos .{ $extension }
# Context: Secondary button in the core picker that opens a file dialog for a core binary. Room: ~20 characters.
dialog-libretro-picker-browse = Procurar núcleo…
# Context: Primary button in the core picker that starts the ROM with the chosen core. Room: ~12 characters.
dialog-libretro-picker-launch = Iniciar

## NES / Famicom board ambiguity dialog (#690).

# Context: Title of the dialog asking which board wiring an ambiguous legacy iNES 1.0 cartridge uses; $title is the game's title. Room: one line.
dialog-nes-board-title = Escolher placa de cartucho para { $title }
# Context: Body of the NES / Famicom board ambiguity dialog; $reason explains why the header is ambiguous. Room: two lines.
dialog-nes-board-body = Esta imagem antiga de cartucho corresponde a mais de uma fiação de placa ({ $reason }). Escolha a placa para iniciar.
# Context: Title of the dialog asking which cartridge board an Atari 7800 image uses; $title is the game's title. Room: one line.
dialog-a7800-board-title = Escolher placa de cartucho para { $title }
# Context: Body of the Atari 7800 board dialog for a file that does not say which board it uses; $size is the file's size as a plain number. Room: two lines.
dialog-a7800-board-body = Nada neste arquivo de { $size } KiB diz qual placa ele usa. Escolha uma para iniciar o jogo. A escolha fica salva para este jogo.
# Context: Body of the Atari 7800 board dialog when the file's header and the cartridge database name different boards. Room: two lines.
dialog-a7800-board-conflict-body = O cabeçalho do arquivo e o banco de dados de cartuchos discordam sobre a placa deste jogo. Escolha qual usar. A escolha fica salva para este jogo.
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-header = Seguir o cabeçalho do arquivo
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-catalogue = Seguir o banco de dados de cartuchos
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-linear = ROM linear
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-linear-ram16 = ROM linear com 16 KiB de RAM
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-supergame = Bancos SuperGame
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-supergame-ram16 = SuperGame com 16 KiB de RAM
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-supergame-ram32 = SuperGame com 32 KiB de RAM
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-supergame-exrom = SuperGame com banco de ROM extra
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-linear-bankset = Bankset com ROM linear
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-supergame-bankset = Bankset SuperGame
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-activision = Bancos Activision
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-absolute = Bancos Absolute

## PC Engine card file order dialog (#542).

# Context: Title of the dialog asking which way round a PC Engine game file was copied; $title is the game's title. Room: one line.
dialog-pce-order-title = Qual é a ordem do arquivo de { $title }?
# Context: Body of that dialog, in plain words for a player. Room: four lines.
dialog-pce-order-body = Este arquivo pode ter sido copiado do cartão de duas formas, e ele não diz qual. Escolha uma para iniciar o jogo. Se aparecer uma tela preta ou lixo gráfico, mude Ordem do arquivo nas configurações do jogo.
# Context: Primary button of that dialog, the usual file order. Room: ~28 characters.
dialog-pce-order-standard = Padrão (a maioria)
# Context: Second button of that dialog, the flipped file order. Room: ~36 characters.
dialog-pce-order-flipped = Invertida (algumas cópias dos EUA)

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Title of the dialog asking which kind of Atari 5200 cartridge a file is; $title is the game's title. Room: one line.
dialog-a5200-type-title = Escolha o tipo de cartucho de { $title }
# Context: Body of the Atari 5200 cartridge type dialog. Room: three lines.
dialog-a5200-type-body = Este arquivo serve em dois tipos de cartucho. Se o jogo não iniciar ou ficar estranho, mude o tipo nas configurações dele.
# Context: Atari 5200 cartridge type; $size is in KB. Room: ~32 characters.
dialog-a5200-type-plain = { $size } KB
# Context: Atari 5200 cartridge type: a board with one memory chip; $size is in KB. Room: ~32 characters.
dialog-a5200-type-one-chip = { $size } KB, um chip
# Context: Atari 5200 cartridge type: a board with two memory chips; $size is in KB. Room: ~32 characters.
dialog-a5200-type-two-chip = { $size } KB, dois chips
# Context: Atari 5200 cartridge type made for the game Bounty Bob (a game name, not translated). Room: ~32 characters.
dialog-a5200-type-bounty-bob = Bounty Bob
# Context: The second arrangement of the Bounty Bob cartridge type. Room: ~32 characters.
dialog-a5200-type-bounty-bob-alt = Bounty Bob (outra ordem)
# Context: Atari 5200 cartridge type for large modern cartridges; Super Cart is a product name, $size is in KB. Room: ~32 characters.
dialog-a5200-type-super-cart = Super Cart { $size } KB
