# SPDX-License-Identifier: MPL-2.0
### Magnavox Odyssey² / Philips Videopac family.

## The family's settings.

# Context: Odyssey² General tab, which console to emulate. Room: ~24 characters.
option-odyssey2-model = Konsole
    .help = Die Bibliothek bevorzugt Titel aus der Region der Konsole. Der brasilianische Odyssey nutzt den Takt und die Firmware des Odyssey². Der C52 hat eine eigene Firmware.
# Context: Odyssey² console choice: the North American console. A product name, never translated. Room: ~32 characters.
option-odyssey2-model-odyssey2 = Magnavox Odyssey² (NTSC)
# Context: Odyssey² console choice: the European console. A product name, never translated. Room: ~32 characters.
option-odyssey2-model-g7000 = Philips Videopac G7000 (PAL)
# Context: Odyssey² console choice: the French console. A product name, never translated. Room: ~32 characters.
option-odyssey2-model-c52 = Philips C52 (PAL)
# Context: Odyssey² console choice: the Brazilian console, sold as Philips Odyssey. Only the country is translated. Room: ~32 characters.
option-odyssey2-model-brazil = Philips Odyssey (PAL-M, Brasilien)
# Context: Odyssey² General tab, switch: whether the speech module is plugged in. "The Voice" is a product name, never translated. Room: ~24 characters.
option-odyssey2-voice = The Voice
    .help = The Voice sitzt zwischen Konsole und Spielmodul. Wähle beide ROMs des Sprachmoduls auf der BIOS-Seite aus. Hat das Spielmodul ein eigenes Sprach-ROM, füge es dem Spiel hinzu.
# Context: Odyssey² Joystick group, switch. Room: ~24 characters.
option-odyssey2-swap-joysticks = Joysticks tauschen
    .help = Vertauscht den linken und den rechten Joystick.

## Cartridge boards in the library and game settings.

# Context: Odyssey² cartridge board, followed by the dump size. Room: one line.
odyssey2-board-standard = Standardmodul
# Context: Odyssey² cartridge with 3 KiB program banks. Room: one line.
odyssey2-board-a10 = Modul mit 3-KiB-Bänken
# Context: Odyssey² cartridge also readable over the external data bus. Room: one line.
odyssey2-board-data = Modul mit Datenzugriff
# Context: Odyssey² cartridge with a bank select latch. Room: one line.
odyssey2-board-latched = Modul mit Bankregister

## The family's console ROMs on the BIOS page.

# Context: BIOS page: name of the Odyssey² and Videopac G7000 firmware slot. Room: ~40 characters.
settings-bios-slot-odyssey2-firmware = Odyssey² / Videopac G7000 Firmware
# Context: BIOS page: name of the Philips C52 firmware slot. Room: ~40 characters.
settings-bios-slot-odyssey2-c52-firmware = Videopac C52 Firmware
# Context: BIOS page: name of the Philips Videopac+ G7400 firmware slot. Room: ~40 characters.
settings-bios-slot-odyssey2-g7400-firmware = Videopac+ G7400 Firmware
# Context: BIOS page: name of the Brandt Jopac JO7400 firmware slot. Room: ~40 characters.
settings-bios-slot-odyssey2-jopac-firmware = Jopac JO7400 Firmware
# Context: BIOS page: name of the slot for the character shapes inside the Odyssey² video chip. Room: ~40 characters.
settings-bios-slot-odyssey2-characters = Odyssey² / Videopac Zeichen-ROM
# Context: BIOS page: name of the extra character ROM slot on Videopac+ and Jopac boards. Room: ~40 characters.
settings-bios-slot-odyssey2-ef9341-characters = Videopac+ EF9341 Zeichen-ROM
# Context: BIOS page: name of the slot for the ROM inside the speech processor of the Odyssey² module "The Voice", a product name. Room: ~40 characters.
settings-bios-slot-odyssey2-voice-processor = The Voice: ROM des Sprachprozessors
# Context: BIOS page: name of the slot for the speech data of the Odyssey² module "The Voice", a product name. Room: ~40 characters.
settings-bios-slot-odyssey2-voice-speech = The Voice: Sprach-ROM

## Launch failures.

