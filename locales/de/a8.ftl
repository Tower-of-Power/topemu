# Context: Name returned for an explicitly opened headless or MCP session.
a8-system-name = Atari XEGS

# Context: Additional guidance for a missing or invalid stock firmware image in a headless launch.
a8-firmware-help = { $detail } Gib eine erkannte Atari-XEGS-Firmware mit bios oder bios_dir an.

# Context: Additional guidance when the cartridge resolver cannot choose a cartridge scheme.
a8-cartridge-help = { $detail } Gib ein Atari-XEGS-Modul an und wähle bei mehrdeutiger Erkennung cart_type.

# Context: Refusal when cartridge identification names another Atari console.
a8-cartridge-family = Dieses Modul gehört zu einem anderen System. Gib ein Atari-XEGS-Modul an.

# Context: Refusal when the selected device is unavailable on an Atari XEGS controller port.
a8-invalid-port = Atari-XEGS-Anschluss { $port } unterstützt { $device } nicht. Wähle empty, joystick oder paddles.

# Context: Usage of the headless Atari XEGS command in command-line help.
a8-headless-usage = topemu --headless --a8 MODUL|- BILDER [XEGS-Optionen aus top-run --help]

# Context: An MCP request supplied XEGS options with a different system selected.
a8-mcp-options = Gib system a8 an, um Atari-XEGS-Optionen zu verwenden.

# Context: An MCP request supplied a cartridge inside the XEGS options object.
a8-mcp-cartridge = Gib das Atari-XEGS-Modul in path an.

# Context: An MCP request supplied both the general bios argument and an XEGS firmware option.
a8-mcp-firmware = Gib die Atari-XEGS-Firmware in bios oder in den a8-Optionen an.

# Context: Name of the Atari XEGS debugger tab with the PIA ports and the memory map. Room: ~16 characters.
debug-a8-system = PIA und Karte

# Context: Atari XEGS PIA and memory map tab, when the machine cannot be read now.
debug-a8-unavailable = PIA und Speicherkarte sind an dieser Stelle nicht verfügbar.

# Context: Atari XEGS PIA table, column heading: port name. Room: ~10 characters.
debug-a8-port = Port

# Context: Atari XEGS PIA table, column heading: the value a CPU read returns. Room: ~10 characters.
debug-a8-read = Lesewert

# Context: Atari XEGS PIA table, column heading: output latch. Room: ~10 characters.
debug-a8-latch = Latch

# Context: Atari XEGS PIA table, column heading: data direction register. Room: ~10 characters.
debug-a8-direction = Richtung

# Context: Atari XEGS PIA table, column heading: control register. Room: ~10 characters.
debug-a8-control = Steuerung

# Context: Atari XEGS PIA tab. The value of PORTB that the memory mapper senses. $value is a hexadecimal byte.
debug-a8-mapping = PORTB am Speicher-Mapper: { $value }

# Context: Atari XEGS PIA tab, when last-writer tracking is off.
debug-a8-writer-off = Schalte die Verfolgung des letzten Schreibers ein, um zu sehen, was PORTB geschrieben hat.

# Context: Atari XEGS PIA tab, when no write to PORTB happened since last-writer tracking started.
debug-a8-writer-before = Seit Beginn der Verfolgung wurde PORTB nicht geschrieben.

# Context: Atari XEGS PIA tab. The instruction that last wrote PORTB. $pc is its address, $value the byte and $tick the machine time.
debug-a8-writer-pc = PORTB zuletzt geschrieben bei { $pc }: { $value }, Tick { $tick }

# Context: Atari XEGS PIA tab. The last write to PORTB, when its instruction is unknown. $value is the byte and $tick the machine time.
debug-a8-writer-other = PORTB zuletzt geschrieben: { $value }, Tick { $tick }

# Context: Atari XEGS PIA tab, heading of the memory map table.
debug-a8-map = Speicherkarte

# Context: Atari XEGS memory map. SALLY is the CPU and ANTIC the display chip.
debug-a8-map-note = SALLY und ANTIC nutzen dieselbe Karte.

# Context: Atari XEGS memory map entry: operating system ROM. Room: ~24 characters.
debug-a8-os = OS-ROM

