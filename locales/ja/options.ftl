# SPDX-License-Identifier: MPL-2.0
### Japanese (ja) translation of locales/en-US/options.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

## Fast-forward (Playback page).

# Context: Settings page, label of the fast-forward speed picker. Room: ~24 characters.
option-fast-forward-speed = 早送りの速度
# Context: Fast-forward speed picker, the choice with no speed cap. Room: ~12 characters.
option-fast-forward-speed-unlimited = 無制限

## Categories: the per-system tabs and the workarounds fold.

# Context: Per-system settings tab with the console, board and run-ahead options. Room: ~20 characters.
option-category-general = 一般
# Context: Per-system settings tab with the controllers and their buttons. Room: ~20 characters.
option-category-controls = 操作
# Context: Per-system settings tab with the picture options. Room: ~20 characters.
option-category-video = 映像
# Context: Per-system settings tab with the sound options. Room: ~20 characters.
option-category-audio = 音声
# Context: Fold on the General tab over the registered emulation workarounds (developer options). Room: ~20 characters.
option-category-hacks = 近似処理

## Any off/on choice without a message of its own.

# Context: Switch caption of any off/on option while it is off. Room: ~10 characters.
option-toggle-off = オフ
# Context: Switch caption of any off/on option while it is on. Room: ~10 characters.
option-toggle-on = オン

## Mega Drive family: console (shared by Mega Drive, Mega CD, 32X, 32X CD and Mega LD).

# Context: Mega Drive General tab (advanced), whether the console boots through its TMSS firmware. Room: ~24 characters.
option-md-tmss = TMSS ファームウェア
    .help = 選択した TMSS ファームウェアか、内蔵のオープンなブート ROM を使います。

# Context: Mega Drive Video tab, switch: draws the picture with the exact, slower renderer. Room: ~24 characters.
option-md-strict-video = 厳密な映像
    .help = 低速で精度の高いレンダラーを使用します。32X と 32X CD で「厳密な映像」を使うには「高精度」が必要です。

# Context: 32X CD General tab (advanced), the execution profile: Fastest or Accurate (debugger). Room: ~24 characters.
option-32xcd-profile = 実行プロファイル
    .help = 「高精度」でデバッガーが使えます。プロファイルの変更はディスクを開き直したときに反映されます。
# Context: The native play schedule uses approximate timing. Use the Fastest label. Room: ~32 characters.
option-32xcd-profile-play = 最速
# Context: Execution profile choice. Room: ~32 characters.
option-32xcd-profile-exact = 高精度

# Context: General tab, run-ahead (a predicted picture that hides input lag). Room: ~24 characters.
option-run-ahead = ランアヘッド
    .help = 音声より先に予測した画面を表示します。デバッガーの待機中や整合性モード中は停止します。
# Context: Run-ahead choice: no frames run ahead. Room: ~32 characters.
option-run-ahead-0 = オフ

# Context: Game settings, Virtua Racing's SVP chip clock (an enhancement). Room: ~24 characters.
option-hack-0021 = SVP クロック倍率
    .help = SVP チップを実機より速く動かします。SVP がボトルネックのときに 3D シーンのフレームレートを上げられます。正確ではなく、タイミングに依存するコードが壊れることがあります。1× が実機と同じです。
# Context: SVP clock choice, a multiple of the real clock. Room: ~32 characters.
option-hack-0021-1 = 1×（実機）
# Context: SVP clock choice, a multiple of the real clock. Room: ~32 characters.
option-hack-0021-1-5 = 1.5×
# Context: SVP clock choice, a multiple of the real clock. Room: ~32 characters.
option-hack-0021-2 = 2×
# Context: SVP clock choice, a multiple of the real clock. Room: ~32 characters.
option-hack-0021-3 = 3×
# Context: SVP clock choice, a multiple of the real clock. Room: ~32 characters.
option-hack-0021-4 = 4×

# Context: 32X game settings, check box that removes cartridge wait states for homebrew. Room: ~40 characters.
option-hack-0027 = カートリッジ ROM の高速アクセス（自作ソフト）
    .help = 32X カートリッジの読み出しウェイトをなくします。エミュレーター上で作られた一部の自作ソフトは、フルフレームレートで動くためにこれを必要とします。32X のプロセッサーが毎フレームより多くのコードを実行するため、エミュレーションに必要なこのコンピューターの CPU 負荷が増え、フルスピードを下回ることがあります。実機とは異なるため、市販ゲームではオフにしてください。カートリッジのタイミングは本体のステートセーブとリプレイの識別情報の一部なので、変更は次回の起動時に反映されます。

## Mega Drive family: controllers.

# Context: Mega Drive Controls tab, what is plugged into the first controller port. Room: ~24 characters.
option-md-pad-1 = コントローラー 1
    .help = このポートに何を接続するかを選びます。
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-none = 未接続
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-3 = 3 ボタンパッド
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-6 = 6 ボタンパッド
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-sega-mouse = Sega Mouse（2 ボタン）
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-mega-mouse = Mega Mouse（4 ボタン）
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-saturn-keyboard = サターンキーボード（アダプター経由）
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-team-player = Team Player（パッド 4 台）
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-ten-key = Mega Anser Ten Key Pad
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-ps2-low = PS/2 キーボード（D0/D1 アダプター）
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-ps2-high = PS/2 キーボード（D2/D3 アダプター）
# Context: Device in controller port 1; product names stay as sold. Room: ~32 characters.
option-md-pad-1-activator = Activator

# Context: Mega Drive Controls tab, what is plugged into the second controller port. Room: ~24 characters.
option-md-pad-2 = コントローラー 2
    .help = このポートに何を接続するかを選びます。
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-none = 未接続
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-3 = ゲームパッド（3 ボタン）
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-6 = ゲームパッド（6 ボタン）
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-sega-mouse = Sega Mouse（2 ボタン）
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-mega-mouse = Mega Mouse（4 ボタン）
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-saturn-keyboard = サターンキーボード（アダプター経由）
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-team-player = Team Player（パッド 4 台）
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-ten-key = Mega Anser Ten Key Pad
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-ps2-low = PS/2 キーボード（D0/D1 アダプター）
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-ps2-high = PS/2 キーボード（D2/D3 アダプター）
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-activator = Activator
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-menacer = Menacer
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-justifier = Justifier（ガン 1 丁）
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-justifiers = Justifier（ガン 2 丁）
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-ea-tap = EA 4 Way Play（両ポート使用）
# Context: Device in controller port 2; product names stay as sold. Room: ~32 characters.
option-md-pad-2-xband-keyboard = XBAND キーボード

# Context: Mega Drive Controls tab, switch that draws a crosshair for a light gun. Room: ~24 characters.
option-md-gun-crosshair = 光線銃の照準
    .help = ゲーム画面に照準を表示します。非表示でもマウスでの照準は有効です。

# Context: Mega Drive Controls tab, switch that marks light-gun shots. Room: ~24 characters.
option-md-gun-shot-marker = 着弾マーカーを表示
    .help = 射撃、画面外リロード、Justifier の Start をゲーム画面に短く表示します。

## Mega Drive family: video.

# Context: Mega Drive Video tab (advanced), the colour table of the video output. Room: ~24 characters.
option-dac-profile = DAC プロファイル
    .help = 映像出力に使う色テーブルを選びます。
# Context: DAC profile choice. Room: ~32 characters.
option-dac-profile-measured-1 = 実測（標準の Mega Drive の色）
# Context: DAC profile choice. Room: ~32 characters.
option-dac-profile-placeholder-1 = 仮（黒出力）

# Context: Mega Drive Video tab (advanced), how interlaced pictures are shown. Room: ~24 characters.
option-md-interlace = インターレース表示
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-md-interlace-bob = Bob
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-md-interlace-weave = Weave
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-md-interlace-single = 単一フィールド

# Context: Mega Drive Video tab, how much of the picture around the active area is shown. Room: ~24 characters.
option-md-aperture = 映像領域
# Context: Video area choice. Room: ~32 characters.
option-md-aperture-active = 有効領域
# Context: Video area choice. Room: ~32 characters.
option-md-aperture-aperture = 全領域

# Context: Mega Drive Video tab, finer rendering of the pictures the Mega CD graphics chip rotates and scales. Room: ~24 characters.
option-mcd-internal-resolution = Mega CDの拡縮精細度
    .help = Mega CDが回転・拡大縮小する画像をより細かく描画します。CPU負荷が増えます。実機とは異なります。整合性モード中は停止します。カートリッジや32X CDのゲームには影響しません。
# Context: Mega CD resolution choice. Room: ~32 characters.
option-mcd-internal-resolution-native = ネイティブ
# Context: Mega CD resolution choice. Room: ~32 characters.
option-mcd-internal-resolution-2x = 2×
# Context: Mega CD resolution choice. Room: ~32 characters.
option-mcd-internal-resolution-4x = 4×

## Mega Drive family: audio.

# Context: Mega Drive Audio tab, the measured console model whose FM/PSG balance is used. Model names stay in English. Room: ~24 characters.
option-md-mix-profile = ミックスプロファイル
    .help = 選んだ本体モデルで測定した FM と PSG のバランスを使います。カスタムでは両方の音量を自分で設定できます。
# Context: Mix profile choice that unlocks the two volume rows. Room: ~32 characters.
option-md-mix-profile-custom = カスタム

# Context: Mega Drive Audio tab, FM volume row shown for the Custom mix. Room: ~32 characters.
option-md-fm-volume = FM 音量（DAC を含む）

