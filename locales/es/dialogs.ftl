# SPDX-License-Identifier: MPL-2.0
### Spanish (es) translation of locales/en-US/dialogs.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: Title of the About dialog. Room: one line.
dialog-about-title = Acerca de { -product-name }
# Context: Default button that dismisses a message dialog. Room: ~10 characters.
dialog-ok = Aceptar
# Context: Button that dismisses a dialog without acting. Room: ~10 characters.
dialog-cancel = Cancelar

## Launch-failure dialog for a file that is gone. Added in UX-A5.

# Context: Launch-failure dialog, primary button when the game's file is missing: opens a file picker to find where it is now. Room: ~20 characters.
dialog-locate-file = Buscar archivo…
# Context: Launch-failure dialog, secondary button when the game's file is missing: drops the entry from the library or Recently played. Room: ~24 characters.
dialog-remove-from-library = Quitar de la biblioteca
# Context: Default button that closes a notice or error dialog. Room: ~10 characters.
dialog-done = Listo
# Context: Error dialogs, quiet line under the reason; $detail is the error as the program reports it, never translated. Room: a paragraph.
dialog-technical-detail = Detalle técnico: { $detail }

## Shell dialogs. Migrated in UX-B1.

# Context: About dialog line under the version: what the product name means. "Tower of Power" is the nickname, kept in English inside the quotes. Room: a paragraph.
dialog-about-name = { -product-name } significa Tower of Power Emulator, por el apodo “Tower of Power” que recibe un Mega Drive con un Mega CD y un 32X apilados.
# Context: Title of the dialog shown while a companion disc is prepared before a game starts. Room: one line.
dialog-preparing-companion-disc = Preparando el disco complementario
# Context: Title of the dialog shown while an MD+ music pack is prepared. MD+ is a product name. Room: one line.
dialog-preparing-mdplus = Preparando la música MD+
# Context: Button of the preparing dialogs: stops the launch and keeps the current game. Room: ~16 characters.
dialog-cancel-launch = Cancelar inicio
# Context: Title of the dialog that links two Game Gears. Room: one line.
dialog-link-game-gears-title = Conectar dos Game Gear
# Context: Line of the link dialog; $title is the first Game Gear's game. Room: one line.
dialog-link-game-gears-first = Game Gear A · { $title }
# Context: Line of the link dialog under the first game. Room: one line.
dialog-link-game-gears-choose = Elige un cartucho para la Game Gear B.
# Context: Link dialog button: the second Game Gear plays the same cartridge. Room: ~24 characters.
dialog-link-game-gears-same = Usar el mismo cartucho
# Context: Link dialog button: opens a file picker for the second cartridge. Room: ~24 characters.
dialog-link-game-gears-other = Elegir cartucho…
# Context: Title of the MD+ consent dialog; $game is the game's title. MD+ is a product name. Room: one line.
dialog-mdplus-title = ¿Jugar a { $game } con música MD+?
# Context: Body of the MD+ consent dialog; $cue is the music pack's file name. MegaSD is a product name; Game settings → Cartridge names the settings page. Room: a paragraph.
dialog-mdplus-body = { $cue } está junto al juego. Sus pistas suenan a través de un cartucho MegaSD emulado. Puedes cambiarlo más tarde en Ajustes del juego → Cartucho.
# Context: MD+ consent dialog, primary button. Room: ~24 characters.
dialog-mdplus-yes = Jugar con música MD+
# Context: MD+ consent dialog, secondary button: plays the game without the pack. Room: ~16 characters.
dialog-mdplus-no = Jugar sin ella
# Context: MD+ consent dialog button: opens a picker for another pack. Room: ~24 characters.
dialog-mdplus-choose = Elegir otro paquete…
# Context: Title of the dialog asking which console a disc belongs to; $title is the disc's title. Room: one line.
dialog-choose-system-title = Elige un sistema para { $title }

# Context: Title of the dialog asking which bank layout an unlisted raw Atari Lynx .lyx file uses; $title is the game's title. Room: one line.
dialog-lynx-geometry-title = Elegir geometría de cartucho para { $title }
# Context: Body of the Atari Lynx raw geometry dialog; $bytes is the file size in bytes as plain digits. Room: two lines.
dialog-lynx-geometry-body = Esta imagen .lyx sin cabecera de { $bytes } bytes encaja con más de una disposición de cartucho. Elige su disposición para iniciarla.

## Hosted libretro core picker dialog (E3.8-2).

