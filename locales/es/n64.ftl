# SPDX-License-Identifier: MPL-2.0
### Spanish (es) translation of locales/en-US/n64.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: BIOS page and launch-failure text: name of the boot ROM image of a Nintendo 64 for the NTSC television standard, used in Japan and North America. Room: ~40 characters.
settings-bios-slot-n64-pif-ntsc = ROM de arranque de Nintendo 64, NTSC
# Context: BIOS page and launch-failure text: name of the boot ROM image of a Nintendo 64 for the PAL television standard, used in Europe and Australia. Room: ~40 characters.
settings-bios-slot-n64-pif-pal = ROM de arranque de Nintendo 64, PAL
# Context: BIOS page and launch-failure text: name of the boot ROM image of a Nintendo 64 for the PAL-M television standard, used in Brazil. Room: ~40 characters.
settings-bios-slot-n64-pif-mpal = ROM de arranque de Nintendo 64, PAL-M
# Context: One ROM image in error-n64-boot-rom-needed and error-n64-boot-rom-unusable; $slot is the slot's name, $size is a plain number, $sha1 the digest. Room: a line.
error-n64-boot-rom-image = { $slot }, { $size } bytes, SHA-1 { $sha1 }
# Context: Launch-failure reason: this cartridge reads a part of the console's boot ROM, so it does not start without the image; $image is error-n64-boot-rom-image. Room: a paragraph.
error-n64-boot-rom-needed = Este cartucho no arranca sin la ROM de arranque de la consola: { $image }. Con ella, el cartucho arranca como en la consola. Añádela en Ajustes → BIOS.
# Context: Launch-failure reason: the file chosen for a Nintendo 64 boot ROM slot cannot be used; $image is error-n64-boot-rom-image and $detail a technical sentence. Room: a paragraph.
error-n64-boot-rom-unusable = El archivo elegido para esta ROM de arranque de Nintendo 64 no se puede usar: { $image }. Elige el correcto en Ajustes → BIOS. { $detail }
# Context: Launch-failure reason: the console checks the start of a cartridge with a chip in it, and no known chip accepts this one. Damaged files and some homebrew have this problem. Room: a paragraph.
error-n64-boot-code = Ningún chip conocido de cartucho de Nintendo 64 acepta el inicio de este programa, así que una consola no lo arrancaría. El archivo puede estar dañado o modificado.
# Context: Launch-failure reason: the file is too short to be a Nintendo 64 cartridge; $size is the size in bytes as plain digits. Room: a paragraph.
error-n64-cart-size = Este archivo tiene { $size } bytes, demasiado poco para un cartucho de Nintendo 64.
# Context: Name of a control of the Nintendo 64 controller: its stick, moved sideways. Room: ~28 characters.
control-n64-controller-stick-x = Palanca, izquierda y derecha
# Context: Name of a control of the Nintendo 64 controller: its stick, moved up or down. Room: ~28 characters.
control-n64-controller-stick-y = Palanca, arriba y abajo
# Context: Name of a control of the Nintendo 64 controller: the yellow C button that points up. Room: ~28 characters.
control-n64-controller-c-up = C arriba
# Context: Name of a control of the Nintendo 64 controller: the yellow C button that points down. Room: ~28 characters.
control-n64-controller-c-down = C abajo
# Context: Name of a control of the Nintendo 64 controller: the yellow C button that points left. Room: ~28 characters.
control-n64-controller-c-left = C izquierda
# Context: Name of a control of the Nintendo 64 controller: the yellow C button that points right. Room: ~28 characters.
control-n64-controller-c-right = C derecha
# Context: Name of a control of the Nintendo 64 controller: the direction pad (called Control Pad), pressed up. Room: ~28 characters.
control-n64-controller-up = Cruceta arriba
# Context: Name of a control of the Nintendo 64 controller: the direction pad (called Control Pad), pressed down. Room: ~28 characters.
control-n64-controller-down = Cruceta abajo
# Context: Name of a control of the Nintendo 64 controller: the direction pad (called Control Pad), pressed left. Room: ~28 characters.
control-n64-controller-left = Cruceta izquierda
# Context: Name of a control of the Nintendo 64 controller: the direction pad (called Control Pad), pressed right. Room: ~28 characters.
control-n64-controller-right = Cruceta derecha
# Context: Name of the reset button on the front of the Nintendo 64 console. Room: ~28 characters.
control-n64-console-reset = Reset
# Context: Nintendo 64 setting: what is plugged into controller port 1. Controller Pak and Rumble Pak are product names. Room: ~28 characters.
option-n64-port1 = Puerto de mando 1
    .help = Qué hay conectado en este puerto. Un Controller Pak guarda partidas; cada puerto tiene su propio Controller Pak, el mismo para todos los juegos. Un Rumble Pak hace vibrar el mando.
# Context: Nintendo 64 controller port 1 choice: nothing is plugged in. Room: ~28 characters.
option-n64-port1-nothing = Desconectado
# Context: Nintendo 64 controller port 1 choice: a controller with nothing in its slot. Room: ~28 characters.
option-n64-port1-controller = Mando
# Context: Nintendo 64 controller port 1 choice: a controller with a memory card (Controller Pak) in its slot. Room: ~28 characters.
option-n64-port1-controller-pak = Mando con Controller Pak
# Context: Nintendo 64 controller port 1 choice: a controller with a vibration motor (Rumble Pak) in its slot. Room: ~28 characters.
option-n64-port1-rumble-pak = Mando con Rumble Pak
# Context: Nintendo 64 setting: what is plugged into controller port 2. Controller Pak and Rumble Pak are product names. Room: ~28 characters.
option-n64-port2 = Puerto de mando 2
    .help = Qué hay conectado en este puerto. Un Controller Pak guarda partidas; cada puerto tiene su propio Controller Pak, el mismo para todos los juegos. Un Rumble Pak hace vibrar el mando.