# Context: Mega Drive Audio tab, PSG volume row shown for the Custom mix. Room: ~24 characters.
option-md-psg-volume = PSG 音量

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays FM channel 1. Room: ~24 characters.
option-md-fm-1 = FM チャンネル 1

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays FM channel 2. Room: ~24 characters.
option-md-fm-2 = FM チャンネル 2

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays FM channel 3. Room: ~24 characters.
option-md-fm-3 = FM チャンネル 3

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays FM channel 4. Room: ~24 characters.
option-md-fm-4 = FM チャンネル 4

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays FM channel 5. Room: ~24 characters.
option-md-fm-5 = FM チャンネル 5

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays FM channel 6. Room: ~24 characters.
option-md-fm-6 = FM チャンネル 6

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays the DAC channel. Room: ~24 characters.
option-md-dac = DAC

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays PSG tone channel 0. Room: ~24 characters.
option-md-psg-tone-0 = PSG トーン 0

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays PSG tone channel 1. Room: ~24 characters.
option-md-psg-tone-1 = PSG トーン 1

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays PSG tone channel 2. Room: ~24 characters.
option-md-psg-tone-2 = PSG トーン 2

# Context: Mega Drive Audio tab (advanced), switch that mutes or plays the PSG noise channel. Room: ~24 characters.
option-md-psg-noise = PSG ノイズ

## Auto HDR

# Context: Global Video page and living room. Feature name for extending game highlights on HDR displays.
option-auto-hdr = 自動 HDR
# Context: Auto HDR mode that keeps the SDR output.
option-auto-hdr-off = オフ
# Context: Gentlest Auto HDR mode.
option-auto-hdr-subtle = 控えめ
# Context: Medium Auto HDR mode.
option-auto-hdr-balanced = 標準
# Context: Strongest Auto HDR mode.
option-auto-hdr-vivid = 鮮やか
# Context: Auto HDR control on the global Video page. The picture stays SDR when the display has no usable headroom.
option-auto-hdr-help = HDR ディスプレイで、暗部や中間調を変えずにゲームの明るい部分を強調します。
# Context: Reference brightness of white in ordinary SDR content.
option-auto-hdr-white = 基準白
# Context: Brightness reference for SDR. On macOS the system controls the absolute brightness.
option-auto-hdr-white-help = 自動では 203 nit を使用します。macOS では 203 がシステムの SDR 基準白に相当します。
# Context: Upper limit on highlight brightness in nits.
option-auto-hdr-peak = ピーク輝度
# Context: The brightness cap can only reduce the live display peak.
option-auto-hdr-peak-help = 自動ではディスプレイの上限に合わせます。光の点滅がまぶしい場合は上限を下げてください。
# Context: Default reference white or live display peak, depending on the row.
option-auto-hdr-auto = 自動
# Context: Brightness choice. $nits is the numeric luminance in cd/m².
option-auto-hdr-nits = { $nits } nit
# Context: Auto HDR was requested but the chosen white, display or renderer has no usable HDR output.
option-auto-hdr-sdr = SDR · 現在のディスプレイ、レンダラー、基準白の設定では HDR を使用できません。
# Context: An OpenGL preset takes precedence over Auto HDR.
option-auto-hdr-shader = SDR · 自動 HDR を使うには OpenGL シェーダーのプリセットをオフにしてください。
# Context: The user set the peak at or below reference white.
option-auto-hdr-limit = SDR · HDR を有効にするには、ピーク輝度を基準白より高く設定してください。
# Context: Negotiated floating-point output. $headroom is the peak divided by reference white.
option-auto-hdr-linear = 拡張リニア HDR · 基準白の最大 { $headroom } 倍
# Context: Negotiated HDR10 output. $headroom is the peak divided by reference white.
option-auto-hdr-pq = HDR10 PQ · 基準白の最大 { $headroom } 倍

## Desktop rows: shader presets, dither blending, diagnostics.

# Context: Video tab of every system, the shader preset drawn over the game picture. Room: ~24 characters.
option-shader = シェーダー
    .help = ゲーム画面の上に描くプリセットです。メニューには描きません。OpenGL が必要で、ない場合はそのまま描画します。
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-off = オフ
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-scanlines = スキャンライン
# Context: Shader preset simulating a CRT electron beam and phosphor stripes. Room: ~32 characters.
option-shader-crt-beam = ブラウン管のビーム
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-scale2x = Scale2x
# Context: Shader preset; Scale2x and Scale4x are algorithm names. Room: ~32 characters.
option-shader-scale4x = Scale4x
# Context: Shader preset choice that draws the player's own preset file. Also the living room's Display panel value. Room: ~32 characters.
option-shader-custom = カスタムプリセット

# Context: Neo Geo Pocket Video tab, the same shader row named for the handheld's LCD. Room: ~24 characters.
option-shader-for-ngp = 液晶の表示
    .help = 画面の上に描くプリセットです。メニューには描きません。OpenGL が必要で、ない場合はそのまま描画します。液晶の残像とピクセルグリッドは、このページの別のオプションです。

# Context: Mega Drive Video tab, blending of dithered transparency. Room: ~24 characters.
option-md-dither-blending = ディザのブレンド
    .help = ゲームが半透明やグラデーションに使ったドットパターンを混ぜ合わせます。「ブレンド」は画面全体をやわらかくします。「スマート」は検出したパターンだけを混ぜます。シェーダーなしの 3 画面表示には適用されません。非常に大きな CPU フレームもフィルターされません。
# Context: Dither blending choice. Room: ~32 characters.
option-md-dither-blending-off = オフ
# Context: Dither blending choice. Room: ~32 characters.
option-md-dither-blending-blend = ブレンド
# Context: Dither blending choice. Room: ~32 characters.
option-md-dither-blending-smart = スマート

# Context: Master System Video tab, blending of dithered transparency. Room: ~24 characters.
option-sms-dither-blending = ディザのブレンド
    .help = ゲームが半透明やグラデーションに使ったドットパターンを混ぜ合わせます。「ブレンド」は画面全体をやわらかくします。「スマート」は検出したパターンだけを混ぜます。シェーダーなしの 3 画面表示には適用されません。非常に大きな CPU フレームもフィルターされません。
# Context: Dither blending choice. Room: ~32 characters.
option-sms-dither-blending-off = オフ
# Context: Dither blending choice. Room: ~32 characters.
option-sms-dither-blending-blend = ブレンド
# Context: Dither blending choice. Room: ~32 characters.
option-sms-dither-blending-smart = スマート

# Context: 32X Video tab, blending of dithered transparency. Room: ~24 characters.
option-32x-dither-blending = ディザのブレンド
    .help = ゲームが半透明やグラデーションに使ったドットパターンを混ぜ合わせます。「ブレンド」は画面全体をやわらかくします。「スマート」は検出したパターンだけを混ぜます。シェーダーなしの 3 画面表示には適用されません。非常に大きな CPU フレームもフィルターされません。
# Context: Dither blending choice. Room: ~32 characters.
option-32x-dither-blending-off = オフ
# Context: Dither blending choice. Room: ~32 characters.
option-32x-dither-blending-blend = ブレンド
# Context: Dither blending choice. Room: ~32 characters.
option-32x-dither-blending-smart = スマート

# Context: Game Gear Video tab, blending of dithered transparency. Room: ~24 characters.
option-gg-dither-blending = ディザのブレンド
    .help = ゲームが半透明やグラデーションに使ったドットパターンを混ぜ合わせます。「ブレンド」は画面全体をやわらかくします。「スマート」は検出したパターンだけを混ぜます。シェーダーなしの 3 画面表示には適用されません。非常に大きな CPU フレームもフィルターされません。
# Context: Dither blending choice. Room: ~32 characters.
option-gg-dither-blending-off = オフ
# Context: Dither blending choice. Room: ~32 characters.
option-gg-dither-blending-blend = ブレンド
# Context: Dither blending choice. Room: ~32 characters.
option-gg-dither-blending-smart = スマート

# Context: Settings, switch that shows compatibility diagnostics for homebrew games. Room: ~24 characters.
option-guest-diagnostics = 自作ソフトの診断
    .help = ゲームのハードウェア互換性の問題になりそうな点を、AI アシスタント用にコピーできるプロンプトとともに表示します。

## Master System family: Enhanced PSG (also the Audio tab's Enhancements row).

# Context: Audio tab, the Enhanced PSG sound enhancement; "Enhanced PSG" is a feature name. Room: ~28 characters.
option-sms-enhanced-psg = Enhanced PSG（拡張）

## Game Boy / Game Boy Color settings.

# Context: Game Boy General tab, hardware model choice. Room: ~24 characters.
option-gb-model = ハードウェアモデル
    .help = 自動では Game Boy Color 専用および両対応ソフトを CGB、モノクロ専用ソフトを DMG で実行します。
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-auto = 自動
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-dmg = Game Boy (DMG-B)
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-mgb = Game Boy Pocket (MGB)
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-sgb = Super Game Boy (SGB)
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-sgb2 = Super Game Boy 2 (SGB2)
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-cgb = Game Boy Color (CGB-E)
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-agb = Game Boy Advance (AGB)
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-dmg0 = Game Boy (DMG-0・初期)
# Context: Game Boy hardware model choice. Room: ~32 characters.
option-gb-model-cgb0 = Game Boy Color (CGB-0・初期)

