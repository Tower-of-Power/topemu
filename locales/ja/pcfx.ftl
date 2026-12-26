# SPDX-License-Identifier: MPL-2.0
### Japanese (ja) translation of locales/en-US/pcfx.ftl.
### Review status: Preview (machine-assisted, not yet reviewed by a fluent
### speaker). Ids, attributes, $variables and selector keys match en-US; the
### comments are the source catalogue's and stay in English (ADR-0023).

# Context: Game menu item and Home button that boot a PC-FX console without a disc inserted. Room: ~24 characters.
pcfx-start-console = PC-FX（ディスクなし）
# Context: BIOS settings row and launch-failure text: the PC-FX console BIOS. Room: ~28 characters.
settings-bios-slot-pcfx-bios = PC-FX BIOS
# Context: BIOS settings status when no PC-FX BIOS file is chosen or found. Room: ~20 characters.
pcfx-bios-needed = ファイルが必要です
# Context: BIOS settings note under the PC-FX BIOS row; says which files are accepted.
pcfx-bios-accepted = PC-FX BIOS 1.00（1 MiB）。
# Context: BIOS settings note and launch refusal for the 1.01 PC-FX BIOS, which cannot boot yet.
pcfx-bios-unqualified = PC-FX BIOS 1.01 にはまだ対応していません。BIOS 1.00 を選んでください。
# Context: BIOS settings note and launch refusal when there is no PC-FX BIOS.
pcfx-bios-missing = 設定 → BIOS で PC-FX の BIOS を選んでください。
# Context: The chosen PC-FX BIOS file has the wrong size; $bytes is its size.
pcfx-bios-size = このファイルは { $bytes } バイトです。PC-FX の BIOS は 1 MiB です。
# Context: The chosen PC-FX BIOS file is not one of the recognised dumps.
pcfx-bios-unknown = このファイルは既知の PC-FX BIOS ではありません。
# Context: The chosen console BIOS file is the ROM of the PC-FXGA expansion card for PCs, which has its own row.
pcfx-bios-fxga = これは PC-FXGA ボードの ROM です。PC-FXGA BIOS の行で選んでください。
# Context: The chosen file is the ROM of the FX-SCSI adapter; FX-SCSI is its product name.
pcfx-bios-scsi = これは FX-SCSI の ROM で、本体の BIOS ではありません。
# Context: The chosen PC-FX BIOS file cannot be read; $error is the system's message.
pcfx-bios-unreadable = BIOS ファイルを読み込めませんでした: { $error }
# Context: Launch refusal for a disc set that mixes PC-FX discs with another console's.
pcfx-disc-foreign = このセットに別の機種用のディスクが含まれています。
# Context: BIOS settings row: the PC-FXGA card ROM. Room: ~28 characters.
settings-bios-slot-pcfx-fxga = PC-FXGA BIOS
# Context: BIOS settings status when no PC-FXGA card ROM is chosen; the file is optional. Room: ~20 characters.
pcfx-fxga-optional = 未指定
# Context: BIOS settings note under the PC-FXGA BIOS row; says which files are accepted and when they are needed.
pcfx-fxga-accepted = PC-FXGA ボードの ROM（1 MiB）。PC-FXGA 用のディスクとプログラムに必要です。
# Context: BIOS settings note and launch refusal when there is no PC-FXGA card ROM.
pcfx-fxga-missing = 設定 → BIOS で PC-FXGA の BIOS を選んでください。
# Context: The chosen PC-FXGA card ROM file has the wrong size; $bytes is its size.
pcfx-fxga-size = このファイルは { $bytes } バイトです。PC-FXGA の BIOS は 1 MiB です。
# Context: The chosen file is not the recognised PC-FXGA card ROM.
pcfx-fxga-unknown = このファイルは既知の PC-FXGA BIOS ではありません。
# Context: The chosen PC-FXGA card ROM file is a console BIOS.
pcfx-fxga-console = これは本体の BIOS で、PC-FXGA ボードの ROM ではありません。
# Context: The file chosen as PC-FXGA card ROM belongs to the FX-SCSI adapter; FX-SCSI is its product name.
pcfx-fxga-scsi = これは FX-SCSI の ROM で、PC-FXGA ボードの ROM ではありません。
# Context: Launch refusal for a PC-FXGA program (.ex or .huexe) that cannot be loaded; $error is the technical reason.
pcfx-exe-invalid = PC-FXGA のプログラムを読み込めませんでした: { $error }
# Context: Refusal to export PC-FX backup memory onto the file the console is saving to.
pcfx-export-live = 別のファイルを選んでください。このファイルには本体がバックアップメモリを保存しています。
# Context: BIOS settings, the file picker refused a PC-FX or PC-FXGA image. $file is its name and $reason is the diagnosis.
pcfx-bios-rejected = { $file } を使用できませんでした。{ $reason }
# Context: Soundtrack tab of a standalone PC-FXGA program, launched without a CD.
pcfx-program-no-disc = この PC-FXGA プログラムには CD 音声がありません。
# Context: Game menu item to export the 32 KiB of internal PC-FX backup RAM. Room: ~30 characters.
pcfx-export-internal = 内蔵バックアップメモリを書き出す…
# Context: Game menu item, PC-FX only: writes the external backup card to a file; FX-BMP is its product name. Room: ~24 characters.
shell-menu-export-pcfx-card = FX-BMP を書き出す…
# Context: Confirmation after exporting the internal PC-FX backup RAM.
pcfx-exported-internal = 内蔵バックアップメモリを書き出しました
# Context: Confirmation after exporting the external FX-BMP card.
pcfx-exported-card = FX-BMP を書き出しました

## PC-FX settings and Controls tab.

# Context: PC-FX setting: the optional external backup memory card; FX-BMP is its product name. Room: ~32 characters.
option-pcfx-fxbmp = FX-BMP メモリーカード
    .help = 128 KiB のバックアップメモリーカードを装着します。

# Context: PC-FX Controls tab, what is plugged into the first controller port. Room: ~24 characters.
option-pcfx-port1 = コントローラーポート 1
    .help = このポートに何を接続するかを選びます。
# Context: PC-FX port 1 choice. Room: ~28 characters.
option-pcfx-port1-none = 未接続
# Context: PC-FX port 1 choice. Room: ~28 characters.
option-pcfx-port1-pad = PC-FX パッド
# Context: PC-FX port 1 choice. Room: ~28 characters.
option-pcfx-port1-mouse = PC-FX マウス

# Context: PC-FX Controls tab, what is plugged into the second controller port. Room: ~24 characters.
option-pcfx-port2 = コントローラーポート 2
    .help = このポートに何を接続するかを選びます。
# Context: PC-FX port 2 choice. Room: ~28 characters.
option-pcfx-port2-none = 未接続
# Context: PC-FX port 2 choice. Room: ~28 characters.
option-pcfx-port2-pad = PC-FX パッド
# Context: PC-FX port 2 choice. Room: ~28 characters.
option-pcfx-port2-mouse = PC-FX マウス
# Context: PC-FX setting, no FX-BMP card in the console.
option-pcfx-fxbmp-off = 未装着
# Context: PC-FX setting, the FX-BMP card is plugged in.
option-pcfx-fxbmp-on = 装着
