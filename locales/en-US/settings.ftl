# SPDX-License-Identifier: MPL-2.0
### Settings window: page list, pages and the footer row.

## Footer row, under every page.

# Context: Settings footer and first-run screen, label beside the language picker. Room: ~12 characters.
settings-language-label = Language
    .tooltip = The language of menus and messages. Auto follows the system language.
# Context: Language picker entry that follows the system; $language is the name of the language it resolved to, in that language (for example "English"). Room: ~24 characters.
settings-language-auto = Auto ({ $language })
# Context: Language picker, badge after a language whose translation is a preview (machine-assisted or incomplete). Room: ~10 characters.
settings-language-preview = Preview
# Context: Settings footer, primary button that closes the window. Changes are already applied. Room: ~10 characters.
settings-done = Done

## Window title and scope chip. Migrated in UX-B1.

# Context: Settings window heading and accessible dialog name. Room: ~16 characters.
settings-title = Settings
# Context: Chip beside the Settings heading when the window edits emulator-wide settings. Room: ~10 characters.
settings-scope-global = Global

## Global Audio page: output rows (UX-A9). A row with one possible choice is shown as plain text.

# Context: Audio settings page, small heading above the driver, device and latency rows. Room: ~16 characters.
settings-audio-output-heading = Output
# Context: Audio settings page, caption of the audio driver choice (for example PulseAudio or WASAPI). Room: ~16 characters.
settings-audio-driver = Driver
# Context: Audio settings page, driver choice that lets SDL pick; $driver is the driver SDL runs now, such as "pipewire". Room: ~28 characters.
settings-audio-driver-automatic = Automatic ({ $driver })
# Context: Audio settings page, caption of the output device choice (speakers, headphones). Room: ~16 characters.
settings-audio-device = Output device
# Context: Audio settings page, device choice that follows the operating system's default output. Room: ~24 characters.
settings-audio-device-default = System default
# Context: Audio settings page, the chosen device when it is not connected; $device is the device's name as the system reports it. Room: ~40 characters.
settings-audio-device-missing = { $device } (not connected)
# Context: Audio settings page, caption of the output buffer length choice. Room: ~16 characters.
settings-audio-latency = Latency
# Context: Audio settings page, latency choice that keeps the driver's own buffer size. Room: ~16 characters.
settings-audio-latency-automatic = Automatic
# Context: Audio settings page, one latency choice; $ms is a number of milliseconds. Room: ~10 characters.
settings-audio-latency-ms = { $ms } ms
# Context: Audio settings page, help line under the rows; $frames is the open device's buffer in sample frames. Room: one short line.
settings-audio-buffer = The device buffer holds { $frames } sample frames.
# Context: Audio settings page, help line under the output rows. Room: one line.
settings-audio-output-help = Changes apply at once. A running game keeps playing. Lower latency reacts faster but may crackle.

## Global Video page (UX-A9).

# Context: Video settings page, caption above the read-only renderer description. Room: ~16 characters.
settings-video-renderer-label = Renderer
# Context: Video settings page, renderer description while a shader preset draws the picture. Room: ~40 characters.
settings-video-renderer-gl = OpenGL (a shader preset is on)
# Context: Video settings page, renderer description without a shader preset; $renderer is SDL's renderer name, such as "metal" or "opengl". Room: ~56 characters.
settings-video-renderer-sdl = SDL ({ $renderer }); OpenGL while a shader preset is on
# Context: Video settings page, renderer description after a shader preset was turned off because OpenGL failed; $renderer is SDL's renderer name; $preset is the preset's name. Room: ~64 characters.
settings-video-renderer-fallback = SDL ({ $renderer }); OpenGL is unavailable, so { $preset } is off
# Context: Video settings page, help line under the renderer. Room: one line.
settings-video-renderer-help = TopEmu picks the renderer: OpenGL while a shader preset is on, SDL otherwise.
# Context: Video settings page, toggle that locks the picture to the display's refresh. Room: ~16 characters.
settings-video-vsync = VSync
# Context: Video settings page, help line under the VSync toggle. Room: one line.
settings-video-vsync-help = Locks the picture to the display's refresh to avoid tearing. Applies at once.
# Context: Video settings page, note under VSync while a shader preset or compare mode paces the picture with a timer instead. Room: one line.
settings-video-vsync-timer = A timer paces the picture while a shader preset or compare is on.
# Context: Video settings page, note under VSync when the display driver refused it. Room: one line.
settings-video-vsync-unsupported = This display driver did not accept VSync, so a timer paces the picture.

## Per-system tabs (General, Video, Audio). Added in UX-A5.

# Context: Settings, per-system tab: fold header over purist and developer options (console board, firmware, DAC profile, per-channel mutes). Closed in the Player view. Room: ~28 characters.
settings-show-advanced = Show advanced options
