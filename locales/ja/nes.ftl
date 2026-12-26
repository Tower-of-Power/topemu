# SPDX-License-Identifier: MPL-2.0
### NES / Famicom.

# Context: NES / Famicom Hardware mods tab, switch that shows the sprites past the hardware limit of eight on a picture line. Room: ~36 characters.
option-nes-sprite-limit-removal = 1ラインに8個を超えるスプライトを表示
    .help = 本体が省くスプライトも描画し、ちらつきを減らします（整合性モードでは拒否）。
# Context: NES / Famicom sprite limit switch, the console's own behaviour. Room: ~16 characters.
option-nes-sprite-limit-removal-off = オフ
# Context: NES / Famicom sprite limit switch, extra sprites shown. Room: ~16 characters.
option-nes-sprite-limit-removal-on = オン

# Context: Launch failure for a raw NES image without a matching board record. Room: a paragraph.
error-nes-headerless = このNESカートリッジには、iNES、NES 2.0、UNIFのいずれかのヘッダーか、カートリッジデータの既知のSHA-256ハッシュが必要です。