# Context: Launch-failure reason: a console ROM of the Odyssey² was not found. $slot names it, $bytes is its length, $sha1 its digest. Room: a paragraph.
error-odyssey2-firmware-missing = { $slot } wurde nicht gefunden. Das Abbild hat { $bytes } Bytes und SHA-1 { $sha1 }. Wählen Sie es unter Einstellungen → BIOS.
# Context: Launch-failure reason: the file chosen for a console ROM of the Odyssey² is another file. $slot names the ROM, $bytes and $sha1 are the length and digest it needs, $found and $found_sha1 those of the chosen file. Room: a paragraph.
error-odyssey2-firmware-wrong = Die für { $slot } gewählte Datei hat { $found } Bytes und SHA-1 { $found_sha1 }. Benötigt werden { $bytes } Bytes mit SHA-1 { $sha1 }. Wählen Sie das passende Abbild unter Einstellungen → BIOS.
# Context: Launch-failure reason: the file chosen for a console ROM of the Odyssey² could not be read. $slot names the ROM, $detail is the OS error. Room: a paragraph.
error-odyssey2-firmware-unreadable = { -product-name } konnte { $slot } nicht lesen. Prüfen Sie die Datei unter Einstellungen → BIOS. { $detail }

## The on-screen keyboard.

# Context: Title of the window with the keys of the Odyssey² keyboard. Room: ~20 characters.
odyssey2-keyboard-title = Konsolentastatur

## The debugger.

