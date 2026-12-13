TopEmu @VERSION@
Source commit @COMMIT@

TopEmu is an accuracy-focused emulator for Sega systems including the
Master System, Game Gear, Mega Drive / Genesis, Mega CD / Sega CD, 32X and
32X CD, as well as Neo Geo CD. This pre-release test build was cross-compiled
on Linux and has yet to be tested on Windows. Savestates may be incompatible
with other test builds.

Getting started

On 64-bit Windows 10 or 11 (x86-64), unzip the archive anywhere and run
TopEmu.exe. By default, the app stores data in the TopEmu
folder inside your Windows Documents folder. It contains Saves, States and
BIOS folders. If only a legacy "Tower of Power" folder exists, the app
continues to use it. The Logs folder is created when diagnostic logs are saved.
Use Settings → Folders to see the locations the app is using.

For command-line help, run the following in Command Prompt. The /wait option
keeps Command Prompt waiting for the GUI-subsystem executable to exit.

    start "" /b /wait "TopEmu.exe" --help

Firmware

Supply your own BIOS files and select them in Settings → BIOS. The archive
includes no external BIOS files. These are the slots shown in Settings.

- Master System (optional) — Master System I export NTSC, Master System II
  export NTSC, Japanese Master System NTSC
- Game Gear (optional) — Game Gear export NTSC
- Mega Drive / Genesis — Mega Drive TMSS boot ROM (a built-in open ROM is
  available), SVP internal ROM (optional, for Virtua Racing)
- Mega CD / Sega CD — Mega CD BIOS · USA, Mega CD BIOS · Europe,
  Mega CD BIOS · Japan. Choose the region of your game.
- 32X — 32X 68000 BIOS, 32X Master SH-2, 32X Slave SH-2. For 32X CD, also
  supply the matching Mega CD BIOS.
- Neo Geo CD — Neo Geo CD · Front loader BIOS, Neo Geo CD · Top loader BIOS,
  Neo Geo CD · CDZ BIOS, Neo Geo CD · Universe BIOS. Choose the BIOS for the
  profile you use and supply Neo Geo CD · Zoom ROM (000-lo.lo).

Reporting a problem

In Settings → General, turn on "Save diagnostic logs" and reproduce the
problem. Send the log file from the Logs folder and a screenshot to the
person who gave you this build. The in-app "Report a problem" link opens
the public Tower-of-Power/games compatibility tracker.
