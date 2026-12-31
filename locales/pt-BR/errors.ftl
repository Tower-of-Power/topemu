# SPDX-License-Identifier: MPL-2.0
### Brazilian Portuguese (pt-BR) translation of locales/en-US/errors.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: Dialog line when a game file cannot be opened; $detail is the system's error text. Room: a paragraph.
error-open-game = Não foi possível abrir o jogo. { $detail }
# Context: Dialog line when the settings file cannot be saved; $detail is the system's error text. Room: a paragraph.
error-save-settings = Não foi possível salvar as configurações. { $detail }

## Launch-failure dialog (UX-B3): its title, buttons and notes. The lines
## below come from typed failures and are worded again on every frame, so
## a language switch reaches an open dialog.

# Context: Launch-failure dialog title; $game is the game's title. Room: one line.
error-launch-title = “{ $game }” não iniciou
# Context: Launch-failure dialog title when the library entry no longer names a game. Room: one line.
error-launch-title-unknown = O jogo não iniciou
# Context: Launch-failure dialog, note under the reason when the disc can be started as Mega CD instead. Room: one line.
error-mega-cd-retry-note = Iniciar como Mega CD também salva esse sistema para este disco ou playlist.
# Context: Launch-failure dialog button: start the refused disc as a Mega CD disc. Room: ~20 characters.
error-action-start-mega-cd = Iniciar como Mega CD
# Context: Launch-failure dialog button: open the game's settings at its cartridge board menu. Room: ~28 characters.
error-action-choose-board = Escolher placa do cartucho…
# Context: Launch-failure dialog button: open the game's settings at its cartridge system menu. Room: ~28 characters.
error-action-choose-system = Escolher sistema do cartucho…
# Context: Launch-failure dialog button: open the BIOS settings page. Room: ~24 characters.
error-action-open-bios = Abrir configurações de BIOS
# Context: Launch-failure line for one Game Gear of a linked pair; $seat is "Game Gear A" or "Game Gear B", $message the reason (already translated). Room: a paragraph.
error-seat-could-not-start = { $seat } não pôde iniciar. { $message }

## Why a game did not start: the library, the loader's preparation and the
## desktop's bookkeeping.

# Context: Launch-failure reason: the library entry has no file any more. Room: a paragraph.
error-not-in-library = Este jogo não está mais na biblioteca. Escolha Atualizar biblioteca e abra-o de novo.
# Context: Launch-failure reason: the background loader could not be started. Room: a paragraph.
error-queue-failed = O { -product-name } não conseguiu começar a carregar este jogo. Abra-o de novo; se isso continuar acontecendo, reinicie o { -product-name }.
# Context: Launch-failure reason: the background loader crashed. Room: a paragraph.
error-worker-stopped = Não foi possível carregar este arquivo: o { -product-name } encontrou um erro interno ao lê-lo. Relate o problema junto com o log de diagnóstico.
# Context: Launch-failure reason: a step before the start failed. $step selects it; $path is the disc description file for attach-disc. Room: a paragraph.
error-launch-setup = O { -product-name } não conseguiu { $step ->
        [mega-cd-system] salvar o Mega CD como sistema deste disco
        [mega-cd-pairing] salvar o pareamento do Mega CD
        [attach-disc] anexar { $path }
        [megasd-firmware] usar a configuração de firmware MegaSD deste jogo
       *[mdplus-pack] salvar a escolha do pacote MD+
    }, então o jogo não foi iniciado. Verifique se os arquivos do jogo podem ser lidos e se a pasta de configurações do { -product-name } aceita gravação, e tente de novo.
# Context: Launch-failure reason: settings changed during loading. Room: a paragraph.
error-settings-changed = As configurações mudaram enquanto este jogo carregava, então ele não foi iniciado. Abra-o de novo para iniciá-lo com as novas configurações.
# Context: Launch-failure reason: a data folder moved during loading. Room: a paragraph.
error-data-folders-changed = Uma pasta de dados mudou enquanto este jogo carregava, então ele não foi iniciado. Abra-o de novo.
# Context: Launch-failure reason when nothing more specific is known. Room: a paragraph.
error-could-not-start = O { -product-name } não conseguiu iniciar este jogo.
# Context: Launch-failure reason: the running game's save could not be written, so the new file was not opened; $folder is the save folder. Room: a paragraph.
error-save-kept = Não foi possível salvar o progresso do jogo em execução; por isso ele continua rodando e este arquivo não foi aberto. Verifique se esta pasta aceita gravação e abra o arquivo de novo: { $folder }

## The file itself.

# Context: Launch-failure reason: the file is gone (the dialog offers Locate file… and Remove from library). Room: a paragraph.
error-file-missing = O arquivo não está mais lá. Ele pode ter sido movido ou renomeado.
# Context: Launch-failure reason: the system refuses to let the app read the file. Room: a paragraph.
error-permission-denied = O { -product-name } não tem permissão para ler este arquivo. Verifique as permissões dele.
# Context: Launch-failure reason: a folder was opened as a game. Room: a paragraph.
error-folder = Isto é uma pasta. Adicione-a à biblioteca em Configurações → Lista de jogos.
# Context: Launch-failure reason: any other read failure. Room: a paragraph.
error-unreadable = Não foi possível ler o arquivo.
# Context: Launch-failure reason: the file has no bytes. Room: a paragraph.
error-empty-file = O arquivo está vazio. Talvez a cópia não tenha terminado: copie-o de novo.
# Context: Launch-failure reason: the file is not a Mega Drive cartridge. Room: a paragraph.
error-not-cartridge = Este arquivo não é um cartucho de Mega Drive.
# Context: Launch-failure reason: the file is a console's firmware (BIOS), not a game. Room: a paragraph.
error-firmware-file = Este arquivo é o firmware de um console.
# Context: Launch-failure reason: an archive; $format is its format's name, such as ZIP or 7z. Room: a paragraph.
error-archive = Isto é um arquivo compactado { $format }. O { -product-name } não abre este formato: extraia o cartucho dele e abra esse arquivo.
# Context: Launch-failure reason: a Mega CD disc opened alone. Room: a paragraph.
error-mega-cd-disc = Isto é um disco de Mega CD. Iniciar o Mega CD sozinho não é suportado. Abra o cartucho complementar para usar a trilha sonora.
# Context: Launch-failure reason: a disc description file; $format is its type, such as cue or CHD. Room: a paragraph.
error-disc-file = Isto é um arquivo de disco ({ $format }). Iniciar o Mega CD sozinho não é suportado. Abra o cartucho complementar para usar a trilha sonora.
# Context: Launch-failure reason: a 32X cartridge opened as a Mega Drive one. Room: a paragraph.
error-needs-32x = Este cartucho exige o adaptador 32X. Selecione a detecção automática do sistema do cartucho.
# Context: Launch-failure reason: another console's image; $system is that console's name. Room: a paragraph.
error-other-system = Isto é uma imagem de { $system }. Esta versão roda cartuchos de Mega Drive, 32X, Master System, Game Gear, SG-1000 e SC-3000.
# Context: Launch-failure reason: the cartridge fits two systems; $first and $second are their names. Room: a paragraph.
error-ambiguous-family = O cartucho pode ser de { $first } ou de { $second }. Escolha o sistema do cartucho e abra-o de novo.
# Context: Launch-failure reason: no system recognises the cartridge. Room: a paragraph.
error-unidentified = O { -product-name } não conseguiu identificar este cartucho. Se você sabe de qual sistema ele é, escolha o sistema do cartucho e abra-o de novo.
# Context: Launch-failure reason: the battery save file is the wrong size; $path is that file. Room: a paragraph.
error-battery-size = O save de bateria não serve para este cartucho. Mova { $path } para outro lugar para iniciar sem ele.
# Context: Launch-failure reason: the game's save file is the wrong size; $path is that file. Button: error-action-start-without. Room: a paragraph.
error-unfit-save = O arquivo de save { $path } não tem o tamanho deste jogo, então o jogo não foi iniciado. Sem ele, o jogo começa sem saves e o arquivo continua como está.
# Context: Launch-failure reason: the SVP internal ROM file chosen cannot be used; $path is that file. Room: a paragraph.
error-svp-irom-file = Não foi possível usar a ROM interna do SVP de 2.048 bytes em { $path }. Escolha o arquivo em Configurações → BIOS.

