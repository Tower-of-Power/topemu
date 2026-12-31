# SPDX-License-Identifier: MPL-2.0
### Text specific to the Sega Dreamcast.

# Context: BIOS page and launch-failure text: name of the Sega Dreamcast 2 MiB boot ROM. Room: ~40 characters.
settings-bios-slot-dc-boot = Dreamcast ブート ROM
# Context: Launch-failure reason: the Sega Dreamcast boot ROM was not found; $slot is its name, $size is a plain number and $sha1 lists the SHA-1 digests of all accepted versions, 40 characters each. Room: a paragraph.
error-dc-firmware-missing = このディスクには本体のブート ROM が必要ですが見つかりませんでした: { $slot }、{ $size } バイト、SHA-1 は次のいずれか: { $sha1 }。設定 → BIOS で追加してください。
# Context: Launch-failure reason: the file chosen for the Dreamcast boot ROM cannot be used; $slot, $size and $sha1 as in error-dc-firmware-missing, $detail is a technical sentence. Room: a paragraph.
error-dc-firmware-unusable = { $slot } に選ばれたファイルは使用できません。{ $size } バイトで、SHA-1 が次のいずれかである必要があります: { $sha1 }。設定 → BIOS で正しいファイルを選んでください。{ $detail }
# Context: Launch-failure reason: the console was asked to start without a disc. Room: a paragraph.
error-dc-no-disc = Dreamcast はディスクで起動します。ディスクイメージを開いてください。
# Context: Launch-failure reason: a numbered set or a playlist of Dreamcast discs has a disc of another console. Room: a paragraph.
error-dc-disc-foreign = このセットに別システムのディスクが含まれています。
# Context: Dreamcast setting: the console region. Automatic follows the disc and defaults to North America. Room: ~28 characters.
option-dc-region = 本体リージョン
    .help = 自動ではディスクのリージョンを使用します。判別できない場合は北米になります。変更は次回のゲーム起動時に反映されます。
# Context: Dreamcast console region choice: follows the disc's IP.BIN area symbols. Room: ~28 characters.
option-dc-region-auto = 自動
# Context: Dreamcast console region choice. Room: ~28 characters.
option-dc-region-japan = 日本
# Context: Dreamcast console region choice: the United States and Canada. Room: ~28 characters.
option-dc-region-usa = 北米
# Context: Dreamcast console region choice: Europe, with a 50 Hz picture. Room: ~28 characters.
option-dc-region-europe = 欧州
# Context: Dreamcast TV standard in the console profile. Room: ~28 characters.
option-dc-broadcast = テレビ方式
    .help = 自動では本体の地域に合わせます。本体設定は方式ごとに保存されます。VGA では 60 Hz になります。ゲームを再起動すると変更が反映されます。
# Context: Use the retail TV standard of the selected region. Room: ~28 characters.
option-dc-broadcast-auto = 自動
# Context: PAL television standard. Room: ~28 characters.
option-dc-broadcast-pal = 50 Hz (PAL)
# Context: NTSC television standard. Room: ~28 characters.
option-dc-broadcast-ntsc = 60 Hz (NTSC)
# Context: Dreamcast setting: the video cable wired to the console. Room: ~28 characters.
option-dc-cable = ビデオケーブル
    .help = 本体に接続するビデオケーブルです。VGA は 480p プログレッシブ出力を選びますが、一部タイトルはコンポジットまたは RGB が必要です。次回のゲーム起動時から反映されます。
# Context: Dreamcast video cable choice: standard composite video. Room: ~28 characters.
option-dc-cable-composite = コンポジット
# Context: Dreamcast video cable choice: RGB SCART video. Room: ~28 characters.
option-dc-cable-rgb = RGB
# Context: Dreamcast video cable choice: VGA 480p video. Room: ~28 characters.
option-dc-cable-vga = VGA
# Context: Dreamcast Video tab: selects the PowerVR2 3D renderer backend. Room: ~28 characters.
option-dc-renderer = 3D レンダラー
    .help = PowerVR2 の 3D レンダラーを選びます。GPU はバランスで使われ、1× ではソフトウェアと同じ映像を描画します。高精度では常にソフトウェアを使います。
# Context: Dreamcast renderer choice: exact software reference renderer (top-pvr2). Room: ~28 characters.
option-dc-renderer-software = ソフトウェア
# Context: Dreamcast renderer choice: host GPU renderer in Balanced profile. Room: ~28 characters.
option-dc-renderer-gpu = GPU
# Context: Dreamcast Video tab: Play-only internal rendering resolution multiplier (1× to 8×). Room: ~28 characters.
option-dc-internal-resolution = 内部解像度
    .help = 本体より多いピクセルで 3D を描画します。バランスの GPU レンダラーでのみ有効です。高い値にはより高速な GPU が必要です。整合性モード中は無効です。
