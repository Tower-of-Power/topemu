# SPDX-License-Identifier: MPL-2.0
### Text specific to the Sega Dreamcast.

# Context: BIOS page and launch-failure text: name of the Sega Dreamcast 2 MiB boot ROM. Room: ~40 characters.
settings-bios-slot-dc-boot = Dreamcast boot ROM
# Context: Launch-failure reason: the Sega Dreamcast boot ROM was not found; $slot is its name, $size is a plain number and $sha1 lists the SHA-1 digests of all accepted versions, 40 characters each. Room: a paragraph.
error-dc-firmware-missing = This disc needs the console's own boot ROM, which was not found: { $slot }, { $size } bytes, with one of these SHA-1 digests: { $sha1 }. Add it in Settings → BIOS.
# Context: Launch-failure reason: the file chosen for the Dreamcast boot ROM cannot be used; $slot, $size and $sha1 as in error-dc-firmware-missing, $detail is a technical sentence. Room: a paragraph.
error-dc-firmware-unusable = The file chosen for { $slot } cannot be used. It must have { $size } bytes and one of these SHA-1 digests: { $sha1 }. Choose the right one in Settings → BIOS. { $detail }
# Context: Launch-failure reason: the console was asked to start without a disc. Room: a paragraph.
error-dc-no-disc = The Dreamcast starts with a disc. Open a disc image.
# Context: Launch-failure reason: a numbered set or a playlist of Dreamcast discs has a disc of another console. Room: a paragraph.
error-dc-disc-foreign = A disc in this set belongs to another system.
# Context: Dreamcast setting: the console region. Automatic follows the disc and defaults to North America. Room: ~28 characters.
option-dc-region = Console region
    .help = Automatic uses the disc’s region when available and falls back to North America. Changes apply the next time the game starts.
# Context: Dreamcast console region choice: follows the disc's IP.BIN area symbols. Room: ~28 characters.
option-dc-region-auto = Automatic
# Context: Dreamcast console region choice. Room: ~28 characters.
option-dc-region-japan = Japan
# Context: Dreamcast console region choice: the United States and Canada. Room: ~28 characters.
option-dc-region-usa = North America
# Context: Dreamcast console region choice: Europe, with a 50 Hz picture. Room: ~28 characters.
option-dc-region-europe = Europe
# Context: Dreamcast TV standard in the console profile. Room: ~28 characters.
option-dc-broadcast = TV standard
    .help = Automatic follows the console region. Each standard has separate console settings. VGA uses 60 Hz. Restart the game to apply changes.
# Context: Use the retail TV standard of the selected region. Room: ~28 characters.
option-dc-broadcast-auto = Automatic
# Context: PAL television standard. Room: ~28 characters.
option-dc-broadcast-pal = 50 Hz (PAL)
# Context: NTSC television standard. Room: ~28 characters.
option-dc-broadcast-ntsc = 60 Hz (NTSC)
# Context: Dreamcast setting: the video cable wired to the console. Room: ~28 characters.
option-dc-cable = Video cable
    .help = The video cable wired to the console. VGA selects 480p progressive scan; some titles require composite or RGB. It changes the next time the game starts.
# Context: Dreamcast video cable choice: standard composite video. Room: ~28 characters.
option-dc-cable-composite = Composite
# Context: Dreamcast video cable choice: RGB SCART video. Room: ~28 characters.
option-dc-cable-rgb = RGB
# Context: Dreamcast video cable choice: VGA 480p video. Room: ~28 characters.
option-dc-cable-vga = VGA
# Context: Dreamcast Video tab: selects the PowerVR2 3D renderer backend. Room: ~28 characters.
option-dc-renderer = 3D renderer
    .help = Selects the PowerVR2 3D renderer. GPU applies in Balanced and draws the same picture as Software at 1×. Accurate always uses Software.
# Context: Dreamcast renderer choice: exact software reference renderer (top-pvr2). Room: ~28 characters.
option-dc-renderer-software = Software
# Context: Dreamcast renderer choice: host GPU renderer in Balanced profile. Room: ~28 characters.
option-dc-renderer-gpu = GPU
# Context: Dreamcast Video tab: Play-only internal rendering resolution multiplier (1× to 8×). Room: ~28 characters.
option-dc-internal-resolution = Internal resolution
    .help = Draws 3D with more pixels than the console. Applies only to the GPU renderer in Balanced. Higher values need a faster GPU. Suspended while integrity mode is on.