## The cartridge loader's refusals. $feature names what the header leaves
## open: serial-eeprom, extended-mapper, known-unresolved or another board.

# Context: Launch-failure reason: a ROM too large for the widest supported mapper. Room: a paragraph.
error-board-wide-ssf-capacity = Esta ROM excede a capacidade de 128 MiB do mapeador de compatibilidade Wide SSF.
# Context: Launch-failure reason: a ROM larger than any board this build has. Room: a paragraph.
error-board-large-image = Este cartucho usa mais de 32 MiB de ROM, além dos mapeadores padrão. Esta versão não tem uma placa de cartucho correspondente, então não pode iniciar este jogo. Imagens deste tamanho costumam ser feitas para o mapeador próprio de um cartucho flash. Relate o arquivo para que esse mapeador possa ser adicionado.
# Context: Launch-failure reason: the cartridge needs a board this build lacks; $feature selects what it uses. Room: a paragraph.
error-board-unsupported = Este cartucho usa { $feature ->
        [serial-eeprom] um chip de save EEPROM serial (uma placa T-5740)
        [extended-mapper] um mapeador de troca de bancos estendido (SSF)
        [large-image] mais de 32 MiB de ROM, além dos mapeadores padrão
        [wide-ssf] mais de 128 MiB de ROM
       *[known-unresolved] uma placa conhecida ainda não resolvida
    }. Esta versão não tem uma placa de cartucho correspondente, então não pode iniciar este jogo.
# Context: Launch-failure reason: the player must choose a board in the game's settings (a button opens them); $feature selects what the cartridge uses. Room: a paragraph.
error-board-needs-profile = Este cartucho usa { $feature ->
        [serial-eeprom] um chip de save EEPROM serial (uma placa T-5740)
        [large-image] mais de 32 MiB de ROM, além dos mapeadores padrão
        [wide-ssf] mais de 128 MiB de ROM
        [known-unresolved] uma placa conhecida ainda não resolvida
       *[extended-mapper] um mapeador de troca de bancos estendido (SSF)
    }, que o cabeçalho não descreve por completo, e o carregador precisa de um perfil de placa. Escolha uma placa de cartucho nas configurações deste jogo.
# Context: Launch-failure reason: Virtua Racing's SVP internal ROM is needed. Room: a paragraph.
error-svp-irom = Com as configurações atuais, este cartucho precisa da ROM interna do SVP de 2.048 bytes. Escolha o arquivo em Configurações → BIOS.
# Context: Launch-failure reason: a damaged SMD or MDX copier image. Room: a paragraph.
error-image-container = O arquivo parece uma imagem de copiadora (SMD ou MDX), mas o conteúdo está danificado. Tente outra cópia do jogo.
# Context: Launch-failure reason: one part of a split copier image. Room: a paragraph.
error-image-part-chain = Isto é uma parte de uma imagem de copiadora dividida. Esta versão só abre jogos de um único arquivo, então não inicia imagens divididas: use uma cópia do jogo em arquivo único.
# Context: Launch-failure reason: out of memory. Room: a paragraph.
error-image-allocation = Não havia memória suficiente para carregar este arquivo.
# Context: Launch-failure reason: the saved game does not fit the cartridge's save memory; $path is the save file. Room: a paragraph.
error-save-length = O jogo salvo deste cartucho não cabe na memória de save dele, então o jogo não foi iniciado. Para iniciar sem ele, mova este arquivo para outro lugar: { $path }
# Context: Message when the game's own saves stop reaching their file, because the player loaded a state with other save data. Room: a paragraph.
save-detached-loaded = O estado carregado tem outros dados de save, então os saves do próprio jogo não são mais gravados no arquivo. O arquivo mantém o que foi salvo antes do carregamento. Para gravar no arquivo os saves de agora, escolha “Manter estes saves” no menu Jogo. Para voltar ao arquivo, inicie o jogo de novo.
# Context: Message when the game's own saves stop reaching their file, because another running game has the save file open. Room: a paragraph.
save-detached-locked = Outro jogo em execução está usando este arquivo de save, então os saves do próprio jogo não são mais gravados nele. Salve um estado para guardar o progresso novo. Para usar o arquivo, feche o outro jogo e inicie este de novo.
# Context: Message when the game's own saves stop reaching their file, because another program changed the save file during the game. Room: a paragraph.
save-detached-replaced = Outro programa mudou o arquivo de save, então os saves do próprio jogo não são mais gravados nele. Para gravar no arquivo os saves de agora, escolha “Manter estes saves” no menu Jogo. Para usar o arquivo alterado, inicie o jogo de novo.
# Context: Message when the game's own saves stop reaching their file, because the game started without a save file of the wrong size or format. Room: a paragraph.
save-detached-unfit = O arquivo de save não tem o tamanho ou o formato deste jogo, então ele continua como estava e os saves do próprio jogo não são gravados nele. Para gravar no arquivo os saves de agora, escolha “Manter estes saves” no menu Jogo. Uma cópia do arquivo antigo é guardada.
# Context: Message after the player chose “Keep these saves” (shell-menu-keep-saves). Room: one line.
save-keep-done = Os saves do jogo voltaram a ser gravados no arquivo
# Context: Message: “Keep these saves” (shell-menu-keep-saves) was not possible, for example while a movie plays. Room: a paragraph.
save-keep-refused = Não foi possível manter estes saves no arquivo. Salve um estado para guardar o progresso novo.
# Context: Launch-failure reason: the chosen board is too small; $bytes and $capacity are byte counts written as plain digits. Room: a paragraph.
error-image-too-large = Este cartucho tem { $bytes } bytes, mas a placa selecionada só endereça { $capacity } bytes. Escolha uma placa maior nas configurações deste jogo.
# Context: Launch-failure reason: the chosen board needs a header that declares SRAM. The quoted text is the board's name in the board menu. Room: a paragraph.
error-board-mismatch = A placa do cartucho não serve para este cartucho: "SRAM at the header's range" precisa de um cabeçalho que declare SRAM. Escolha outra placa nas configurações deste jogo.
# Context: Launch-failure reason: the console profile has no cartridge slot. Room: a paragraph.
error-no-native-interface = Este perfil de console não tem uma interface nativa de cartucho de Mega Drive.
# Context: Launch-failure reason: the XBAND modem image is not the USA one. Room: a paragraph.
error-xband-modem-image = A imagem do modem precisa ser a do XBAND (EUA).
# Context: Launch-failure reason: the game paired with XBAND uses an unsupported board. Room: a paragraph.
error-xband-game-board = O jogo acoplado ao XBAND precisa usar uma placa linear de Mega Drive suportada.
# Context: Launch-failure reason: the emulated console could not be built from the settings. Room: a paragraph.
error-machine-setup = Não foi possível montar o console com as configurações atuais. Verifique Configurações → Máquina e entrada ou volte-as ao padrão.

