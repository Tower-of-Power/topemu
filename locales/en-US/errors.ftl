# SPDX-License-Identifier: MPL-2.0
### Errors shown to the player. Keep the technical detail ($detail) as the
### system reported it; translate only the sentence around it.

# Context: Dialog line when a game file cannot be opened; $detail is the system's error text. Room: a paragraph.
error-open-game = Could not open the game. { $detail }
# Context: Dialog line when the settings file cannot be saved; $detail is the system's error text. Room: a paragraph.
error-save-settings = Could not save the settings. { $detail }
