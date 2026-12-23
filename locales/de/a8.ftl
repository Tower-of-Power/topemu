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