## 32X CD firmware. $slot is a BIOS slot's name as the BIOS page shows it.

# Context: Launch-failure reason: a 32X CD firmware file is missing; $slot names it. Room: a paragraph.
error-x32cd-firmware-missing = Escolha { $slot } em Configurações → BIOS.
# Context: Launch-failure reason: the chosen 32X CD firmware file is unusable; $slot names it. Room: a paragraph.
error-x32cd-firmware-invalid = O 32X CD não pôde usar o arquivo selecionado para { $slot }. Verifique o arquivo em Configurações → BIOS.
# Context: Launch-failure reason: a Japanese console board at 50 Hz has no Mega CD. Names the options Region and Console board and its choice Match the region. Room: a paragraph.
error-x32cd-unsupported-board = A placa japonesa a 50 Hz não tem Mega CD, então o 32X CD não pode iniciar. Em Configurações → Geral, escolha outra região ou ajuste Placa do console para Acompanhar a região.
# Context: Launch-failure reason: the Mega CD BIOS is for another region. $actual is the BIOS's region and $expected the console's: japan, usa or europe. Room: a paragraph.
error-x32cd-region-mismatch = A BIOS do Mega CD é para { $actual ->
        [japan] o Japão
        [usa] os EUA
       *[europe] a Europa
    }. Escolha uma BIOS para { $expected ->
        [japan] o Japão
        [usa] os EUA
       *[europe] a Europa
    } em Configurações → BIOS.

## Game Boy / Game Boy Color firmware.

# Context: Launch-failure reason: Official boot ROM mode is selected, and the official boot ROM for $role was not found. $fallback is open or handover. Room: a paragraph.
error-gb-firmware-missing = { $fallback ->
        [open] { $role } não foi encontrada. Adicione a imagem oficial em Configurações → BIOS, ou mude ROM de boot para Automático para jogar com a ROM de boot aberta.
       *[handover] { $role } não foi encontrada. Adicione a imagem oficial em Configurações → BIOS, ou mude ROM de boot para Automático para jogar sem dump.
    }
# Context: Launch-failure reason: chosen Game Boy boot ROM has the wrong byte count; $role names it, $expected and $found are plain numbers. Room: a paragraph.
error-gb-firmware-wrong-length = O arquivo escolhido para { $role } tem { $found } bytes, mas são necessários { $expected } bytes. Escolha a imagem correta em Configurações → BIOS.
# Context: Launch-failure reason: chosen Game Boy boot ROM SHA-1 is not in the catalogue; $role names it. Room: a paragraph.
error-gb-firmware-unknown = O arquivo escolhido para { $role } não corresponde a um SHA-1 conhecido. Escolha uma imagem verificada em Configurações → BIOS.
# Context: Launch-failure reason: chosen file belongs to another Game Boy boot ROM role; $role is expected, $found is actual. Room: a paragraph.
error-gb-firmware-wrong-role = Este arquivo é { $found }, não { $role }. Escolha a imagem correspondente em Configurações → BIOS.
# Context: Launch-failure reason: user chose Official boot ROM mode, but the selected file is the project open boot ROM; $role names it. Room: a paragraph.
error-gb-firmware-open-not-official = O arquivo escolhido para { $role } é a ROM de boot aberta, mas o modo oficial está ativo. Escolha um dump oficial em Configurações → BIOS ou mude para Automático.
# Context: Launch-failure reason: chosen Game Boy boot ROM file could not be read; $role names it, $detail is the OS error. Room: a paragraph.
error-gb-firmware-unreadable = { -product-name } não pôde ler { $role }. Verifique o arquivo em Configurações → BIOS. { $detail }

## Atari Lynx boot ROM firmware.

# Context: Launch-failure reason: stock Atari Lynx cartridge opened without a verified 512-byte boot ROM; $slot names it. Room: a paragraph.
error-lynx-firmware-missing = { $slot } não foi encontrada. Escolha a imagem verificada de 512 bytes em Configurações → BIOS.
# Context: Launch-failure reason: chosen Atari Lynx boot ROM has the wrong byte count; $slot names it, $expected and $found are plain numbers. Room: a paragraph.
error-lynx-firmware-wrong-length = O arquivo selecionado para { $slot } tem { $found } bytes, mas são necessários { $expected } bytes. Escolha a imagem correspondente em Configurações → BIOS.
# Context: Launch-failure reason: chosen Atari Lynx boot ROM SHA-1 is not in the catalogue; $slot names it. Room: a paragraph.
error-lynx-firmware-unknown = O arquivo selecionado para { $slot } não corresponde a um resumo SHA-1 conhecido. Escolha uma imagem verificada em Configurações → BIOS.
# Context: Launch-failure reason: chosen Atari Lynx boot ROM file could not be read; $slot names it, $detail is the OS error. Room: a paragraph.
error-lynx-firmware-unreadable = { -product-name } não conseguiu ler { $slot }. Verifique o arquivo em Configurações → BIOS. { $detail }

## Famicom Disk System BIOS firmware. $slot is the BIOS slot's name as the BIOS page shows it.

