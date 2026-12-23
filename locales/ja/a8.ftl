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

# Context: Name of the Atari XEGS debugger tab with the PIA ports and the memory map. Room: ~16 characters.
debug-a8-system = PIA とマップ

# Context: Atari XEGS PIA and memory map tab, when the machine cannot be read now.
debug-a8-unavailable = この時点では PIA とメモリーマップを表示できません。

# Context: Atari XEGS PIA table, column heading: port name. Room: ~10 characters.
debug-a8-port = ポート

# Context: Atari XEGS PIA table, column heading: the value a CPU read returns. Room: ~10 characters.
debug-a8-read = 読み出し

# Context: Atari XEGS PIA table, column heading: output latch. Room: ~10 characters.
debug-a8-latch = ラッチ

# Context: Atari XEGS PIA table, column heading: data direction register. Room: ~10 characters.
debug-a8-direction = 方向

# Context: Atari XEGS PIA table, column heading: control register. Room: ~10 characters.
debug-a8-control = 制御

# Context: Atari XEGS PIA tab. The value of PORTB that the memory mapper senses. $value is a hexadecimal byte.
debug-a8-mapping = メモリーマッパーから見た PORTB: { $value }

# Context: Atari XEGS PIA tab, when last-writer tracking is off.
debug-a8-writer-off = PORTB に書き込んだ命令を表示するには、最終書き込みの追跡をオンにしてください。

# Context: Atari XEGS PIA tab, when no write to PORTB happened since last-writer tracking started.
debug-a8-writer-before = 追跡の開始以降、PORTB への書き込みはありません。

# Context: Atari XEGS PIA tab. The instruction that last wrote PORTB. $pc is its address, $value the byte and $tick the machine time.
debug-a8-writer-pc = PORTB への最終書き込み { $pc }: { $value }、ティック { $tick }

# Context: Atari XEGS PIA tab. The last write to PORTB, when its instruction is unknown. $value is the byte and $tick the machine time.
debug-a8-writer-other = PORTB への最終書き込み: { $value }、ティック { $tick }

# Context: Atari XEGS PIA tab, heading of the memory map table.
debug-a8-map = メモリーマップ

# Context: Atari XEGS memory map. SALLY is the CPU and ANTIC the display chip.
debug-a8-map-note = SALLY と ANTIC は同じマップを使います。

# Context: Atari XEGS memory map entry: operating system ROM. Room: ~24 characters.
debug-a8-os = OS ROM

# Context: Atari XEGS memory map entry: the self-test part of the OS ROM. Room: ~24 characters.
debug-a8-self-test = セルフテスト ROM

# Context: Atari XEGS memory map entry: built-in BASIC ROM. Room: ~24 characters.
debug-a8-basic = BASIC ROM

# Context: Atari XEGS memory map entry: ROM of the built-in game. Room: ~24 characters.
debug-a8-game = 内蔵ゲーム ROM

# Context: Atari XEGS memory map entry: cartridge ROM. Room: ~24 characters.
debug-a8-cartridge = カートリッジ ROM

# Context: Atari XEGS memory map entry: cartridge ROM. $bank is the selected bank number. Room: ~24 characters.
debug-a8-cartridge-bank = カートリッジ ROM、バンク { $bank }

# Context: Atari XEGS memory map entry: addresses that switch the cartridge bank. Room: ~24 characters.
debug-a8-cartridge-control = カートリッジ制御

# Context: Atari XEGS memory map entry: addresses left for expansion devices. Room: ~24 characters.
debug-a8-expansion = 拡張