# Context: Atari XEGS memory map entry: the self-test part of the OS ROM. Room: ~24 characters.
debug-a8-self-test = Selbsttest-ROM

# Context: Atari XEGS memory map entry: built-in BASIC ROM. Room: ~24 characters.
debug-a8-basic = BASIC-ROM

# Context: Atari XEGS memory map entry: ROM of the built-in game. Room: ~24 characters.
debug-a8-game = ROM des eingebauten Spiels

# Context: Atari XEGS memory map entry: cartridge ROM. Room: ~24 characters.
debug-a8-cartridge = Modul-ROM

# Context: Atari XEGS memory map entry: cartridge ROM. $bank is the selected bank number. Room: ~24 characters.
debug-a8-cartridge-bank = Modul-ROM, Bank { $bank }

# Context: Atari XEGS memory map entry: addresses that switch the cartridge bank. Room: ~24 characters.
debug-a8-cartridge-control = Modulsteuerung

# Context: Atari XEGS memory map entry: addresses left for expansion devices. Room: ~24 characters.
debug-a8-expansion = Erweiterung

# Context: Atari XEGS cartridge type with no known board name; $number is its catalogue number. Room: ~40 characters.
a8-type-other = Modultyp { $number }

# Context: Atari XEGS cartridge type: $board is a board maker or family name, not translated; $size is in KB. Room: ~40 characters.
a8-type-named = { $board }-Modul, { $size } KB

# Context: Atari XEGS cartridge type: a plain cartridge without bank switching; $size is in KB. Room: ~40 characters.
a8-type-standard = Standard, { $size } KB

# Context: Atari XEGS cartridge type: a plain cartridge seen in the lower half of the cartridge area; $size is in KB. Room: ~40 characters.
a8-type-low = Untere Bank, { $size } KB

# Context: Atari XEGS cartridge type: a bank-switched XEGS board (XEGS is a name, not translated); $size is in KB. Room: ~40 characters.
a8-type-banked = XEGS mit Bänken, { $size } KB

# Context: Atari XEGS cartridge type: the other wiring of a bank-switched XEGS board; $size is in KB. Room: ~40 characters.
a8-type-banked-alternate = XEGS mit Bänken, Variante, { $size } KB

# Context: Atari XEGS cartridge type: a bank-switched XEGS board that the program can turn off; $size is in KB. Room: ~40 characters.
a8-type-banked-switchable = XEGS mit Bänken, abschaltbar, { $size } KB

# Context: Atari XEGS cartridge type: a file holding the chip contents in the order the chip stores them; $board is a board name, $size is in KB. Room: ~40 characters.
a8-type-raw = { $board }-Modul, rohe Chip-Reihenfolge, { $size } KB

# Context: Window and library title of a console started without a cartridge, running its built-in game.
a8-start-game-name = Atari XEGS (eingebautes Spiel)

# Context: Window and library title of a console started without a cartridge, running its built-in BASIC (a name, not translated).
a8-start-basic-name = Atari XEGS (BASIC)

# Context: Entry of the "Start console without a game" menu: the Atari XEGS with its built-in game. Room: ~40 characters.
a8-menu-start-game = Atari XEGS (eingebautes Spiel)

# Context: Entry of the "Start console without a game" menu: the Atari XEGS in its built-in BASIC. Room: ~40 characters.
a8-menu-start-basic = Atari XEGS (BASIC)

# Context: Title of the Atari XEGS cartridge type dialog; $title is the game file name. Room: one or two lines.
a8-type-title = Modultyp für { $title } wählen

# Context: Body of the Atari XEGS cartridge type dialog. Room: three lines.
a8-type-body = Diese Datei passt zu mehr als einem Modultyp. Wenn das Spiel nicht startet oder falsch aussieht, ändere den Typ in seinen Einstellungen.

# Context: Launch-failure reason: no Atari XEGS operating system ROM was found. "Settings → BIOS" is the screen. Room: a paragraph.
a8-error-firmware-os = Die Atari XEGS-Firmware wurde nicht gefunden. Füge unter Einstellungen → BIOS das kombinierte 32-KB-ROM oder das 16-KB-Betriebssystem-ROM hinzu.