# Context: Launch-failure reason: Famicom Disk System disk opened without a verified 8,192-byte BIOS ROM; $slot names it. Room: a paragraph.
error-fds-firmware-missing = { $slot } não foi encontrada. Escolha a imagem verificada de 8.192 bytes em Configurações → BIOS.
# Context: Launch-failure reason: chosen Famicom Disk System BIOS ROM has the wrong byte count; $slot names it, $expected and $found are plain numbers. Room: a paragraph.
error-fds-firmware-wrong-size = O arquivo selecionado para { $slot } tem { $found } bytes, mas são necessários { $expected } bytes. Escolha a imagem correspondente em Configurações → BIOS.
# Context: Launch-failure reason: chosen Famicom Disk System BIOS ROM SHA-256 is not verified; $slot names it. Room: a paragraph.
error-fds-firmware-unverified = O arquivo selecionado para { $slot } não corresponde a um resumo SHA-256 verificado. Escolha uma imagem verificada em Configurações → BIOS.
# Context: Launch-failure reason: chosen Famicom Disk System BIOS ROM file could not be read; $slot names it, $detail is the OS error. Room: a paragraph.
error-fds-firmware-unreadable = { -product-name } não conseguiu ler { $slot }. Verifique o arquivo em Configurações → BIOS. { $detail }

## Hosted libretro cores (E3.8-2).

# Context: Error dialog when a hosted libretro core binary could not be loaded; $detail is the technical error text. Room: a paragraph.
error-libretro-load-core = { -product-name } não pôde carregar o núcleo libretro. { $detail }
# Context: Error dialog when a hosted libretro core rejected a ROM file; $detail is the technical error text. Room: a paragraph.
error-libretro-load-game = O núcleo libretro não pôde carregar este arquivo. { $detail }
# Context: Error dialog when no installed libretro core supports a file's extension; $extension is without leading dot. Room: a paragraph.
error-libretro-no-core = Nenhum núcleo libretro instalado suporta arquivos .{ $extension }. Adicione um núcleo em Configurações → Núcleos Libretro.
# Context: Error dialog when a hosted libretro core fails ABI or capability checks; $detail is the technical error text. Room: a paragraph.
error-libretro-core-incompatible = Este núcleo libretro não é compatível com { -product-name }. { $detail }

## Atari 7800 launch and run failures.

# Context: Launch-failure reason: an Atari 7800 game opened without the console BIOS of its TV standard; $slot names it. Room: a paragraph.
error-a7800-bios-missing = { $slot } não foi encontrada. Escolha o arquivo em Configurações → BIOS.
# Context: Launch-failure reason: the file chosen for an Atari 7800 firmware slot is not that image; $slot names it. Room: a paragraph.
error-a7800-bios-wrong = O arquivo escolhido para { $slot } não é a imagem esperada. Escolha uma verificada em Configurações → BIOS.
# Context: Launch-failure reason: several files could be an Atari 7800 BIOS; $slot names the slot. Room: a paragraph.
error-a7800-bios-ambiguous = Mais de um arquivo na pasta de BIOS pode ser { $slot }. Escolha um em Configurações → BIOS.
# Context: Launch-failure reason: the High Score Cartridge is plugged in and its ROM is missing; $slot names the ROM. Room: a paragraph.
error-a7800-hsc-missing = { $slot } não foi encontrada. Escolha o arquivo em Configurações → BIOS, ou desligue o cartucho High Score nas configurações.
# Context: Launch-failure reason: the file opened as an Atari 7800 game is a BIOS or High Score Cartridge ROM. Room: a paragraph.
error-a7800-firmware-image = Este arquivo é uma BIOS de console ou a ROM do cartucho High Score, não um jogo.
# Context: Launch-failure reason: an Atari 7800 cartridge header is damaged or names unknown hardware. Room: a paragraph.
error-a7800-header = O cabeçalho do cartucho está danificado ou indica um hardware que o { -product-name } não conhece.
# Context: Launch-failure reason: an Atari 7800 cartridge uses hardware that is not emulated yet. Room: a paragraph.
error-a7800-unsupported = Este cartucho usa um hardware que o { -product-name } ainda não suporta.
# Context: Launch-failure reason: an Atari 7800 file has a size no supported cartridge board can hold. Room: a paragraph.
error-a7800-no-layout = Nenhuma placa de cartucho suportada pelo { -product-name } serve para um arquivo deste tamanho.
# Context: Launch-failure reason: an Atari 7800 file's header and the cartridge database name different boards. Room: a paragraph.
error-a7800-conflict = O cabeçalho do arquivo e o banco de dados de cartuchos discordam sobre a placa. Escolha uma na seção Cartucho das configurações do jogo.
# Context: Error shown when the Atari 7800's own BIOS rejects the cartridge and locks Atari 2600 mode. Room: a paragraph.
error-a7800-signature-refused = A BIOS do console recusou este cartucho e mudou para o modo Atari 2600, então o jogo não roda. O arquivo pode estar danificado ou sem assinatura; só a BIOS NTSC verifica assinatura.
# Context: Error shown when a running Atari 7800 game switches the console to Atari 2600 video. Room: a paragraph.
error-a7800-2600-video = O jogo mudou o console para o vídeo do Atari 2600, então não pode continuar como jogo de Atari 7800.
# Context: Message when foreign code changed the floating-point mode and the session refused to go on. Room: a paragraph.
error-float-mode = Outro programa ou driver mudou a forma como este aplicativo faz cálculos, então o jogo foi parado antes de dar errado. Você pode retroceder ou carregar um estado salvo. Se acontecer de novo, reinicie o { -product-name }.

## PC Engine CD.

# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-japan-only = Esta configuração de CD só existe para o PC Engine japonês. Deixe o Console em PC Engine ou Automático.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-super-japan-only = A unidade Super CD-ROM² só foi feita para o PC Engine japonês. Para um TurboGrafx-16, escolha a unidade de CD Duo ou TurboGrafx-CD.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-lt-japan-only = O PC Engine LT é um console japonês. Deixe o Console em PC Engine ou Automático.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-duo-supergrafx = Não existe um Duo com hardware SuperGrafx. Escolha outra unidade de CD ou outro console.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-arcade-duo-needs-super-cd = O Arcade Card Duo precisa de uma unidade Super CD-ROM² ou de um Duo. Troque a unidade de CD ou use o Arcade Card Pro.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-gex-turbografx = Os cartões da Games Express não funcionam com a unidade TurboGrafx-CD. Use o Super CD-ROM² ou um Duo.
# Context: Launch-failure reason: the needed PC Engine CD boot card has no file; $card names it. Room: a paragraph.
pce-cd-card-missing = { $card } não está entre seus arquivos de BIOS. Adicione em Configurações → BIOS.
# Context: Launch-failure reason: the chosen boot card file cannot be used; $card names the card, $reason says what is wrong. Room: a paragraph.
pce-cd-card-invalid = O arquivo escolhido para { $card } não pode ser usado. { $reason }
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-arcade-slot-occupied = O Arcade Card usa o slot de cartão, que já está ocupado.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-start-failed = Não foi possível iniciar o CD de PC Engine com esta configuração.
# Context: Launch-failure reason: a Games Express card was chosen for a disc of another publisher. Room: a paragraph.
pce-cd-gex-other-disc = Este disco não é da Games Express. Deixe a System Card de CD em Automático.
# Context: Launch-failure reason for a PC Engine CD. Room: a paragraph.
pce-cd-gex-conflicting-disc = Este disco tem dados de inicialização da Games Express e licenciados, então nenhum cartão da Games Express pode ser escolhido para ele.
# Context: Note in the hardware summary of a started PC Engine CD when the Tennokoe 2 setting is ignored. Room: one line.
pce-cd-tennokoe-unplugged = O Tennokoe 2 está desconectado: a unidade de CD usa a porta dele.
# Context: Short notice after a PC Engine save memory was written to a file.
pce-save-exported = Memória de save exportada
# Context: Short notice after a PC Engine save memory was replaced by a file.
pce-save-imported = Memória de save importada
# Context: Error when a PC Engine save memory cannot take an imported file. Room: a paragraph.
pce-save-import-refused = A memória de save não foi substituída. Depois de carregar um estado, ou se outro programa mudou o arquivo, inicie o jogo de novo primeiro.
# Context: Error when a save memory import is refused because Hardcore or integrity mode is on.
pce-save-import-integrity = Não é possível importar a memória de save no modo Hardcore.
# Context: Error when a save memory is exported over the file the running game writes.
pce-save-export-live = Esse é o arquivo em que o jogo em execução salva. Escolha outro nome ou pasta.
# Context: Error when an imported save file has the wrong length; $expected and $actual are byte counts.
pce-save-wrong-size = O arquivo tem { $actual } bytes; esta memória de save tem { $expected } bytes.
# Context: Short notice after card strips were sent to the e-Reader; $count is the number of strips.
ereader-card-queued = { $count ->
    [one] Faixa do cartão pronta. Leia-a no e-Reader.
   *[other] { $count } faixas prontas. Leia-as em ordem no e-Reader.
    }
