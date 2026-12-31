# SPDX-License-Identifier: MPL-2.0
### German (de) translation of locales/en-US/intv.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: BIOS page and launch-failure text: name of the system ROM (called the Executive) of the first Intellivision. Room: ~40 characters.
settings-bios-slot-intv-exec = Executive-ROM des Intellivision
# Context: BIOS page and launch-failure text: name of the system ROM of the Intellivision that Sears sold. Room: ~40 characters.
settings-bios-slot-intv-exec-sears = Executive-ROM des Sears-Modells
# Context: BIOS page and launch-failure text: name of the system ROM of the Intellivision II. Room: ~40 characters.
settings-bios-slot-intv-exec-2 = Executive-ROM des Intellivision II
# Context: BIOS page and launch-failure text: name of the ROM that holds the Intellivision's letters and shapes. Room: ~40 characters.
settings-bios-slot-intv-grom = Grafik-ROM des Intellivision
# Context: BIOS page and launch error, resident speech ROM of the optional Intellivoice. Room for about 40 characters.
settings-bios-slot-intv-speech = Sprach-ROM des Intellivoice
# Context: BIOS page, description of the speech image. Room for one line.
settings-bios-detail-intv-speech = Das 2.048 Byte große ROM im Sprachprozessor SP0256-012.
# Context: One firmware image in error-intv-firmware-missing and error-intv-firmware-unusable; $slot is the slot's name, $size is a plain number, $sha1 is 40 characters. Room: a line.
error-intv-firmware-image = { $slot }, { $size } Bytes, SHA-1 { $sha1 }
# Context: Launch-failure reason: one or both of the ROM images of the chosen Intellivision model were not found; $images lists them, each as error-intv-firmware-image. Room: a paragraph.
error-intv-firmware-missing = Intellivision-Spiele brauchen die ROM-Abbilder der Konsole. Nicht gefunden: { $images }. Fügen Sie sie unter Einstellungen → BIOS hinzu.
# Context: Launch-failure reason: the file chosen for an Intellivision ROM slot cannot be used; $image is error-intv-firmware-image and $detail a technical sentence. Room: a paragraph.
error-intv-firmware-unusable = Die für dieses Intellivision-ROM-Abbild gewählte Datei ist nicht verwendbar: { $image }. Wählen Sie die richtige unter Einstellungen → BIOS. { $detail }
# Context: Launch-failure reason: the file is empty, too large or an odd number of bytes; $size is the size in bytes as plain digits. Room: a paragraph.
error-intv-cart-size = Diese Datei hat { $size } Bytes. Das ist nicht die Größe eines Intellivision-Moduls.
# Context: Launch-failure reason: a cartridge file in the Intellicart container (.rom, or .bin) ends too early or fails its checksum. Room: a paragraph.
error-intv-cart-damaged = Diese Moduldatei ist beschädigt oder unvollständig.
# Context: Launch-failure reason: the .cfg text file next to the cartridge file, which says where its parts go in memory, has a mistake or asks for something unsupported. Room: a paragraph.
error-intv-cart-description = Die .cfg-Datei neben diesem Modul ist nicht verwendbar. Korrigieren oder verschieben Sie sie, um das Spiel ohne sie zu starten.
# Context: Launch-failure reason: the memory layout of the cartridge asks for more than the file has or uses addresses of the console. Room: a paragraph.
error-intv-cart-map = Die Speicheraufteilung dieses Moduls passt nicht zur Datei oder zur Konsole.
# Context: Launch-failure reason: the cartridge is made for JLP, a modern cartridge board with extra memory. JLP is its name. Room: a paragraph.
# Context: Intellivision setting: which console runs the game. The Executive ROM is the console's system ROM. Room: ~28 characters.
option-intv-model = Konsole
    .help = Die Konsole, auf der das Spiel läuft. Jede braucht ihr eigenes Executive-ROM. Die Änderung gilt ab dem nächsten Spielstart.
