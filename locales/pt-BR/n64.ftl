# SPDX-License-Identifier: MPL-2.0
### Brazilian Portuguese (pt-BR) translation of locales/en-US/n64.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: BIOS page and launch-failure text: name of the boot ROM image of a Nintendo 64 for the NTSC television standard, used in Japan and North America. Room: ~40 characters.
settings-bios-slot-n64-pif-ntsc = ROM de inicialização do Nintendo 64, NTSC
# Context: BIOS page and launch-failure text: name of the boot ROM image of a Nintendo 64 for the PAL television standard, used in Europe and Australia. Room: ~40 characters.
settings-bios-slot-n64-pif-pal = ROM de inicialização do Nintendo 64, PAL
# Context: BIOS page and launch-failure text: name of the boot ROM image of a Nintendo 64 for the PAL-M television standard, used in Brazil. Room: ~40 characters.
settings-bios-slot-n64-pif-mpal = ROM de inicialização do Nintendo 64, PAL-M
# Context: One ROM image in error-n64-boot-rom-needed and error-n64-boot-rom-unusable; $slot is the slot's name, $size is a plain number, $sha1 the digest. Room: a line.
error-n64-boot-rom-image = { $slot }, { $size } bytes, SHA-1 { $sha1 }
# Context: Launch-failure reason: this cartridge reads a part of the console's boot ROM, so it does not start without the image; $image is error-n64-boot-rom-image. Room: a paragraph.
error-n64-boot-rom-needed = Este cartucho não inicia sem a ROM de inicialização do console: { $image }. Com ela, o cartucho inicia como no console. Adicione-a em Configurações → BIOS.
# Context: Launch-failure reason: the file chosen for a Nintendo 64 boot ROM slot cannot be used; $image is error-n64-boot-rom-image and $detail a technical sentence. Room: a paragraph.
error-n64-boot-rom-unusable = O arquivo escolhido para esta ROM de inicialização do Nintendo 64 não pode ser usado: { $image }. Escolha o correto em Configurações → BIOS. { $detail }
# Context: Launch-failure reason: the console checks the start of a cartridge with a chip in it, and no known chip accepts this one. Damaged files and some homebrew have this problem. Room: a paragraph.
error-n64-boot-code = Nenhum chip conhecido de cartucho de Nintendo 64 aceita o início deste programa, então um console não o iniciaria. O arquivo pode estar danificado ou alterado.
# Context: Launch-failure reason: the file is too short to be a Nintendo 64 cartridge; $size is the size in bytes as plain digits. Room: a paragraph.
error-n64-cart-size = Este arquivo tem { $size } bytes, pouco demais para um cartucho de Nintendo 64.
# Context: Name of a control of the Nintendo 64 controller: its stick, moved sideways. Room: ~28 characters.
control-n64-controller-stick-x = Alavanca, esquerda e direita
# Context: Name of a control of the Nintendo 64 controller: its stick, moved up or down. Room: ~28 characters.
control-n64-controller-stick-y = Alavanca, cima e baixo
# Context: Name of a control of the Nintendo 64 controller: the yellow C button that points up. Room: ~28 characters.
control-n64-controller-c-up = C para cima
# Context: Name of a control of the Nintendo 64 controller: the yellow C button that points down. Room: ~28 characters.
control-n64-controller-c-down = C para baixo
# Context: Name of a control of the Nintendo 64 controller: the yellow C button that points left. Room: ~28 characters.
control-n64-controller-c-left = C para a esquerda
# Context: Name of a control of the Nintendo 64 controller: the yellow C button that points right. Room: ~28 characters.
control-n64-controller-c-right = C para a direita
# Context: Name of a control of the Nintendo 64 controller: the direction pad (called Control Pad), pressed up. Room: ~28 characters.
control-n64-controller-up = Direcional para cima
# Context: Name of a control of the Nintendo 64 controller: the direction pad (called Control Pad), pressed down. Room: ~28 characters.
control-n64-controller-down = Direcional para baixo
# Context: Name of a control of the Nintendo 64 controller: the direction pad (called Control Pad), pressed left. Room: ~28 characters.
control-n64-controller-left = Direcional para a esquerda
# Context: Name of a control of the Nintendo 64 controller: the direction pad (called Control Pad), pressed right. Room: ~28 characters.
control-n64-controller-right = Direcional para a direita
# Context: Name of the reset button on the front of the Nintendo 64 console. Room: ~28 characters.
control-n64-console-reset = Reset
# Context: Nintendo 64 setting: what is plugged into controller port 1. Controller Pak and Rumble Pak are product names. Room: ~28 characters.
option-n64-port1 = Porta de controle 1
    .help = O que está conectado a esta porta. Um Controller Pak guarda saves; cada porta tem o seu próprio Controller Pak, o mesmo para todos os jogos. Um Rumble Pak faz o controle vibrar.