# Context: Launch-failure reason: BASIC (a name, not translated) was asked for and its ROM was not found. Room: a paragraph.
a8-error-firmware-basic = Atari BASIC wurde nicht gefunden. Füge unter Einstellungen → BIOS das 8-KB-BASIC-ROM oder das kombinierte 32-KB-ROM hinzu.

# Context: Launch-failure reason: the built-in game was asked for and its ROM was not found. Room: a paragraph.
a8-error-firmware-game = Das eingebaute Spiel wurde nicht gefunden. Füge unter Einstellungen → BIOS das 8-KB-Spiel-ROM oder das kombinierte 32-KB-ROM hinzu.

# Context: Launch-failure reason: a firmware file exists but cannot be used; $slot names it and $detail is the cause. Room: a paragraph.
a8-error-firmware-unusable = { -product-name } konnte { $slot } nicht verwenden. Prüfe die Datei unter Einstellungen → BIOS. { $detail }

# Context: Launch-failure reason: an Atari XEGS cartridge file is cut short. Room: a paragraph.
a8-error-cart-truncated = Diese Datei ist unvollständig. Besorge eine vollständige Kopie des Spiels.

# Context: Launch-failure reason: the file header names a cartridge type that is not supported; $number is that type. Room: a paragraph.
a8-error-cart-unsupported = Diese Datei ist für den Modultyp { $number }, der nicht unterstützt wird.

# Context: Launch-failure reason: the cartridge type saved for this game does not fit its file. "Cartridge type" and "Auto" are settings labels. Room: a paragraph.
a8-error-cart-wrong-choice = Der für dieses Spiel gewählte Modultyp passt nicht zur Datei. Stelle in den Einstellungen des Spiels den Modultyp auf Auto.

# Context: Launch-failure reason: the file size matches no Atari XEGS cartridge; $bytes is the size. Room: a paragraph.
a8-error-cart-size = Diese Datei ist { $bytes } Byte groß. Das ist keine Größe eines Atari XEGS-Moduls.

# Context: Launch-failure reason: the file fits several Atari XEGS cartridge types. Room: a paragraph.
a8-error-cart-ambiguous = Diese Datei passt zu mehr als einem Modultyp. Wähle den Modultyp in den Einstellungen des Spiels.

# Context: Console switch name: the momentary Start key of the Atari XEGS, as printed on the console. Room: ~12 characters.
a8-console-start = Start

# Context: Console switch name: the momentary Option key of the Atari XEGS, as printed on the console. Room: ~12 characters.
a8-console-option = Option

# Context: Tooltip of the Atari XEGS Reset button. Room: one line.
a8-console-reset-hint = Drückt die Reset-Taste der Konsole. Die Maschine wird nicht ausgeschaltet.

# Context: Checkbox and menu item: whether the XEGS keyboard is plugged into the console. Room: ~16 characters.
a8-console-keyboard = Tastatur

# Context: Tooltip of the Keyboard checkbox of the Atari XEGS. Room: one line.
a8-console-keyboard-hint = Die XEGS-Tastatur an die Konsole anschließen oder abziehen.

# Context: Button and menu item that opens the on-screen keyboard. Room: ~24 characters.
a8-console-screen-keyboard = Bildschirmtastatur

# Context: Title of the Atari XEGS on-screen keyboard window. Room: ~24 characters.
a8-keyboard-title = XEGS-Tastatur

# Context: On-screen keyboard window, when the keyboard is unplugged from the console. Room: one line.
a8-keyboard-detached = Die Tastatur ist nicht an die Konsole angeschlossen.

# Context: On-screen keyboard window button that plugs the keyboard in. Room: ~16 characters.
a8-keyboard-attach = Anschließen

# Context: Help line under the on-screen keyboard. Shift and Control are key names, not translated. Room: two lines.
a8-keyboard-hint = Shift und Control bleiben für die nächste Taste aktiv. Mit einem Controller bewegst du dich mit dem Steuerkreuz, drückst mit der Bestätigen-Taste und schließt mit der Zurück-Taste.

