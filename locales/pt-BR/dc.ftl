# SPDX-License-Identifier: MPL-2.0
### Text specific to the Sega Dreamcast.

# Context: BIOS page and launch-failure text: name of the Sega Dreamcast 2 MiB boot ROM. Room: ~40 characters.
settings-bios-slot-dc-boot = ROM de boot do Dreamcast
# Context: Launch-failure reason: the Sega Dreamcast boot ROM was not found; $slot is its name, $size is a plain number and $sha1 lists the SHA-1 digests of all accepted versions, 40 characters each. Room: a paragraph.
error-dc-firmware-missing = Este disco precisa da ROM de boot do console, que não foi encontrada: { $slot }, { $size } bytes, com um destes digests SHA-1: { $sha1 }. Adicione em Configurações → BIOS.
# Context: Launch-failure reason: the file chosen for the Dreamcast boot ROM cannot be used; $slot, $size and $sha1 as in error-dc-firmware-missing, $detail is a technical sentence. Room: a paragraph.
error-dc-firmware-unusable = O arquivo escolhido para { $slot } não pode ser usado. Ele precisa ter { $size } bytes e um destes digests SHA-1: { $sha1 }. Escolha o arquivo correto em Configurações → BIOS. { $detail }
# Context: Launch-failure reason: the console was asked to start without a disc. Room: a paragraph.
error-dc-no-disc = O Dreamcast inicia com um disco. Abra uma imagem de disco.
# Context: Launch-failure reason: a numbered set or a playlist of Dreamcast discs has a disc of another console. Room: a paragraph.
error-dc-disc-foreign = Um disco deste conjunto pertence a outro sistema.
# Context: Dreamcast setting: the console region. Automatic follows the disc and defaults to North America. Room: ~28 characters.
option-dc-region = Região do console
    .help = A opção automática usa a região do disco quando disponível. Caso contrário, usa a América do Norte. As alterações valem a partir da próxima vez que o jogo iniciar.
# Context: Dreamcast console region choice: follows the disc's IP.BIN area symbols. Room: ~28 characters.
option-dc-region-auto = Automático
# Context: Dreamcast console region choice. Room: ~28 characters.
option-dc-region-japan = Japão
# Context: Dreamcast console region choice: the United States and Canada. Room: ~28 characters.
option-dc-region-usa = América do Norte
# Context: Dreamcast console region choice: Europe, with a 50 Hz picture. Room: ~28 characters.
option-dc-region-europe = Europa
# Context: Dreamcast setting: the video cable wired to the console. Room: ~28 characters.
option-dc-cable = Cabo de vídeo
    .help = O cabo de vídeo ligado ao console. VGA seleciona varredura progressiva 480p; alguns títulos exigem composto ou RGB. Passa a valer na próxima vez que o jogo iniciar.
# Context: Dreamcast video cable choice: standard composite video. Room: ~28 characters.
option-dc-cable-composite = Composto
# Context: Dreamcast video cable choice: RGB SCART video. Room: ~28 characters.
option-dc-cable-rgb = RGB
# Context: Dreamcast video cable choice: VGA 480p video. Room: ~28 characters.
option-dc-cable-vga = VGA
# Context: Saves tab. Console settings shared across games in the same region and video standard. Room: ~30 characters.
console-memory-dc-flash = Flash do console
# Context: Dreamcast switch for the default VMU in the first socket of controller A. Room: ~30 characters.
option-dc-vmu-a1 = Unidade de memória em A1
    .help = Todos os jogos compartilham uma unidade de memória no primeiro encaixe do controle A. Desative-a para carregar estados salvos com o encaixe vazio. Reinicie o jogo para aplicar as alterações.
