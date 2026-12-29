# SPDX-License-Identifier: MPL-2.0
### Japanese (ja) translation of locales/en-US/n64.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: BIOS page and launch-failure text: name of the boot ROM image of a Nintendo 64 for the NTSC television standard, used in Japan and North America. Room: ~40 characters.
settings-bios-slot-n64-pif-ntsc = NINTENDO 64 ブート ROM、NTSC
# Context: BIOS page and launch-failure text: name of the boot ROM image of a Nintendo 64 for the PAL television standard, used in Europe and Australia. Room: ~40 characters.
settings-bios-slot-n64-pif-pal = NINTENDO 64 ブート ROM、PAL
# Context: BIOS page and launch-failure text: name of the boot ROM image of a Nintendo 64 for the PAL-M television standard, used in Brazil. Room: ~40 characters.
settings-bios-slot-n64-pif-mpal = NINTENDO 64 ブート ROM、PAL-M
# Context: One ROM image in error-n64-boot-rom-needed and error-n64-boot-rom-unusable; $slot is the slot's name, $size is a plain number, $sha1 the digest. Room: a line.
error-n64-boot-rom-image = { $slot }、{ $size } バイト、SHA-1 { $sha1 }
# Context: Launch-failure reason: this cartridge reads a part of the console's boot ROM, so it does not start without the image; $image is error-n64-boot-rom-image. Room: a paragraph.
error-n64-boot-rom-needed = このカートリッジは本体のブート ROM がないと起動しません: { $image }。これがあれば、実機と同じように起動します。設定 → BIOS で追加してください。
# Context: Launch-failure reason: the file chosen for a Nintendo 64 boot ROM slot cannot be used; $image is error-n64-boot-rom-image and $detail a technical sentence. Room: a paragraph.
error-n64-boot-rom-unusable = この NINTENDO 64 のブート ROM に選択されたファイルは使用できません: { $image }。設定 → BIOS で正しいファイルを選択してください。{ $detail }
# Context: Launch-failure reason: the console checks the start of a cartridge with a chip in it, and no known chip accepts this one. Damaged files and some homebrew have this problem. Room: a paragraph.
error-n64-boot-code = このプログラムの先頭部分を受け付ける NINTENDO 64 カートリッジのチップは知られていないため、実機でも起動しません。ファイルが破損しているか、変更されている可能性があります。
# Context: Launch-failure reason: the file is too short to be a Nintendo 64 cartridge; $size is the size in bytes as plain digits. Room: a paragraph.
error-n64-cart-size = このファイルは { $size } バイトで、NINTENDO 64 のカートリッジとしては短すぎます。
# Context: Name of a control of the Nintendo 64 controller: its stick, moved sideways. Room: ~28 characters.
control-n64-controller-stick-x = スティック左右
# Context: Name of a control of the Nintendo 64 controller: its stick, moved up or down. Room: ~28 characters.
control-n64-controller-stick-y = スティック上下
# Context: Name of a control of the Nintendo 64 controller: the yellow C button that points up. Room: ~28 characters.
control-n64-controller-c-up = C ボタン上
# Context: Name of a control of the Nintendo 64 controller: the yellow C button that points down. Room: ~28 characters.
control-n64-controller-c-down = C ボタン下
# Context: Name of a control of the Nintendo 64 controller: the yellow C button that points left. Room: ~28 characters.
control-n64-controller-c-left = C ボタン左
# Context: Name of a control of the Nintendo 64 controller: the yellow C button that points right. Room: ~28 characters.
control-n64-controller-c-right = C ボタン右
# Context: Name of a control of the Nintendo 64 controller: the direction pad (called Control Pad), pressed up. Room: ~28 characters.
control-n64-controller-up = 十字ボタン上
# Context: Name of a control of the Nintendo 64 controller: the direction pad (called Control Pad), pressed down. Room: ~28 characters.
control-n64-controller-down = 十字ボタン下
# Context: Name of a control of the Nintendo 64 controller: the direction pad (called Control Pad), pressed left. Room: ~28 characters.
control-n64-controller-left = 十字ボタン左
# Context: Name of a control of the Nintendo 64 controller: the direction pad (called Control Pad), pressed right. Room: ~28 characters.
control-n64-controller-right = 十字ボタン右
# Context: Name of the reset button on the front of the Nintendo 64 console. Room: ~28 characters.
control-n64-console-reset = リセット
# Context: Nintendo 64 setting: what is plugged into controller port 1. Controller Pak and Rumble Pak are product names. Room: ~28 characters.
option-n64-port1 = コントローラーポート 1
    .help = このポートに接続するものです。コントローラパックにはセーブデータが入ります。ポートごとに専用のコントローラパックがあり、すべてのゲームで共用です。振動パックはコントローラーを振動させます。