# Context: Intellivision console choice: the first model. Its name. Room: ~28 characters.
option-intv-model-intellivision = Intellivision
# Context: Intellivision console choice: the model that Sears sold. Its name. Room: ~28 characters.
option-intv-model-sears = Sears Super Video Arcade
# Context: Intellivision console choice: the smaller, later model. Its name. Room: ~28 characters.
option-intv-model-intellivision-2 = Intellivision II
# Context: Console setting for the optional speech module. Intellivoice is the product name.
option-intv-voice = Intellivoice
    .help = Schließt das Sprachmodul an. Fügen Sie das Sprach-ROM unter Einstellungen → BIOS hinzu.
# Context: Board status when the speech module is attached.
intv-voice-connected = Intellivoice angeschlossen.
# Context: Board status when the cartridge supports speech but the module is unplugged.
intv-voice-disconnected = Dieses Modul unterstützt Sprachausgabe. Aktivieren Sie dazu Intellivoice in den Konsoleneinstellungen.
# Context: Intellivision setting: which boot firmware starts the console, the original ROMs or the free replacement that comes with TopEmu. Hardcore, Ranked and Verify are mode names. Room: ~28 characters.
option-intv-firmware = Start-Firmware
    .help = Homebrew, die die Original-ROMs nicht benutzt, kann mit der offenen Start-Firmware von TopEmu starten. Normalerweise springt sie nur ein, wenn diese ROMs fehlen. Spiele aus der damaligen Zeit brauchen sie. Mit der offenen Firmware sind Hardcore, Ranked und Verify nicht verfügbar. Die Änderung gilt ab dem nächsten Start des Spiels.
# Context: Intellivision boot firmware choice, the default: the original ROMs, and the open firmware only if they are missing and the game can run without them. Room: ~28 characters.
option-intv-firmware-auto = Original, falls vorhanden
# Context: Intellivision boot firmware choice: use the open firmware even if the original ROMs are there. Room: ~28 characters.
option-intv-firmware-open = Immer offen
# Context: Board status when the console runs on the open boot firmware that comes with TopEmu. Room: a line or two.
intv-open-firmware = Läuft mit der offenen Start-Firmware von TopEmu statt mit den Original-ROMs. Hardcore, Ranked und Verify sind nicht verfügbar.
# Context: Controls page: horizontal axis of the Intellivision hand controller's 16-direction disc. Room: ~28 characters.
control-intv-hand-disc-x = Scheibe, links und rechts
# Context: Controls page: vertical axis of the Intellivision hand controller's 16-direction disc. Room: ~28 characters.
control-intv-hand-disc-y = Scheibe, hoch und runter
# Context: Intellivision status chip. $keys names bound keys and $panel the keypad panel. Some games also start with the controller disc. Room: ~55 characters.
shell-chip-start-keys-intv-hand = Mit { $keys } oder der Scheibe starten · { $panel }
# Context: Controls page: the two upper side action buttons on the Intellivision hand controller (wired as one contact). Room: ~28 characters.
control-intv-hand-top = Obere Tasten
# Context: Controls page: the lower left side action button on the Intellivision hand controller. Room: ~28 characters.
control-intv-hand-bottom-left = Untere linke Taste
# Context: Controls page: the lower right side action button on the Intellivision hand controller. Room: ~28 characters.
control-intv-hand-bottom-right = Untere rechte Taste

## The debugger.

