# SPDX-License-Identifier: MPL-2.0
### Brazilian Portuguese (pt-BR) translation of locales/en-US/psx.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: BIOS page and launch-failure text: name of the PlayStation system ROM for consoles sold in Japan. Room: ~40 characters.
settings-bios-slot-psx-bios-japan = BIOS do PlayStation · Japão
# Context: BIOS page and launch-failure text: name of the PlayStation system ROM for consoles sold in North America. Room: ~40 characters.
settings-bios-slot-psx-bios-usa = BIOS do PlayStation · América do Norte
# Context: BIOS page and launch-failure text: name of the PlayStation system ROM for consoles sold in Europe. Room: ~40 characters.
settings-bios-slot-psx-bios-europe = BIOS do PlayStation · Europa
# Context: Launch-failure reason: the system ROM of the console's region was not found; $slot is its name, $size is a plain number and $sha1 lists the SHA-1 digests of all accepted versions, 40 characters each. Room: a paragraph.
error-psx-firmware-missing = Este disco precisa da BIOS do próprio console, que não foi encontrada: { $slot }, { $size } bytes, com um destes SHA-1: { $sha1 }. Adicione-a em Configurações → BIOS.
# Context: Launch-failure reason: the file chosen for the PlayStation system ROM cannot be used; $slot, $size and $sha1 as in error-psx-firmware-missing, $detail is a technical sentence. Room: a paragraph.
error-psx-firmware-unusable = O arquivo escolhido para { $slot } não pode ser usado. Ele precisa ter { $size } bytes e um destes SHA-1: { $sha1 }. Escolha o correto em Configurações → BIOS. { $detail }
# Context: Launch-failure reason: the console was asked to start without a disc. Room: a paragraph.
error-psx-no-disc = O PlayStation inicia com um disco. Abra uma imagem de disco.
# Context: Launch-failure reason: a numbered set or a playlist of PlayStation discs has a disc of another console. Room: a paragraph.
error-psx-disc-foreign = Um disco deste conjunto é de outro sistema.
# Context: PlayStation setting: the sales region of the console. Room: ~28 characters.
option-psx-region = Região do console
    .help = A região do console. Um console só roda os discos da sua própria região. Cada região precisa da sua própria BIOS. Muda na próxima vez que o jogo começar.
# Context: PlayStation console region choice: the region that the disc names. Room: ~28 characters.
option-psx-region-auto = Automática
# Context: PlayStation console region choice. Room: ~28 characters.
option-psx-region-japan = Japão
# Context: PlayStation console region choice: the United States and Canada. Room: ~28 characters.
option-psx-region-usa = América do Norte
# Context: PlayStation console region choice: Europe, with a 50 Hz picture. Room: ~28 characters.
option-psx-region-europe = Europa
# Context: PlayStation: name of a memory card slot on the console. Room: ~28 characters.
memory-card-slot-psx-1 = Slot de cartão de memória 1
# Context: PlayStation: name of a memory card slot on the console. Room: ~28 characters.
memory-card-slot-psx-2 = Slot de cartão de memória 2
# Context: PlayStation Video tab (advanced), how interlaced pictures are shown. Room: ~24 characters.
option-psx-interlace = Apresentação entrelaçada
    .help = Weave junta dois campos em uma imagem mais nítida e mostra serrilhado em movimento. Bob e Campo único mostram cada campo separadamente.
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-psx-interlace-bob = Bob
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-psx-interlace-weave = Weave
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-psx-interlace-single = Campo único

# Context: Console firmware machine in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-machine-psx = PlayStation
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-psx-retail = modelo comercial
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-psx-north-america = América do Norte
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-psx-europe = Europa
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-psx-psx-bios-japan = a BIOS do sistema
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-psx-psx-bios-usa = a BIOS do sistema
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-psx-psx-bios-europe = a BIOS do sistema
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-1-0 = a versão 1.0
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-1-1 = a versão 1.1
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-2-0 = a versão 2.0
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-2-1 = a versão 2.1
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-2-2 = a versão 2.2
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-3-0 = a versão 3.0
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-4-0 = a versão 4.0
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-4-1 = a versão 4.1
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-4-3 = a versão 4.3
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-4-4 = a versão 4.4
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-4-5 = a versão 4.5