# Context: Nintendo 64 controller port 1 choice: nothing is plugged in. Room: ~28 characters.
option-n64-port1-nothing = 未接続
# Context: Nintendo 64 controller port 1 choice: a controller with nothing in its slot. Room: ~28 characters.
option-n64-port1-controller = コントローラー
# Context: Nintendo 64 controller port 1 choice: a controller with a memory card (Controller Pak) in its slot. Room: ~28 characters.
option-n64-port1-controller-pak = コントローラパック付きコントローラー
# Context: Nintendo 64 controller port 1 choice: a controller with a vibration motor (Rumble Pak) in its slot. Room: ~28 characters.
option-n64-port1-rumble-pak = 振動パック付きコントローラー
# Context: Nintendo 64 setting: what is plugged into controller port 2. Controller Pak and Rumble Pak are product names. Room: ~28 characters.
option-n64-port2 = コントローラーポート 2
    .help = このポートに接続するものです。コントローラパックにはセーブデータが入ります。ポートごとに専用のコントローラパックがあり、すべてのゲームで共用です。振動パックはコントローラーを振動させます。
# Context: Nintendo 64 controller port 2 choice: nothing is plugged in. Room: ~28 characters.
option-n64-port2-nothing = 未接続
# Context: Nintendo 64 controller port 2 choice: a controller with nothing in its slot. Room: ~28 characters.
option-n64-port2-controller = コントローラー
# Context: Nintendo 64 controller port 2 choice: a controller with a memory card (Controller Pak) in its slot. Room: ~28 characters.
option-n64-port2-controller-pak = コントローラパック付きコントローラー
# Context: Nintendo 64 controller port 2 choice: a controller with a vibration motor (Rumble Pak) in its slot. Room: ~28 characters.
option-n64-port2-rumble-pak = 振動パック付きコントローラー
# Context: Nintendo 64 setting: what is plugged into controller port 3. Controller Pak and Rumble Pak are product names. Room: ~28 characters.
option-n64-port3 = コントローラーポート 3
    .help = このポートに接続するものです。コントローラパックにはセーブデータが入ります。ポートごとに専用のコントローラパックがあり、すべてのゲームで共用です。振動パックはコントローラーを振動させます。
# Context: Nintendo 64 controller port 3 choice: nothing is plugged in. Room: ~28 characters.
option-n64-port3-nothing = 未接続
# Context: Nintendo 64 controller port 3 choice: a controller with nothing in its slot. Room: ~28 characters.
option-n64-port3-controller = コントローラー
# Context: Nintendo 64 controller port 3 choice: a controller with a memory card (Controller Pak) in its slot. Room: ~28 characters.
option-n64-port3-controller-pak = コントローラパック付きコントローラー
# Context: Nintendo 64 controller port 3 choice: a controller with a vibration motor (Rumble Pak) in its slot. Room: ~28 characters.
option-n64-port3-rumble-pak = 振動パック付きコントローラー
# Context: Nintendo 64 setting: what is plugged into controller port 4. Controller Pak and Rumble Pak are product names. Room: ~28 characters.
option-n64-port4 = コントローラーポート 4
    .help = このポートに接続するものです。コントローラパックにはセーブデータが入ります。ポートごとに専用のコントローラパックがあり、すべてのゲームで共用です。振動パックはコントローラーを振動させます。
