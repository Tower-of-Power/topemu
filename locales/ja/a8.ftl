# Context: Name returned for an explicitly opened headless or MCP session.
a8-system-name = Atari XEGS

# Context: Additional guidance for a missing or invalid stock firmware image in a headless launch.
a8-firmware-help = { $detail } bios または bios_dir に対応する Atari XEGS のファームウェアを指定してください。

# Context: Additional guidance when the cartridge resolver cannot choose a cartridge scheme.
a8-cartridge-help = { $detail } Atari XEGS のカートリッジを指定し、種類を判別できない場合は cart_type を指定してください。

# Context: Refusal when cartridge identification names another Atari console.
a8-cartridge-family = このカートリッジは別のシステム用です。Atari XEGS 用のカートリッジを指定してください。

# Context: Refusal when the selected device is unavailable on an Atari XEGS controller port.
a8-invalid-port = Atari XEGS のポート { $port } では { $device } を使用できません。empty、joystick、paddles のいずれかを指定してください。

# Context: Usage of the headless Atari XEGS command in command-line help.
a8-headless-usage = topemu --headless --a8 カートリッジ|- フレーム数 [top-run --help の XEGS オプション]

# Context: An MCP request supplied XEGS options with a different system selected.
a8-mcp-options = Atari XEGS のオプションを使用するには system に a8 を指定してください。

# Context: An MCP request supplied a cartridge inside the XEGS options object.
a8-mcp-cartridge = path に Atari XEGS のカートリッジを指定してください。

# Context: An MCP request supplied both the general bios argument and an XEGS firmware option.
a8-mcp-firmware = Atari XEGS のファームウェアは bios または a8 オプションのどちらか一方に指定してください。