# Context: Dreamcast internal resolution choice: native 1× resolution. Room: ~28 characters.
option-dc-internal-resolution-1x = 1× (Native)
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
dc-render-fallback-exact = Accurate enforces 1× native software rendering.
# Context: Dreamcast board status fallback note when GPU rendering or internal resolution >1× is requested outside Balanced profile. Room: ~72 characters.
dc-render-fallback-play-only = GPU rendering and scales above 1× require Balanced; using 1× software.
# Context: Dreamcast board status fallback note when >1× scale is configured with the software reference renderer. Room: ~72 characters.
dc-render-fallback-software-native = The software renderer runs at 1× native resolution.
# Context: Dreamcast board status fallback note when no host GPU 3D backend is available. Room: ~72 characters.
dc-render-fallback-gpu-unavailable = GPU renderer unavailable; falling back to software.
# Context: Dreamcast board status fallback note when the host GPU lacks required PowerVR2 features. Room: ~72 characters.
dc-render-fallback-gpu-features = GPU lacks required PowerVR2 features; falling back to software.
# Context: Dreamcast board status fallback note when the requested internal resolution exceeds GPU limits. Room: ~72 characters.
dc-render-fallback-gpu-limits = Requested scale exceeds GPU limits; falling back to software.
# Context: Dreamcast board status note when the GPU renderer draws at a lower internal resolution than requested. Room: ~72 characters.
dc-render-fallback-gpu-scale = The GPU renderer does not support this resolution; using a lower one.
# Context: Dreamcast board status line. $device is the name of the graphics device that draws, such as Apple M4. Room: ~72 characters.
dc-renderer-device = GPU: { $device }
# Context: Notice and Dreamcast board status line when the GPU renderer cannot start or stops during a game. $reason is a technical text in English. Room: ~120 characters.
dc-renderer-stopped = The GPU renderer stopped ({ $reason }). Drawing in software.
# Context: Saves tab. Console settings shared across games in the same region and video standard. Room: ~30 characters.
console-memory-dc-flash = Console flash memory
# Context: Dreamcast settings category for four controller ports and eight VMU sockets. Room: ~32 characters.
option-category-dc-ports = Controllers and memory units
# Context: Connect the standard Dreamcast controller to port A at launch. Room: ~28 characters.
option-dc-port-a = Controller A
    .help = Connect a controller on the next start. Its memory units are available only while it is connected.
# Context: Enable the shared VMU in controller socket A1 at launch. Room: ~30 characters.
option-dc-vmu-a1 = Memory unit in A1
    .help = Share a memory unit across games in this socket. Match the socket settings used when saving a state before loading it. Restart the game to apply changes.
# Context: Enable the shared VMU in controller socket A2 at launch. Room: ~30 characters.
option-dc-vmu-a2 = Memory unit in A2
    .help = { option-dc-vmu-a1.help }
# Context: Connect the standard Dreamcast controller to port B at launch. Room: ~28 characters.
option-dc-port-b = Controller B
    .help = { option-dc-port-a.help }
# Context: Enable the shared VMU in controller socket B1 at launch. Room: ~30 characters.
option-dc-vmu-b1 = Memory unit in B1
    .help = { option-dc-vmu-a1.help }
# Context: Enable the shared VMU in controller socket B2 at launch. Room: ~30 characters.
option-dc-vmu-b2 = Memory unit in B2
    .help = { option-dc-vmu-a1.help }
# Context: Connect the standard Dreamcast controller to port C at launch. Room: ~28 characters.
option-dc-port-c = Controller C
    .help = { option-dc-port-a.help }
# Context: Enable the shared VMU in controller socket C1 at launch. Room: ~30 characters.
option-dc-vmu-c1 = Memory unit in C1
    .help = { option-dc-vmu-a1.help }
# Context: Enable the shared VMU in controller socket C2 at launch. Room: ~30 characters.
option-dc-vmu-c2 = Memory unit in C2
    .help = { option-dc-vmu-a1.help }
# Context: Connect the standard Dreamcast controller to port D at launch. Room: ~28 characters.
option-dc-port-d = Controller D
    .help = { option-dc-port-a.help }
# Context: Enable the shared VMU in controller socket D1 at launch. Room: ~30 characters.
option-dc-vmu-d1 = Memory unit in D1
    .help = { option-dc-vmu-a1.help }
# Context: Enable the shared VMU in controller socket D2 at launch. Room: ~30 characters.
option-dc-vmu-d2 = Memory unit in D2
    .help = { option-dc-vmu-a1.help }
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-1 = Memory unit socket A1
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-2 = Memory unit socket A2
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-3 = Memory unit socket B1
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-4 = Memory unit socket B2
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-5 = Memory unit socket C1
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-6 = Memory unit socket C2
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-7 = Memory unit socket D1
# Context: Dreamcast: name of a controller expansion socket in the Memory Cards window. Room: ~32 characters.
memory-card-slot-dc-8 = Memory unit socket D2
