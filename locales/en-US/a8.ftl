# Context: Name returned for an explicitly opened headless or MCP session.
a8-system-name = Atari XEGS

# Context: Additional guidance for a missing or invalid stock firmware image in a headless launch.
a8-firmware-help = { $detail } Supply recognized Atari XEGS firmware with bios or bios_dir.

# Context: Additional guidance when the cartridge resolver cannot choose a cartridge scheme.
a8-cartridge-help = { $detail } Supply an Atari XEGS cartridge and specify cart_type when detection is ambiguous.

# Context: Refusal when cartridge identification names another Atari console.
a8-cartridge-family = This cartridge belongs to another system. Supply an Atari XEGS cartridge.

# Context: Refusal when the selected device is unavailable on an Atari XEGS controller port.
a8-invalid-port = Atari XEGS port { $port } cannot use { $device }. Choose empty, joystick or paddles.

# Context: Usage of the headless Atari XEGS command in command-line help.
a8-headless-usage = topemu --headless --a8 CARTRIDGE|- FRAMES [XEGS options from top-run --help]

# Context: An MCP request supplied XEGS options with a different system selected.
a8-mcp-options = Supply system a8 to use Atari XEGS options.

# Context: An MCP request supplied a cartridge inside the XEGS options object.
a8-mcp-cartridge = Supply the Atari XEGS cartridge through path.

# Context: An MCP request supplied both the general bios argument and an XEGS firmware option.
a8-mcp-firmware = Supply Atari XEGS firmware in either bios or a8 options.

# Context: Name of the Atari XEGS debugger tab with the PIA ports and the memory map. Room: ~16 characters.
debug-a8-system = PIA and map

# Context: Atari XEGS PIA and memory map tab, when the machine cannot be read now.
debug-a8-unavailable = The PIA and the memory map are unavailable at this point.

# Context: Atari XEGS PIA table, column heading: port name. Room: ~10 characters.
debug-a8-port = Port

# Context: Atari XEGS PIA table, column heading: the value a CPU read returns. Room: ~10 characters.
debug-a8-read = Read

# Context: Atari XEGS PIA table, column heading: output latch. Room: ~10 characters.
debug-a8-latch = Latch

# Context: Atari XEGS PIA table, column heading: data direction register. Room: ~10 characters.
debug-a8-direction = Direction

# Context: Atari XEGS PIA table, column heading: control register. Room: ~10 characters.
debug-a8-control = Control

# Context: Atari XEGS PIA tab. The value of PORTB that the memory mapper senses. $value is a hexadecimal byte.
debug-a8-mapping = PORTB at the memory mapper: { $value }

# Context: Atari XEGS PIA tab, when last-writer tracking is off.
debug-a8-writer-off = Turn on last-writer tracking to see what wrote PORTB.

# Context: Atari XEGS PIA tab, when no write to PORTB happened since last-writer tracking started.
debug-a8-writer-before = No write to PORTB since tracking started.

# Context: Atari XEGS PIA tab. The instruction that last wrote PORTB. $pc is its address, $value the byte and $tick the machine time.
debug-a8-writer-pc = PORTB last written at { $pc }: { $value }, tick { $tick }

# Context: Atari XEGS PIA tab. The last write to PORTB, when its instruction is unknown. $value is the byte and $tick the machine time.
debug-a8-writer-other = PORTB last written: { $value }, tick { $tick }

# Context: Atari XEGS PIA tab, heading of the memory map table.
debug-a8-map = Memory map

# Context: Atari XEGS memory map. SALLY is the CPU and ANTIC the display chip.
debug-a8-map-note = SALLY and ANTIC share this map.

# Context: Atari XEGS memory map entry: operating system ROM. Room: ~24 characters.
debug-a8-os = OS ROM

# Context: Atari XEGS memory map entry: the self-test part of the OS ROM. Room: ~24 characters.
debug-a8-self-test = Self-test ROM

# Context: Atari XEGS memory map entry: built-in BASIC ROM. Room: ~24 characters.
debug-a8-basic = BASIC ROM

# Context: Atari XEGS memory map entry: ROM of the built-in game. Room: ~24 characters.
debug-a8-game = Built-in game ROM

# Context: Atari XEGS memory map entry: cartridge ROM. Room: ~24 characters.
debug-a8-cartridge = Cartridge ROM

# Context: Atari XEGS memory map entry: cartridge ROM. $bank is the selected bank number. Room: ~24 characters.
debug-a8-cartridge-bank = Cartridge ROM, bank { $bank }

# Context: Atari XEGS memory map entry: addresses that switch the cartridge bank. Room: ~24 characters.
debug-a8-cartridge-control = Cartridge control

# Context: Atari XEGS memory map entry: addresses left for expansion devices. Room: ~24 characters.
debug-a8-expansion = Expansion
