# SPDX-License-Identifier: MPL-2.0
### Mega Drive family: Mega Drive, Mega CD, 32X, 32X CD and Mega LD.

## Console.

# Context: Mega Drive General tab, the region of the console the game runs on. Room: ~24 characters.
option-md-region = Região
    .help = O console em que o jogo roda. Automática lê a região do jogo e prefere EUA, depois Japão, depois Europa quando o jogo aceita várias. Europa roda a 50 Hz; as outras, a 60 Hz.
# Context: Region choice; the game decides. Room: ~32 characters.
option-md-region-auto = Automática
# Context: Region choice Automatic, once the game's region is known; it is named in brackets. Room: ~32 characters.
option-md-region-auto-for-japan = Automática (Japão)
# Context: Region choice Automatic, once the game's region is known; it is named in brackets. Room: ~32 characters.
option-md-region-auto-for-usa = Automática (EUA)
# Context: Region choice Automatic, once the game's region is known; it is named in brackets. Room: ~32 characters.
option-md-region-auto-for-europe = Automática (Europa)
# Context: Region choice, a Japanese console. Room: ~32 characters.
option-md-region-japan = Japão
# Context: Region choice, a console of the Americas. Room: ~32 characters.
option-md-region-usa = EUA
# Context: Region choice, a European console. Room: ~32 characters.
option-md-region-europe = Europa

# Context: Mega Drive General tab (advanced), which market's console board is emulated. Room: ~24 characters.
option-md-board = Placa do console
    .help = Define se os jogos veem um console japonês ou de exportação. Mude só para uma combinação que Região não oferece, como um console japonês a 50 Hz, que não tem Mega CD.
# Context: Console board choice; the board follows the Region option. Room: ~32 characters.
option-md-board-region = Acompanhar a região
# Context: Console board choice; Export means a console sold outside Japan. Room: ~32 characters.
option-md-board-export = Exportação
# Context: Console board choice; a console sold in Japan. Room: ~32 characters.
option-md-board-domestic = Japonesa

# Context: Mega Drive General tab, the clock of the main processor (an enhancement). "Strict video" is the option of that name. Room: ~24 characters.
option-md-m68k-clock = Multiplicador do 68000
    .help = Roda o processador principal do Mega Drive mais rápido que o hardware real. Pode eliminar lentidão em cenas carregadas. Vídeo e som mantêm a velocidade real. Não é preciso; alguns jogos podem se comportar mal. Só para cartuchos de Mega Drive: não tem efeito com “Vídeo estrito” nem em jogos de Mega CD e 32X.
# Context: 68000 clock choice, a percentage of the real clock. Room: ~32 characters.
option-md-m68k-clock-100 = 100% (hardware)
# Context: 68000 clock choice, a percentage of the real clock. Room: ~32 characters.
option-md-m68k-clock-150 = 150%
# Context: 68000 clock choice, a percentage of the real clock. Room: ~32 characters.
option-md-m68k-clock-200 = 200%

## Saved states.

# Context: Message when a saved state belongs to a console of another region or with other settings. "Region" is the option of that name. $slot is the slot number.
md-state-machine-mismatch = O slot { $slot } foi salvo em outro console. Escolha a Região e as configurações do console usadas quando ele foi salvo e inicie o jogo de novo.

## Mega CD BIOS.

# Context: Game settings, General tab: the BIOS of a Mega CD game on an American console. Room: ~32 characters.
option-mega-cd-usa = BIOS do Mega CD · EUA
    .help = A BIOS com que este jogo inicia. Enquanto você não escolher uma, vale a das configurações do Mega CD para todos os jogos.
# Context: Game settings, General tab: the BIOS of a Mega CD game on a European console. Room: ~32 characters.
option-mega-cd-europe = BIOS do Mega CD · Europa
    .help = A BIOS com que este jogo inicia. Enquanto você não escolher uma, vale a das configurações do Mega CD para todos os jogos.
# Context: Game settings, General tab: the BIOS of a Mega CD game on a Japanese console. Room: ~32 characters.
option-mega-cd-japan = BIOS do Mega CD · Japão
    .help = A BIOS com que este jogo inicia. Enquanto você não escolher uma, vale a das configurações do Mega CD para todos os jogos.
# Context: BIOS settings, quiet line under the first Mega CD BIOS menu: how the choice Automatic works. Room: two lines.
md-bios-rule = Automática usa a melhor BIOS verificada da pasta para cada região: primeiro Model 1, depois Model 2. Outros modelos e arquivos não verificados só são usados se escolhidos.
# Context: Mega CD BIOS menu, the automatic choice. $image names the BIOS it picks, such as Sega CD (USA) (Rev B) · Model 1. Room: ~48 characters.
md-bios-automatic = Automática ({ $image })
# Context: Mega CD BIOS menu, the automatic choice when the BIOS folder has no BIOS it can pick. Room: ~48 characters.
md-bios-automatic-none = Automática (nenhuma encontrada)
# Context: Mega CD BIOS menu, a file of the right size that TopEmu does not recognise. $file is its name, $hash the start of its SHA-1. Room: ~48 characters.
md-bios-unverified = Não verificada · { $file } · SHA-1 { $hash }
# Context: Mega CD BIOS menu, a game's chosen BIOS that is no longer in the folder. $hash is the start of its SHA-1. Room: ~48 characters.
md-bios-missing = Ausente · SHA-1 { $hash }
# Context: Mega CD BIOS menu of a game: the file chosen for all games cannot be used. $file is its name. Room: ~48 characters.
md-bios-unusable = Indisponível · { $file }
# Context: Launch error when the BIOS chosen for one game is gone. $hash is the start of its SHA-1.
md-bios-missing-for-game = A BIOS do Mega CD escolhida para este jogo (SHA-1 { $hash }) não foi encontrada. Coloque-a de volta na pasta de BIOS ou escolha outra nas configurações do jogo.
# Context: BIOS settings row status: files were found, but none that is picked automatically. Room: one line.
md-bios-choose = Escolha uma BIOS · Nenhuma pode ser escolhida automaticamente
# Context: BIOS settings, accessible name of the menu of Mega CD BIOS images. $slot is the row's name. Read by screen readers only.
settings-bios-image-for = { $slot }: versão

