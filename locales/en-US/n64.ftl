# SPDX-License-Identifier: MPL-2.0
### Text specific to the Nintendo 64.

# Context: BIOS page and launch-failure text: name of the boot ROM image of a Nintendo 64 for the NTSC television standard, used in Japan and North America. Room: ~40 characters.
settings-bios-slot-n64-pif-ntsc = Nintendo 64 boot ROM, NTSC
# Context: BIOS page and launch-failure text: name of the boot ROM image of a Nintendo 64 for the PAL television standard, used in Europe and Australia. Room: ~40 characters.
settings-bios-slot-n64-pif-pal = Nintendo 64 boot ROM, PAL
# Context: BIOS page and launch-failure text: name of the boot ROM image of a Nintendo 64 for the PAL-M television standard, used in Brazil. Room: ~40 characters.
settings-bios-slot-n64-pif-mpal = Nintendo 64 boot ROM, PAL-M
# Context: One ROM image in error-n64-boot-rom-needed and error-n64-boot-rom-unusable; $slot is the slot's name, $size is a plain number, $sha1 the digest. Room: a line.
error-n64-boot-rom-image = { $slot }, { $size } bytes, SHA-1 { $sha1 }
# Context: Launch-failure reason: this cartridge reads a part of the console's boot ROM, so it does not start without the image; $image is error-n64-boot-rom-image. Room: a paragraph.
error-n64-boot-rom-needed = This cartridge does not start without the boot ROM of the console: { $image }. With it, the cartridge starts as on the console. Add it in Settings → BIOS.
# Context: Launch-failure reason: the file chosen for a Nintendo 64 boot ROM slot cannot be used; $image is error-n64-boot-rom-image and $detail a technical sentence. Room: a paragraph.
error-n64-boot-rom-unusable = The file chosen for this Nintendo 64 boot ROM cannot be used: { $image }. Choose the right one in Settings → BIOS. { $detail }
# Context: Launch-failure reason: the console checks the start of a cartridge with a chip in it, and no known chip accepts this one. Damaged files and some homebrew have this problem. Room: a paragraph.
error-n64-boot-code = No known Nintendo 64 cartridge chip accepts the start of this program, so a console would not start it. The file may be damaged or changed.
# Context: Launch-failure reason: the file is too short to be a Nintendo 64 cartridge; $size is the size in bytes as plain digits. Room: a paragraph.
error-n64-cart-size = This file is { $size } bytes, which is too short for a Nintendo 64 cartridge.
# Context: Name of a control of the Nintendo 64 controller: its stick, moved sideways. Room: ~28 characters.
control-n64-controller-stick-x = Stick, left and right
# Context: Name of a control of the Nintendo 64 controller: its stick, moved up or down. Room: ~28 characters.
control-n64-controller-stick-y = Stick, up and down
# Context: Name of a control of the Nintendo 64 controller: the yellow C button that points up. Room: ~28 characters.
control-n64-controller-c-up = C up
# Context: Name of a control of the Nintendo 64 controller: the yellow C button that points down. Room: ~28 characters.
control-n64-controller-c-down = C down
# Context: Name of a control of the Nintendo 64 controller: the yellow C button that points left. Room: ~28 characters.
control-n64-controller-c-left = C left
# Context: Name of a control of the Nintendo 64 controller: the yellow C button that points right. Room: ~28 characters.
control-n64-controller-c-right = C right
# Context: Name of a control of the Nintendo 64 controller: the direction pad (called Control Pad), pressed up. Room: ~28 characters.
control-n64-controller-up = Control pad up
# Context: Name of a control of the Nintendo 64 controller: the direction pad (called Control Pad), pressed down. Room: ~28 characters.
control-n64-controller-down = Control pad down
# Context: Name of a control of the Nintendo 64 controller: the direction pad (called Control Pad), pressed left. Room: ~28 characters.
control-n64-controller-left = Control pad left
# Context: Name of a control of the Nintendo 64 controller: the direction pad (called Control Pad), pressed right. Room: ~28 characters.
control-n64-controller-right = Control pad right
# Context: Name of the reset button on the front of the Nintendo 64 console. Room: ~28 characters.
control-n64-console-reset = Reset
# Context: Nintendo 64 setting: what is plugged into controller port 1. Controller Pak and Rumble Pak are product names. Room: ~28 characters.
option-n64-port1 = Controller port 1
    .help = What is plugged into this port. A Controller Pak holds saves; each port has a Controller Pak of its own, the same for all games. A Rumble Pak makes the controller shake.
# Context: Nintendo 64 controller port 1 choice: nothing is plugged in. Room: ~28 characters.
option-n64-port1-nothing = Disconnected
# Context: Nintendo 64 controller port 1 choice: a controller with nothing in its slot. Room: ~28 characters.
option-n64-port1-controller = Controller
# Context: Nintendo 64 controller port 1 choice: a controller with a memory card (Controller Pak) in its slot. Room: ~28 characters.
option-n64-port1-controller-pak = Controller with Controller Pak
# Context: Nintendo 64 controller port 1 choice: a controller with a vibration motor (Rumble Pak) in its slot. Room: ~28 characters.
option-n64-port1-rumble-pak = Controller with Rumble Pak
# Context: Nintendo 64 setting: what is plugged into controller port 2. Controller Pak and Rumble Pak are product names. Room: ~28 characters.
option-n64-port2 = Controller port 2
    .help = What is plugged into this port. A Controller Pak holds saves; each port has a Controller Pak of its own, the same for all games. A Rumble Pak makes the controller shake.