# Context: Game Boy General tab, switch that runs the game on a Game Boy Advance. Room: ~28 characters.
option-gb-on-gba = GBAで動かす
    .help = ハードウェアモデルの設定にかかわらず、ゲームボーイアドバンスで遊びます。LまたはRで中央表示と引き伸ばし表示を切り替え、色はGBAの画面モデルに従います。

# Context: Game Boy General tab, global preference to run monochrome games on Game Boy Color. Room: ~28 characters.
option-gb-prefer-cgb = Game Boy Color を優先
    .help = ハードウェアモデルが自動のとき、モノクロの Game Boy ソフトも DMG 着色付きで Game Boy Color で実行します。

# Context: Game Boy General tab, boot ROM policy. Room: ~24 characters.
option-gb-boot-mode = ブート ROM
    .help = 自動では検証済み公式ブート ROM があれば使い、なければオープンブート ROM または引き継ぎで起動します。
# Context: Game Boy boot ROM mode choice. Room: ~36 characters.
option-gb-boot-mode-auto = 自動（公式があれば公式、なければオープン）
# Context: Game Boy boot ROM mode choice. Room: ~36 characters.
option-gb-boot-mode-official = 公式ブート ROM 必須
# Context: Game Boy boot ROM mode choice. Room: ~36 characters.
option-gb-boot-mode-open = オープンブート ROM
# Context: Game Boy boot ROM mode choice. Room: ~36 characters.
option-gb-boot-mode-fast = 高速起動（ロゴ省略）

# Context: Game Boy General tab (advanced), developer cold-boot RAM randomisation. Room: ~28 characters.
option-gb-power-on-random = 電源投入時のランダム化
    .help = 開発者向け: コールドブートごとに未初期化 RAM へ新しい乱数シードを使い、決定的な既定値を置き換えます。

# Context: Game Boy General tab, speculative run-ahead depth. Room: ~24 characters.
option-gb-run-ahead = 先読み (Run-ahead)
    .help = 1〜2 フレーム先を投機実行して入力遅延を抑えます。ハードコアモードでは無効です。
# Context: Game Boy run-ahead choice. Room: ~24 characters.
option-gb-run-ahead-0 = オフ
# Context: Game Boy run-ahead choice. Room: ~24 characters.
option-gb-run-ahead-1 = 1 フレーム
# Context: Game Boy run-ahead choice. Room: ~24 characters.
option-gb-run-ahead-2 = 2 フレーム

# Context: Game Boy Video tab, monochrome DMG shade palette. Room: ~24 characters.
option-gb-palette = DMG パレット
    .help = モノクロ Game Boy 出力に使うカラーパレットです。
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-auto = 自動（本体に合わせる）
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-green = クラシック DMG グリーン
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-pocket = Pocket グレー
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-amber = ウォームアンバー
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-classic = クラシックオリーブ
# Context: Game Boy DMG palette choice. Room: ~32 characters.
option-gb-palette-custom = ユーザーパレット

# Context: Game Boy Video tab, integer LCD colour correction matrix. Room: ~28 characters.
option-gb-lcd-correction = LCD 色補正
    .help = Game Boy Color や Game Boy Advance の反射型液晶に合わせた整数カラーマトリクスです。
# Context: Game Boy LCD colour correction choice. Room: ~28 characters.
option-gb-lcd-correction-off = オフ
# Context: Game Boy LCD colour correction choice. Room: ~28 characters.
option-gb-lcd-correction-cgb = Game Boy Color
# Context: Game Boy LCD colour correction choice. Room: ~28 characters.
option-gb-lcd-correction-agb = Game Boy Advance

# Context: Game Boy Video tab, integer LCD frame blending. Room: ~24 characters.
option-gb-lcd-blend = フレームブレンド
    .help = 浮動小数点を使わない整数固定小数点 LCD ブレンドで点滅表現を滑らかにします。
# Context: Game Boy frame blending choice. Room: ~24 characters.
option-gb-lcd-blend-off = オフ
# Context: Game Boy frame blending choice. Room: ~24 characters.
option-gb-lcd-blend-quarter = 25%
# Context: Game Boy frame blending choice. Room: ~24 characters.
option-gb-lcd-blend-half = 50%
# Context: Game Boy frame blending choice. Room: ~24 characters.
option-gb-lcd-blend-three-quarters = 75%

# Context: Game Boy Video tab, the shader row named for the handheld's LCD. Room: ~24 characters.
option-shader-for-gb = LCD 表示
    .help = メニューではなく画面上に適用するプリセットです。OpenGL が必要で、無い場合はそのまま描画します。DMG パレット・色補正・フレームブレンドはこのページの別項目です。

## Atari 5200 BIOS settings.

# Context: Atari 5200 game settings, General tab: which BIOS starts the console; .help explains it under the row. Room: ~24 characters.
option-a5200-bios = 起動 BIOS
    .help = 自動では、純正 BIOS が利用できる場合にそれを使用します。オープン BIOS は通常プレイ用です。
# Context: Choice of the Atari 5200 Boot BIOS option: use the stock BIOS when there is one, else the open one. Room: ~28 characters.
option-a5200-bios-auto = 自動
# Context: Choice of the Atari 5200 Boot BIOS option: the original Atari BIOS. Room: ~28 characters.
option-a5200-bios-stock = 純正 BIOS
# Context: Choice of the Atari 5200 Boot BIOS option: the built-in open-source replacement. Room: ~28 characters.
option-a5200-bios-open = オープン BIOS

## Atari Lynx settings.

# Context: Atari Lynx General tab, hardware model choice. Room: ~24 characters.
option-lynx-model = ハードウェアモデル
    .help = 自動ではカートリッジが Lynx I を指定しない限り Lynx II を使用します。
# Context: Atari Lynx hardware model choice. Room: ~28 characters.
option-lynx-model-auto = 自動 (Lynx II)
# Context: Atari Lynx hardware model choice. Room: ~28 characters.
option-lynx-model-lynx1 = Atari Lynx I
# Context: Atari Lynx hardware model choice. Room: ~28 characters.
option-lynx-model-lynx2 = Atari Lynx II

# Context: Atari Lynx General tab, toggle for BLL .o direct DRAM load (HACK-0029). Room: ~32 characters.
option-lynx-bll-direct-load = BLL 直接ロード (HACK-0029)
    .help = 純正ブート ROM なしで BS93 .o 実行ファイルを DRAM に直接読み込みます。整合性モードでは拒否されます。

# Context: Atari Lynx Video tab, display rotation override. Room: ~24 characters.
option-lynx-rotation = 画面の回転
    .help = 自動ではカートリッジヘッダーまたはカタログの向きに従います。
# Context: Atari Lynx display rotation choice. Room: ~28 characters.
option-lynx-rotation-auto = 自動
# Context: Atari Lynx display rotation choice. Room: ~28 characters.
option-lynx-rotation-none = 横向き
# Context: Atari Lynx display rotation choice. Room: ~28 characters.
option-lynx-rotation-cw90 = 時計回り (90°)
# Context: Atari Lynx display rotation choice. Room: ~28 characters.
option-lynx-rotation-ccw90 = 反時計回り (90°)

# Context: Atari Lynx Video tab, integer fixed-point LCD ghosting switch. Room: ~24 characters.
option-lynx-lcd-ghosting = LCD 残像
    .help = パッシブマトリクス LCD の応答に合わせた整数固定小数点の残像表現です。

# Context: Atari Lynx Video tab, colour DAC profile choice. Room: ~28 characters.
option-lynx-lcd-dac-profile = パレット / DAC プロファイル
    .help = 12 ビット Mikey パレットの色変換プロファイルです。
# Context: Atari Lynx DAC profile choice. Room: ~32 characters.
option-lynx-lcd-dac-profile-linear = リニア 4→8 ビット (rev 1)

# Context: Atari Lynx Video tab, opt-in Follow the flip switch. Room: ~24 characters.
option-lynx-lcd-follow-flip = 反転に追従
    .help = ゲームが左手反転モードを切り替えたときに画面と方向キーを自動で回転します。

# Context: Atari Lynx Video tab, Lynx II LCD backlight switch. Room: ~24 characters.
option-lynx-lcd-backlight = Lynx II バックライト
    .help = Lynx II の LCD バックライトを切り替えます。Lynx I には影響しません。

# Context: Atari Lynx Video tab, the shader row named for the handheld's LCD. Room: ~24 characters.
option-shader-for-lynx = LCD 表示
    .help = メニューではなく画面上に適用するプリセットです。OpenGL が必要で、利用できない場合はそのまま描画されます。回転、残像、反転に追従はこのページの別オプションです。

## NES / Famicom settings (#690).

# Context: NES / Famicom General tab, TV timing region selection. Room: ~24 characters.
option-nes-region = リージョン
    .help = 本体のクロックとテレビ方式（NTSC、PAL、または Dendy）。
# Context: NES / Famicom region choice. Room: ~28 characters.
option-nes-region-auto = 自動（カートリッジから）
# Context: NES / Famicom region choice. Room: ~28 characters.
option-nes-region-ntsc = NTSC (60.1 Hz)
# Context: NES / Famicom region choice. Room: ~28 characters.
option-nes-region-pal = PAL (50.0 Hz)
# Context: NES / Famicom region choice. Room: ~28 characters.
option-nes-region-dendy = Dendy (50.0 Hz)

# Context: NES / Famicom General tab, physical console profile choice. Room: ~24 characters.
option-nes-console = 本体モデル
    .help = 物理本体の配線、コントローラーポート、およびリセット動作。
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-auto = 自動（カートリッジから）
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-nes-001 = NES-001（フロントローダー）
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-nes-101 = NES-101（トップローダー）
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-famicom = Famicom (HVC-001)
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-av-famicom = AV Famicom (HVC-101)
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-pal-nes = PAL NES
# Context: NES / Famicom console model choice. Room: ~28 characters.
option-nes-console-dendy = Dendy

