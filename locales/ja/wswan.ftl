# SPDX-License-Identifier: MPL-2.0
### Bandai WonderSwan, WonderSwan Color and SwanCrystal.

# Context: Console model for the next launch. Room: ~28 characters.
option-wswan-model = 本体
    .help = 自動選択ではカートリッジのヘッダーにあるカラー対応フラグを使います。
# Context: Choose the console from the cartridge header. Room: ~28 characters.
option-wswan-model-auto = 自動
# Context: Original monochrome console. Keep the product name.
option-wswan-model-swan = WonderSwan
# Context: First color console. Keep the product name.
option-wswan-model-color = WonderSwan Color
# Context: Console with a TFT display. Keep the product name.
option-wswan-model-crystal = SwanCrystal
# Context: Saves tab. Owner settings shared by games on this console. Room: ~28 characters.
console-memory-wswan-eeprom = 本体のEEPROM
# Context: Printed key on the WonderSwan. Keep the label.
control-wswan-keys-x1 = X1
# Context: Printed key on the WonderSwan. Keep the label.
control-wswan-keys-x2 = X2
# Context: Printed key on the WonderSwan. Keep the label.
control-wswan-keys-x3 = X3
# Context: Printed key on the WonderSwan. Keep the label.
control-wswan-keys-x4 = X4
# Context: Printed key on the WonderSwan. Keep the label.
control-wswan-keys-y1 = Y1
# Context: Printed key on the WonderSwan. Keep the label.
control-wswan-keys-y2 = Y2
# Context: Printed key on the WonderSwan. Keep the label.
control-wswan-keys-y3 = Y3
# Context: Printed key on the WonderSwan. Keep the label.
control-wswan-keys-y4 = Y4
# Context: Printed key on the WonderSwan. Keep the label.
control-wswan-keys-a = A
# Context: Printed key on the WonderSwan. Keep the label.
control-wswan-keys-b = B
# Context: Start key on the handheld. Room: ~20 characters.
control-wswan-keys-start = スタート
# Context: Console button that cycles the sound level. Room: ~20 characters.
control-wswan-console-sound = サウンド

# Context: Video tab. How the player holds the handheld. Room: ~28 characters.
option-wswan-orientation = 画面の向き
    .help = 画面の向きに合わせて操作も切り替わります。自動ではゲームの指定に従います。
# Context: Follow the cartridge and the game's panel icons. Room: ~24 characters.
option-wswan-orientation-auto = 自動
# Context: Landscape grip in Settings and the status bar. Room: ~18 characters.
option-wswan-orientation-horizontal = 横持ち
# Context: Portrait grip in Settings and the status bar. Room: ~18 characters.
option-wswan-orientation-vertical = 縦持ち
# Context: Audio tab. The emulated console's sound jack. Room: ~28 characters.
option-wswan-output = 音声出力
    .help = ステレオヘッドホンか本体のモノラルスピーカーを選びます。
# Context: Stereo output in Settings and the status bar. Room: ~20 characters.
option-wswan-output-headphones = ヘッドホン
# Context: Mono output in Settings and the status bar. Room: ~20 characters.
option-wswan-output-speaker = スピーカー
# Context: Controls section for the horizontal grip. Room: ~28 characters.
controls-wswan-horizontal = ボタン · 横持ち
# Context: Controls section for the vertical grip. Room: ~28 characters.
controls-wswan-vertical = ボタン · 縦持ち
# Context: Sleep indicator on the handheld panel. Room: ~16 characters.
wswan-panel-sleep = スリープ
# Context: Cartridge indicator on the handheld panel. Room: ~16 characters.
wswan-panel-cartridge = カートリッジ
# Context: Speaker volume on the handheld panel. $level is a number from 0 to 3. Room: ~20 characters.
wswan-panel-volume = 音量 { $level }
# Context: Status tooltip. $lights lists the lit icons on the handheld panel. Room: a line.
wswan-panel-lights = 点灯中のアイコン · { $lights }
# Context: No named icon is lit on the handheld panel. Room: ~16 characters.
wswan-panel-none = なし
# Context: Largest of three independent panel indicators. Room: ~24 characters.
wswan-panel-large = 大きな丸
# Context: Middle panel indicator. Room: ~24 characters.
wswan-panel-medium = 中くらいの丸
# Context: Smallest panel indicator. Room: ~24 characters.
wswan-panel-small = 小さな丸
# Context: Launch failure for an undersized cartridge image. Room: a sentence.
error-wswan-cartridge = ワンダースワンのカートリッジイメージには 64 KiB 以上のデータが必要です。
