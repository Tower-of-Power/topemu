# SPDX-License-Identifier: MPL-2.0
### Brazilian Portuguese (pt-BR) translation of locales/en-US/channelf.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: BIOS page and launch-failure text: name of the first of the two system ROM chips of the Channel F. Room: ~40 characters.
settings-bios-slot-channelf-1 = Primeira ROM de firmware do Channel F
# Context: BIOS page and launch-failure text: name of the second of the two system ROM chips of the Channel F. Room: ~40 characters.
settings-bios-slot-channelf-2 = Segunda ROM de firmware do Channel F
# Context: One ROM chip in error-channelf-firmware-missing and error-channelf-firmware-unusable; $slot is the slot's name, $size is a plain number, $images holds chip names with their SHA-1, separated by slashes: any one of them will do. Room: a line.
error-channelf-firmware-image = { $slot }, { $size } bytes: { $images }
# Context: Launch-failure reason: one or both of the Channel F's ROM images were not found; $images lists them, each as error-channelf-firmware-image. Room: a paragraph.
error-channelf-firmware-missing = Os jogos de Channel F precisam das duas imagens de ROM do console. Imagens não encontradas: { $images }. Adicione-as em Configurações → BIOS.
# Context: Launch-failure reason: the file chosen for a Channel F ROM slot cannot be used; $image is error-channelf-firmware-image and $detail a technical sentence. Room: a paragraph.
error-channelf-firmware-unusable = O arquivo escolhido para esta imagem de ROM do Channel F não pode ser usado: { $image }. Escolha o correto em Configurações → BIOS. { $detail }
# Context: Launch-failure reason: the cartridge file holds no program. Room: a paragraph.
error-channelf-cart-empty = Este arquivo não contém nenhum programa de cartucho.
# Context: Launch-failure reason: the cartridge file is longer than any Channel F cartridge can be. Room: a paragraph.
error-channelf-cart-size = Este arquivo é grande demais para um cartucho de Channel F.
# Context: Launch-failure reason: a cartridge file in the .chf container ends too early or contradicts itself. Room: a paragraph.
error-channelf-cart-damaged = Este arquivo de cartucho está danificado ou incompleto.
# Context: Launch-failure reason: the .chf file asks for a cartridge board, a chip or a format version that TopEmu does not know. Room: a paragraph.
error-channelf-cart-board = Este arquivo de cartucho pede uma placa de cartucho que não é emulada.
# Context: Library, title of the Fairchild Channel F with no cartridge in it: the two games in its firmware. The names are those of the games: keep them. Room: ~60 characters, cut at the end if longer.
game-channelf-empty = Jogos do console: Tennis, Hockey

# Context: Channel F General tab, board and television standard. Room: ~24 characters.
option-channelf-model = Console
    .help = O System II requer o SL90025.
# Context: Original console, product name. Room: ~32 characters.
option-channelf-model-ntsc = Channel F (NTSC)
# Context: Second console, product name. Room: ~32 characters.
option-channelf-model-system2 = Channel F System II (NTSC)
# Context: First PAL model. Room: ~32 characters.
option-channelf-model-pal = Primeira geração (PAL)
# Context: Second PAL model. Room: ~32 characters.
option-channelf-model-pal2 = Segunda geração (PAL)
# Context: BIOS page, accepted first firmware chip. Room: a line.
settings-bios-detail-channelf-1 = Use o SL31253 ou o SL90025. O System II requer o SL90025.
# Context: BIOS page, shared second firmware chip. Room: a line.
settings-bios-detail-channelf-2 = Todos os modelos exigem o SL31254.
# Context: BIOS page, incompatible first chip selected. Room: a line.
settings-bios-channelf-system2 = O System II requer o SL90025.
# Context: Reason a RAM cheat cannot be enabled on this Channel F cartridge. Room: two lines.
cheats-channelf-unmounted = Este cartucho não tem RAM gravável nesse endereço.