# Context: Processor panel with The Voice installed. $reset is On or Off, $t0 is the pin level (0 or 1), $position is the next speech ROM address and bit. Room: one line.
debug-odyssey2-voice = The Voice · Reset { $reset } · T0 { $t0 } · Sprach-ROM { $position }
# Context: Odyssey² debugger, tab for the video and sound chip. Room: ~16 characters.
debug-odyssey2-video = Videochip
# Context: Odyssey² debugger, video chip page, shown when there is no data yet. Room: a line.
debug-odyssey2-video-none = Der Videochip ist an dieser Stelle nicht verfügbar.
# Context: Odyssey² debugger, video chip page, one line of switches. Each value is On or Off. Objects are sprites and characters; dots are drawn at the crossings of the grid; fill widens the vertical bars of the grid. Room: a line.
debug-odyssey2-switches = Objekte: { $objects } · Gitter: { $grid } · Gitterpunkte: { $dots } · Gitterfüllung: { $fill }
# Context: Odyssey² debugger, video chip page, state of a switch. Room: ~8 characters.
debug-odyssey2-on = An
# Context: Odyssey² debugger, video chip page, state of a switch. Room: ~8 characters.
debug-odyssey2-off = Aus
# Context: Odyssey² debugger, video chip page, name beside the background colour. Room: ~16 characters.
debug-odyssey2-background = Hintergrund
# Context: Odyssey² debugger, video chip page, name of the grid of bars behind the objects, beside its colour and over its picture. Room: ~16 characters.
debug-odyssey2-grid = Gitter
# Context: Odyssey² debugger, video chip page, heading over the table of the four sprites. Room: ~16 characters.
debug-odyssey2-sprites = Sprites
# Context: Odyssey² debugger, video chip page, one sprite in a list of collisions, $number is 0 to 3. Room: ~16 characters.
debug-odyssey2-sprite = Sprite { $number }
# Context: Odyssey² debugger, video chip page, heading over the table of the twelve characters from the character ROM, and their name in a list of collisions. Room: ~16 characters.
debug-odyssey2-characters = Zeichen
# Context: Odyssey² debugger, video chip page, heading over the table of the quads: four characters that move together. Room: ~24 characters.
debug-odyssey2-quads = Vierergruppen
# Context: Odyssey² debugger, video chip page, the vertical bars of the grid in a list of collisions. Room: ~20 characters.
debug-odyssey2-vertical = Senkrechtes Gitter
# Context: Odyssey² debugger, video chip page, the horizontal bars of the grid in a list of collisions. Room: ~20 characters.
debug-odyssey2-horizontal = Waagerechtes Gitter
# Context: Odyssey² debugger, video chip page, a signal from outside the chip in a list of collisions. Room: ~20 characters.
debug-odyssey2-external = Externes Signal
# Context: Odyssey² debugger, video chip page, $objects lists the objects whose collisions the program asked for. Room: a line.
debug-odyssey2-tested = Kollisionen geprüft mit: { $objects }
# Context: Odyssey² debugger, video chip page, $objects lists the objects that touched a tested object since the program last read the register. Room: a line.
debug-odyssey2-met = Seit dem letzten Lesen berührt: { $objects }
# Context: Odyssey² debugger, video chip page, the sound generator. $state and $noise are On or Off, $volume is 0 to 15, $lines is 4 or 16: the picture lines between two steps of the sound. Room: a line.
debug-odyssey2-sound = Ton: { $state } · Lautstärke { $volume } · Rauschen: { $noise } · Ein Schritt alle { $lines } Zeilen
# Context: Odyssey² debugger, video chip page, the sprite is drawn half a pixel to the right. Room: ~24 characters.
debug-odyssey2-shift-all = Halbes Pixel rechts
# Context: Odyssey² debugger, video chip page, rows 0, 2, 4 and 6 of the sprite are drawn half a pixel to the right. Room: ~24 characters.
debug-odyssey2-shift-even = Gerade Zeilen halb
# Context: Odyssey² debugger, video chip page, rows 1, 3, 5 and 7 of the sprite are drawn half a pixel to the right. Room: ~24 characters.
debug-odyssey2-shift-odd = Ungerade Zeilen halb
# Context: Odyssey² debugger, tab for the processor. Room: ~16 characters.
debug-odyssey2-processor = Prozessor
# Context: Odyssey² debugger, processor page, shown when there is no data yet. Room: a line.
debug-odyssey2-processor-none = Der Prozessor ist an dieser Stelle nicht verfügbar.
# Context: Odyssey² debugger, processor page, shown when the console has no cartridge. Room: a line.
debug-odyssey2-no-cartridge = Kein Modul
# Context: Odyssey² debugger, processor page, the part of the cartridge ROM that the program sees. $bank is its number, counted from 0, $last the number of the last one. Room: a line.
debug-odyssey2-bank = Modulbank: { $bank } (0 bis { $last })
# Context: Odyssey² debugger, processor page, where the next instruction is. $offset is a place in the cartridge ROM, in hexadecimal. Room: a line.
debug-odyssey2-next = Nächster Befehl bei { $offset } im Modul-ROM
# Context: Odyssey² debugger, processor page, the next instruction is in the ROM of the console, not of the cartridge. Room: a line.
debug-odyssey2-next-firmware = Nächster Befehl im ROM der Konsole
# Context: Odyssey² debugger, processor page, button that sets a breakpoint at the next instruction, in its cartridge bank. Room: ~32 characters.
debug-odyssey2-stop-in-bank = Hier in dieser Bank anhalten
# Context: Odyssey² debugger, processor page, tooltip of the button “Stop here in this bank”. Room: a line.
debug-odyssey2-stop-in-bank-hint = Dieselbe Adresse in einer anderen Bank hält nicht an.
# Context: Odyssey² debugger, processor page, after the row of the register bank that the program uses. Room: ~12 characters.
debug-odyssey2-selected = Ausgewählt
# Context: Odyssey² debugger, processor page, $bank is MB0 or MB1, the half of program memory for the next jump or call. Room: a line.
debug-odyssey2-memory-bank = Sprünge und Aufrufe gehen nach { $bank }
# Context: Odyssey² debugger, processor page, heading over the list of return addresses, newest first. Room: ~32 characters.
debug-odyssey2-stack = Rücksprungadressen
# Context: Odyssey² debugger, processor page, the stack has no return address. Room: a line.
debug-odyssey2-stack-empty = Der Stapel ist leer.
# Context: Odyssey² debugger, processor page, after a return address. $ram is where it is in the internal RAM, $status the flags saved with it, both hexadecimal. Room: ~40 characters.
debug-odyssey2-stack-level = RAM { $ram } · gesicherte Flags { $status }
# Context: Odyssey² debugger, processor page, $value is the timer in hexadecimal, $mode says what it counts, $flag is On or Off: the timer ran over. Room: a line.
debug-odyssey2-timer = Timer: { $value } · { $mode } · Überlauf-Flag: { $flag }
# Context: Odyssey² debugger, processor page, the timer does not count. Room: ~32 characters.
debug-odyssey2-timer-stopped = Angehalten
# Context: Odyssey² debugger, processor page, the timer steps every 32 machine cycles. $count is how many of them have passed. Room: ~40 characters.
debug-odyssey2-timer-cycles = Maschinenzyklen, { $count } von 32
# Context: Odyssey² debugger, processor page, the timer counts the blanking signals of the picture. Room: ~40 characters.
debug-odyssey2-timer-blanks = Zählt Austastsignale
# Context: Odyssey² debugger, processor page, interrupt of the timer. $enabled and $request are On or Off. Room: a line.
debug-odyssey2-timer-interrupt = Timer-Interrupt: { $enabled } · Anforderung: { $request }
# Context: Odyssey² debugger, processor page, interrupt of the video chip. $enabled and $request are On or Off. Room: a line.
debug-odyssey2-video-interrupt = Video-Interrupt: { $enabled } · Anforderung: { $request }
# Context: Odyssey² debugger, processor page, the program is inside an interrupt handler. Room: a line.
debug-odyssey2-in-service = Ein Interrupt wird bearbeitet.
# Context: Odyssey² debugger, processor page, the two output ports in hexadecimal. $pins has the levels on the pins of port 2, where the keyboard answers. Room: a line.
debug-odyssey2-ports = Port 1: { $port1 } · Port 2: { $port2 } · Pins von Port 2: { $pins }
# Context: Odyssey² debugger, tab for the objects in the picture and the writes to the video chip. Room: ~16 characters.
debug-odyssey2-picture = Bild
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, button that starts keeping the writes. Room: ~24 characters.
debug-odyssey2-log-start = Protokoll starten
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, button that stops keeping the writes and discards them. Room: ~24 characters.
debug-odyssey2-log-stop = Protokoll beenden
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, shown while no writes are kept. Room: a line.
debug-odyssey2-log-off = Protokoll starten und ein Bild ausführen, um Objekte und Registerschreibzugriffe zu sehen.
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, legend: the colour of places where two or more objects lie on each other. Room: ~24 characters.
debug-odyssey2-overlap = Überlappung
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, the place under the mouse pointer. $line counts lines from the top, $dot is the pixel from the left, $objects lists the objects there or is a dash. Room: a line.
debug-odyssey2-place = Zeile { $line }, Punkt { $dot }: { $objects }
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, heading over the list of register writes in one frame. $count is their number. Room: ~32 characters.
debug-odyssey2-writes = Schreibzugriffe: { $count }
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, column heading: the line of the picture. Room: ~10 characters.
debug-odyssey2-write-line = Zeile
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, column heading: the pixel on the line. Room: ~10 characters.
debug-odyssey2-write-dot = Punkt
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, column heading: the address of the register. Room: ~12 characters.
debug-odyssey2-write-register = Register
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, column heading: the value written. Room: ~10 characters.
debug-odyssey2-write-value = Wert
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, column heading: the address of the instruction that wrote. Room: ~12 characters.
debug-odyssey2-write-from = Befehl
# Context: Odyssey² debugger, page of the picture and the writes to the video chip, after a write that had no effect, because the chip locks the registers of what it is showing. Room: ~32 characters.
debug-odyssey2-write-ignored = Ignoriert: Angezeigtes ist gesperrt

