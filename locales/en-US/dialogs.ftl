# SPDX-License-Identifier: MPL-2.0
### Dialogs and notices: modal messages and their buttons.

# Context: Title of the About dialog. Room: one line.
dialog-about-title = About { -product-name }
# Context: Default button that dismisses a message dialog. Room: ~10 characters.
dialog-ok = OK
# Context: Button that dismisses a dialog without acting. Room: ~10 characters.
dialog-cancel = Cancel

## Launch-failure dialog for a file that is gone. Added in UX-A5.

# Context: Launch-failure dialog, primary button when the game's file is missing: opens a file picker to find where it is now. Room: ~20 characters.
dialog-locate-file = Locate file…
# Context: Launch-failure dialog, secondary button when the game's file is missing: drops the entry from the library or Recently played. Room: ~24 characters.
dialog-remove-from-library = Remove from library
# Context: Default button that closes a notice or error dialog. Room: ~10 characters.
dialog-done = Done
# Context: Error dialogs, quiet line under the reason; $detail is the error as the program reports it, never translated. Room: a paragraph.
dialog-technical-detail = Technical detail: { $detail }