# Context: Atari XEGS General tab: the television standard of the console. Room: ~24 characters.
option-a8-video = TV-Norm
    .help = NTSC-Konsolen wurden in Amerika verkauft, PAL-Konsolen in Europa.

# Context: Television standard choice. Room: ~8 characters.
option-a8-video-ntsc = NTSC

# Context: Television standard choice. Room: ~8 characters.
option-a8-video-pal = PAL

# Context: Atari XEGS General tab: run-ahead, an input lag reduction. Room: ~24 characters.
option-a8-run-ahead = Run-ahead
    .help = Zeigt Bilder früher, um die Eingabeverzögerung zu verbergen.

# Context: Run-ahead choice. Room: ~16 characters.
option-a8-run-ahead-0 = Aus

# Context: Run-ahead choice. Room: ~16 characters.
option-a8-run-ahead-1 = Ein Bild

# Context: Run-ahead choice. Room: ~16 characters.
option-a8-run-ahead-2 = Zwei Bilder

# Context: Atari XEGS Controls tab: the device plugged into port 1. Room: ~24 characters.
option-a8-port1 = Anschluss 1
    .help = Was an diesem Anschluss der Konsole steckt.

# Context: Choice of the Atari XEGS port 1 option. Room: ~28 characters.
option-a8-port1-joystick = Joystick

# Context: Choice of the Atari XEGS port 1 option. Room: ~28 characters.
option-a8-port1-paddles = Atari-Paddles

# Context: Choice of the Atari XEGS port 1 option. Room: ~28 characters.
option-a8-port1-lightgun = XG-1-Lichtpistole

# Context: Choice of the Atari XEGS port 1 option. Room: ~28 characters.
option-a8-port1-empty = Nichts

# Context: Atari XEGS Controls tab: the device plugged into port 2. Room: ~24 characters.
option-a8-port2 = Anschluss 2
    .help = Was an diesem Anschluss der Konsole steckt.

# Context: Choice of the Atari XEGS port 2 option. Room: ~28 characters.
option-a8-port2-joystick = Joystick

# Context: Choice of the Atari XEGS port 2 option. Room: ~28 characters.
option-a8-port2-paddles = Atari-Paddles

# Context: Choice of the Atari XEGS port 2 option. Room: ~28 characters.
option-a8-port2-lightgun = XG-1-Lichtpistole

# Context: Choice of the Atari XEGS port 2 option. Room: ~28 characters.
option-a8-port2-empty = Nichts

# Context: Atari XEGS Controls tab: whether the keyboard peripheral is plugged in. Room: ~24 characters.
option-a8-keyboard = Tastatur
    .help = Die XEGS-Tastatur wird an die Konsole angeschlossen. Automatisch schließt sie für BASIC an.

# Context: Keyboard choice. Room: ~16 characters.
option-a8-keyboard-auto = Automatisch

# Context: Keyboard choice: plugged in. Room: ~16 characters.
option-a8-keyboard-attached = Verbunden

# Context: Keyboard choice: unplugged. Room: ~16 characters.
option-a8-keyboard-detached = Getrennt

# Context: Atari XEGS Video tab: the borders around the picture. Room: ~24 characters.
option-a8-crop = Ränder
    .help = Ausgeblendet zeigt den üblichen TV-Bildausschnitt. Sichtbar zeigt auch die sichtbaren Randbereiche.

# Context: Border choice. Room: ~16 characters.
option-a8-crop-active = Ausgeblendet

# Context: Border choice. Room: ~16 characters.
option-a8-crop-full = Sichtbar

# Context: Atari XEGS Video tab: the shape of the picture. Room: ~24 characters.
option-a8-aspect = Seitenverhältnis
    .help = Die Form des Bildes.

# Context: Aspect choice: as on a television. Room: ~24 characters.
option-a8-aspect-television = TV

# Context: Aspect choice. Room: ~24 characters.
option-a8-aspect-square = Quadratische Pixel

# Context: BIOS settings row and launch-failure text: the Atari XEGS operating system ROM. Room: ~32 characters.
settings-bios-slot-a8-os-16k = Atari XEGS-Betriebssystem

