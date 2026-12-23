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

# Context: Atari XEGS Guest faults panel, button that turns the fault detectors on. Room: ~24 characters.
debug-a8-fault-start = 検出を開始

# Context: Atari XEGS Guest faults panel, button that turns the fault detectors off. Room: ~24 characters.
debug-a8-fault-stop = 検出を停止

# Context: Atari XEGS Guest faults panel, button that empties the list of findings. Room: ~24 characters.
debug-a8-fault-clear = 検出結果を消去

# Context: Atari XEGS Guest faults panel, hint while the detectors are off. Room: one or two lines.
debug-a8-fault-hint = 検出を開始してから、実行またはステップ実行するとハードウェア上の問題を探せます。

# Context: Atari XEGS Guest faults panel, note while the detectors are on. Room: one or two lines.
debug-a8-fault-coverage = ルールごとに結果を1件残し、繰り返しを数えます。検出を停止すると結果は消えます。

# Context: Atari XEGS Guest faults panel, empty state while the detectors run. Room: one line.
debug-a8-fault-empty = まだ何も検出されていません。

# Context: Atari XEGS Guest faults panel, button under a finding that copies a question for an AI assistant. Room: ~24 characters.
debug-a8-fault-copy = プロンプトをコピー

# Context: Atari XEGS Guest faults panel, $pc is the hex address of the CPU instruction behind a finding. SALLY is the name of the CPU. Followed by the number of occurrences. Room: ~32 characters.
debug-a8-fault-pc = SALLY 命令 { $pc }

# Context: Atari XEGS Guest faults panel, how often a finding happened. Room: ~32 characters.
debug-a8-fault-count = 発生回数: { $count }

# Context: Atari XEGS Guest faults panel, question ending the copied prompt for a finding; read by an AI assistant. Room: a paragraph.
debug-a8-fault-prompt = Atari XEGS でこの結果が出た原因を調べ、必要であれば修正案を出してください。

# Context: Atari XEGS Guest faults panel, title: the game wrote to RAM that a ROM was covering. OS is the console firmware. Room: ~48 characters.
debug-a8-fault-rom = OS ROM の下への書き込みが無効

# Context: Atari XEGS Guest faults panel, description (also in the copied prompt): $value and $address are hexadecimal, such as $5A and $C123. PORTB is a hardware register, keep it. Room: a paragraph.
debug-a8-fault-rom-text = OS ROM が RAM を覆っている間に、ゲームが { $address } に { $value } を書き込みました。この書き込みはハードウェアに無視されます。$C000 以降の RAM を使うには PORTB のビット 0 をクリアし、$5000 の RAM を使うにはビット 7 をセットしてください。

# Context: Atari XEGS Guest faults panel, title: the CPU met an opcode that stops it. Room: ~48 characters.
debug-a8-fault-jam = JAM オペコードで CPU が停止

# Context: Atari XEGS Guest faults panel, description (also in the copied prompt): $value and $address are hexadecimal, such as $02 and $A000. SALLY is the name of the CPU. Room: a paragraph.
debug-a8-fault-jam-text = SALLY が { $address } でオペコード { $value } を実行しました。リセットするまで停止したままになります。データ、または誤ったカートリッジバンクにジャンプした可能性があります。
