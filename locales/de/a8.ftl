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

# Context: Atari XEGS Guest faults panel, button that turns the fault detectors on. Room: ~24 characters.
debug-a8-fault-start = Prüfungen starten

# Context: Atari XEGS Guest faults panel, button that turns the fault detectors off. Room: ~24 characters.
debug-a8-fault-stop = Prüfungen stoppen

# Context: Atari XEGS Guest faults panel, button that empties the list of findings. Room: ~24 characters.
debug-a8-fault-clear = Meldungen löschen

# Context: Atari XEGS Guest faults panel, hint while the detectors are off. Room: one or two lines.
debug-a8-fault-hint = Starte die Prüfungen und führe das Spiel dann normal oder schrittweise aus, um Hardwarefehler zu finden.

# Context: Atari XEGS Guest faults panel, note while the detectors are on. Room: one or two lines.
debug-a8-fault-coverage = Jede Regel behält eine Meldung und zählt Wiederholungen. Beim Stoppen werden die Meldungen verworfen.

# Context: Atari XEGS Guest faults panel, empty state while the detectors run. Room: one line.
debug-a8-fault-empty = Noch keine Meldungen.

# Context: Atari XEGS Guest faults panel, button under a finding that copies a question for an AI assistant. Room: ~24 characters.
debug-a8-fault-copy = Prompt kopieren

# Context: Atari XEGS Guest faults panel, $pc is the hex address of the CPU instruction behind a finding. SALLY is the name of the CPU. Followed by the number of occurrences. Room: ~32 characters.
debug-a8-fault-pc = SALLY-Befehl { $pc }

# Context: Atari XEGS Guest faults panel, how often a finding happened. Room: ~32 characters.
debug-a8-fault-count = Vorkommen: { $count }

# Context: Atari XEGS Guest faults panel, question ending the copied prompt for a finding; read by an AI assistant. Room: a paragraph.
debug-a8-fault-prompt = Hilf mir, die Ursache für diese Meldung beim Atari XEGS zu finden, und schlage bei Bedarf eine Änderung vor.

# Context: Atari XEGS Guest faults panel, title: the game wrote to RAM that a ROM was covering. OS is the console firmware. Room: ~48 characters.
debug-a8-fault-rom = Schreibzugriff unter dem OS-ROM verloren

# Context: Atari XEGS Guest faults panel, description (also in the copied prompt): $value and $address are hexadecimal, such as $5A and $C123. PORTB is a hardware register, keep it. Room: a paragraph.
debug-a8-fault-rom-text = Das Spiel hat { $value } nach { $address } geschrieben, während dort das OS-ROM den RAM verdeckte. Die Hardware verwirft diesen Schreibzugriff. Lösche Bit 0 von PORTB, um den RAM ab $C000 zu erreichen, oder setze Bit 7 für den RAM bei $5000.

# Context: Atari XEGS Guest faults panel, title: the CPU met an opcode that stops it. Room: ~48 characters.
debug-a8-fault-jam = Die CPU blieb an einem JAM-Opcode stehen

# Context: Atari XEGS Guest faults panel, description (also in the copied prompt): $value and $address are hexadecimal, such as $02 and $A000. SALLY is the name of the CPU. Room: a paragraph.
debug-a8-fault-jam-text = SALLY hat bei { $address } den Opcode { $value } ausgeführt, der sie bis zu einem Reset anhält. Das Spiel ist vermutlich in Daten oder in die falsche Modulbank gesprungen.