# Context: Intellivision debugger, video chip pages, shown when there is no data yet. Room: a line.
debug-intv-none = Der Videochip ist an dieser Stelle nicht verfügbar.
# Context: Intellivision debugger, tab with the picture made of cards behind the objects; also the name of that picture in a list of what an object touched. Room: ~16 characters.
debug-intv-background = Hintergrund
# Context: Intellivision debugger, tab with every card. A card is a picture of 8 by 8 pixels, the console's word for a tile. Room: ~16 characters.
debug-intv-cards = Karten
# Context: Intellivision debugger, tab with the eight moving objects (sprites). Room: ~16 characters.
debug-intv-objects = Objekte
# Context: Intellivision debugger, tab that shows how far the video chip is in the present frame. Room: ~16 characters.
debug-intv-frame = Bildablauf
# Context: Intellivision debugger, video chip pages, value of a state. Room: ~8 characters.
debug-intv-yes = Ja
# Context: Intellivision debugger, video chip pages, value of a state. Room: ~8 characters.
debug-intv-no = Nein
# Context: Intellivision debugger, background page: the mode in which the background colours come from a stack of four colours. Room: a line.
debug-intv-colour-stack = Modus mit Farbstapel
# Context: Intellivision debugger, background page: the mode in which each card has its own foreground and background colour. Room: a line.
debug-intv-two-colours = Modus mit Vorder- und Hintergrundfarbe
# Context: Intellivision debugger, background page, name before the four colours of the stack. Room: ~16 characters.
debug-intv-stack = Farbstapel
# Context: Intellivision debugger, name before the border's colour; also the border in a list of what an object touched. Room: ~16 characters.
debug-intv-border = Rand
# Context: Intellivision debugger, background page: how many pixels the picture moves, and whether the border hides the first column and row of cards. $column and $row are Yes or No. Room: a line.
debug-intv-scroll = Nach rechts verschoben: { $right } · Nach unten verschoben: { $down } · Erste Spalte verdeckt: { $column } · Erste Zeile verdeckt: { $row }
# Context: Intellivision debugger, background and card pages: hint under the picture. Room: a line.
debug-intv-point = Zeige auf eine Karte, um ihre Details zu sehen.
# Context: Intellivision debugger, background page, the place under the pointer: its column and row, the address of its word and the word, both hexadecimal. Room: a line.
debug-intv-cell = Spalte { $column }, Zeile { $row } · Adresse { $address } · Wort { $word }
# Context: Intellivision debugger, background page, the card under the pointer with the numbers of its two colours. Room: a line.
debug-intv-cell-card = Karte { $card } · Vordergrundfarbe { $foreground } · Hintergrundfarbe { $background }
# Context: Intellivision debugger, background page, note on the card under the pointer: from here on the next colour of the stack is the background colour. Room: a line.
debug-intv-cell-advances = Der Farbstapel wechselt hier zur nächsten Farbe.
# Context: Intellivision debugger, background page, a place with four coloured squares instead of a card; $colours are four colour numbers. Room: a line.
debug-intv-cell-squares = Quadrate mit den Farben { $colours } · Hintergrundfarbe { $background }
# Context: Intellivision debugger, card page, heading over the cards of the graphics ROM. Room: ~24 characters.
debug-intv-graphics-rom = Grafik-ROM
# Context: Intellivision debugger, card page, heading over the cards of the graphics RAM. Room: ~24 characters.
debug-intv-graphics-ram = Grafik-RAM
# Context: Intellivision debugger, card page, the card under the pointer and its hexadecimal address. Room: a line.
debug-intv-card = Karte { $card } · Adresse { $address }
# Context: Intellivision debugger, object page, one of the eight objects in a list of what an object touched. Room: ~12 characters.
debug-intv-object = Objekt { $number }
# Context: Intellivision debugger, object page, number of the object's card and of its colour. Room: ~24 characters.
debug-intv-object-card = Karte { $card } · Farbe { $colour }
# Context: Intellivision debugger, object page, what the object has touched since the program cleared the list. Room: a line.
debug-intv-touched = Berührt: { $objects }
# Context: Intellivision debugger, object page, note on an object that is switched off. Room: ~24 characters.
debug-intv-object-off = Aus
# Context: Intellivision debugger, object page, note on an object that is on but not drawn. Room: ~24 characters.
debug-intv-object-hidden = Nicht gezeichnet
# Context: Intellivision debugger, object page, note on an object that takes no part in collisions. Room: ~24 characters.
debug-intv-object-passes = Keine Kollisionen
# Context: Intellivision debugger, object page, note on an object that the background covers. Room: ~24 characters.
debug-intv-object-behind = Hinter dem Hintergrund
# Context: Intellivision debugger, object page, note on an object drawn with left and right swapped. Room: ~24 characters.
debug-intv-mirror-x = Waagerecht gespiegelt
# Context: Intellivision debugger, object page, note on an object drawn upside down. Room: ~24 characters.
debug-intv-mirror-y = Senkrecht gespiegelt
# Context: Intellivision debugger, frame page: machine cycles and scan lines since the video chip asked for its interrupt. Room: a line.
debug-intv-position = Zyklus { $cycle } von { $cycles } · Zeile { $line } nach der Interruptanforderung
# Context: Intellivision debugger, frame page: what the processor can use now; $parts is a dash or a list of debug-intv-registers and debug-intv-graphics. Room: a line.
debug-intv-reach = Der Prozessor erreicht: { $parts }
# Context: Intellivision debugger, frame page: the registers of the video chip, in a list and in the legend of the frame bar. Room: ~24 characters.
debug-intv-registers = Register
# Context: Intellivision debugger, frame page: the graphics ROM and RAM, in a list and in the legend of the frame bar. Room: ~24 characters.
debug-intv-graphics = Grafikspeicher
# Context: Intellivision debugger, frame page, legend of the frame bar: the times when the video chip stops the processor to read a row of cards. Room: ~32 characters.
debug-intv-row-requests = Busanforderungen für Zeilen
# Context: Intellivision debugger, frame page: whether the program asked for a picture, whether the frame has one, and whether the interrupt request is on. Each value is Yes or No. Room: a line.
debug-intv-picture = Bild angefordert: { $requested } · Bild gezeigt: { $picture } · Interruptanforderung: { $interrupt }
# Context: Intellivision debugger, frame page: the video chip is not asking for the bus now. Room: a line.
debug-intv-bus-none = Keine Busanforderung
# Context: Intellivision debugger, frame page: the video chip asks the processor for the bus; $cycles is what is left of the request and $granted is Yes or No. Room: a line.
debug-intv-bus = Busanforderung, verbleibende Zyklen: { $cycles } · Rechtzeitig gewährt: { $granted }
# Context: Intellivision debugger, frame page: the row of cards drawn last, the row of the background table that is read next and the present entry of the colour stack, all counted from 0. Room: a line.
debug-intv-rows = Zuletzt gezeichnete Zeile: { $row } · Nächste Zeile der Tabelle: { $table } · Eintrag im Farbstapel: { $entry }
# Context: Intellivision debugger, frame page: how many rows of cards the picture moved down in this frame because the processor gave the bus too late. Room: a line.
debug-intv-late = Zeilen, um die das Bild nach unten rutschte, weil der Bus zu spät kam: { $rows }
# Context: Intellivision debugger, frame page, heading over the background words of the row of cards drawn last. Room: ~32 characters.
debug-intv-words = Wörter der letzten Zeile
# Context: Intellivision debugger, tab with the AY-3-8914 sound chip. Room: ~16 characters.
debug-intv-sound = Ton
# Context: Intellivision debugger, sound page, shown when there is no data yet. Room: a line.
debug-intv-sound-none = Der Soundchip ist an dieser Stelle nicht verfügbar.
# Context: Intellivision debugger, sound page, heading for the main console sound chip. Room: ~28 characters.
debug-intv-sound-main = Konsolen-AY-3-8914
# Context: Intellivision debugger, sound page, input clock in Hz and combined channel sum. Room: a line.
debug-intv-sound-clock = Takt: { $clock } Hz · Mischsumme: { $mix }
# Context: Intellivision debugger, sound page, table column header for channels A, B, C. Room: ~12 characters.
debug-intv-sound-channel = Kanal
# Context: Intellivision debugger, sound page, table column header for raw and effective tone period. Room: ~16 characters.
debug-intv-sound-period = Periode
# Context: Intellivision debugger, sound page, table column header for frequency and note name. Room: ~16 characters.
debug-intv-sound-pitch = Tonhöhe
# Context: Intellivision debugger, sound page, table column header for tone and noise mixer gates. Room: ~16 characters.
debug-intv-sound-gates = Tore
# Context: Intellivision debugger, sound page, table column header for volume or envelope mode. Room: ~16 characters.
debug-intv-sound-level = Pegel
# Context: Intellivision debugger, sound page, table column header for current DAC output. Room: ~12 characters.
debug-intv-sound-output = Ausgabe
# Context: Intellivision debugger, sound page, tone mixer gate enabled with square wave high. Room: ~12 characters.
debug-intv-sound-tone-high = Ton (hoch)
# Context: Intellivision debugger, sound page, tone mixer gate enabled with square wave low. Room: ~12 characters.
debug-intv-sound-tone-low = Ton (tief)
# Context: Intellivision debugger, sound page, noise mixer gate enabled. Room: ~12 characters.
debug-intv-sound-noise-gate = Rauschen
# Context: Intellivision debugger, sound page, channel using a fixed volume level (0 to 15) and its raw hex register. Room: ~20 characters.
debug-intv-sound-level-fixed = Fest { $level } ({ $raw })
# Context: Intellivision debugger, sound page, channel driven by the envelope at full scale and its raw hex register. Room: ~20 characters.
debug-intv-sound-level-env = Hüllkurve ({ $raw })
# Context: Intellivision debugger, sound page, channel driven by an attenuated envelope (divided by 2 or 4) and its raw hex register. Room: ~20 characters.
debug-intv-sound-level-env-shift = Hüllkurve ÷{ $divisor } ({ $raw })
# Context: Intellivision debugger, sound page, section heading for the noise generator. Room: ~20 characters.
debug-intv-sound-noise = Rauschgenerator
# Context: Intellivision debugger, sound page, noise generator raw period, effective period and LFSR hex value. Room: a line.
debug-intv-sound-noise-state = Periode: { $raw } (effektiv { $period }) · LFSR: { $lfsr }
# Context: Intellivision debugger, sound page, section heading for the envelope generator. Room: ~20 characters.
debug-intv-sound-envelope = Hüllkurvengenerator
# Context: Intellivision debugger, sound page, envelope period, shape flags, current level and state. Room: a line.
debug-intv-sound-envelope-state = Periode: { $period } · Form: { $shape } · Pegel: { $level } · { $state }
# Context: Intellivision debugger, sound page, envelope generator is ascending. Room: ~12 characters.
debug-intv-sound-env-rising = Steigend
# Context: Intellivision debugger, sound page, envelope generator is descending. Room: ~12 characters.
debug-intv-sound-env-falling = Fallend
# Context: Intellivision debugger, sound page, envelope generator is held. Room: ~12 characters.
debug-intv-sound-env-held = Gehalten
# Context: Intellivision debugger, sound page, section heading for the two controller I/O ports. Room: ~20 characters.
debug-intv-sound-ports = E/A-Ports
# Context: Intellivision debugger, sound page, I/O port configured as input. Room: ~10 characters.
debug-intv-sound-port-in = Eingang
# Context: Intellivision debugger, sound page, I/O port configured as output. Room: ~10 characters.
debug-intv-sound-port-out = Ausgang
# Context: Intellivision debugger, sound page, one I/O port line with port letter, bus address, direction and hex byte. Room: a line.
debug-intv-sound-port-row = Port { $port } ({ $address }): { $direction } · { $value }
# Context: Intellivision debugger, sound page, section heading for raw registers in machine bus address order. Room: ~32 characters.
debug-intv-sound-registers = Register (Busadressreihenfolge)