# Context: Nintendo 64 controller port 1 choice: nothing is plugged in. Room: ~28 characters.
option-n64-port1-nothing = Desconectado
# Context: Nintendo 64 controller port 1 choice: a controller with nothing in its slot. Room: ~28 characters.
option-n64-port1-controller = Controle
# Context: Nintendo 64 controller port 1 choice: a controller with a memory card (Controller Pak) in its slot. Room: ~28 characters.
option-n64-port1-controller-pak = Controle com Controller Pak
# Context: Nintendo 64 controller port 1 choice: a controller with a vibration motor (Rumble Pak) in its slot. Room: ~28 characters.
option-n64-port1-rumble-pak = Controle com Rumble Pak
# Context: Nintendo 64 setting: what is plugged into controller port 2. Controller Pak and Rumble Pak are product names. Room: ~28 characters.
option-n64-port2 = Porta de controle 2
    .help = O que está conectado a esta porta. Um Controller Pak guarda saves; cada porta tem o seu próprio Controller Pak, o mesmo para todos os jogos. Um Rumble Pak faz o controle vibrar.
# Context: Nintendo 64 controller port 2 choice: nothing is plugged in. Room: ~28 characters.
option-n64-port2-nothing = Desconectado
# Context: Nintendo 64 controller port 2 choice: a controller with nothing in its slot. Room: ~28 characters.
option-n64-port2-controller = Controle
# Context: Nintendo 64 controller port 2 choice: a controller with a memory card (Controller Pak) in its slot. Room: ~28 characters.
option-n64-port2-controller-pak = Controle com Controller Pak
# Context: Nintendo 64 controller port 2 choice: a controller with a vibration motor (Rumble Pak) in its slot. Room: ~28 characters.
option-n64-port2-rumble-pak = Controle com Rumble Pak
# Context: Nintendo 64 setting: what is plugged into controller port 3. Controller Pak and Rumble Pak are product names. Room: ~28 characters.
option-n64-port3 = Porta de controle 3
    .help = O que está conectado a esta porta. Um Controller Pak guarda saves; cada porta tem o seu próprio Controller Pak, o mesmo para todos os jogos. Um Rumble Pak faz o controle vibrar.
# Context: Nintendo 64 controller port 3 choice: nothing is plugged in. Room: ~28 characters.
option-n64-port3-nothing = Desconectado
# Context: Nintendo 64 controller port 3 choice: a controller with nothing in its slot. Room: ~28 characters.
option-n64-port3-controller = Controle
# Context: Nintendo 64 controller port 3 choice: a controller with a memory card (Controller Pak) in its slot. Room: ~28 characters.
option-n64-port3-controller-pak = Controle com Controller Pak
# Context: Nintendo 64 controller port 3 choice: a controller with a vibration motor (Rumble Pak) in its slot. Room: ~28 characters.
option-n64-port3-rumble-pak = Controle com Rumble Pak
# Context: Nintendo 64 setting: what is plugged into controller port 4. Controller Pak and Rumble Pak are product names. Room: ~28 characters.
option-n64-port4 = Porta de controle 4
    .help = O que está conectado a esta porta. Um Controller Pak guarda saves; cada porta tem o seu próprio Controller Pak, o mesmo para todos os jogos. Um Rumble Pak faz o controle vibrar.
