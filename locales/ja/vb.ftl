# SPDX-License-Identifier: MPL-2.0
### Japanese (ja) translation of locales/en-US/vb.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: Launch-failure reason: no Virtual Boy cartridge has this size; $size is the size in bytes as plain digits. Room: a paragraph.
error-vb-cart-size = このファイルは { $size } バイトで、バーチャルボーイのカートリッジの大きさではありません。
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the left pad, pressed up. Room: ~28 characters.
control-vb-pad-left-up = 左十字キー: 上
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the left pad, pressed down. Room: ~28 characters.
control-vb-pad-left-down = 左十字キー: 下
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the left pad, pressed left. Room: ~28 characters.
control-vb-pad-left-left = 左十字キー: 左
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the left pad, pressed right. Room: ~28 characters.
control-vb-pad-left-right = 左十字キー: 右
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the right pad, pressed up. Room: ~28 characters.
control-vb-pad-right-up = 右十字キー: 上
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the right pad, pressed down. Room: ~28 characters.
control-vb-pad-right-down = 右十字キー: 下
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the right pad, pressed left. Room: ~28 characters.
control-vb-pad-right-left = 右十字キー: 左
# Context: Name of a control of the Virtual Boy controller, which has two direction pads: the right pad, pressed right. Room: ~28 characters.
control-vb-pad-right-right = 右十字キー: 右
# Context: Virtual Boy setting: how the two pictures of the console, one for each eye, are shown. Room: ~28 characters.
option-vb-3d = 3D 映像
    .help = 左右の目の映像を表示する方法です。メガネでは、赤または緑のレンズを左目側にします。
# Context: Virtual Boy 3-D picture choice: only the picture for the left eye. Room: ~28 characters.
option-vb-3d-left = 左目のみ
# Context: Virtual Boy 3-D picture choice: only the picture for the right eye. Room: ~28 characters.
option-vb-3d-right = 右目のみ
# Context: Virtual Boy 3-D picture choice: both pictures next to each other. Room: ~28 characters.
option-vb-3d-side-by-side = 左右に並べる
# Context: Virtual Boy 3-D picture choice: for glasses with a red and a blue lens. Room: ~28 characters.
option-vb-3d-anaglyph-red-blue = 赤/青メガネ
# Context: Virtual Boy 3-D picture choice: for glasses with a red and a cyan lens. Room: ~28 characters.
option-vb-3d-anaglyph-red-cyan = 赤/シアンメガネ
# Context: Virtual Boy 3-D picture choice: for glasses with a green and a magenta lens. Room: ~28 characters.
option-vb-3d-anaglyph-green-magenta = 緑/マゼンタメガネ
# Context: Virtual Boy setting, on or off: exchange the pictures of the two eyes. Room: ~28 characters.
option-vb-swap-eyes = 左右の目を入れ替える
    .help = 左目用の映像を右目に、右目用の映像を左目に表示します。
# Context: Virtual Boy setting: the colors the picture is shown in. Room: ~28 characters.
option-vb-tint = 映像の色
    .help = 映像の色です。色付きメガネ用の映像では赤と白は使われません。
# Context: Virtual Boy picture color: red, as on the console. Room: ~28 characters.
option-vb-tint-red = 赤
# Context: Virtual Boy picture color: white and grays. Room: ~28 characters.
option-vb-tint-white = 白
# Context: Virtual Boy picture color: three colors on dark blue, one for each brightness level. Room: ~28 characters.
option-vb-tint-blue-pink-yellow = 青・ピンク・黄
# Context: Virtual Boy picture color: three colors on dark green, one for each brightness level. Room: ~28 characters.
option-vb-tint-green-orange-cream = 緑・オレンジ・クリーム
# Context: Virtual Boy picture color: three colors on dark purple, one for each brightness level. Room: ~28 characters.
option-vb-tint-purple-teal-gold = 紫・青緑・金
# Context: Virtual Boy picture color: from dark to light blue, by brightness. Room: ~28 characters.
option-vb-tint-shades-blue = 青の濃淡
# Context: Virtual Boy picture color: from dark to light green, by brightness. Room: ~28 characters.
option-vb-tint-shades-green = 緑の濃淡
# Context: Virtual Boy picture color: from dark to light amber, by brightness. Room: ~28 characters.
option-vb-tint-shades-amber = 琥珀色の濃淡
# Context: Virtual Boy setting, on or off: the emulator colors the parts of the picture; the console itself shows one color. Room: ~28 characters.
option-vb-auto-colour = 自動カラー
    .help = 映像を部分ごとに色付けします。背景は距離、キャラクターはゲームが指定するパレットで色が決まります。本体が表示するのは1色だけです。
# Context: Virtual Boy setting, on or off: use the player's color pack file, made for the VBoyColor project, for the running game. Room: ~28 characters.
option-vb-packs = カラーパック
    .help = お手持ちのVBoyColorパック（.vbcp）でゲームに色を付けます。ファイルはパックフォルダーに入れるか、ゲームと同じ名前で同じ場所に置いてください。パックに色がない部分は、選んだ配色のまま、または自動カラーになります。
# Context: Notice when a Virtual Boy game starts: its color pack is not used because the file is not a pack of a known version; $file is the file name. The game runs without it. Room: a line.
notice-vb-pack-unknown = カラーパック { $file } は使用しません：このバージョンでは読み込めないファイルです。
# Context: Notice when a Virtual Boy game starts: its color pack is not used because the file is too large; $file is the file name. The game runs without it. Room: a line.
notice-vb-pack-too-large = カラーパック { $file } は使用しません：ファイルが大きすぎます。
# Context: Notice when a Virtual Boy game starts: its color pack is not used because the file is damaged; $file is the file name. The game runs without it. Room: a line.
notice-vb-pack-damaged = カラーパック { $file } は使用しません：ファイルが壊れています。
# Context: Notice when a Virtual Boy game starts: its color pack is not used because it was made for another game; $file is the file name. The game runs without it. Room: a line.
notice-vb-pack-other-game = カラーパック { $file } は使用しません：別のゲーム用です。
# Context: Notice when a Virtual Boy game starts: its color pack is not used because the file cannot be read, and $reason says why; $file is the file name. The game runs without it. Room: a line.
notice-vb-pack-unreadable = カラーパック { $file } は使用しません：{ $reason }