# Context: BIOS settings row and launch-failure text: the BASIC ROM. Room: ~32 characters.
settings-bios-slot-a8-basic = Atari BASIC

# Context: BIOS settings row and launch-failure text: the ROM of the built-in game. Room: ~32 characters.
settings-bios-slot-a8-xegs-game = Eingebautes Spiel des Atari XEGS

# Context: BIOS settings row and launch-failure text: one ROM holding the operating system, BASIC and the game. Room: ~32 characters.
settings-bios-slot-a8-xegs-combined = Kombinierte Atari XEGS-Firmware

# Context: BIOS settings, detail text of an Atari XEGS firmware row. Room: one or two lines.
settings-bios-detail-a8-os-16k = Das 16-KB-Betriebssystem-ROM. Mit dem kombinierten 32-KB-ROM nicht nötig.

# Context: BIOS settings, detail text of an Atari XEGS firmware row. Room: one or two lines.
settings-bios-detail-a8-basic = Das 8-KB-BASIC-ROM, nötig, um BASIC ohne das kombinierte ROM zu starten.

# Context: BIOS settings, detail text of an Atari XEGS firmware row. Room: one or two lines.
settings-bios-detail-a8-xegs-game = Das 8-KB-Spiel-ROM, nötig, um das eingebaute Spiel ohne das kombinierte ROM zu starten.

# Context: BIOS settings, detail text of an Atari XEGS firmware row. Room: one or two lines.
settings-bios-detail-a8-xegs-combined = Ein 32-KB-ROM mit Betriebssystem, BASIC und eingebautem Spiel.

# Context: Guest faults button to start tracking. Room: ~24 characters.
debug-a8-fault-start = Prüfungen starten

# Context: Guest faults button to stop tracking. Room: ~24 characters.
debug-a8-fault-stop = Prüfungen stoppen

# Context: Guest faults button to clear findings. Room: ~24 characters.
debug-a8-fault-clear = Meldungen löschen

# Context: Guest faults hint displayed while tracking is off. Room: two lines.
debug-a8-fault-hint = Starte die Prüfungen. Führe das Spiel dann normal oder schrittweise aus.

# Context: Guest faults status displayed while tracking is on. Room: two lines.
debug-a8-fault-coverage = Jede Regel behält eine Meldung und zählt Wiederholungen. Beim Stoppen werden die Meldungen verworfen.

# Context: Instruction address in hexadecimal. SALLY is the CPU name. Room: ~32 characters.
debug-a8-fault-pc = SALLY-Befehl { $pc }

# Context: Number of times the rule fired. Room: ~32 characters.
debug-a8-fault-count = Vorkommen: { $count }

# Context: Question at the end of the copied prompt. Room: a paragraph.
debug-a8-fault-prompt = Hilf mir, die Ursache für diese Meldung beim Atari XEGS zu finden, und schlage bei Bedarf eine Änderung vor.

# Context: Title for a write ignored by firmware ROM. Room: ~48 characters.
debug-a8-fault-rom = Schreiben ins Firmware-ROM ignoriert

# Context: Description of an ignored ROM write. $value and $address are hexadecimal.
debug-a8-fault-rom-text = SALLY hat { $value } nach { $address } geschrieben, während das Firmware-ROM den RAM dort verdeckte. Der Schreibzugriff änderte den RAM nicht.

# Context: Title for a write to cartridge control while the slot is empty. Room: ~48 characters.
debug-a8-fault-empty-cart = Schreibzugriff auf leeren Modulschacht

# Context: Description of a write to an empty cartridge slot. $value and $address are hexadecimal.
debug-a8-fault-empty-cart-text = SALLY hat { $value } an die Modulsteueradresse { $address } geschrieben. Es war kein Modul eingesetzt.

# Context: Title for a CPU halted on JAM. Room: ~48 characters.
debug-a8-fault-jam = Die CPU blieb an einem JAM-Opcode stehen

# Context: Description of SALLY halting. $value and $address are hexadecimal.
debug-a8-fault-jam-text = SALLY hat den Opcode { $value } bei { $address } gelesen und hält bis zum Reset an.
