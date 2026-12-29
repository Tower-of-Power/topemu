# SPDX-License-Identifier: MPL-2.0
### German (de) translation of locales/en-US/n64.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: BIOS page and launch-failure text: name of the boot ROM image of a Nintendo 64 for the NTSC television standard, used in Japan and North America. Room: ~40 characters.
settings-bios-slot-n64-pif-ntsc = Nintendo-64-Boot-ROM, NTSC
# Context: BIOS page and launch-failure text: name of the boot ROM image of a Nintendo 64 for the PAL television standard, used in Europe and Australia. Room: ~40 characters.
settings-bios-slot-n64-pif-pal = Nintendo-64-Boot-ROM, PAL
# Context: BIOS page and launch-failure text: name of the boot ROM image of a Nintendo 64 for the PAL-M television standard, used in Brazil. Room: ~40 characters.
settings-bios-slot-n64-pif-mpal = Nintendo-64-Boot-ROM, PAL-M
# Context: One ROM image in error-n64-boot-rom-needed and error-n64-boot-rom-unusable; $slot is the slot's name, $size is a plain number, $sha1 the digest. Room: a line.
error-n64-boot-rom-image = { $slot }, { $size } Bytes, SHA-1 { $sha1 }
# Context: Launch-failure reason: this cartridge reads a part of the console's boot ROM, so it does not start without the image; $image is error-n64-boot-rom-image. Room: a paragraph.
error-n64-boot-rom-needed = Dieses Modul startet nicht ohne das Boot-ROM der Konsole: { $image }. Damit startet das Modul wie auf der Konsole. Fügen Sie es unter Einstellungen → BIOS hinzu.
# Context: Launch-failure reason: the file chosen for a Nintendo 64 boot ROM slot cannot be used; $image is error-n64-boot-rom-image and $detail a technical sentence. Room: a paragraph.
error-n64-boot-rom-unusable = Die für dieses Nintendo-64-Boot-ROM gewählte Datei ist nicht verwendbar: { $image }. Wählen Sie die richtige unter Einstellungen → BIOS. { $detail }
# Context: Launch-failure reason: the console checks the start of a cartridge with a chip in it, and no known chip accepts this one. Damaged files and some homebrew have this problem. Room: a paragraph.
error-n64-boot-code = Kein bekannter Chip eines Nintendo-64-Moduls akzeptiert den Anfang dieses Programms, daher würde eine Konsole es nicht starten. Die Datei ist möglicherweise beschädigt oder verändert.
# Context: Launch-failure reason: the file is too short to be a Nintendo 64 cartridge; $size is the size in bytes as plain digits. Room: a paragraph.
error-n64-cart-size = Diese Datei hat { $size } Bytes und ist zu kurz für ein Nintendo-64-Modul.
# Context: Name of a control of the Nintendo 64 controller: its stick, moved sideways. Room: ~28 characters.
control-n64-controller-stick-x = Stick, links und rechts
# Context: Name of a control of the Nintendo 64 controller: its stick, moved up or down. Room: ~28 characters.
control-n64-controller-stick-y = Stick, hoch und runter
# Context: Name of a control of the Nintendo 64 controller: the yellow C button that points up. Room: ~28 characters.
control-n64-controller-c-up = C hoch
# Context: Name of a control of the Nintendo 64 controller: the yellow C button that points down. Room: ~28 characters.
control-n64-controller-c-down = C runter
# Context: Name of a control of the Nintendo 64 controller: the yellow C button that points left. Room: ~28 characters.
control-n64-controller-c-left = C links
# Context: Name of a control of the Nintendo 64 controller: the yellow C button that points right. Room: ~28 characters.
control-n64-controller-c-right = C rechts
# Context: Name of a control of the Nintendo 64 controller: the direction pad (called Control Pad), pressed up. Room: ~28 characters.
control-n64-controller-up = Steuerkreuz hoch
# Context: Name of a control of the Nintendo 64 controller: the direction pad (called Control Pad), pressed down. Room: ~28 characters.
control-n64-controller-down = Steuerkreuz runter
# Context: Name of a control of the Nintendo 64 controller: the direction pad (called Control Pad), pressed left. Room: ~28 characters.
control-n64-controller-left = Steuerkreuz links
# Context: Name of a control of the Nintendo 64 controller: the direction pad (called Control Pad), pressed right. Room: ~28 characters.
control-n64-controller-right = Steuerkreuz rechts
# Context: Name of the reset button on the front of the Nintendo 64 console. Room: ~28 characters.
control-n64-console-reset = Reset
# Context: Nintendo 64 setting: what is plugged into controller port 1. Controller Pak and Rumble Pak are product names. Room: ~28 characters.
option-n64-port1 = Controller-Anschluss 1
    .help = Was in diesem Anschluss steckt. Ein Controller Pak speichert Spielstände; jeder Anschluss hat sein eigenes Controller Pak, das für alle Spiele dasselbe ist. Ein Rumble Pak lässt den Controller vibrieren.