# Context: Nintendo 64 controller port 2 choice: nothing is plugged in. Room: ~28 characters.
option-n64-port2-nothing = Disconnected
# Context: Nintendo 64 controller port 2 choice: a controller with nothing in its slot. Room: ~28 characters.
option-n64-port2-controller = Controller
# Context: Nintendo 64 controller port 2 choice: a controller with a memory card (Controller Pak) in its slot. Room: ~28 characters.
option-n64-port2-controller-pak = Controller with Controller Pak
# Context: Nintendo 64 controller port 2 choice: a controller with a vibration motor (Rumble Pak) in its slot. Room: ~28 characters.
option-n64-port2-rumble-pak = Controller with Rumble Pak
# Context: Nintendo 64 setting: what is plugged into controller port 3. Controller Pak and Rumble Pak are product names. Room: ~28 characters.
option-n64-port3 = Controller port 3
    .help = What is plugged into this port. A Controller Pak holds saves; each port has a Controller Pak of its own, the same for all games. A Rumble Pak makes the controller shake.
# Context: Nintendo 64 controller port 3 choice: nothing is plugged in. Room: ~28 characters.
option-n64-port3-nothing = Disconnected
# Context: Nintendo 64 controller port 3 choice: a controller with nothing in its slot. Room: ~28 characters.
option-n64-port3-controller = Controller
# Context: Nintendo 64 controller port 3 choice: a controller with a memory card (Controller Pak) in its slot. Room: ~28 characters.
option-n64-port3-controller-pak = Controller with Controller Pak
# Context: Nintendo 64 controller port 3 choice: a controller with a vibration motor (Rumble Pak) in its slot. Room: ~28 characters.
option-n64-port3-rumble-pak = Controller with Rumble Pak
# Context: Nintendo 64 setting: what is plugged into controller port 4. Controller Pak and Rumble Pak are product names. Room: ~28 characters.
option-n64-port4 = Controller port 4
    .help = What is plugged into this port. A Controller Pak holds saves; each port has a Controller Pak of its own, the same for all games. A Rumble Pak makes the controller shake.
# Context: Nintendo 64 controller port 4 choice: nothing is plugged in. Room: ~28 characters.
option-n64-port4-nothing = Disconnected
# Context: Nintendo 64 controller port 4 choice: a controller with nothing in its slot. Room: ~28 characters.
option-n64-port4-controller = Controller
# Context: Nintendo 64 controller port 4 choice: a controller with a memory card (Controller Pak) in its slot. Room: ~28 characters.
option-n64-port4-controller-pak = Controller with Controller Pak
# Context: Nintendo 64 controller port 4 choice: a controller with a vibration motor (Rumble Pak) in its slot. Room: ~28 characters.
option-n64-port4-rumble-pak = Controller with Rumble Pak
# Context: Nintendo 64 setting: the television standard of the console. Room: ~28 characters.
option-n64-standard = Video standard
    .help = The television standard the console is built for. Automatic uses the region of the cartridge.
# Context: Nintendo 64 video standard choice: taken from the cartridge. Room: ~28 characters.
option-n64-standard-auto = Automatic
# Context: Nintendo 64 video standard choice, with its picture rate. Room: ~28 characters.
option-n64-standard-ntsc = NTSC (60 Hz)
# Context: Nintendo 64 video standard choice, with its picture rate. Room: ~28 characters.
option-n64-standard-pal = PAL (50 Hz)
# Context: Nintendo 64 video standard choice, with its picture rate. Room: ~28 characters.
option-n64-standard-mpal = PAL-M (60 Hz)
# Context: Nintendo 64 setting, on or off: the memory expansion (Expansion Pak, a product name). Room: ~28 characters.
option-n64-expansion-pak = Expansion Pak
    .help = Gives the console 8 MB of memory instead of 4 MB. Some games need it.
# Context: Nintendo 64 setting: which memory chip for saves is in the cartridge. Room: ~28 characters.
option-n64-save = Cartridge save memory
    .help = Most cartridges do not say which save memory they have, and Automatic then uses none. If a game does not save, choose its memory here, for this game only.
# Context: Nintendo 64 cartridge save memory choice: what the cartridge says. Room: ~28 characters.
option-n64-save-auto = Automatic
# Context: Nintendo 64 cartridge save memory choice: the cartridge has none. Room: ~28 characters.
option-n64-save-none = None
# Context: Nintendo 64 cartridge save memory choice: an EEPROM chip and its size. Room: ~28 characters.
option-n64-save-eeprom-4k = EEPROM, 4 Kbit
# Context: Nintendo 64 cartridge save memory choice: an EEPROM chip and its size. Room: ~28 characters.
option-n64-save-eeprom-16k = EEPROM, 16 Kbit
# Context: Nintendo 64 cartridge save memory choice: a battery-backed SRAM chip and its size. Room: ~28 characters.
option-n64-save-sram = SRAM, 256 Kbit
# Context: Nintendo 64 cartridge save memory choice: battery-backed SRAM chips and their total size. Room: ~28 characters.
option-n64-save-sram-banked = SRAM, 768 Kbit
# Context: Nintendo 64 cartridge save memory choice: a flash memory chip and its size. Room: ~28 characters.
option-n64-save-flash = Flash memory, 1 Mbit

# Context: Console firmware machine in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-machine-n64 = Nintendo 64
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-n64-console = standard model
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-n64-ntsc = NTSC
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-n64-pal = PAL
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-n64-mpal = PAL-M
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-n64-stock = the original firmware
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-n64-n64-pif-ntsc = the PIF boot ROM
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-n64-n64-pif-pal = the PIF boot ROM
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-n64-n64-pif-mpal = the PIF boot ROM