# Context: Dreamcast internal resolution choice: native 1× resolution. Room: ~28 characters.
option-dc-internal-resolution-1x = 1× (ネイティブ)
# Context: Dreamcast internal resolution choice: 2× native resolution. Room: ~12 characters.
option-dc-internal-resolution-2x = 2×
# Context: Dreamcast internal resolution choice: 3× native resolution. Room: ~12 characters.
option-dc-internal-resolution-3x = 3×
# Context: Dreamcast internal resolution choice: 4× native resolution. Room: ~12 characters.
option-dc-internal-resolution-4x = 4×
# Context: Dreamcast internal resolution choice: 5× native resolution. Room: ~12 characters.
option-dc-internal-resolution-5x = 5×
# Context: Dreamcast internal resolution choice: 6× native resolution. Room: ~12 characters.
option-dc-internal-resolution-6x = 6×
# Context: Dreamcast internal resolution choice: 7× native resolution. Room: ~12 characters.
option-dc-internal-resolution-7x = 7×
# Context: Dreamcast internal resolution choice: 8× native resolution. Room: ~12 characters.
option-dc-internal-resolution-8x = 8×
# Context: Dreamcast board status fallback note when Accurate profile overrides GPU or >1× internal resolution. Room: ~72 characters.
dc-render-fallback-exact = 高精度ではネイティブ 1× のソフトウェア描画に固定されます。
# Context: Dreamcast board status fallback note when GPU rendering or internal resolution >1× is requested outside Balanced profile. Room: ~72 characters.
dc-render-fallback-play-only = GPU 描画と 1× を超える解像度にはバランスが必要です。1× ソフトウェアを使用します。
# Context: Dreamcast board status fallback note when >1× scale is configured with the software reference renderer. Room: ~72 characters.
dc-render-fallback-software-native = ソフトウェアレンダラーはネイティブ 1× で動作します。
# Context: Dreamcast board status fallback note when no host GPU 3D backend is available. Room: ~72 characters.
dc-render-fallback-gpu-unavailable = GPU レンダラーは利用できません。ソフトウェアへ戻ります。
# Context: Dreamcast board status fallback note when the host GPU lacks required PowerVR2 features. Room: ~72 characters.
dc-render-fallback-gpu-features = GPU に必要な PowerVR2 機能がありません。ソフトウェアへ戻ります。
# Context: Dreamcast board status fallback note when the requested internal resolution exceeds GPU limits. Room: ~72 characters.
dc-render-fallback-gpu-limits = 指定倍率が GPU の上限を超えています。ソフトウェアへ戻ります。
# Context: Dreamcast board status note when the GPU renderer draws at a lower internal resolution than requested. Room: ~72 characters.
dc-render-fallback-gpu-scale = GPU レンダラーはこの解像度に対応していません。低い解像度を使用します。
# Context: Dreamcast board status line. $device is the name of the graphics device that draws, such as Apple M4. Room: ~72 characters.
dc-renderer-device = GPU: { $device }
# Context: Notice and Dreamcast board status line when the GPU renderer cannot start or stops during a game. $reason is a technical text in English. Room: ~120 characters.
dc-renderer-stopped = GPU レンダラーが停止しました ({ $reason })。ソフトウェアで描画します。
# Context: Saves tab. Console settings shared across games in the same region and video standard. Room: ~30 characters.
console-memory-dc-flash = 本体フラッシュメモリ
# Context: Dreamcast settings category for four controller ports and eight VMU sockets. Room: ~32 characters.
option-category-dc-ports = コントローラとメモリユニット
# Context: Connect the standard Dreamcast controller to port A at launch. Room: ~28 characters.
option-dc-port-a = コントローラ A
    .help = 次回の起動時にコントローラを接続します。メモリユニットはコントローラの接続中のみ使えます。
# Context: Enable the shared VMU in controller socket A1 at launch. Room: ~30 characters.
option-dc-vmu-a1 = A1 のメモリユニット
    .help = このスロットのメモリユニットをゲーム間で共有します。ステートを読み込むときは、保存時と同じスロット設定にしてください。ゲームを再起動すると変更が反映されます。
# Context: Enable the shared VMU in controller socket A2 at launch. Room: ~30 characters.
option-dc-vmu-a2 = A2 のメモリユニット
    .help = { option-dc-vmu-a1.help }
# Context: Connect the standard Dreamcast controller to port B at launch. Room: ~28 characters.
option-dc-port-b = コントローラ B
    .help = { option-dc-port-a.help }
# Context: Enable the shared VMU in controller socket B1 at launch. Room: ~30 characters.
option-dc-vmu-b1 = B1 のメモリユニット
    .help = { option-dc-vmu-a1.help }
# Context: Enable the shared VMU in controller socket B2 at launch. Room: ~30 characters.
option-dc-vmu-b2 = B2 のメモリユニット
    .help = { option-dc-vmu-a1.help }
# Context: Connect the standard Dreamcast controller to port C at launch. Room: ~28 characters.
option-dc-port-c = コントローラ C
    .help = { option-dc-port-a.help }
# Context: Enable the shared VMU in controller socket C1 at launch. Room: ~30 characters.
option-dc-vmu-c1 = C1 のメモリユニット
    .help = { option-dc-vmu-a1.help }
# Context: Enable the shared VMU in controller socket C2 at launch. Room: ~30 characters.
option-dc-vmu-c2 = C2 のメモリユニット
    .help = { option-dc-vmu-a1.help }
# Context: Connect the standard Dreamcast controller to port D at launch. Room: ~28 characters.
option-dc-port-d = コントローラ D
    .help = { option-dc-port-a.help }
# Context: Enable the shared VMU in controller socket D1 at launch. Room: ~30 characters.
option-dc-vmu-d1 = D1 のメモリユニット
    .help = { option-dc-vmu-a1.help }
# Context: Enable the shared VMU in controller socket D2 at launch. Room: ~30 characters.
option-dc-vmu-d2 = D2 のメモリユニット
    .help = { option-dc-vmu-a1.help }
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-1 = メモリユニットスロット A1
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-2 = メモリユニットスロット A2
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-3 = メモリユニットスロット B1
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-4 = メモリユニットスロット B2
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-5 = メモリユニットスロット C1
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-6 = メモリユニットスロット C2
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-7 = メモリユニットスロット D1
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-8 = メモリユニットスロット D2
