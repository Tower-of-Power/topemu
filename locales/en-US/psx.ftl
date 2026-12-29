# SPDX-License-Identifier: MPL-2.0
### Text specific to the Sony PlayStation.

# Context: BIOS page and launch-failure text: name of the PlayStation system ROM for consoles sold in Japan. Room: ~40 characters.
settings-bios-slot-psx-bios-japan = PlayStation BIOS · Japan
# Context: BIOS page and launch-failure text: name of the PlayStation system ROM for consoles sold in North America. Room: ~40 characters.
settings-bios-slot-psx-bios-usa = PlayStation BIOS · North America
# Context: BIOS page and launch-failure text: name of the PlayStation system ROM for consoles sold in Europe. Room: ~40 characters.
settings-bios-slot-psx-bios-europe = PlayStation BIOS · Europe
# Context: Launch-failure reason: the system ROM of the console's region was not found; $slot is its name, $size is a plain number and $sha1 lists the SHA-1 digests of all accepted versions, 40 characters each. Room: a paragraph.
error-psx-firmware-missing = This disc needs the console's own BIOS, which was not found: { $slot }, { $size } bytes, with one of these SHA-1 digests: { $sha1 }. Add it in Settings → BIOS.
# Context: Launch-failure reason: the file chosen for the PlayStation system ROM cannot be used; $slot, $size and $sha1 as in error-psx-firmware-missing, $detail is a technical sentence. Room: a paragraph.
error-psx-firmware-unusable = The file chosen for { $slot } cannot be used. It must have { $size } bytes and one of these SHA-1 digests: { $sha1 }. Choose the right one in Settings → BIOS. { $detail }
# Context: Launch-failure reason: the console was asked to start without a disc. Room: a paragraph.
error-psx-no-disc = The PlayStation starts with a disc. Open a disc image.
# Context: Launch-failure reason: a numbered set or a playlist of PlayStation discs has a disc of another console. Room: a paragraph.
error-psx-disc-foreign = A disc in this set belongs to another system.
# Context: PlayStation setting: the sales region of the console. Room: ~28 characters.
option-psx-region = Console region
    .help = The region of the console. A console plays only the discs of its own region. Each region needs its own BIOS. It changes the next time the game starts.
# Context: PlayStation console region choice: the region that the disc names. Room: ~28 characters.
option-psx-region-auto = Automatic
# Context: PlayStation console region choice. Room: ~28 characters.
option-psx-region-japan = Japan
# Context: PlayStation console region choice: the United States and Canada. Room: ~28 characters.
option-psx-region-usa = North America
# Context: PlayStation console region choice: Europe, with a 50 Hz picture. Room: ~28 characters.
option-psx-region-europe = Europe
# Context: PlayStation: name of a memory card slot on the console. Room: ~28 characters.
memory-card-slot-psx-1 = Memory card slot 1
# Context: PlayStation: name of a memory card slot on the console. Room: ~28 characters.
memory-card-slot-psx-2 = Memory card slot 2
# Context: PlayStation Video tab (advanced), how interlaced pictures are shown. Room: ~24 characters.
option-psx-interlace = Interlace presentation
    .help = Weave joins two fields into one sharper picture and shows combs on motion. Bob and Single field show each field alone.
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-psx-interlace-bob = Bob
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-psx-interlace-weave = Weave
# Context: Interlace presentation choice; Bob and Weave are technical names. Room: ~32 characters.
option-psx-interlace-single = Single field

# Context: Console firmware machine in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-machine-psx = PlayStation
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-psx-retail = retail model
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-psx-north-america = North America
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-psx-europe = Europe
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-psx-psx-bios-japan = the system BIOS
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-psx-psx-bios-usa = the system BIOS
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-psx-psx-bios-europe = the system BIOS
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-1-0 = version 1.0
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-1-1 = version 1.1
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-2-0 = version 2.0
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-2-1 = version 2.1
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-2-2 = version 2.2
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-3-0 = version 3.0
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-4-0 = version 4.0
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-4-1 = version 4.1
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-4-3 = version 4.3
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-4-4 = version 4.4
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-psx-version-4-5 = version 4.5
