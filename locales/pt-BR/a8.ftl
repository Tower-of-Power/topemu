# Context: Name returned for an explicitly opened headless or MCP session.
a8-system-name = Atari XEGS

# Context: Additional guidance for a missing or invalid stock firmware image in a headless launch.
a8-firmware-help = { $detail } Forneça um firmware reconhecido do Atari XEGS em bios ou bios_dir.

# Context: Additional guidance when the cartridge resolver cannot choose a cartridge scheme.
a8-cartridge-help = { $detail } Forneça um cartucho do Atari XEGS e informe cart_type se a detecção for ambígua.

# Context: Refusal when cartridge identification names another Atari console.
a8-cartridge-family = Este cartucho pertence a outro sistema. Forneça um cartucho do Atari XEGS.

# Context: Refusal when the selected device is unavailable on an Atari XEGS controller port.
a8-invalid-port = A porta { $port } do Atari XEGS não aceita { $device }. Escolha empty, joystick ou paddles.

# Context: Usage of the headless Atari XEGS command in command-line help.
a8-headless-usage = topemu --headless --a8 CARTUCHO|- QUADROS [opções do XEGS em top-run --help]

# Context: An MCP request supplied XEGS options with a different system selected.
a8-mcp-options = Informe system a8 para usar as opções do Atari XEGS.

# Context: An MCP request supplied a cartridge inside the XEGS options object.
a8-mcp-cartridge = Forneça o cartucho do Atari XEGS em path.

# Context: An MCP request supplied both the general bios argument and an XEGS firmware option.
a8-mcp-firmware = Forneça o firmware do Atari XEGS em bios ou nas opções de a8.