# Context: NES / Famicom General tab, cold-boot RAM fill policy. Room: ~24 characters.
option-nes-power-on-ram = 電源投入時 RAM
    .help = コールドブート時に適用する決定論的 WRAM 初期化パターン。
# Context: NES / Famicom power-on RAM choice. Room: ~28 characters.
option-nes-power-on-ram-zero = 全ゼロ ($00)
# Context: NES / Famicom power-on RAM choice. Room: ~28 characters.
option-nes-power-on-ram-all-ff = 全 1 ($FF)
# Context: NES / Famicom power-on RAM choice. Room: ~28 characters.
option-nes-power-on-ram-alternating = 4 バイト交互 ($00/$FF)
# Context: NES / Famicom power-on RAM choice. Room: ~28 characters.
option-nes-power-on-ram-seeded = 決定論的シード

# Context: NES / Famicom General tab, run-ahead depth. Room: ~24 characters.
option-nes-run-ahead = ランアヘッド
    .help = 入力遅延を減らすために先のフィールドを予測します（整合性モードでは停止）。
# Context: NES / Famicom run-ahead choice. Room: ~16 characters.
option-nes-run-ahead-0 = オフ
# Context: NES / Famicom run-ahead choice. Room: ~16 characters.
option-nes-run-ahead-1 = 1 フィールド
# Context: NES / Famicom run-ahead choice. Room: ~16 characters.
option-nes-run-ahead-2 = 2 フィールド

# Context: NES / Famicom Video tab, colour palette selection. Room: ~24 characters.
option-nes-palette = パレット
    .help = 内蔵の信号合成パレットまたは読み込んだ .pal ファイル。
# Context: NES / Famicom palette choice. Room: ~28 characters.
option-nes-palette-auto = 自動（テレビ方式に従う）
# Context: NES / Famicom palette choice. Room: ~28 characters.
option-nes-palette-ntsc-v1 = NTSC V1 (RP2C02G)
# Context: NES / Famicom palette choice. Room: ~28 characters.
option-nes-palette-pal-v1 = PAL V1 (RP2C07)
# Context: NES / Famicom palette choice. Room: ~28 characters.
option-nes-palette-custom = カスタム（.pal ファイル）

# Context: NES / Famicom Video tab, overscan crop setting. Room: ~24 characters.
option-nes-overscan-crop = オーバースキャン切り抜き
    .help = 見えないオーバースキャン領域を切り抜きます（既定は上下 8 ライン）。
# Context: NES / Famicom overscan crop choice. Room: ~32 characters.
option-nes-overscan-crop-ntsc-8 = 上下 8 ライン (256x224)
# Context: NES / Famicom overscan crop choice. Room: ~32 characters.
option-nes-overscan-crop-off = 有効画面全体 (256x240)
# Context: NES / Famicom overscan crop choice. Room: ~32 characters.
option-nes-overscan-crop-all-8 = 四辺 8 px (240x224)

# Context: NES / Famicom Video tab, NTSC composite filter switch. Room: ~24 characters.
option-nes-ntsc-filter = NTSC コンポジットフィルター
    .help = ドットクロールと色のにじみを再現する整数コンポジット復調。
# Context: NES / Famicom NTSC composite filter choice. Room: ~20 characters.
option-nes-ntsc-filter-off = オフ
# Context: NES / Famicom NTSC composite filter choice. Room: ~20 characters.
option-nes-ntsc-filter-composite = コンポジット

# Context: NES / Famicom Video tab, pixel aspect ratio choice. Room: ~24 characters.
option-nes-aspect = ピクセル縦横比
    .help = 表示ピクセル縦横比（8:7 NTSC、Rec. 601 PAL、または正方形）。
# Context: NES / Famicom aspect ratio choice. Room: ~32 characters.
option-nes-aspect-native = ネイティブ (8:7 NTSC / Rec. 601 PAL)
# Context: NES / Famicom aspect ratio choice. Room: ~32 characters.
option-nes-aspect-pal-11-8 = 11:8 (PAL プリセット)
# Context: NES / Famicom aspect ratio choice. Room: ~32 characters.
option-nes-aspect-square = 1:1（正方形ピクセル）

# Context: NES / Famicom Hardware mods tab, non-stock expansion audio mod. Room: ~28 characters.
option-nes-expansion-audio-mod = NES-001 拡張音源改造
    .help = 改造済み NES-001 でカートリッジ拡張音源を接続します（整合性モードでは拒否）。
# Context: NES / Famicom expansion audio mod choice. Room: ~28 characters.
option-nes-expansion-audio-mod-off = 標準本体配線
# Context: NES / Famicom expansion audio mod choice. Room: ~28 characters.
option-nes-expansion-audio-mod-nes001-mod = NES-001 EXP6 音声改造
# Context: NES / Famicom expansion audio mod choice. Room: ~28 characters.
option-nes-expansion-audio-mod-adapter-passthrough = アダプター音声パススルー

# Context: NES / Famicom Controls tab, controller port 1 device. Room: ~24 characters.
option-nes-port1 = コントローラーポート 1
    .help = コントローラーポート 1 に接続する周辺機器（Zapper・Vaus・Power Pad・Four Score・SNES マウス）。
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-pad = NES / Famicom コントローラー
# Context: NES / Famicom port 1 choice. Room: ~16 characters.
option-nes-port1-zapper = Zapper
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-four-score = Four Score（4P）
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-vaus = アルカノイド Vaus
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-power-pad-b = Power Pad（B 面）
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-power-pad-a = Power Pad（A 面）
# Context: NES / Famicom port 1 choice. Room: ~28 characters.
option-nes-port1-snes-mouse = SNES マウス

# Context: NES / Famicom Controls tab, controller port 2 / DA-15 device. Room: ~24 characters.
option-nes-port2 = コントローラーポート 2
    .help = コントローラーポート 2（または Famicom DA-15 拡張ポート）に接続する周辺機器。
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-pad = NES / Famicom コントローラー
# Context: NES / Famicom port 2 choice. Room: ~16 characters.
option-nes-port2-zapper = Zapper
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-four-score = Four Score（4P）
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-hori-4p = ホリ 4 プレイヤーアダプター
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-vaus = アルカノイド Vaus
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-power-pad-b = Power Pad（B 面）
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-power-pad-a = Power Pad（A 面）
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-family-trainer-b = ファミリートレーナー（B 面）
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-family-trainer-a = ファミリートレーナー（A 面）
# Context: NES / Famicom port 2 choice. Room: ~28 characters.
option-nes-port2-snes-mouse = SNES マウス

## PC Engine / TurboGrafx-16 settings.

# Context: PC Engine General tab, console model and region choice. Room: ~24 characters.
option-pce-model = 本体
    .help = リージョンは本体側で決まるため、変更するとゲームが再起動します。自動はカードに合わせます。
# Context: PC Engine console choice. Room: ~28 characters.
option-pce-model-auto = 自動
# Context: PC Engine console choice. Room: ~28 characters.
option-pce-model-japan = PCエンジン（日本）
# Context: PC Engine console choice. Room: ~28 characters.
option-pce-model-us = TurboGrafx-16（北米）
# Context: PC Engine console choice. Room: ~28 characters.
option-pce-model-sgx = SuperGrafx

# Context: PC Engine General tab, which CD drive hardware the console has. Room: ~24 characters.
option-pce-cd-unit = CDドライブ
    .help = 本体のCDドライブの種類です。変更するとゲームは最初から始まります。
# Context: PC Engine CD drive choice. Room: ~28 characters.
option-pce-cd-unit-auto = 自動
# Context: PC Engine CD drive choice; hardware names. Room: ~28 characters.
option-pce-cd-unit-interface = CD-ROM² / TurboGrafx-CD
# Context: PC Engine CD drive choice; hardware name. Room: ~28 characters.
option-pce-cd-unit-super = Super CD-ROM²
# Context: PC Engine CD drive choice; console names. Room: ~28 characters.
option-pce-cd-unit-duo = Duo / TurboDuo
# Context: PC Engine CD drive choice; a handheld console and its adapter. Room: ~28 characters.
option-pce-cd-unit-lt = PC Engine LT + PI-AD18
# Context: PC Engine General tab, which card boots the CD. Room: ~24 characters.
option-pce-system-card = CDのシステムカード
    .help = ディスクを起動するカードです。ファイルはBIOSで追加します。変更するとゲームは最初から始まります。
# Context: PC Engine CD boot card choice. Room: ~28 characters.
option-pce-system-card-auto = 自動
# Context: PC Engine CD boot card choice. Room: ~28 characters.
option-pce-system-card-v1 = System Card 1.0
# Context: PC Engine CD boot card choice. Room: ~28 characters.
option-pce-system-card-v2 = System Card 2.x
# Context: PC Engine CD boot card choice. Room: ~28 characters.
option-pce-system-card-v3 = System Card 3.0
# Context: PC Engine CD boot card choice; product name. Room: ~28 characters.
option-pce-system-card-arcade-pro = Arcade Card Pro
# Context: PC Engine CD boot card choice; product name. Room: ~28 characters.
option-pce-system-card-arcade-duo = Arcade Card Duo
# Context: PC Engine CD boot card choice; card of the publisher Games Express. Room: ~28 characters.
option-pce-system-card-gex-blue = Games Express 青
# Context: PC Engine CD boot card choice; card of the publisher Games Express. Room: ~28 characters.
option-pce-system-card-gex-green = Games Express 緑