# Context: Error when the chosen file is not an e-Reader card image.
ereader-card-invalid = Este não é um arquivo de cartão do e-Reader utilizável.
# Context: Error when the running session does not accept a card.
ereader-card-refused = O cartão não foi lido. Não é possível ler cartões no modo Hardcore nem durante um filme.
# Context: Error when the e-Reader has no room for more card strips.
ereader-card-queue-full = O e-Reader já tem o máximo de faixas na fila. Leia algumas primeiro.

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Launch-failure reason: an Atari 5200 game needs the console's BIOS and none was found; $slot names it. Room: a paragraph.
error-a5200-bios-missing = { $slot } não foi encontrada. Escolha a sua cópia em Configurações → BIOS.
# Context: Launch-failure reason: the chosen Atari 5200 BIOS file cannot be used; $slot names it, $detail is the program's error. Room: a paragraph.
error-a5200-bios-unusable = O { -product-name } não conseguiu usar { $slot }. Verifique o arquivo em Configurações → BIOS. { $detail }
# Context: Launch-failure reason: an incomplete Atari 5200 .car file. Room: a paragraph.
error-a5200-cart-truncated = Este arquivo está incompleto. Consiga uma cópia completa do jogo.
# Context: Launch-failure reason: the cartridge type saved for this game does not match the file. Auto is the menu choice. Room: a paragraph.
error-a5200-cart-wrong-choice = O tipo de cartucho escolhido para este jogo não serve para o arquivo. Nas configurações do jogo, coloque Tipo de cartucho em Automático.
# Context: Launch-failure reason: the file is not the size of any Atari 5200 cartridge; $bytes is the size in bytes as plain digits. Room: a paragraph.
error-a5200-cart-size = Este arquivo tem { $bytes } bytes, que não é o tamanho de um cartucho de Atari 5200.
# Context: Cartridge page status: the file fits two kinds of cartridge and none is chosen yet. Room: a paragraph.
error-a5200-cart-ambiguous = Este arquivo serve em dois tipos de cartucho. Escolha o tipo nas configurações do jogo.

## Game Boy Advance BIOS failures.

# Context: Launch failure: the Game Boy Advance BIOS dump was asked for but not found; $slot is the BIOS slot name. Room: two lines.
error-gba-bios-missing = { $slot } não foi encontrada. Escolha o seu dump de 16 KiB em Configurações → BIOS, ou mude BIOS para Automático ou BIOS aberta.
# Context: Launch failure: the BIOS file has the wrong size; $slot is the slot name, $found and $expected are byte counts. Room: two lines.
error-gba-bios-wrong-length = O arquivo selecionado para { $slot } tem { $found } bytes, mas são necessários { $expected } bytes. Escolha a imagem correspondente em Configurações → BIOS.
# Context: Launch failure: the BIOS file is not a known dump; $slot is the slot name. Room: two lines.
error-gba-bios-unknown = O arquivo selecionado para { $slot } não corresponde a um resumo SHA-1 conhecido. Escolha uma imagem verificada em Configurações → BIOS.
# Context: Launch failure: the BIOS file could not be read; $slot is the slot name, $detail the system's error text. Room: two lines.
error-gba-bios-unreadable = { -product-name } não conseguiu ler { $slot }. Verifique o arquivo em Configurações → BIOS. { $detail }
# Context: Under a GBA cheat in the cheats panel: how many code lines it has.
cheats-gba-lines = { $count ->
    [one] { $count } linha
   *[other] { $count } linhas
    }
# Context: Under a GBA cheat: a line of its code list that does nothing; $note is English text from the decoder.
cheats-gba-note = Linha { $line }: { $note }
# Context: Error when a GBA cheat list cannot be installed; $reason completes the sentence.
cheats-gba-refused = Os códigos não foram aplicados: { $reason }
# Context: Reason completing cheats-gba-refused.
cheats-gba-too-many = há códigos demais ativados.
# Context: Reason completing cheats-gba-refused.
cheats-gba-session = a sessão atual não aceita trapaças (modo Hardcore ou filme).

## Atari Jaguar and Jaguar CD (issue #718).