# Context: Nintendo 64 controller port 1 choice: nothing is plugged in. Room: ~28 characters.
option-n64-port1-nothing = Nicht verbunden
# Context: Nintendo 64 controller port 1 choice: a controller with nothing in its slot. Room: ~28 characters.
option-n64-port1-controller = Controller
# Context: Nintendo 64 controller port 1 choice: a controller with a memory card (Controller Pak) in its slot. Room: ~28 characters.
option-n64-port1-controller-pak = Controller mit Controller Pak
# Context: Nintendo 64 controller port 1 choice: a controller with a vibration motor (Rumble Pak) in its slot. Room: ~28 characters.
option-n64-port1-rumble-pak = Controller mit Rumble Pak
# Context: Nintendo 64 setting: what is plugged into controller port 2. Controller Pak and Rumble Pak are product names. Room: ~28 characters.
option-n64-port2 = Controller-Anschluss 2
    .help = Was in diesem Anschluss steckt. Ein Controller Pak speichert Spielstände; jeder Anschluss hat sein eigenes Controller Pak, das für alle Spiele dasselbe ist. Ein Rumble Pak lässt den Controller vibrieren.
# Context: Nintendo 64 controller port 2 choice: nothing is plugged in. Room: ~28 characters.
option-n64-port2-nothing = Nicht verbunden
# Context: Nintendo 64 controller port 2 choice: a controller with nothing in its slot. Room: ~28 characters.
option-n64-port2-controller = Controller
# Context: Nintendo 64 controller port 2 choice: a controller with a memory card (Controller Pak) in its slot. Room: ~28 characters.
option-n64-port2-controller-pak = Controller mit Controller Pak
# Context: Nintendo 64 controller port 2 choice: a controller with a vibration motor (Rumble Pak) in its slot. Room: ~28 characters.
option-n64-port2-rumble-pak = Controller mit Rumble Pak
# Context: Nintendo 64 setting: what is plugged into controller port 3. Controller Pak and Rumble Pak are product names. Room: ~28 characters.
option-n64-port3 = Controller-Anschluss 3
    .help = Was in diesem Anschluss steckt. Ein Controller Pak speichert Spielstände; jeder Anschluss hat sein eigenes Controller Pak, das für alle Spiele dasselbe ist. Ein Rumble Pak lässt den Controller vibrieren.
# Context: Nintendo 64 controller port 3 choice: nothing is plugged in. Room: ~28 characters.
option-n64-port3-nothing = Nicht verbunden
# Context: Nintendo 64 controller port 3 choice: a controller with nothing in its slot. Room: ~28 characters.
option-n64-port3-controller = Controller
# Context: Nintendo 64 controller port 3 choice: a controller with a memory card (Controller Pak) in its slot. Room: ~28 characters.
option-n64-port3-controller-pak = Controller mit Controller Pak
# Context: Nintendo 64 controller port 3 choice: a controller with a vibration motor (Rumble Pak) in its slot. Room: ~28 characters.
option-n64-port3-rumble-pak = Controller mit Rumble Pak
# Context: Nintendo 64 setting: what is plugged into controller port 4. Controller Pak and Rumble Pak are product names. Room: ~28 characters.
option-n64-port4 = Controller-Anschluss 4
    .help = Was in diesem Anschluss steckt. Ein Controller Pak speichert Spielstände; jeder Anschluss hat sein eigenes Controller Pak, das für alle Spiele dasselbe ist. Ein Rumble Pak lässt den Controller vibrieren.