# Context: PC Engine General tab, the way round the game file was copied from the card. Room: ~24 characters.
option-pce-encoding = ファイルの並び
    .help = ゲームファイルがカードから吸い出されたときの並びです。黒い画面や乱れた表示になる場合は変更してください。
# Context: PC Engine card file order choice. Room: ~28 characters.
option-pce-encoding-auto = 自動
# Context: PC Engine card file order choice. Room: ~28 characters.
option-pce-encoding-cpu = 標準
# Context: PC Engine card file order choice. Room: ~28 characters.
option-pce-encoding-reversed = 反転

# Context: PC Engine General tab, the backup memory add-on for HuCard games. Room: ~30 characters.
option-pce-tennokoe2 = 天の声2（セーブユニット）
    .help = HuCARDゲームのセーブを保存する周辺機器を接続します。変更するとゲームを最初から起動し直します。
# Context: PC Engine General tab, the external save memory on the controller port. Room: ~30 characters.
option-pce-memory-base = メモリーベース128
    .help = 一部のゲームが使う増設セーブメモリーを、本体とコントローラーの間に接続します。変更するとゲームを最初から起動し直します。

# Context: PC Engine Video tab, how much of the picture to show. Room: ~24 characters.
option-pce-viewport = 表示範囲
    .help = 標準の切り出し、または PCエンジンの全画面を表示します。
# Context: PC Engine display area choice. Room: ~28 characters.
option-pce-viewport-active = 標準の切り出し
# Context: PC Engine display area choice. Room: ~28 characters.
option-pce-viewport-full = 全画面

# Context: PC Engine General tab, run-ahead depth. Room: ~24 characters.
option-pce-run-ahead = 先行実行
    .help = 現在の入力と音声の流れを保ったまま、先の映像を予測します。
# Context: PC Engine run-ahead choice. Room: ~16 characters.
option-pce-run-ahead-off = オフ
# Context: PC Engine run-ahead choice. Room: ~16 characters.
option-pce-run-ahead-1 = 1フィールド
# Context: PC Engine run-ahead choice. Room: ~16 characters.
option-pce-run-ahead-2 = 2フィールド

# Context: PC Engine Video tab, switch for the blur of the handheld PC Engine GT screen. Room: ~24 characters.
option-pce-lcd = GT液晶画面
    .help = PCエンジンGT や TurboExpress の画面のように、前の映像と混ぜて表示します。
# Context: PC Engine GT screen choice. Room: ~16 characters.
option-pce-lcd-off = オフ
# Context: PC Engine GT screen choice. Room: ~16 characters.
option-pce-lcd-on = オン

## Atari 7800.

# Context: Atari 7800 General tab, the television standard of the console. Room: ~24 characters.
option-a7800-region = TV 方式
    .help = 「自動」はゲームに記録された方式を使い、記録がなければ NTSC にします。方式ごとに専用の BIOS が必要です。
# Context: Choice of the Atari 7800 TV standard option. Room: ~28 characters.
option-a7800-region-auto = 自動
# Context: Choice of the Atari 7800 TV standard option. Room: ~28 characters.
option-a7800-region-ntsc = NTSC
# Context: Choice of the Atari 7800 TV standard option. Room: ~28 characters.
option-a7800-region-pal = PAL

# Context: Atari 7800 Controls tab, the device plugged into a jack. Room: ~24 characters.
option-a7800-port-1 = 左の端子
    .help = この端子につなぐ機器です。
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-auto = ゲームに合わせる
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-proline = ProLine パッド
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-joystick = Atari ジョイスティック
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-paddles = Atari パドル
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-lightgun = XG-1 光線銃
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-driving = ドライビングコントローラー
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-keypad = Atari キーパッド
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-trackball = Trak-Ball
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-st-mouse = Atari ST マウス
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-amiga-mouse = Amiga マウス
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-snes2atari = SNES2Atari アダプター
# Context: Choice of the Atari 7800 left jack option. Room: ~28 characters.
option-a7800-port-1-none = なし

# Context: Atari 7800 Controls tab, the device plugged into a jack. Room: ~24 characters.
option-a7800-port-2 = 右の端子
    .help = この端子につなぐ機器です。SaveKey や AtariVox なしで始めたゲームで選んだ場合は、次回の起動から有効になります。
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-auto = ゲームに合わせる
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-proline = ProLine パッド
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-joystick = Atari ジョイスティック
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-paddles = Atari パドル
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-lightgun = XG-1 光線銃
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-driving = ドライビングコントローラー
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-keypad = Atari キーパッド
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-trackball = Trak-Ball
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-st-mouse = Atari ST マウス
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-amiga-mouse = Amiga マウス
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-snes2atari = SNES2Atari アダプター
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-atarivox = SaveKey / AtariVox
# Context: Choice of the Atari 7800 right jack option. Room: ~28 characters.
option-a7800-port-2-none = なし

# Context: Atari 7800 General tab, a console difficulty switch. Room: ~24 characters.
option-a7800-difficulty-left = 左の難易度
    .help = 電源を入れたときの難易度スイッチです。出荷時は B（アマチュア）です。
# Context: Choice of the Atari 7800 left difficulty option. Room: ~28 characters.
option-a7800-difficulty-left-b = B（アマチュア）
# Context: Choice of the Atari 7800 left difficulty option. Room: ~28 characters.
option-a7800-difficulty-left-a = A（プロ）

# Context: Atari 7800 General tab, a console difficulty switch. Room: ~24 characters.
option-a7800-difficulty-right = 右の難易度
    .help = 電源を入れたときの難易度スイッチです。出荷時は B（アマチュア）です。
# Context: Choice of the Atari 7800 right difficulty option. Room: ~28 characters.
option-a7800-difficulty-right-b = B（アマチュア）
# Context: Choice of the Atari 7800 right difficulty option. Room: ~28 characters.
option-a7800-difficulty-right-a = A（プロ）

# Context: Atari 7800 General tab, speculative run-ahead depth. Room: ~24 characters.
option-a7800-run-ahead = 先読み (Run-ahead)
    .help = 操作より 1～2 フィールド先の映像を表示して入力遅延を隠します。1 フィールドごとに同じ処理時間が追加でかかります。
# Context: Choice of the Atari 7800 run-ahead option. Room: ~28 characters.
option-a7800-run-ahead-0 = オフ
# Context: Choice of the Atari 7800 run-ahead option. Room: ~28 characters.
option-a7800-run-ahead-1 = 1 フィールド
# Context: Choice of the Atari 7800 run-ahead option. Room: ~28 characters.
option-a7800-run-ahead-2 = 2 フィールド

# Context: Atari 7800 Video tab, how much of the picture to show. Room: ~24 characters.
option-a7800-crop = 表示範囲
    .help = 映像のどこまでを表示するかを選びます。
# Context: Choice of the Atari 7800 visible picture option. Room: ~28 characters.
option-a7800-crop-stock = テレビ相当
# Context: Choice of the Atari 7800 visible picture option. Room: ~28 characters.
option-a7800-crop-safe = テレビの安全領域
# Context: Choice of the Atari 7800 visible picture option. Room: ~28 characters.
option-a7800-crop-full = 全ラスター

# Context: Atari 7800 Cartridge section, the sound chip on the cartridge. POKEY is a chip name. Room: ~24 characters.
option-a7800-sound = サウンドチップ
    .help = カートリッジに載っている POKEY です。「ゲームに合わせる」はヘッダーかカートリッジデータベースに従います。
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-auto = ゲームに合わせる
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-none = なし
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-pokey-0440 = $0440 の POKEY
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-pokey-0450 = $0450 の POKEY
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-pokey-dual = POKEY 2 個
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-pokey-0800 = $0800 の POKEY
# Context: Choice of the Atari 7800 sound chip option. Room: ~28 characters.
option-a7800-sound-pokey-4000 = $4000 の POKEY

# Context: Atari 7800 General tab, the expansion under the game cartridge. Room: ~24 characters.
option-a7800-hsc = カートリッジ拡張
    .help = ゲームカートリッジの下に接続する拡張機器を選びます。ゲームに合わせる場合は、ヘッダーかカートリッジデータベースの設定を使います。
# Context: Choice of the Atari 7800 cartridge expansion option. Room: ~28 characters.
option-a7800-hsc-auto = ゲームに合わせる
# Context: Choice of the Atari 7800 cartridge expansion option. Room: ~28 characters.
option-a7800-hsc-on = High Score Cartridge
# Context: Choice of the Atari 7800 cartridge expansion option. Room: ~28 characters.
option-a7800-hsc-off = オフ
# Context: Choice of the Atari 7800 cartridge expansion option. XM is a product name. Room: ~28 characters.
option-a7800-hsc-xm = XM

# Context: Atari 7800 Video tab, the color table. Room: ~24 characters.
option-a7800-palette = パレット
    .help = 本体のカラーコードを表示するための色表です。
# Context: Choice of the Atari 7800 palette option. Room: ~28 characters.
option-a7800-palette-auto = 本体の方式
# Context: Choice of the Atari 7800 palette option. Room: ~28 characters.
option-a7800-palette-ntsc = NTSC
# Context: Choice of the Atari 7800 palette option. Room: ~28 characters.
option-a7800-palette-pal = PAL
# Context: Atari 7800 Video tab: extra colors a television shows on fine detail. Room: ~24 characters.
option-a7800-artifact = アーティファクトカラー
    .help = 一部のゲームが古いテレビで利用していた追加の色を表示します。NTSC本体のみ。
