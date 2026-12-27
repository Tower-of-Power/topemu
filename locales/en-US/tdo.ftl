# SPDX-License-Identifier: MPL-2.0
### Text specific to the 3DO.

# Context: Disc dialog detail when the 3DO volume label is damaged or unsupported; a technical line follows. Room: a paragraph.
tdo-disc-label-unread = The 3DO volume label on this disc could not be read.
# Context: Disc dialog detail when the 3DO root directory is damaged or unsupported; a technical line follows. Room: a paragraph.
tdo-disc-directory-unread = The 3DO file list on this disc could not be read.
# Context: Disc dialog detail when two copies of the 3DO volume label differ; a technical line follows. Room: a paragraph.
tdo-disc-labels-disagree = The copies of the 3DO volume label on this disc do not match.

# Context: 3DO Video tab (advanced), how interlaced pictures are shown. Room: ~24 characters.
option-tdo-interlace = Interlace presentation
    .help = Weave joins two fields into one sharper picture and shows combs on motion. Bob and Single field show each field alone.
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-tdo-interlace-bob = Bob
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-tdo-interlace-weave = Weave
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-tdo-interlace-single = Single field

# Context: 3DO General tab (advanced), the execution profile. Room: ~24 characters.
option-tdo-execution = Execution profile
    .help = Fastest uses less processing time, but a picture can appear one field early or late. Accurate follows the hardware timing step by step. It is slower and is required for debugging and integrity claims. Each profile has its own save slots. Applies when the game is opened.
# Context: Execution profile choice, also shown in the board's status detail.
option-tdo-execution-exact = Accurate
# Context: The native play schedule uses approximate timing. Use the Fastest label. Room: ~32 characters.
option-tdo-execution-play = Fastest

# Context: The 3DO debugger needs the reference timing model.
tdo-debugger-requires-exact = The 3DO debugger requires Accurate. Choose Accurate in Game settings and reopen the game.
# Context: An integrity claim is unavailable with batched 3DO device timing.
tdo-claim-requires-exact = 3DO integrity claims require Accurate because the current profile processes device events in batches.

# Context: 3DO Video tab, higher-internal-resolution CEL edge rendering. Room: ~24 characters.
option-tdo-cel-resolution = CEL internal resolution
    .help = Renders MADAM CEL edges at a higher internal resolution. Presentation-only; off by default and locked while an integrity claim is active.
# Context: CEL internal resolution choice: disabled (native picture). Room: ~16 characters.
option-tdo-cel-resolution-off = Off
# Context: CEL internal resolution choice: 2x samples per native dot. Room: ~16 characters.
option-tdo-cel-resolution-2x = 2×
# Context: CEL internal resolution choice: 4x samples per native dot. Room: ~16 characters.
option-tdo-cel-resolution-4x = 4×