# Context: Title of the modal dialog asking which libretro core to launch a ROM with; $title is the ROM title. Room: one line.
dialog-libretro-picker-title = Elegir núcleo libretro para { $title }
# Context: Subtitle under the picker title when the file has an extension; $extension is without leading dot (e.g. "nes"). Room: one line.
dialog-libretro-picker-subtitle = Selecciona un núcleo libretro para abrir este archivo .{ $extension }.
# Context: Subtitle under the picker title when the file has no extension. Room: one line.
dialog-libretro-picker-subtitle-generic = Selecciona un núcleo libretro para abrir este archivo.
# Context: Empty state in the core picker when no installed core matches the file. Room: two lines.
dialog-libretro-picker-empty = No se encontraron núcleos libretro compatibles. Elige Buscar núcleo… para seleccionar un archivo de núcleo.
# Context: Checkbox in the core picker to save the selected core as default for this extension; $extension is without leading dot. Room: one line.
dialog-libretro-picker-remember = Recordar este núcleo para archivos .{ $extension }
# Context: Secondary button in the core picker that opens a file dialog for a core binary. Room: ~20 characters.
dialog-libretro-picker-browse = Buscar núcleo…
# Context: Primary button in the core picker that starts the ROM with the chosen core. Room: ~12 characters.
dialog-libretro-picker-launch = Iniciar

## NES / Famicom board ambiguity dialog (#690).

# Context: Title of the dialog asking which board wiring an ambiguous legacy iNES 1.0 cartridge uses; $title is the game's title. Room: one line.
dialog-nes-board-title = Elegir placa de cartucho para { $title }
# Context: Body of the NES / Famicom board ambiguity dialog; $reason explains why the header is ambiguous. Room: two lines.
dialog-nes-board-body = Esta imagen antigua de cartucho coincide con más de una placa ({ $reason }). Elige su placa para iniciarlo.
# Context: Title of the dialog asking which cartridge board an Atari 7800 image uses; $title is the game's title. Room: one line.
dialog-a7800-board-title = Elegir placa de cartucho para { $title }
# Context: Body of the Atari 7800 board dialog for a file that does not say which board it uses; $size is the file's size as a plain number. Room: two lines.
dialog-a7800-board-body = Nada en este archivo de { $size } KiB dice qué placa usa. Elige una para iniciar el juego. La elección se guarda para este juego.
# Context: Body of the Atari 7800 board dialog when the file's header and the cartridge database name different boards. Room: two lines.
dialog-a7800-board-conflict-body = La cabecera del archivo y la base de datos de cartuchos no coinciden sobre la placa de este juego. Elige cuál usar. La elección se guarda para este juego.
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-header = Seguir la cabecera del archivo
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-catalogue = Seguir la base de datos de cartuchos
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-linear = ROM plana
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-linear-ram16 = ROM plana con 16 KiB de RAM
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-supergame = Bancos SuperGame
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-supergame-ram16 = SuperGame con 16 KiB de RAM
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-supergame-ram32 = SuperGame con 32 KiB de RAM
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-supergame-exrom = SuperGame con un banco de ROM extra
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-linear-bankset = Bankset de ROM plana
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-supergame-bankset = Bankset SuperGame
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-activision = Bancos Activision
# Context: Atari 7800 cartridge board choice, in the board dialog and the Cartridge section. Hardware names (SuperGame, Bankset, Activision, Absolute) stay as they are. Room: ~36 characters.
a7800-board-absolute = Bancos Absolute

## PC Engine card file order dialog (#542).

# Context: Title of the dialog asking which way round a PC Engine game file was copied; $title is the game's title. Room: one line.
dialog-pce-order-title = ¿En qué orden está el archivo de { $title }?
# Context: Body of that dialog, in plain words for a player. Room: four lines.
dialog-pce-order-body = Este archivo pudo copiarse de la tarjeta de dos maneras y no indica cuál. Elige una para iniciar el juego. Si ves una pantalla negra o basura, cambia Orden del archivo en los ajustes del juego.
# Context: Primary button of that dialog, the usual file order. Room: ~28 characters.
dialog-pce-order-standard = Estándar (la mayoría)
# Context: Second button of that dialog, the flipped file order. Room: ~36 characters.
dialog-pce-order-flipped = Invertido (algunas copias de EE. UU.)

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Title of the dialog asking which kind of Atari 5200 cartridge a file is; $title is the game's title. Room: one line.
dialog-a5200-type-title = Elige el tipo de cartucho de { $title }
# Context: Body of the Atari 5200 cartridge type dialog. Room: three lines.
dialog-a5200-type-body = Este archivo encaja en dos tipos de cartucho. Si el juego no arranca o se ve mal, cambia el tipo en sus ajustes.
# Context: Atari 5200 cartridge type; $size is in KB. Room: ~32 characters.
dialog-a5200-type-plain = { $size } KB
# Context: Atari 5200 cartridge type: a board with one memory chip; $size is in KB. Room: ~32 characters.
dialog-a5200-type-one-chip = { $size } KB, un chip
# Context: Atari 5200 cartridge type: a board with two memory chips; $size is in KB. Room: ~32 characters.
dialog-a5200-type-two-chip = { $size } KB, dos chips
# Context: Atari 5200 cartridge type made for the game Bounty Bob (a game name, not translated). Room: ~32 characters.
dialog-a5200-type-bounty-bob = Bounty Bob
# Context: The second arrangement of the Bounty Bob cartridge type. Room: ~32 characters.
dialog-a5200-type-bounty-bob-alt = Bounty Bob (otro orden)
# Context: Atari 5200 cartridge type for large modern cartridges; Super Cart is a product name, $size is in KB. Room: ~32 characters.
dialog-a5200-type-super-cart = Super Cart { $size } KB