# Context: Nintendo 64 controller port 4 choice: nothing is plugged in. Room: ~28 characters.
option-n64-port4-nothing = Nicht verbunden
# Context: Nintendo 64 controller port 4 choice: a controller with nothing in its slot. Room: ~28 characters.
option-n64-port4-controller = Controller
# Context: Nintendo 64 controller port 4 choice: a controller with a memory card (Controller Pak) in its slot. Room: ~28 characters.
option-n64-port4-controller-pak = Controller mit Controller Pak
# Context: Nintendo 64 controller port 4 choice: a controller with a vibration motor (Rumble Pak) in its slot. Room: ~28 characters.
option-n64-port4-rumble-pak = Controller mit Rumble Pak
# Context: Nintendo 64 setting: the television standard of the console. Room: ~28 characters.
option-n64-standard = Videonorm
    .help = Die Fernsehnorm, für die die Konsole gebaut ist. Automatisch nimmt die Region des Moduls.
# Context: Nintendo 64 video standard choice: taken from the cartridge. Room: ~28 characters.
option-n64-standard-auto = Automatisch
# Context: Nintendo 64 video standard choice, with its picture rate. Room: ~28 characters.
option-n64-standard-ntsc = NTSC (60 Hz)
# Context: Nintendo 64 video standard choice, with its picture rate. Room: ~28 characters.
option-n64-standard-pal = PAL (50 Hz)
# Context: Nintendo 64 video standard choice, with its picture rate. Room: ~28 characters.
option-n64-standard-mpal = PAL-M (60 Hz)
# Context: Nintendo 64 setting, on or off: the memory expansion (Expansion Pak, a product name). Room: ~28 characters.
option-n64-expansion-pak = Expansion Pak
    .help = Gibt der Konsole 8 MB statt 4 MB Speicher. Einige Spiele brauchen es.
# Context: Nintendo 64 setting: which memory chip for saves is in the cartridge. Room: ~28 characters.
option-n64-save = Speicherbaustein im Modul
    .help = Die meisten Module geben ihren Speicherbaustein nicht an, und Automatisch nimmt dann keinen. Wenn ein Spiel nicht speichert, wählen Sie hier seinen Baustein, nur für dieses Spiel.
# Context: Nintendo 64 cartridge save memory choice: what the cartridge says. Room: ~28 characters.
option-n64-save-auto = Automatisch
# Context: Nintendo 64 cartridge save memory choice: the cartridge has none. Room: ~28 characters.
option-n64-save-none = Keiner
# Context: Nintendo 64 cartridge save memory choice: an EEPROM chip and its size. Room: ~28 characters.
option-n64-save-eeprom-4k = EEPROM, 4 Kbit
# Context: Nintendo 64 cartridge save memory choice: an EEPROM chip and its size. Room: ~28 characters.
option-n64-save-eeprom-16k = EEPROM, 16 Kbit
# Context: Nintendo 64 cartridge save memory choice: a battery-backed SRAM chip and its size. Room: ~28 characters.
option-n64-save-sram = SRAM, 256 Kbit
# Context: Nintendo 64 cartridge save memory choice: battery-backed SRAM chips and their total size. Room: ~28 characters.
option-n64-save-sram-banked = SRAM, 768 Kbit
# Context: Nintendo 64 cartridge save memory choice: a flash memory chip and its size. Room: ~28 characters.
option-n64-save-flash = Flash-Speicher, 1 Mbit

# Context: Console firmware machine in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-machine-n64 = Nintendo 64
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-n64-console = Standardmodell
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-n64-ntsc = NTSC
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-n64-pal = PAL
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-n64-mpal = PAL-M
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-n64-stock = die Originalfirmware
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-n64-n64-pif-ntsc = das PIF-Boot-ROM
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-n64-n64-pif-pal = das PIF-Boot-ROM
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-n64-n64-pif-mpal = das PIF-Boot-ROM