# Context: Launch-failure reason: no Jaguar boot ROM. Room: a paragraph.
jaguar-need-boot = A boot ROM do Jaguar não foi encontrada. Escolha-a em Configurações → BIOS.
# Context: Launch-failure reason: the chosen boot ROM file does not match the Boot ROM setting. Room: a paragraph.
jaguar-wrong-boot = O arquivo escolhido para a boot ROM do Jaguar em Configurações → BIOS não corresponde à opção ROM de boot. Escolha ali uma imagem verificada correspondente ou pressione Usar pasta para que ela seja encontrada automaticamente.
# Context: Launch-failure reason: no Jaguar DSP wave table ROM. Room: a paragraph.
jaguar-need-wave = A ROM de ondas do DSP do Jaguar não foi encontrada. Escolha-a em Configurações → BIOS.
# Context: Launch-failure reason: the chosen DSP wave ROM file is another image. Room: a paragraph.
jaguar-wrong-wave = O arquivo escolhido para a ROM de ondas do DSP do Jaguar não é a imagem esperada. Escolha uma verificada em Configurações → BIOS.
# Context: Launch-failure reason: no Jaguar CD BIOS. Room: a paragraph.
jaguar-need-cd-bios = O BIOS do Jaguar CD não foi encontrado. Escolha-o em Configurações → BIOS.
# Context: Launch-failure reason: the chosen Jaguar CD BIOS file does not match the CD BIOS setting. Room: a paragraph.
jaguar-wrong-cd-bios = O arquivo escolhido para o BIOS do Jaguar CD não corresponde à opção BIOS do CD. Escolha uma imagem verificada em Configurações → BIOS.
# Context: Launch-failure reason: a developer boot ROM was combined with the retail CD BIOS. Room: a paragraph.
jaguar-need-developer-bios = A boot ROM escolhida precisa do BIOS de CD de desenvolvimento. Nas configurações deste jogo, defina BIOS do CD como Desenvolvimento ou escolha outra ROM de boot.
# Context: Status line naming the running console: console name, TV standard, boot ROM. Room: one line.
jaguar-board-full = { $console } · { $region } · { $boot }
# Context: Launch-failure reason and settings line: the file is not a Jaguar cartridge image. Room: a paragraph.
jaguar-cartridge-invalid = Este arquivo não é uma imagem de cartucho de Jaguar utilizável.
# Context: Game settings, cartridge line; $size is a whole number of megabytes. Room: ~32 characters.
jaguar-cartridge-size = Cartucho de { $size } MB
# Context: Error when a file is chosen for a Jaguar BIOS slot it does not fit; $role is the slot name. Room: a paragraph.
jaguar-bios-invalid = Este arquivo não serve como { $role }.
# Context: Launch-failure reason: a firmware file could not be read; $role is the slot name. Room: a paragraph.
jaguar-bios-unreadable = O { -product-name } não conseguiu ler: { $role }. Confira o arquivo em Configurações → BIOS.
# Context: Error: the chosen path is a folder or a device, not a file. Room: a paragraph.
jaguar-bios-not-a-file = O caminho escolhido não é um arquivo.
# Context: BIOS settings row, description of the console boot ROM. Room: one line.
jaguar-bios-boot-detail = Boot ROM do console, 128 KiB: Series K, Model M ou um Stubulator. Com ROM de boot em Automática e nenhum arquivo escolhido ou encontrado, os cartuchos iniciam com a do TopEmu, exceto no modo Hardcore.
# Context: BIOS settings row, description of the DSP wave table ROM. Room: one line.
jaguar-bios-wave-detail = ROM de tabelas de onda do DSP, 4 KiB, necessária para iniciar qualquer jogo de Jaguar.
# Context: BIOS settings row, description of the retail Jaguar CD BIOS. Room: one line.
jaguar-bios-cd-detail = BIOS da unidade de CD de varejo, 256 KiB, necessário para jogos de Jaguar CD.
# Context: BIOS settings row, description of the developer Jaguar CD BIOS. Room: one line.
jaguar-bios-cd-developer-detail = BIOS da unidade de CD de desenvolvimento, 256 KiB, usado quando BIOS do CD está em Desenvolvimento.
# Context: BIOS settings row, description of the Memory Track cartridge image. Room: one line.
jaguar-bios-memory-track-detail = Programa do cartucho de saves Memory Track. Opcional, usado pelo Jaguar CD.
# Context: BIOS settings row status: an optional file that was not chosen. Room: ~28 characters.
jaguar-bios-optional = Opcional · nenhum escolhido
# Context: BIOS settings row status: a required file that was not found. Room: ~28 characters.
jaguar-bios-not-found = Não encontrado
# Context: Launch-failure reason: the disc image lost its session layout. Room: a paragraph.
jaguar-disc-flattened = Esta imagem não preserva as duas sessões de um Jaguar CD, então o console não consegue iniciá-la. É o que acontece com um CHD achatado; use o dump CUE/BIN que o gerou.
# Context: Launch-failure reason: the session layout of the disc image is ambiguous. Room: a paragraph.
jaguar-disc-ambiguous = O layout de sessões desta imagem admite mais de uma leitura. Use um dump CUE/BIN que marque as sessões.
# Context: Launch-failure reason: the session layout of the disc image contradicts its tracks. Room: a paragraph.
jaguar-disc-contradictory = O layout de sessões desta imagem contradiz as faixas. Use um dump verificado do disco.
# Context: Appended to the launch failure of a disc that looks like a plain audio CD. Room: a paragraph.
jaguar-disc-flattened-hint = Se este for um jogo de Jaguar CD, a imagem perdeu o layout de sessões (CHD achatado); use o dump CUE/BIN.
# Context: System name in launch messages, saved games and the library. A product name.
jaguar-console = Jaguar
# Context: System name for a Jaguar with the CD unit. A product name.
jaguar-cd-console = Jaguar CD
# Context: Name of the console's own controller in the controller settings.
jaguar-standard-pad = Controle do Jaguar
# Context: Jaguar controller port device list: nothing is plugged in. Room: one line.
jaguar-port-empty = Nada conectado
# Context: Jaguar controller port device list: four-player adapter. Room: one line.
jaguar-team-tap = Team Tap
# Context: Jaguar controller port device list: spinner controller. Room: one line.
jaguar-rotary = Controle giratório
# Context: Jaguar controller port device list: spinner controller that games can detect. Room: one line.
jaguar-rotary-identified = Controle giratório (detectável)
# Context: Jaguar controller port device list: Atari ST computer mouse with its adapter. Room: one line.
jaguar-mouse-st = Mouse de Atari ST
# Context: Jaguar controller port device list: Amiga computer mouse with its adapter. Room: one line.
jaguar-mouse-amiga = Mouse de Amiga
# Context: Jaguar controller port device list: Amiga computer mouse plugged into an Atari ST mouse adapter. Room: one line.
jaguar-mouse-amiga-st-adapter = Mouse de Amiga no adaptador ST
# Context: Command-line usage printed when the Jaguar options are wrong. Keep every option name as it is.
-jaguar-launch-options = topemu --jaguar --console ARQUIVO --wave ARQUIVO [--cart ARQUIVO] [--boot k|m|stub93|stub94|open|topemu] [--cd ARQUIVO] [--cd-eeprom ARQUIVO] [--memory-track atmel|amd] [--cd-boot retail|developer] [--region ntsc|pal] [--cd-speed native|1x|2x] [--clock-scale 1/1|5/4] [--idle-loop-skip off|on] [--sideload ARQUIVO --sideload-ready 0xPC]
# Context: Jaguar cartridge and CD command-line help. Keep the profile keys literal. The exact-only form is for builds without Fastest.
jaguar-launch-usage = { -jaguar-launch-options } [--execution-profile exact|fast]
    .exact-only = { -jaguar-launch-options } [--execution-profile exact]