# Context: Artifact colors choice. Room: ~24 characters.
option-a7800-artifact-off = オフ
# Context: Artifact colors choice. Room: ~24 characters.
option-a7800-artifact-normal = オン
# Context: Artifact colors choice, with the two colors exchanged. Room: ~24 characters.
option-a7800-artifact-reversed = オン（色を入れ替え）

## PC Engine controller port (#568).

# Context: PC Engine settings, controller port device. Room: ~30 characters.
option-pce-port = コントローラー端子
    .help = 本体に接続する機器です。変更するとゲームが再起動します。
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-pad = 2ボタンパッド
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-turbo-pad = 連射パッド
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-avenue3 = Avenue Pad 3
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-avenue6 = Avenue Pad 6
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-multitap = TurboTap
# Context: PC Engine controller port device choice. Room: ~28 characters.
option-pce-port-mouse = マウス
# Context: PC Engine settings, TurboTap socket 1 device. Room: ~30 characters.
option-pce-tap1 = TurboTap 端子 1
    .help = この TurboTap 端子に接続する機器です。変更するとゲームが再起動します。
# Context: PC Engine TurboTap socket 1 device choice. Room: ~28 characters.
option-pce-tap1-pad = パッド
# Context: PC Engine TurboTap socket 1 device choice. Room: ~28 characters.
option-pce-tap1-avenue3 = Avenue Pad 3
# Context: PC Engine TurboTap socket 1 device choice. Room: ~28 characters.
option-pce-tap1-avenue6 = Avenue Pad 6
# Context: PC Engine TurboTap socket 1 device choice. Room: ~28 characters.
option-pce-tap1-mouse = マウス
# Context: PC Engine TurboTap socket 1 device choice. Room: ~28 characters.
option-pce-tap1-empty = なし
# Context: PC Engine settings, TurboTap socket 2 device. Room: ~30 characters.
option-pce-tap2 = TurboTap 端子 2
    .help = この TurboTap 端子に接続する機器です。変更するとゲームが再起動します。
# Context: PC Engine TurboTap socket 2 device choice. Room: ~28 characters.
option-pce-tap2-pad = パッド
# Context: PC Engine TurboTap socket 2 device choice. Room: ~28 characters.
option-pce-tap2-avenue3 = Avenue Pad 3
# Context: PC Engine TurboTap socket 2 device choice. Room: ~28 characters.
option-pce-tap2-avenue6 = Avenue Pad 6
# Context: PC Engine TurboTap socket 2 device choice. Room: ~28 characters.
option-pce-tap2-mouse = マウス
# Context: PC Engine TurboTap socket 2 device choice. Room: ~28 characters.
option-pce-tap2-empty = なし
# Context: PC Engine settings, TurboTap socket 3 device. Room: ~30 characters.
option-pce-tap3 = TurboTap 端子 3
    .help = この TurboTap 端子に接続する機器です。変更するとゲームが再起動します。
# Context: PC Engine TurboTap socket 3 device choice. Room: ~28 characters.
option-pce-tap3-pad = パッド
# Context: PC Engine TurboTap socket 3 device choice. Room: ~28 characters.
option-pce-tap3-avenue3 = Avenue Pad 3
# Context: PC Engine TurboTap socket 3 device choice. Room: ~28 characters.
option-pce-tap3-avenue6 = Avenue Pad 6
# Context: PC Engine TurboTap socket 3 device choice. Room: ~28 characters.
option-pce-tap3-mouse = マウス
# Context: PC Engine TurboTap socket 3 device choice. Room: ~28 characters.
option-pce-tap3-empty = なし
# Context: PC Engine settings, TurboTap socket 4 device. Room: ~30 characters.
option-pce-tap4 = TurboTap 端子 4
    .help = この TurboTap 端子に接続する機器です。変更するとゲームが再起動します。
# Context: PC Engine TurboTap socket 4 device choice. Room: ~28 characters.
option-pce-tap4-pad = パッド
# Context: PC Engine TurboTap socket 4 device choice. Room: ~28 characters.
option-pce-tap4-avenue3 = Avenue Pad 3
# Context: PC Engine TurboTap socket 4 device choice. Room: ~28 characters.
option-pce-tap4-avenue6 = Avenue Pad 6
# Context: PC Engine TurboTap socket 4 device choice. Room: ~28 characters.
option-pce-tap4-mouse = マウス
# Context: PC Engine TurboTap socket 4 device choice. Room: ~28 characters.
option-pce-tap4-empty = なし
# Context: PC Engine settings, TurboTap socket 5 device. Room: ~30 characters.
option-pce-tap5 = TurboTap 端子 5
    .help = この TurboTap 端子に接続する機器です。変更するとゲームが再起動します。
# Context: PC Engine TurboTap socket 5 device choice. Room: ~28 characters.
option-pce-tap5-pad = パッド
# Context: PC Engine TurboTap socket 5 device choice. Room: ~28 characters.
option-pce-tap5-avenue3 = Avenue Pad 3
# Context: PC Engine TurboTap socket 5 device choice. Room: ~28 characters.
option-pce-tap5-avenue6 = Avenue Pad 6
# Context: PC Engine TurboTap socket 5 device choice. Room: ~28 characters.
option-pce-tap5-mouse = マウス
# Context: PC Engine TurboTap socket 5 device choice. Room: ~28 characters.
option-pce-tap5-empty = なし
# Context: PC Engine settings, turbo switch of button I. Room: ~30 characters.
option-pce-turbo-i = 連射 I
    .help = I ボタンの連射スイッチです。スイッチのあるすべてのパッドに適用されます。
# Context: PC Engine turbo switch of button I choice. Room: ~16 characters.
option-pce-turbo-i-off = オフ
# Context: PC Engine turbo switch of button I choice. Room: ~16 characters.
option-pce-turbo-i-fast = 高速
# Context: PC Engine turbo switch of button I choice. Room: ~16 characters.
option-pce-turbo-i-slow = 低速
# Context: PC Engine settings, turbo switch of button II. Room: ~30 characters.
option-pce-turbo-ii = 連射 II
    .help = II ボタンの連射スイッチです。スイッチのあるすべてのパッドに適用されます。
# Context: PC Engine turbo switch of button II choice. Room: ~16 characters.
option-pce-turbo-ii-off = オフ
# Context: PC Engine turbo switch of button II choice. Room: ~16 characters.
option-pce-turbo-ii-fast = 高速
# Context: PC Engine turbo switch of button II choice. Room: ~16 characters.
option-pce-turbo-ii-slow = 低速
# Context: PC Engine settings, Avenue Pad 3 wiring. Room: ~30 characters.
option-pce-avenue3-switch = Avenue Pad 3 の III ボタン
    .help = III で押すボタンです。
# Context: PC Engine Avenue Pad 3 wiring choice. Room: ~16 characters.
option-pce-avenue3-switch-select = Select
# Context: PC Engine Avenue Pad 3 wiring choice. Room: ~16 characters.
option-pce-avenue3-switch-run = Run
# Context: PC Engine settings, Avenue Pad 6 mode switch. Room: ~30 characters.
option-pce-avenue6-mode = Avenue Pad 6 のモード
    .help = 対応ゲームは6ボタン、非対応ゲームは2ボタンを選びます。
# Context: PC Engine Avenue Pad 6 mode switch choice. Room: ~16 characters.
option-pce-avenue6-mode-six = 6ボタン
# Context: PC Engine Avenue Pad 6 mode switch choice. Room: ~16 characters.
option-pce-avenue6-mode-two = 2ボタン

## Atari 5200 (M-A52, ADR-0036 section 6).

# Context: Atari 5200 General tab: how many controller ports the console has. Room: ~24 characters.
option-a5200-model = 本体
    .help = 本体のコントローラー端子の数です。
# Context: Console choice. Room: ~32 characters.
option-a5200-model-four = コントローラー端子 4 つ
# Context: Console choice. Room: ~32 characters.
option-a5200-model-two = コントローラー端子 2 つ
# Context: Atari 5200 Controls tab: what is plugged into port 1. Room: ~28 characters.
option-a5200-port1 = ポート 1 のコントローラー
    .help = 本体のこの端子に接続するものです。
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port1-cx52 = ジョイスティック（CX52）
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port1-trakball = Trak-Ball
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port1-wico = Wico アナログスティック
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port1-masterplay = Masterplay とデジタルジョイスティック
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port1-none = なし
# Context: Atari 5200 Controls tab: what is plugged into port 2. Room: ~28 characters.
option-a5200-port2 = ポート 2 のコントローラー
    .help = 本体のこの端子に接続するものです。
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port2-cx52 = ジョイスティック（CX52）
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port2-trakball = Trak-Ball
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port2-wico = Wico アナログスティック
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port2-masterplay = Masterplay とデジタルジョイスティック
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port2-none = なし
# Context: Atari 5200 Controls tab: what is plugged into port 3. Room: ~28 characters.
option-a5200-port3 = ポート 3 のコントローラー
    .help = 本体のこの端子に接続するものです。
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port3-cx52 = ジョイスティック（CX52）
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port3-trakball = Trak-Ball
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port3-wico = Wico アナログスティック
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port3-masterplay = Masterplay とデジタルジョイスティック
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port3-none = なし
# Context: Atari 5200 Controls tab: what is plugged into port 4. Room: ~28 characters.
option-a5200-port4 = ポート 4 のコントローラー
    .help = 本体のこの端子に接続するものです。
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port4-cx52 = ジョイスティック（CX52）
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port4-trakball = Trak-Ball
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port4-wico = Wico アナログスティック
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port4-masterplay = Masterplay とデジタルジョイスティック
# Context: Controller choice. Trak-Ball, Wico and Masterplay are product names. Room: ~40 characters.
option-a5200-port4-none = なし
# Context: Atari 5200 Video tab: which colors the picture uses. Room: ~24 characters.
option-a5200-palette = パレット
    .help = 画面に使う色の組です。