## Cartridge speech ROM.

# Context: Name of the slot for a cartridge's own serial speech ROM on the game's page (group library-attached) and inside launch-failure text. Room: ~24 characters.
library-slot-odyssey2-speech = Sprach-ROM
# Context: Launch-failure reason: a cartridge with The Voice enabled needs its own speech ROM, which is not attached. $slot names the slot, $role is its technical role id, $bytes is the expected length, $sha1 the expected digest. Room: a paragraph.
error-odyssey2-speech-missing = Dieses Modul benötigt bei aktiviertem The Voice ein { $slot } ({ $role }) mit { $bytes } Bytes und SHA-1 { $sha1 }. Wähle es auf der Spieleseite aus oder schalte The Voice aus.
# Context: Launch-failure reason: the speech ROM attached to an Odyssey² cartridge does not match the expected image. $slot names the slot, $role is its technical role id, $bytes and $sha1 are the expected length and digest, $found and $found_sha1 those of the attached file. Room: a paragraph.
error-odyssey2-speech-wrong = Die für { $slot } ({ $role }) angehängte Datei hat { $found } Bytes und SHA-1 { $found_sha1 }. Erforderlich sind { $bytes } Bytes mit SHA-1 { $sha1 }. Wähle die passende Datei auf der Spieleseite aus.
# Context: Launch-failure reason: the chosen speech ROM file is empty or larger than the 32 KiB serial speech window; $size is the size in bytes as plain digits. Room: a paragraph.
error-odyssey2-speech-size = Diese Datei hat { $size } Bytes und keine gültige Größe für ein Odyssey²-Sprach-ROM.

# Context: Console firmware machine in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-machine-odyssey2 = Odyssey²
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-odyssey2-magnavox = Magnavox
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-odyssey2-magnavox-voice = Magnavox mit The Voice
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-odyssey2-g7000 = Videopac G7000
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-odyssey2-g7000-voice = Videopac G7000 mit The Voice
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-odyssey2-c52 = Philips C52
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-odyssey2-c52-voice = Philips C52 mit The Voice
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-odyssey2-brazil = Philips Odyssey
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-odyssey2-brazil-voice = Philips Odyssey mit The Voice
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-odyssey2-north-america = Nordamerika
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-odyssey2-europe = Europa
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-odyssey2-france = Frankreich
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-odyssey2-brazil = Brasilien
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-odyssey2-stock = die Originalfirmware
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-odyssey2-odyssey2-firmware = das interne Programm-ROM des 8048
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-odyssey2-odyssey2-c52-firmware = das interne Programm-ROM des 8048
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-odyssey2-odyssey2-characters = das Zeichen-ROM
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-odyssey2-odyssey2-voice-processor = das interne ROM von The Voice
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-odyssey2-odyssey2-voice-speech = das Sprach-ROM von The Voice