# Context: Nintendo 64 controller port 4 choice: nothing is plugged in. Room: ~28 characters.
option-n64-port4-nothing = 未接続
# Context: Nintendo 64 controller port 4 choice: a controller with nothing in its slot. Room: ~28 characters.
option-n64-port4-controller = コントローラー
# Context: Nintendo 64 controller port 4 choice: a controller with a memory card (Controller Pak) in its slot. Room: ~28 characters.
option-n64-port4-controller-pak = コントローラパック付きコントローラー
# Context: Nintendo 64 controller port 4 choice: a controller with a vibration motor (Rumble Pak) in its slot. Room: ~28 characters.
option-n64-port4-rumble-pak = 振動パック付きコントローラー
# Context: Nintendo 64 setting: the television standard of the console. Room: ~28 characters.
option-n64-standard = 映像方式
    .help = 本体が対応するテレビ方式です。自動ではカートリッジの地域に合わせます。
# Context: Nintendo 64 video standard choice: taken from the cartridge. Room: ~28 characters.
option-n64-standard-auto = 自動
# Context: Nintendo 64 video standard choice, with its picture rate. Room: ~28 characters.
option-n64-standard-ntsc = NTSC (60 Hz)
# Context: Nintendo 64 video standard choice, with its picture rate. Room: ~28 characters.
option-n64-standard-pal = PAL (50 Hz)
# Context: Nintendo 64 video standard choice, with its picture rate. Room: ~28 characters.
option-n64-standard-mpal = PAL-M (60 Hz)
# Context: Nintendo 64 setting, on or off: the memory expansion (Expansion Pak, a product name). Room: ~28 characters.
option-n64-expansion-pak = メモリー拡張パック
    .help = 本体のメモリーを 4 MB から 8 MB にします。必要とするゲームがあります。
# Context: Nintendo 64 setting: which memory chip for saves is in the cartridge. Room: ~28 characters.
option-n64-save = カートリッジのセーブメモリー
    .help = ほとんどのカートリッジはセーブメモリーの種類を示さず、その場合、自動では「なし」になります。セーブできないゲームでは、そのゲームだけの設定としてここで種類を選んでください。
# Context: Nintendo 64 cartridge save memory choice: what the cartridge says. Room: ~28 characters.
option-n64-save-auto = 自動
# Context: Nintendo 64 cartridge save memory choice: the cartridge has none. Room: ~28 characters.
option-n64-save-none = なし
# Context: Nintendo 64 cartridge save memory choice: an EEPROM chip and its size. Room: ~28 characters.
option-n64-save-eeprom-4k = EEPROM、4 Kbit
# Context: Nintendo 64 cartridge save memory choice: an EEPROM chip and its size. Room: ~28 characters.
option-n64-save-eeprom-16k = EEPROM、16 Kbit
# Context: Nintendo 64 cartridge save memory choice: a battery-backed SRAM chip and its size. Room: ~28 characters.
option-n64-save-sram = SRAM、256 Kbit
# Context: Nintendo 64 cartridge save memory choice: battery-backed SRAM chips and their total size. Room: ~28 characters.
option-n64-save-sram-banked = SRAM、768 Kbit
# Context: Nintendo 64 cartridge save memory choice: a flash memory chip and its size. Room: ~28 characters.
option-n64-save-flash = フラッシュメモリー、1 Mbit

# Context: Console firmware machine in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-machine-n64 = Nintendo 64
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-n64-console = 標準モデル
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-n64-ntsc = NTSC
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-n64-pal = PAL
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-n64-mpal = PAL-M
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-n64-stock = 純正ファームウェア
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-n64-n64-pif-ntsc = PIF ブート ROM
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-n64-n64-pif-pal = PIF ブート ROM
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-n64-n64-pif-mpal = PIF ブート ROM