# Context: Palette choice: colors measured from a real console. Room: ~24 characters.
option-a5200-palette-measured = 実機のような色合い
# Context: Palette choice: the standard comparison colors. Room: ~24 characters.
option-a5200-palette-reference = 標準
# Context: Atari 5200 Video tab: extra colors a television shows on fine detail. Room: ~24 characters.
option-a5200-artifact = アーティファクトカラー
    .help = 一部のゲームが古いテレビで利用していた追加の色を表示します。
# Context: Artifact colors choice. Room: ~24 characters.
option-a5200-artifact-off = オフ
# Context: Artifact colors choice. Room: ~24 characters.
option-a5200-artifact-normal = オン
# Context: Artifact colors choice, with the two colors exchanged. Room: ~24 characters.
option-a5200-artifact-reversed = オン（色を入れ替え）
# Context: Atari 5200 Video tab: the shape of the picture. Room: ~24 characters.
option-a5200-aspect = 画面の比率
    .help = 画面の形です。
# Context: Aspect choice: as on a television. Room: ~24 characters.
option-a5200-aspect-television = テレビ
# Context: Aspect choice. Room: ~24 characters.
option-a5200-aspect-square = 正方形ピクセル

## Game Boy Advance settings.

# Context: Game Boy Advance General tab, which BIOS to run. Room: ~24 characters.
option-gba-bios = BIOS
    .help = 自動では、設定 → BIOS に BIOS ダンプがあればそれを使い、なければ内蔵のオープン BIOS を使います。
# Context: Game Boy Advance BIOS choice. Room: ~24 characters.
option-gba-bios-auto = 自動
# Context: Game Boy Advance BIOS choice: the dump of the original BIOS. Room: ~24 characters.
option-gba-bios-stock = 純正 BIOS
# Context: Game Boy Advance BIOS choice: the built-in replacement. Room: ~24 characters.
option-gba-bios-open = オープン BIOS
# Context: Game Boy Advance General tab, how a game starts. Room: ~24 characters.
option-gba-boot = 起動方法
    .help = イントロはゲームの前に BIOS の起動画面を再生します。直接はカートリッジから始めます。
# Context: Game Boy Advance boot path choice: play the startup animation. Room: ~24 characters.
option-gba-boot-intro = イントロ
# Context: Game Boy Advance boot path choice: skip to the cartridge. Room: ~24 characters.
option-gba-boot-direct = 直接
# Context: Game Boy Advance General tab, the kind of save memory on the cartridge. Room: ~24 characters.
option-gba-save-type = セーブ方式
    .help = ゲームがセーブを保持しない場合にのみ変更してください。反映にはゲームの再起動が必要です。
# Context: Game Boy Advance save type choice: use the detected type. Room: ~28 characters.
option-gba-save-type-auto = 自動（検出）
# Context: Game Boy Advance save type choice: no save memory. Room: ~28 characters.
option-gba-save-type-none = セーブなし
# Context: Game Boy Advance save type choice. Room: ~28 characters.
option-gba-save-type-sram = SRAM 32 KiB
# Context: Game Boy Advance save type choice. Room: ~28 characters.
option-gba-save-type-flash64 = フラッシュ 64 KiB
# Context: Game Boy Advance save type choice. Room: ~28 characters.
option-gba-save-type-flash128 = フラッシュ 128 KiB
# Context: Game Boy Advance save type choice. Room: ~28 characters.
option-gba-save-type-eeprom512 = EEPROM 512 B
# Context: Game Boy Advance save type choice. Room: ~28 characters.
option-gba-save-type-eeprom8k = EEPROM 8 KiB
# Context: Game Boy Advance General tab, whether the cartridge has a real-time clock chip. Room: ~24 characters.
option-gba-clock = カートリッジの時計
    .help = 自動で認識されないリアルタイムクロック搭載ゲームでは有効にします。
# Context: Game Boy Advance cartridge clock choice. Room: ~24 characters.
option-gba-clock-auto = 自動
# Context: Game Boy Advance cartridge clock choice: the cartridge has a clock. Room: ~24 characters.
option-gba-clock-on = あり
# Context: Game Boy Advance cartridge clock choice: the cartridge has no clock. Room: ~24 characters.
option-gba-clock-off = なし
# Context: General tab of a system with a clock, the time its clock starts from. Room: ~24 characters.
option-clock-start = 時計の開始時刻
    .help = 本体の時刻は、経過時間の分だけ保存された時計を進めます。固定は毎回同じ日付から始まり、何も保存しません。
# Context: Clock start choice: the computer's time. Room: ~28 characters.
option-clock-start-host = 本体の時刻
# Context: Clock start choice: a fixed date; $date is that date, such as 2000-01-01. Room: ~28 characters.
option-clock-start-fixed = 固定（{ $date }）
# Context: Game Boy Advance General tab, emulator log ports for homebrew developers. Room: ~24 characters.
option-gba-log-ports = 自作ソフトのデバッグログ
    .help = 本体にはない mGBA と no$gba のログポートを追加します。メッセージはデバッガーのコンソールに表示されます。反映にはゲームの再起動が必要です。
# Context: Game Boy Advance homebrew debug log choice: not present. Room: ~24 characters.
option-gba-log-ports-off = オフ
# Context: Game Boy Advance homebrew debug log choice: present. Room: ~24 characters.
option-gba-log-ports-on = オン
# Context: Game Boy Advance Video tab, which handheld screen the picture imitates. Room: ~24 characters.
option-gba-screen = 画面モデル
    .help = 映像が再現する液晶パネルです。実測プロファイルがまだないため、現在はどのモデルも色を加工せず表示します。
# Context: Game Boy Advance screen model choice: the original handheld. Room: ~32 characters.
option-gba-screen-agb = Game Boy Advance (AGB)
# Context: Game Boy Advance screen model choice: GBA SP with front light. Room: ~32 characters.
option-gba-screen-ags001 = GBA SP (AGS-001)
# Context: Game Boy Advance screen model choice: GBA SP with backlight. Room: ~32 characters.
option-gba-screen-ags101 = GBA SP (AGS-101)
# Context: Game Boy Advance screen model choice: Game Boy Micro. Room: ~32 characters.
option-gba-screen-oxy = Game Boy Micro (OXY)
# Context: Game Boy Advance screen model choice: the GameCube adapter. Room: ~32 characters.
option-gba-screen-gbp = Game Boy Player
# Context: Game Boy Advance Video tab, LCD frame blending. Room: ~24 characters.
option-gba-blend = フレームブレンド
    .help = 応答の遅い LCD のように、各フレームを直前のフレームと混ぜます。意図的に点滅させるゲームに必要です。
# Context: Game Boy Advance frame blending choice. Room: ~24 characters.
option-gba-blend-off = オフ
# Context: Game Boy Advance frame blending choice. Room: ~24 characters.
option-gba-blend-quarter = 25%
# Context: Game Boy Advance frame blending choice. Room: ~24 characters.
option-gba-blend-half = 50%
# Context: Game Boy Advance frame blending choice. Room: ~24 characters.
option-gba-blend-three-quarters = 75%
# Context: Game Boy Advance Video tab, the shader row named for the handheld's LCD. Room: ~24 characters.
option-shader-for-gba = LCD 表示
    .help = メニューではなく画面上に適用するプリセットです。OpenGL が必要で、無い場合はそのまま描画します。画面モデルとフレームブレンドはこのページの別項目です。

## Atari Jaguar and Jaguar CD rows (issue #718).

# Context: Jaguar settings, the TV standard the console is built for. Room: ~24 characters.
option-jag-region = 映像方式
    .help = 本体が対応するテレビ方式です。
# Context: Jaguar settings, a choice of Video standard. Room: ~32 characters.
option-jag-region-ntsc = NTSC (60 Hz)
# Context: Jaguar settings, a choice of Video standard. Room: ~32 characters.
option-jag-region-pal = PAL (50 Hz)
# Context: Jaguar settings, which console boot ROM starts the game. Room: ~24 characters.
option-jag-boot-rom = ブートROM
    .help = 「自動」は設定 → BIOS で選んだファイルを使います。指定がなければ Series K、次に Model M です。TopEmu オープンブートROMはファイル不要で、純正の起動時チェックを行わず、カートリッジ専用です。カートリッジでは、ブートROMが見つからずHardcore モードがオフの場合と、ブートヘッダーのないファイルで Stubulator が見つからない場合に、「自動」でもこれを使います。動作しないゲームもあります。ステートとムービーは、作成時と同じブートROMでのみ読み込めます。