# Context: Nintendo 64 controller port 2 choice: nothing is plugged in. Room: ~28 characters.
option-n64-port2-nothing = Desconectado
# Context: Nintendo 64 controller port 2 choice: a controller with nothing in its slot. Room: ~28 characters.
option-n64-port2-controller = Mando
# Context: Nintendo 64 controller port 2 choice: a controller with a memory card (Controller Pak) in its slot. Room: ~28 characters.
option-n64-port2-controller-pak = Mando con Controller Pak
# Context: Nintendo 64 controller port 2 choice: a controller with a vibration motor (Rumble Pak) in its slot. Room: ~28 characters.
option-n64-port2-rumble-pak = Mando con Rumble Pak
# Context: Nintendo 64 setting: what is plugged into controller port 3. Controller Pak and Rumble Pak are product names. Room: ~28 characters.
option-n64-port3 = Puerto de mando 3
    .help = Qué hay conectado en este puerto. Un Controller Pak guarda partidas; cada puerto tiene su propio Controller Pak, el mismo para todos los juegos. Un Rumble Pak hace vibrar el mando.
# Context: Nintendo 64 controller port 3 choice: nothing is plugged in. Room: ~28 characters.
option-n64-port3-nothing = Desconectado
# Context: Nintendo 64 controller port 3 choice: a controller with nothing in its slot. Room: ~28 characters.
option-n64-port3-controller = Mando
# Context: Nintendo 64 controller port 3 choice: a controller with a memory card (Controller Pak) in its slot. Room: ~28 characters.
option-n64-port3-controller-pak = Mando con Controller Pak
# Context: Nintendo 64 controller port 3 choice: a controller with a vibration motor (Rumble Pak) in its slot. Room: ~28 characters.
option-n64-port3-rumble-pak = Mando con Rumble Pak
# Context: Nintendo 64 setting: what is plugged into controller port 4. Controller Pak and Rumble Pak are product names. Room: ~28 characters.
option-n64-port4 = Puerto de mando 4
    .help = Qué hay conectado en este puerto. Un Controller Pak guarda partidas; cada puerto tiene su propio Controller Pak, el mismo para todos los juegos. Un Rumble Pak hace vibrar el mando.
# Context: Nintendo 64 controller port 4 choice: nothing is plugged in. Room: ~28 characters.
option-n64-port4-nothing = Desconectado
# Context: Nintendo 64 controller port 4 choice: a controller with nothing in its slot. Room: ~28 characters.
option-n64-port4-controller = Mando
# Context: Nintendo 64 controller port 4 choice: a controller with a memory card (Controller Pak) in its slot. Room: ~28 characters.
option-n64-port4-controller-pak = Mando con Controller Pak
# Context: Nintendo 64 controller port 4 choice: a controller with a vibration motor (Rumble Pak) in its slot. Room: ~28 characters.
option-n64-port4-rumble-pak = Mando con Rumble Pak
# Context: Nintendo 64 setting: the television standard of the console. Room: ~28 characters.
option-n64-standard = Norma de vídeo
    .help = La norma de televisión para la que está hecha la consola. Automático usa la región del cartucho.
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
    .help = Da a la consola 8 MB de memoria en lugar de 4 MB. Algunos juegos lo necesitan.
# Context: Nintendo 64 setting: which memory chip for saves is in the cartridge. Room: ~28 characters.
option-n64-save = Memoria del cartucho
    .help = La mayoría de los cartuchos no dice qué memoria de guardado tiene, y entonces Automático no usa ninguna. Si un juego no guarda, elige aquí su memoria, solo para ese juego.
# Context: Nintendo 64 cartridge save memory choice: what the cartridge says. Room: ~28 characters.
option-n64-save-auto = Automático
# Context: Nintendo 64 cartridge save memory choice: the cartridge has none. Room: ~28 characters.
option-n64-save-none = Ninguna
# Context: Nintendo 64 cartridge save memory choice: an EEPROM chip and its size. Room: ~28 characters.
option-n64-save-eeprom-4k = EEPROM, 4 Kbit
# Context: Nintendo 64 cartridge save memory choice: an EEPROM chip and its size. Room: ~28 characters.
option-n64-save-eeprom-16k = EEPROM, 16 Kbit
# Context: Nintendo 64 cartridge save memory choice: a battery-backed SRAM chip and its size. Room: ~28 characters.
option-n64-save-sram = SRAM, 256 Kbit
# Context: Nintendo 64 cartridge save memory choice: battery-backed SRAM chips and their total size. Room: ~28 characters.
option-n64-save-sram-banked = SRAM, 768 Kbit
# Context: Nintendo 64 cartridge save memory choice: a flash memory chip and its size. Room: ~28 characters.
option-n64-save-flash = Memoria flash, 1 Mbit

# Context: Console firmware machine in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-machine-n64 = Nintendo 64
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-n64-console = modelo estándar
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-n64-ntsc = NTSC
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-n64-pal = PAL
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-n64-mpal = PAL-M
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-n64-stock = el firmware original
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-n64-n64-pif-ntsc = la ROM de inicio PIF
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-n64-n64-pif-pal = la ROM de inicio PIF
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-n64-n64-pif-mpal = la ROM de inicio PIF