# Context: Launch error. $role is the file's purpose, $path its location and $error the system's reason.
jaguar-launch-read = Não foi possível ler { $role } de { $path }. { $error }
# Context: Launch error when the chosen console and expansion ROMs do not belong together. All three values are names.
jaguar-firmware-pairing = { $profile } não pode usar o firmware de console { $console } com a expansão { $expansion }.
# Context: First sentence of the two firmware errors below. $role is the ROM's purpose, $image its name, $length its size.
jaguar-firmware-expected = { $profile } precisa de { $role } ({ $image }, { $length } bytes)
# Context: Launch error when a required ROM was not chosen. $expected is the sentence above.
jaguar-firmware-missing = { $expected }. A imagem não foi fornecida.
# Context: Launch error when a ROM file is not the expected one. $expected is the sentence above, $hash a SHA-1.
jaguar-firmware-mismatch = { $expected }. A imagem fornecida tem { $length } bytes e SHA-1 { $hash }.
# Context: Launch error for every other reason. $error is a technical text in English.
jaguar-start-failed = Não foi possível iniciar o Jaguar. { $error }
# Context: Launch error when the CD unit's EEPROM file has the wrong size.
jaguar-cd-eeprom-size = A imagem da EEPROM do Jaguar CD precisa ter exatamente 128 bytes.
# Context: Launch error for a fixed CD speed. Names the option CD data speed and its value Guest-controlled.
jaguar-cd-speed-unqualified = Uma velocidade fixa de CD exige um firmware de Jaguar CD verificado para isso. Defina Velocidade de dados do CD como Controlada pelo jogo para continuar.
# Context: Message when a saved state does not fit the running game, on any system without its own message. $slot is the slot number. Room: a sentence.
state-machine-mismatch = O slot { $slot } não serve para este jogo como ele está rodando agora. Ele foi salvo com outra versão do jogo, outras configurações da máquina ou uma versão anterior do TopEmu.
# Context: Message when a saved state belongs to another machine setup. $slot is the slot number.
jaguar-state-machine-mismatch = O slot { $slot } exige a placa, o firmware, a mídia e as configurações de máquina originais do Jaguar.
# Context: Message when a saved state needs other save files. EEPROM and Memory Track are save devices.
jaguar-state-save-mismatch = O slot { $slot } exige as imagens de EEPROM e Memory Track do início da sessão original.
# Context: Message when a saved state cannot be read. $slot is the slot number.
jaguar-state-invalid = Não foi possível carregar o slot { $slot }: o estado do Jaguar é inválido ou está danificado.
# Context: Reason why a verified run cannot start: the CD data speed option is changed.
jaguar-claim-cd-speed = Reivindicações de integridade exigem a velocidade de dados do CD controlada pelo jogo.
# Context: Reason why a verified run cannot start: the console clock option is changed.
jaguar-claim-clock-scale = Reivindicações de integridade exigem o clock original do Jaguar.
# Context: Reason why a verified run cannot start: the idle-loop skip option is on.
jaguar-claim-idle-loop = Reivindicações de integridade exigem que o salto de loop ocioso do Jaguar esteja desligado.
# Context: Reason why a verified run cannot start with this firmware and game.
jaguar-claim-unqualified = Esta combinação de firmware e disco ou cartucho do Jaguar ainda não foi verificada para reivindicações de integridade.

## Atari Jaguar, strings from earlier issues of the epic.

# Context: Window and library label of a session running an uploaded homebrew program; $console is the console name. Room: one line.
jaguar-sideload-session = { $console } · programa de desenvolvimento
# Context: Launch-failure reason: RetroAchievements Hardcore mode is on. "Hardcore" is that service's mode name. Room: a paragraph.
jaguar-sideload-integrity = Um programa de desenvolvimento não pode rodar no modo Hardcore do RetroAchievements. Desligue o Hardcore para usá-lo.
# Context: Launch-failure reason for an uploaded Jaguar program file. Room: a paragraph.
jaguar-sideload-too-large = O arquivo executável é grande demais.
# Context: Launch-failure reason. ABS, COFF and JagServer are file format names. Room: a paragraph.
jaguar-sideload-unrecognized = O arquivo não é um executável ABS, COFF ou JagServer.
# Context: Launch-failure reason for an uploaded Jaguar program file. Room: a paragraph.
jaguar-sideload-truncated = O arquivo executável é menor do que o cabeçalho informa.
# Context: Launch-failure reason for an uploaded Jaguar program file. Room: a paragraph.
jaguar-sideload-layout = O executável usa um formato que não é suportado.
# Context: Launch-failure reason. DRAM is the console's main memory. Room: a paragraph.
jaguar-sideload-range = O programa não cabe nos 2 MiB de DRAM do console nem no espaço do cartucho depois do cabeçalho de boot.
# Context: Launch-failure reason for an uploaded Jaguar program file. Room: a paragraph.
jaguar-sideload-entry = O endereço inicial do programa é ímpar ou está fora do programa carregado.
# Context: Launch-failure reason. stub93, stub94 and open are command-line values, never translated. Room: a paragraph.
jaguar-sideload-firmware = Um programa de desenvolvimento precisa de uma boot ROM de desenvolvimento: --boot stub93, stub94 ou open.
# Context: Launch-failure reason. --sideload-ready is a command-line flag, never translated. Room: a paragraph.
jaguar-sideload-ready-pc = O endereço de --sideload-ready precisa ser um endereço par de 24 bits.

## Patches and ROM overlays (ADR-0043). A ROM overlay is a pack that changes
## a cartridge image. Names between ` marks are keys of the pack's manifest.

# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the file is not a patch of a known format. Room: one line.
error-patch-format = O formato do patch não é compatível.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the file is not of the format it was listed as. Room: one line.
error-patch-other-format = O patch não corresponde ao formato indicado.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the patch file is cut short. Room: one line.
error-patch-incomplete = O patch está incompleto.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: damaged data; $reason is a technical detail in English. Room: two lines.
error-patch-invalid = O patch contém dados inválidos ({ $reason }).
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: $feature is a technical feature name in English. Room: two lines.
error-patch-unsupported = O patch usa um recurso não compatível: { $feature }.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the patch points outside the ROM. Room: one line.
error-patch-offset = O patch se refere a uma posição inválida.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the result is over the size limit. Room: one line.
error-patch-too-large = A ROM com o patch é grande demais.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: out of memory. Room: one line.
error-patch-memory = Não há memória suficiente para aplicar este patch.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the ROM has another size than the patch expects. Room: one line.
error-patch-size = O tamanho da ROM não corresponde ao patch.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the patch file is damaged; $algorithm is CRC32 or SHA-1, for example. Room: one line.
error-patch-check-patch = O patch falhou na verificação { $algorithm }.
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the player's ROM is not the one the patch was made for; $algorithm is CRC32 or SHA-1, for example. Room: one line.
error-patch-check-base = Sua ROM não é a que este patch exige (verificação { $algorithm }).
# Context: Patch failure, after 'The patch was not applied.' or a pack's name: the result is wrong; $algorithm is CRC32 or SHA-1, for example. Room: one line.
error-patch-check-result = A ROM com o patch falhou na verificação { $algorithm }.
# Context: ROM overlay failure, after the pack's name and a colon: it is a graphics pack. Room: one line.
error-overlay-graphics = Este é um pacote de gráficos. Ele não altera a ROM.
# Context: ROM overlay failure, after the pack's name and a colon: it changes a disc. Room: one line.
error-overlay-needs-disc = Este overlay é para um disco, não para uma ROM.
# Context: ROM overlay failure, after the pack's name and a colon: $found is the SHA-1 of the player's ROM, $listed the SHA-1s and titles it accepts, separated by commas. Room: a paragraph.
error-overlay-other-rom = Este overlay é para outra ROM. A sua é { $found }. Ele lista: { $listed }.
# Context: ROM overlay failure, after the pack's name and a colon: a change is past the end of the ROM. $path is a file, $line a line of pack.toml, $end and $length hexadecimal positions. Room: a paragraph.
error-overlay-past-end = { $path } (linha { $line }) termina em { $end }, depois do fim da ROM ({ $length }). Defina `grow = true` em `[overlay]` para aumentar a ROM.
# Context: ROM overlay failure, after the pack's name and a colon: one patch file of the pack failed. $path is the file, $reason one of the patch failures above. Room: a paragraph.
error-overlay-patch = Não é possível aplicar { $path }. { $reason }
# Context: ROM overlay failure, after the pack's name and a colon: $system is a console's name. Room: two lines.
error-overlay-not-mega-drive = `md-checksum` é para cartuchos de Mega Drive. Esta ROM inicia como { $system }.
# Context: ROM overlay failure, after the pack's name and a colon: the ROM file is in a format of a copier. Room: two lines.
error-overlay-not-plain = `md-checksum` exige uma imagem de ROM simples. Esta é intercalada, tem bytes trocados ou um cabeçalho de copiador.
# Context: ROM overlay failure, after the pack's name and a colon: $length is the size of the result in bytes. Room: two lines.
error-overlay-no-checksum = `md-checksum` exige um tamanho par e espaço para o cabeçalho do cartucho. O resultado tem { $length } bytes.
# Context: ROM overlay failure, after the pack's name and a colon: $expected and $found are SHA-1 checksums. Room: a paragraph.
error-overlay-other-result = O resultado não é o que este overlay espera. A ROM ou os arquivos do pacote mudaram. Esperado: { $expected }; obtido: { $found }.

## Media attached to a game (ADR-0066).

# Context: Launch-failure reason: media attached to this game were not found; $media lists them, each on its own line as error-attached-medium. Buttons: error-action-choose-attached and error-action-start-without. Room: a paragraph and the list.
error-attached-missing =
    Este jogo foi configurado com mídias que não estão na biblioteca:
    { $media }
    Escolha o arquivo ou inicie sem ele. Iniciar sem ele esvazia o slot.
# Context: One medium in error-attached-missing; $slot is the slot's name, $size a plain number, $digest hexadecimal, $scheme tells a SHA-256 of the whole file from a fingerprint of a disc. Room: two lines.
error-attached-medium = { $slot }, { $size } bytes, { $scheme ->
        [fingerprint] impressão digital
       *[sha256] SHA-256
    } { $digest }
# Context: Launch-failure reason: the stored setting that says what is in this slot cannot be read; $slot is the slot's name. Room: a paragraph.
error-attached-unreadable = Não foi possível ler o ajuste de “{ $slot }”. Escolha de novo o que há nele na página do jogo.
# Context: Launch-failure dialog button: open a file dialog for the missing medium. Room: ~20 characters.
error-action-choose-attached = Escolher o arquivo…
# Context: Launch-failure dialog button: empty the slot and start the game. Room: ~20 characters.
error-action-start-without = Iniciar sem ele

## Firmware catalogue (ADR-0091). A family's machine, model, role and revision names are in its own file.

# Context: A console in the firmware messages below: $machine is a brand such as “Pippin”, $model a model such as “Atmark”, $region a place such as “Japan”. Room: ~40 characters.
error-firmware-catalogue-board = { $machine } { $model } ({ $region })
# Context: Takes the place of $revision in the firmware messages below when no revision was chosen. Room: ~30 characters.
error-firmware-catalogue-any-revision = qualquer revisão conhecida
# Context: Launch-failure reason: a firmware file is missing; $board is error-firmware-catalogue-board, $role a part of the firmware such as “lane 4”, $revision a revision such as “ROM 1.0”. Room: a paragraph.
error-firmware-catalogue-missing = { $board } precisa de { $role } para { $revision }. Adicione o arquivo que falta em Configurações → BIOS.
# Context: Launch-failure reason: the firmware files belong to different revisions; $board is error-firmware-catalogue-board, $role a part of the firmware such as “lane 4”, $revision a revision such as “ROM 1.0”, $other the revision of the file that was found. Room: a paragraph.
error-firmware-catalogue-conflict = { $board } precisa de { $role } para { $revision }, mas o arquivo encontrado é de { $other }. Não é possível misturar arquivos de revisões diferentes. Adicione o arquivo correto em Configurações → BIOS.
# Context: Launch-failure reason: the file chosen for a part of the firmware is another one; $board is error-firmware-catalogue-board, $role a part of the firmware such as “lane 4”, $revision a revision such as “ROM 1.0”. Room: a paragraph.
error-firmware-catalogue-mismatch = { $board } não pode usar o arquivo escolhido para { $role }: ele não é o de { $revision }. Escolha o arquivo correto em Configurações → BIOS.
# Context: Launch-failure reason: a file was chosen for a part that this revision does not have; $board is error-firmware-catalogue-board, $role a part of the firmware such as “lane 4”, $revision a revision such as “ROM 1.0”. Room: a paragraph.
error-firmware-catalogue-unknown-role = { $board } não tem lugar para { $role } com { $revision }. Remova esse arquivo em Configurações → BIOS.
# Context: Launch-failure reason: the console cannot use the chosen firmware; $board is error-firmware-catalogue-board, $revision a revision such as “ROM 1.0”. Room: a paragraph.
error-firmware-catalogue-unsupported = { $board } não pode iniciar com { $revision }. Escolha outra revisão e confira os arquivos dela em Configurações → BIOS.
# Context: Launch-failure reason: the program's own firmware list is wrong, not the player's files; $board is error-firmware-catalogue-board, $revision a revision such as “ROM 1.0”. Room: a paragraph.
error-firmware-catalogue-invalid = O { -product-name } tem uma entrada de firmware errada para { $board }, { $revision }. Seus arquivos em Configurações → BIOS não são a causa. Copie os detalhes e relate o problema.
# Context: Region of a console, $region in error-firmware-catalogue-board. Room: ~20 characters.
firmware-region-japan = Japão
# Context: Region of a console, $region in error-firmware-catalogue-board. Room: ~20 characters.
firmware-region-usa = EUA
# Context: Region of a console, $region in error-firmware-catalogue-board. Room: ~20 characters.
firmware-region-europe-canada = Europa e Canadá