# Context: Jaguar settings, a choice of Boot ROM. Room: ~32 characters.
option-jag-boot-rom-auto = 自動
# Context: Jaguar settings, a choice of Boot ROM; a hardware name, left untranslated. Room: ~32 characters.
option-jag-boot-rom-k = Series K
# Context: Jaguar settings, a choice of Boot ROM; a hardware name, left untranslated. Room: ~32 characters.
option-jag-boot-rom-m = Model M
# Context: Jaguar settings, a choice of Boot ROM; a hardware name, left untranslated. Room: ~32 characters.
option-jag-boot-rom-stub93 = Stubulator '93
# Context: Jaguar settings, a choice of Boot ROM; a hardware name, left untranslated. Room: ~32 characters.
option-jag-boot-rom-stub94 = Stubulator '94
# Context: Jaguar settings, a choice of Boot ROM: the boot ROM made by the TopEmu project. Room: ~32 characters.
option-jag-boot-rom-topemu = TopEmu オープンブートROM
# Context: Jaguar settings, which Jaguar CD unit BIOS is used. Room: ~24 characters.
option-jag-cd-unit = CD BIOS
    .help = Stubulator のブートROMには開発用 BIOS が必要です。
# Context: Jaguar settings, a choice of CD BIOS. Room: ~32 characters.
option-jag-cd-unit-retail = 市販版
# Context: Jaguar settings, a choice of CD BIOS. Room: ~32 characters.
option-jag-cd-unit-developer = 開発用
# Context: Jaguar settings, the flash chip of the Memory Track save cartridge. Room: ~24 characters.
option-jag-memory-track-chip = Memory Track
    .help = 設定 → BIOS でカートリッジイメージを選ぶと装着されます。
# Context: Jaguar settings, a choice of Memory Track. Room: ~32 characters.
option-jag-memory-track-chip-atmel = Atmel フラッシュ
# Context: Jaguar settings, a choice of Memory Track. Room: ~32 characters.
option-jag-memory-track-chip-amd = AMD フラッシュ
# Context: Jaguar settings, a choice of Memory Track. Room: ~32 characters.
option-jag-memory-track-chip-off = 未装着
# Context: Jaguar settings, what is plugged into controller port 1. Room: ~24 characters.
option-jag-port-1 = コントローラーポート 1
    .help = このポートに接続するコントローラーです。
# Context: Jaguar settings, a choice of Controller port 1. Room: ~32 characters.
option-jag-port-1-none = 未接続
# Context: Jaguar settings, a choice of Controller port 1. Room: ~32 characters.
option-jag-port-1-pad = Jaguar コントローラー
# Context: Jaguar settings, a choice of Controller port 1. Room: ~32 characters.
option-jag-port-1-tap = Team Tap
# Context: Jaguar settings, a choice of Controller port 1. Room: ~32 characters.
option-jag-port-1-rotary = ロータリーコントローラー
# Context: Jaguar settings, a choice of Controller port 1. Room: ~32 characters.
option-jag-port-1-rotary-id = ロータリーコントローラー(識別可能)
# Context: Jaguar settings, what is plugged into controller port 2. Room: ~24 characters.
option-jag-port-2 = コントローラーポート 2
    .help = このポートに接続するコントローラーです。
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-none = 未接続
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-pad = Jaguar コントローラー
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-tap = Team Tap
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-rotary = ロータリーコントローラー
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-rotary-id = ロータリーコントローラー(識別可能)
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-mouse-st = Atari ST マウス
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-mouse-amiga = Amiga マウス
# Context: Jaguar settings, a choice of Controller port 2. Room: ~32 characters.
option-jag-port-2-mouse-amiga-st = ST アダプター経由の Amiga マウス
# Context: Heading of the Jaguar hardware options in the settings.
option-category-jag-machine = Jaguar 本体
# Context: Jaguar machine option with its help text: how fast the CD unit reads data.
option-jag-cd-speed = CD データ速度
    .help = 固定速度には検証済みの CD ファームウェアが必要で、データだけに適用されます。CD 音声は 44.1 kHz のままです。
# Context: Value of CD data speed: the game chooses the speed.
option-jag-cd-speed-native = ゲーム制御
# Context: Value of CD data speed: always single speed.
option-jag-cd-speed-1x = 固定 1×
# Context: Value of CD data speed: always double speed.
option-jag-cd-speed-2x = 固定 2×
# Context: Jaguar machine option with its help text: overclocks the whole console.
option-jag-clock-scale = 本体クロック
    .help = CPU、システムバス、映像、内蔵音声のクロックをまとめて変えます。
# Context: Value of Console clock: the original speed.
option-jag-clock-scale-1-1 = 標準 (1/1)
# Context: Value of Console clock: 25 percent faster, as a fraction.
option-jag-clock-scale-5-4 = 5/4
# Context: Jaguar machine option with its help text: a speed-up while the console waits. 68000 is a processor.
option-jag-idle-loop-skip = アイドルループスキップ
    .help = 本体ROM内の 68000 の自己分岐でバス読み込みを省きます。バスの競合が変わることがあります。
# Context: Jaguar option with its help text: shows the picture earlier to reduce input delay.
option-jag-run-ahead = 先行実行
    .help = 先読みしたフィールドを表示し、音声とセーブは確定済みのフィールドのままにします。
# Context: Value of Run-ahead: disabled.
option-jag-run-ahead-0 = オフ
# Context: Value of Run-ahead: one field, a 60th or 50th of a second.
option-jag-run-ahead-1 = 1 フィールド
# Context: Value of Run-ahead: two fields.
option-jag-run-ahead-2 = 2 フィールド

# Context: System settings, profile selector. Room: ~28 characters.
execution-profile = 実行プロファイル
# Context: Reference model. Room: ~12 characters.
execution-exact = 高精度
# Context: Qualified lighter profile. Room: ~12 characters.
execution-play = バランス
# Context: Lightest profile. Room: ~12 characters.
execution-fast = 最速
# Context: System settings, below the profile selector.
execution-help = 「高精度」は基準モデルを使用します。軽量なプロファイルでは CPU 負荷を軽減できます。変更は次回起動時に反映されます。
# Context: Slowdown banner, potential saving before listing the timing differences.
execution-fast-saving = 「最速」にすると CPU 負荷を軽減できます。
# Context: Slowdown banner, potential saving of Balanced. That profile has no timing differences to list.
execution-play-saving = 「バランス」にすると CPU 負荷を軽減できます。
# Context: Settings and slowdown banner, approximate timing on a 32X cartridge. Keep TAS/FRC.
execution-fast-note-s32x = 32X の「最速」では協調スケジューリングを使い、TAS/FRC の調停と自動塗りつぶしのタイミングを近似します。
# Context: Settings and slowdown banner, approximate timing on 32X CD. Keep TAS/FRC.
execution-fast-note-x32cd = 32X CD の「最速」では協調スケジューリングを使い、TAS/FRC の調停と自動塗りつぶしのタイミングを近似します。
# Context: Settings and slowdown banner, approximate 3DO device and CEL rendering timing.
execution-fast-note-tdo = 3DO の「最速」では各デバイスを 64 ティックずつ交互に実行し、CEL の待機スロット数を平均化します。映像の表示が 1 フィールド前後することがあります。
# Context: Settings and slowdown banner, approximate Jaguar and Jaguar CD bus and blitter timing.
execution-fast-note-jag = Jaguar と Jaguar CD の「最速」ではバスの競合を 64 クロック単位で近似します。ブリッターをインラインで実行するため、完了時刻が変わることがあります。
# Context: 32X cartridge or 32X CD launch refused because Strict video needs the reference model.
execution-strict-video-requires-exact = 32X と 32X CD で「厳密な映像」を使うには「高精度」が必要です。「最速」を使う場合は「厳密な映像」をオフにしてください。
# Context: Debugger refusal when the current profile cannot expose precise timing.
execution-debugger-requires-exact = デバッガーには「高精度」が必要です。ゲーム設定で「高精度」を選び、ゲームを開き直してください。
# Context: Integrity claim refused because the current session does not run the reference model.
execution-claim-requires-exact = 整合性の認証には、ゲームを「高精度」で実行する必要があります。
# Context: Disabled selector or stale request during a locked session.
execution-locked = プロファイルを変更する前に、ハードコアモード、ムービーの記録や再生、通信プレイを終了してください。
# Context: Warning before a cold restart. Only durable in-game saves survive.
execution-restart-help = 再起動後に残るのはゲーム内のセーブデータだけです。未保存の進行状況と巻き戻し履歴は失われます。
# Context: Button that flushes save media before a cold restart.
execution-restart = バッテリー保存データを書き込んで今すぐ再起動
# Context: Button that stores a game preference without restarting.
execution-next = 次回起動時に適用
# Context: System-wide checkbox. $system is the console name.
execution-mute = { $system } で軽量なプロファイルを提案しない
# Context: Explicit launch refusal. $profile is the requested profile.
execution-unavailable = このバージョンでは、このハードウェアで「{ $profile }」を使用できません。「高精度」を選ぶか、対応するバージョンを使用してください。
# Context: Config warning. $profile is the localized profile name or an unknown stored value and $key is the setting key.
execution-fallback = { $key } に保存された「{ $profile }」は使用できません。設定を保持したまま「高精度」で実行します。
# Context: Banner during play after sustained slowdown or audio underruns.
execution-slowdown = ゲームの処理が追いついていません。
# Context: Button proposing the next lighter profile. $profile is its localized name.
execution-switch = 「{ $profile }」に切り替える
# Context: Dismiss suggestions until the game closes.
execution-not-now = 今はしない
# Context: Disable suggestions for this system across games.
execution-do-not-ask = 今後は確認しない
# Context: Return from the restart choices to the suggestion.
execution-back = 戻る
# Context: The running session refused a live switch.
execution-switch-failed = プロファイルを切り替えられませんでした。設定で現在のセッションを確認してください。
