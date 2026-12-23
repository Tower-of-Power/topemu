# SPDX-License-Identifier: MPL-2.0

# Context: Launch-failure reason: a .jag, .abs or .cof file whose contents are not a Jaguar program. ABS, COFF and JagServer are file formats. Room: a paragraph.
error-not-jaguar = Este arquivo não é do Jaguar. O { -product-name } esperava uma imagem de cartucho (.j64, .jag ou .rom) ou um executável ABS, COFF ou JagServer. Se você sabe que é um cartucho de Jaguar, escolha o sistema do cartucho e abra-o de novo.
# Context: Game details and settings, cartridge line, for an image without its first 8 KiB; $size is in megabytes. Room: ~40 characters.
jaguar-headerless-size = Cartucho de { $size } MB sem cabeçalho
# Context: Game details and settings, cartridge line, for a program file; $format is ABS, COFF or JagServer. Room: ~32 characters.
jaguar-executable = Executável { $format }
# Context: Launch-failure reason: an executable or headerless image without a development boot ROM. $newer and $older each name a boot ROM and the start of its SHA-1, $folder is a path. Room: a paragraph.
jaguar-need-development-boot = Este arquivo só inicia com uma boot ROM de desenvolvimento do Jaguar, e nenhuma foi encontrada. Coloque { $newer } ou { $older } na pasta de BIOS: { $folder }. A boot ROM normal do console não consegue iniciá-lo.

# Context: Jaguar General tab (advanced), the execution profile. Room: ~24 characters.
option-jag-execution-profile = Perfil de execução
    .help = Play é mais rápido e indicado para jogar. Exact segue a temporização do hardware passo a passo, é bem mais lento e é necessário para o depurador de temporização e as validações de integridade. A escolha vale ao abrir o jogo.
# Context: Execution profile choice, also shown in the board's status detail.
option-jag-execution-profile-exact = Exact
# Context: Execution profile choice, also shown in the board's status detail.
option-jag-execution-profile-play = Play

# Context: An integrity claim was attempted while running the Play profile.
jaguar-claim-play = As validações de integridade exigem o perfil Exact do Jaguar.
# Context: A savestate needs a different execution profile. The slot is a number.
jaguar-state-requires-exact = O slot { $slot } exige o perfil Exact do Jaguar. Selecione Exact e abra o jogo novamente.
# Context: A savestate needs the Play schedule. The slot is a number.
jaguar-state-requires-play = O slot { $slot } exige o perfil Play do Jaguar. Selecione Play e abra o jogo novamente.

# Context: A timing debugger command was refused in the Play profile.
jaguar-debugger-requires-exact = No Jaguar, Play agrupa a temporização. Selecione Exact e abra o jogo novamente para usar os controles de temporização.

# Context: A savestate requires the older Play build that created it. The slot is a number.
jaguar-state-requires-older-play = O slot { $slot } exige a versão anterior que o salvou com o perfil Play do Jaguar.