## The debugger.

# Context: Virtual Boy debugger, tab for the video chip. Room: ~16 characters.
debug-vb-video = 映像チップ
# Context: Virtual Boy debugger, video chip page, shown when there is no data yet. Room: a line.
debug-vb-video-none = この時点では映像チップを表示できません。
# Context: Virtual Boy debugger, video chip page, choice of the picture on the page: the one for the left eye. Room: ~16 characters.
debug-vb-eye-left = 左目
# Context: Virtual Boy debugger, video chip page, choice of the picture on the page: the one for the right eye. Room: ~16 characters.
debug-vb-eye-right = 右目
# Context: Virtual Boy debugger, video chip page, choice between the two pictures the chip keeps for an eye: the one on the display now. Room: ~20 characters.
debug-vb-buffer-shown = 表示中
# Context: Virtual Boy debugger, video chip page, choice between the two pictures the chip keeps for an eye: the one it draws now, to show it next. Room: ~20 characters.
debug-vb-buffer-drawn = 次の画像
# Context: Virtual Boy debugger, video chip page, spoken name of the picture for one eye. Room: a line.
debug-vb-picture = 片目用の画像
# Context: Virtual Boy debugger, video chip page, heading over the color tables. Room: ~24 characters.
debug-vb-palettes = パレット
# Context: Virtual Boy debugger, video chip page, heading over the list of the chip's registers. Room: ~24 characters.
debug-vb-registers = レジスタ
# Context: Virtual Boy debugger, video chip page, heading over the table of worlds, the console's name for the 32 layers of the picture. Room: ~24 characters.
debug-vb-worlds = ワールド (レイヤー)
# Context: Virtual Boy debugger, video chip page, heading over the list of objects, which are small movable pictures. The list has only those switched on; $count is how many. The chip has 1,024. Room: a line.
debug-vb-objects = 有効なオブジェクト: 1024 個中 { $count } 個
# Context: Virtual Boy debugger, video chip page, one of the four groups of objects, $number is 0 to 3. The chip draws the objects of the group from number $first down to number $last. Room: a line.
debug-vb-group = グループ { $number }: オブジェクト { $first } から { $last } まで
# Context: Virtual Boy debugger, video chip page, kind of a layer: a plain background. Room: ~16 characters.
debug-vb-mode-normal = 通常
# Context: Virtual Boy debugger, video chip page, kind of a layer: a background whose lines are each moved sideways. Room: ~16 characters.
debug-vb-mode-h-bias = 行シフト
# Context: Virtual Boy debugger, video chip page, kind of a layer: a background that is turned, scaled or tilted. Room: ~16 characters.
debug-vb-mode-affine = アフィン
# Context: Virtual Boy debugger, video chip page, kind of a layer: group $number of the objects, 0 to 3. Room: ~16 characters.
debug-vb-mode-group = オブジェクト { $number }
# Context: Virtual Boy debugger, tab for the sound chip (VSU). Room: ~16 characters.
debug-vb-sound = サウンドチップ
# Context: Virtual Boy debugger, sound chip page, shown when there is no data yet. Room: a line.
debug-vb-sound-none = この時点ではサウンドチップを表示できません。
# Context: Virtual Boy debugger, sound chip page, heading over the six channels table. Room: ~24 characters.
debug-vb-sound-channels = チャンネル
# Context: Virtual Boy debugger, sound chip page, heading over channel 5 sweep and modulation. Room: ~28 characters.
debug-vb-sound-sweep = スイープと変調 (S5)
# Context: Virtual Boy debugger, sound chip page, heading over channel 6 noise generator. Room: ~24 characters.
debug-vb-sound-noise = ノイズ (S6)
# Context: Virtual Boy debugger, sound chip page, heading over the five wave tables. Room: ~24 characters.
debug-vb-sound-waves = 波形テーブル
# Context: Virtual Boy debugger, sound chip page, heading over the modulation table. Room: ~24 characters.
debug-vb-sound-modulation = 変調テーブル
# Context: Virtual Boy debugger, tab for the board hardware (timer, controller port, link port). Room: ~16 characters.
debug-vb-hardware = ハードウェア
# Context: Virtual Boy debugger, hardware page, shown when there is no data yet. Room: a line.
debug-vb-hardware-none = この時点では基板ハードウェアを表示できません。
# Context: Virtual Boy debugger, hardware page, heading over interrupt request lines. Room: ~24 characters.
debug-vb-hw-interrupts = 割り込み
# Context: Virtual Boy debugger, hardware page, heading over the hardware timer. Room: ~24 characters.
debug-vb-hw-timer = タイマー
# Context: Virtual Boy debugger, hardware page, heading over the game pad port. Room: ~24 characters.
debug-vb-hw-pad = コントローラー
# Context: Virtual Boy debugger, hardware page, checkbox toggling the controller low-battery flag. Room: ~32 characters.
debug-vb-low-battery = バッテリー残量低下フラグ
# Context: Virtual Boy debugger, hardware page, heading over the link port. Room: ~24 characters.
debug-vb-hw-link = 通信ポート
# Context: Virtual Boy debugger, hardware page, heading over cartridge wait control. Room: ~24 characters.
debug-vb-hw-wait = ウェイト制御