# Context: Nintendo 64 controller port 4 choice: nothing is plugged in. Room: ~28 characters.
option-n64-port4-nothing = Desconectado
# Context: Nintendo 64 controller port 4 choice: a controller with nothing in its slot. Room: ~28 characters.
option-n64-port4-controller = Controle
# Context: Nintendo 64 controller port 4 choice: a controller with a memory card (Controller Pak) in its slot. Room: ~28 characters.
option-n64-port4-controller-pak = Controle com Controller Pak
# Context: Nintendo 64 controller port 4 choice: a controller with a vibration motor (Rumble Pak) in its slot. Room: ~28 characters.
option-n64-port4-rumble-pak = Controle com Rumble Pak
# Context: Nintendo 64 setting: the television standard of the console. Room: ~28 characters.
option-n64-standard = Padrão de vídeo
    .help = O padrão de televisão para o qual o console foi feito. Automático usa a região do cartucho.
# Context: Nintendo 64 video standard choice: taken from the cartridge. Room: ~28 characters.
option-n64-standard-auto = Automático
# Context: Nintendo 64 video standard choice, with its picture rate. Room: ~28 characters.
option-n64-standard-ntsc = NTSC (60 Hz)
# Context: Nintendo 64 video standard choice, with its picture rate. Room: ~28 characters.
option-n64-standard-pal = PAL (50 Hz)
# Context: Nintendo 64 video standard choice, with its picture rate. Room: ~28 characters.
option-n64-standard-mpal = PAL-M (60 Hz)
# Context: Nintendo 64 setting, on or off: the memory expansion (Expansion Pak, a product name). Room: ~28 characters.
option-n64-expansion-pak = Expansion Pak
    .help = Dá ao console 8 MB de memória em vez de 4 MB. Alguns jogos precisam dele.
# Context: Nintendo 64 setting: which memory chip for saves is in the cartridge. Room: ~28 characters.
option-n64-save = Memória de save do cartucho
    .help = A maioria dos cartuchos não diz qual memória de save tem, e então Automático não usa nenhuma. Se um jogo não salva, escolha a memória dele aqui, só para esse jogo.
# Context: Nintendo 64 cartridge save memory choice: what the cartridge says. Room: ~28 characters.
option-n64-save-auto = Automático
# Context: Nintendo 64 cartridge save memory choice: the cartridge has none. Room: ~28 characters.
option-n64-save-none = Nenhuma
# Context: Nintendo 64 cartridge save memory choice: an EEPROM chip and its size. Room: ~28 characters.
option-n64-save-eeprom-4k = EEPROM, 4 Kbit
# Context: Nintendo 64 cartridge save memory choice: an EEPROM chip and its size. Room: ~28 characters.
option-n64-save-eeprom-16k = EEPROM, 16 Kbit
# Context: Nintendo 64 cartridge save memory choice: a battery-backed SRAM chip and its size. Room: ~28 characters.
option-n64-save-sram = SRAM, 256 Kbit
# Context: Nintendo 64 cartridge save memory choice: battery-backed SRAM chips and their total size. Room: ~28 characters.
option-n64-save-sram-banked = SRAM, 768 Kbit
# Context: Nintendo 64 cartridge save memory choice: a flash memory chip and its size. Room: ~28 characters.
option-n64-save-flash = Memória flash, 1 Mbit

# Context: Console firmware machine in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-machine-n64 = Nintendo 64
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-n64-console = modelo padrão
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-n64-ntsc = NTSC
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-n64-pal = PAL
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-n64-mpal = PAL-M
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-n64-stock = o firmware original
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-n64-n64-pif-ntsc = a ROM de boot do PIF
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-n64-n64-pif-pal = a ROM de boot do PIF
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-n64-n64-pif-mpal = a ROM de boot do PIF
