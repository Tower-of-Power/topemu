TopEmu @VERSION@ (@PLATFORM@)
Source commit @COMMIT@

TopEmu is an accuracy-focused emulator for Sega systems including the
Master System, Game Gear, SG-1000, Mega Drive / Genesis, Mega CD / Sega CD,
32X and 32X CD, as well as Neo Geo CD. This is a development build. Savestates
may be incompatible with other builds.

Getting started

- Windows: unzip the archive anywhere and run "TopEmu.exe".
- macOS: unzip the archive and move "TopEmu.app" to Applications. The
  app is not notarized, so the first launch needs right-click > Open (or
  System Settings > Privacy & Security > Open Anyway).
- Linux: extract the archive and run ./topemu. X11 or Wayland and an ALSA,
  PulseAudio or PipeWire audio stack are loaded at run time.

The app keeps Saves, States and BIOS folders in a "TopEmu" folder in
your Documents folder. If only a legacy "Tower of Power" folder exists,
the app continues to use it. Use Settings > Folders to see the locations in use.

Firmware

Supply your own BIOS files and select them in Settings > BIOS. The archive
includes no external BIOS files. Mega Drive works without a BIOS through the
built-in open TMSS boot ROM. Mega CD, 32X, 32X CD and Neo Geo CD need the
BIOS files listed in Settings.

Reporting a problem

In Settings > General, turn on "Save diagnostic logs" and reproduce the
problem. Open an issue at https://github.com/Tower-of-Power/topemu/issues
with the log file from the Logs folder, your platform and this build's
version and commit. Game compatibility reports, cheats and ROM hacks go to
https://github.com/Tower-of-Power/games instead.