## Moved Mega CD disc.

# Context: Launch-failure dialog, primary button when the Mega CD disc paired with a 32X cartridge is gone: looks for the disc in the library by its content. Room: ~20 characters.
md-find-disc = Procurar
# Context: Dialog title while the library is searched for a moved Mega CD disc.
md-find-disc-title = Procurando o disco de Mega CD
# Context: Progress of the search for a moved Mega CD disc. $title is the game, $image the number of the disc image being read, $images how many there are, $percent how much of this one is read. Room: one line.
md-find-disc-progress = { $title } · Imagem de disco { $image } de { $images } · { $percent }%
# Context: Notice after a moved Mega CD disc is found. $files are the paths now used.
md-find-disc-found = Disco de Mega CD encontrado: { $files }

## A disc on a Mega CD whose program looks for a 32X.

# Context: Notice, the disc starts again on the 32X CD, or a dialog names the missing firmware. Mega CD, 32X and 32X CD are system names. Room: one line, ~70 characters.
md-disc-x32-detected = Este disco procura um 32X. De agora em diante ele inicia no 32X CD.
# Context: Notice well into a game on the Mega CD. The quoted names are library-disc-system and library-disc-use-32x-cd. Room: two lines.
md-disc-x32-late = Este disco também procura um 32X. Para jogar com ele, escolha “Usar 32X CD” em “Sistema do disco”, nos detalhes do jogo.

## Mega EverDrive PRO.

# Context: Game settings, disc-first 32X CD. Label for a shared battery slot.
md-pro-battery = Bateria compartilhada (16 MiB)
# Context: Why the battery is shared and what write protection covers.
md-pro-battery-help = Jogos que usam o mesmo slot compartilham os dados salvos. A proteção contra gravação impede que este jogo os altere.
# Context: Game settings, heading above the virtual card folder.
md-pro-sd = Cartão SD virtual do Mega EverDrive PRO
# Context: Button to open the system folder picker.
md-pro-sd-choose = Escolher pasta…
# Context: Button to remove this game’s override without deleting files.
md-pro-sd-clear = Limpar seleção de pasta
# Context: TOP_PRO_SD is the literal name of an environment variable.
md-pro-sd-fallback = Se o jogo não tiver uma pasta definida, o cartão usará TOP_PRO_SD, se disponível.
# Context: Virtual card limits and saved state compatibility.
md-pro-sd-help = Escolha uma pasta com até 64 arquivos e no máximo 16 MiB no total. Os estados salvos exigem os mesmos nomes e conteúdos dos arquivos.
# Context: Dialog title above the path and technical error.
md-pro-sd-error = Não foi possível definir a pasta do SD virtual
# Context: Saved state refused. $slot is the saved state slot number.
md-pro-state-mismatch = O slot { $slot } exige o mesmo cartão SD virtual do Mega EverDrive PRO. Restaure o conteúdo original da pasta, confira a pasta nas configurações do jogo e reinicie o jogo.
# Context: An invalid battery slot in the game settings file. Also shown in the slot menu.
md-pro-slot-invalid = Slot de bateria inválido. Escolha um slot de 1 a 9.

# Context: Notice when opening the 32X CD debugger with a lighter profile.
md-32xcd-debugger-profile = O depurador do 32X CD exige o perfil Preciso. Selecione Preciso nas configurações do jogo e abra o disco novamente.
# Context: Detail explaining the 32X CD launch refusal.
md-32xcd-strict-profile = Vídeo estrito exige o perfil Preciso.
# Context: Launch refusal detail for a CartFX-HUR board that needs the Fastest schedule.
md-cartfx-requires-play = O CartFX-HUR exige uma versão compatível com o perfil Mais rápido e com Vídeo estrito desativado.
# Context: Launch refusal for a Mega EverDrive PRO graphics accelerator.
md-pro-requires-play = O acelerador gráfico PRO exige uma versão compatível com o perfil Mais rápido e com Vídeo estrito desativado.
# Context: Launch refusal for the live Irem M92 board on 32X.
md-m92-requires-play = O Irem M92 em tempo real exige uma versão compatível com o perfil Mais rápido do 32X e com Vídeo estrito desativado.

# Context: Mega Drive Audio tab, the on/off switch for the console output filter. Room: ~24 characters.
option-md-board-filter = Filtro da placa
    .help = Usa o filtro passa-baixas medido no console selecionado. Desative para ouvir a mixagem sem filtro.
# Context: Mega Drive Audio tab, console model used by the Custom mix. Room: ~24 characters.
option-md-custom-board = Modelo do filtro
    .help = O perfil personalizado começa com o filtro do perfil de mixagem anterior. Trocar de modelo mantém as configurações de volume.
