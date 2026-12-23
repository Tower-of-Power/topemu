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
