// SPDX-License-Identifier: MPL-2.0
//! `BupChip` — cartridge music device of the Atari 7800 Souper boards (high level)
//!
//! # Used in
//!
//! The SOUPER, SUBPAR and SUBLET cartridge boards. The retail cartridges use
//! SUBLET \[6]. This is a model of what the device plays. The microcontroller's
//! instruction set and firmware, `GameDrive` ADPCM and COVOX are out of scope.
//!
//! **Provenance.** This text is the research part of the work under the
//! clean-room policy. Its author read the hardware
//! author's released HDL and engine source, `ProSystem`, js7800, the MiSTer core and
//! the Pocket port. No private or leaked material was used. That
//! author took no part in the code.
//!
//! "The author" is Osman Celimli (`TailChao`, `PenguiNet`), who designed the board,
//! the `BupChip` and its `CoreTone` engine. The code was written from this text alone.
//!
//! # Overview
//!
//! The `BupChip` is a Fujitsu FM-3 microcontroller on the cartridge. It has its own
//! flash, its own clock and one audio output to the cartridge's external audio
//! pin. It runs a modified release 1.2.2cz of the `CoreTone` engine, a 16-voice
//! sample player driven by scripts. SALLY can only send it one-byte commands. The
//! music data is not in the 6502's address space.
//!
//! ```text
//! SALLY --write $8007--> board register --request line--> BupChip --> EAudio pin
//!                                                           ^
//!                               samples, instruments, up to 32 songs (own flash)
//! ```
//!
//! # Register / port map
//!
//! This is §2.
//!
//! | Board variant | Port answers writes at | Notes |
//! |---|---|---|
//! | SOUPER, SUBPAR | `$8000–$FFFF` with A2–A0 = 7 | software should use `$8007` only |
//! | SUBLET (retail boards) | `$8000–$BFFF` with A7 = 0 and A2–A0 = 7 | A7 = 1 selects the flash registers |
//!
//! 1. **Write only.** A read at the port address returns cartridge ROM from the
//!    bank mapped there. There is no status register, no busy flag, no interrupt
//!    and no wait state. SALLY cannot tell whether a command was taken, whether a
//!    song is playing or whether it has ended. A read while a command runs
//!    returns the same byte as at any other time.
//! 2. **Two writes per command.** Each write stores the byte in the port and
//!    inverts a request line. The line is high after the board resets. The
//!    microcontroller takes the byte on the **falling** edge only. So the 1st,
//!    3rd, 5th write after reset delivers its byte and the 2nd, 4th, 6th only
//!    returns the line to high. Programs write the same byte twice.
//! 3. **Order of the pair.** With equal bytes it does not matter which write of
//!    the pair delivers. With different bytes the first one counts.
//! 4. **Odd counts.** One unpaired write leaves the line low. From then on the
//!    second write of each pair delivers. Its byte is the same, so commands still
//!    arrive. Nothing resynchronises the line except a board reset.
//!
//! # Behaviour and quirks
//!
//! ## §3 Commands
//!
//! Bit 5 is not used and is ignored. Bits 7–6 select the group.
//!
//! | Byte (`x` ignored) | Command | Effect at the next engine tick (§6) |
//! |---|---|---|
//! | `%00x00000` | Reset | Stop all voices, cancel pause, music volume to full |
//! | `%00x00010` | Resume | Continue from the paused position |
//! | `%00x00011` | Pause | Freeze scripts and voices. Output is silence |
//! | `%01xxxxxx` | Stop | Stop the song and its voices at once, with no release |
//! | `%10xSSSSS` | Play song S, 0–31 | Stop the current song, start song S from its beginning |
//! | `%11xVVVVV` | Music volume V, 0–31 | Set the music volume, see below |
//!
//! 1. Other bytes in group `%00` have no documented meaning. Ignore them.
//! 2. Playing a song number that has no song, or an empty song, gives silence.
//!    The song that was playing stops.
//! 3. Volume V gives an amplitude A from 0 to 127: `A = 4V`, plus 3 when V is
//!    odd. V = 31 gives 127. The volume belongs to the player, not to the song:
//!    it survives Stop and Play. The start value is 127.
//! 4. Play does not cancel a pause. A song started while paused begins to sound
//!    after Resume.
//! 5. A song that reaches its end stays silent. It does not restart. Looping is
//!    part of the song script.
//!
//! Known gaps: the scope of Reset ([U-3729]) and the volume curve ([U-3728]).
//!
//! ## §4 Reset and power-on
//!
//! 1. At power-on the port byte is 0, the request line is high, nothing plays,
//!    the player is not paused and the volume is 127.
//! 2. The console's Reset switch is an input that the program reads
//!    (`a7800::io`). It does not reset the cartridge. Music keeps playing until
//!    the program sends a command.
//! 3. How long the microcontroller needs after power-on before it accepts a
//!    command is unknown ([U-3725]). Model it as ready at once.
//!
//! ## §5 Data that playback needs
//!
//! The 512 KiB cartridge image holds **no** music. A launch needs, in addition:
//!
//! - one sample pack;
//! - one instrument pack;
//! - 1 to 32 songs, in the order of their song numbers.
//!
//! On the cartridge, all of it shares 224 KiB.
//!
//! Three containers exist. All carry the same native chunks.
//!
//! | Container | Layout |
//! |---|---|
//! | CDF text file with separate files | Line 1 platform (`ProSystem`), line 2 mapper (`SOUPER`, `SUBPAR` or `SUBLET`), line 3 title, line 4 cartridge image. Then an optional line `CORETONE`, the sample pack, the instrument pack and the songs, one path per line. `;` starts a comment anywhere in a line. Spaces belong to a token, tabs do not. Empty lines are skipped. Paths use `\` and are relative to the CDF file |
//! | Block appended to an `.a78` file | Starts at 128 + the ROM size in header bytes 49–52 (big-endian). Offset 0: the four letters `ARSC`. Offset 4: u32 offset of the sample pack. Offset 8: u32 offset of the instrument pack. Offset 12: 32 u32 song offsets, 0 = no song. Offsets are little-endian, from the start of the block, and 4-byte aligned |
//! | 1 MiB image | The 512 KiB ROM followed by the files joined together, with no directory. A loader needs sizes known in advance for one title. Not recommended |
//!
//! Without the data, or with data that fails its checks, the game itself runs
//! normally on a console and only the `BupChip` is silent. The media resolver
//! (`top_cart::a7800`) decides what TopEmu answers in that case.
//!
//! `Music::new` refuses damaged chunks: wrong letters, a directory that is cut
//! short, and entries that start outside their chunk (choice).
//!
//! [`media`] reads the first two containers. The appended block does not name
//! its board: the caller gives SUBLET for the catalogued cartridges and SOUPER
//! for others (choice). A chunk of the block ends where the next one starts
//! (choice).
//!
//! No source gives hashes for the companion data of the three catalogued
//! revisions. They must come from an owner's copy.
//!
//! ## §6 Time base
//!
//! | Quantity | Value |
//! |---|---|
//! | Output rate | 48,000 frames per second |
//! | Engine tick | 240 per second, one per 200 frames |
//! | Voices | 16 |
//! | Script stack | 16 entries for each song track and for each instrument script |
//!
//! 1. The device has its own clock. Pitch and tempo are the same on NTSC and PAL
//!    consoles, and do not depend on the video frame.
//! 2. Commands are requests. They act at the start of the next tick, so a command
//!    takes 0 to 4.17 ms to act, plus an unknown firmware delay ([U-3726]).
//! 3. Order of work in one tick:
//!    1. If a stop, reset or play request is pending, silence every voice and
//!       deactivate every track.
//!    2. If a play request is pending, load that song (§8).
//!    3. If a volume request is pending, set the volume of all 16 tracks.
//!    4. If a song is active and the player is not paused, run tracks 0 to 15 in
//!       order. If no track is active afterwards, the song has ended.
//!    5. If not paused, for voices 0 to 15 in order: run the instrument script,
//!       apply the slides, then render 200 frames.
//!    6. If paused, or if no voice sounds, output 200 frames of zero.
//! 4. Requests of one kind overwrite each other: the last one before the tick
//!    wins. (The original engine applies pause and resume at once to a flag that the
//!    tick reads, which gives the same output.) Because stop is handled before play, **play followed by stop inside
//!    one tick still starts the song.** Reset behaves like stop here. Pause and
//!    resume take the last value.
//!
//! ## §7 Sample pack and instrument pack
//!
//! All integers in all three formats are little-endian. "16.16" is a 32-bit
//! number with 16 fraction bits.
//!
//! **Sample pack**
//!
//! | Offset | Size | Contents |
//! |---|---|---|
//! | 0 | 4 | the letters `CSMP` |
//! | 4 | u32 | number of samples, at most 256 |
//! | 8 | 16 each | directory |
//!
//! | Offset in entry | Size | Contents |
//! |---|---|---|
//! | 0 | u32 | start of the data, from the start of the pack |
//! | 4 | u32 | length in samples, at most 32,768 |
//! | 8 | 16.16 unsigned | sampling rate `Sf` in Hz |
//! | 12 | 16.16 unsigned | frequency `Bf` in Hz of the recorded sound |
//!
//! The data is signed 8-bit mono.
//!
//! **Instrument pack**
//!
//! | Offset | Size | Contents |
//! |---|---|---|
//! | 0 | 4 | the letters `CINS` |
//! | 4 | u32 | number of instruments |
//! | 8 | 12 each | directory |
//!
//! | Offset in entry | Size | Contents |
//! |---|---|---|
//! | 0 | u32 | sample number |
//! | 4 | u32 | start of the script, from the start of the pack |
//! | 8 | u32 | release point, from the start of **this script** |
//!
//! A sample number outside the pack gives a voice that is silent. The original
//! engine checks nothing else, so these are choices: a note on whose instrument
//! number is outside the pack ends the note that sounds and starts nothing; a
//! release point outside the pack ends the instrument; a `Bf` of 0 gives a step
//! of 0.
//!
//! ## §8 Song
//!
//! | Offset | Size | Contents |
//! |---|---|---|
//! | 0 | 4 | the letters `CMUS` |
//! | 4 | u32 | number of tracks. Tracks after the 16th are ignored |
//! | 8 | 5 each | directory, not aligned |
//!
//! | Offset in entry | Size | Contents |
//! |---|---|---|
//! | 0 | s8 | priority. 0 = track inactive |
//! | 1 | u32 | start of the script, from the start of the song |
//!
//! Track *n* always plays on voice *n*. Loading a song sets each of its tracks to:
//! script position at the start, no delay, empty stack, instrument 0, pan
//! (127, 127), and pitch offset and pitch slide 0. A chunk without the four
//! letters does not play.
//!
//! Priorities matter only against sound effects, which no cartridge command can
//! start. Any positive priority behaves the same.
//!
//! ## §9 Script encoding
//!
//! Songs and instruments use the same scheme. A script runs until it has a delay
//! to wait for or has ended.
//!
//! - **Byte with bit 7 set: delay.** Bits 6–0 are 7 bits of a count, lowest group
//!   first. Up to four such bytes in a row form one count. A count of N means
//!   that the next command runs N ticks later. A count of 0 does not wait.
//! - **Byte with bit 7 clear: command**, followed by its operands.
//!
//! **Song commands**
//!
//! | Byte | Operands | Effect |
//! |---|---|---|
//! | 0 | u8 | Set priority. 0 ends the track and silences its voice |
//! | 1 | s8, s8 | Set pan: left, right |
//! | 2 | u8 | Select the instrument for later notes |
//! | 3 | u8 | Note on, MIDI note number 0–127. For 128–255 the byte is consumed and nothing else happens (choice) |
//! | 4 | — | Note off: the instrument script jumps to its release point |
//! | 5 | 16.16 signed, 16.16 signed | Set the pitch offset and the pitch slide per tick, both as phase step (§10) |
//! | 6 | s8 | Loop start with a count |
//! | 7 | — | Loop end |
//! | 8 | s32 | Call. The target is the byte after the operand plus the operand |
//! | 9 | — | Return to the byte after the matching call operand |
//! | 10 | — | Break: **every** track returns from its outermost call and drops its delay |
//! | 11 | — | No effect |
//! | 12 | u32 | Mood flag for a host program. No audible effect |
//! | 13–127 | — | End the track and silence its voice |
//!
//! **Instrument commands**
//!
//! | Byte | Operands | Effect |
//! |---|---|---|
//! | 0 | — | End: the voice becomes silent and free |
//! | 1 | — | Play the sample once, from the current position |
//! | 2 | s16, s16 | Loop the region from start (inclusive) to end (exclusive), from the current position |
//! | 3 | s8, s16 | Set the level, and the level slide per tick in 1/256 |
//! | 4 | 16.16 signed, 16.16 signed | Set the frequency offset and its slide per tick, both as phase step |
//! | 5 | s8 | Loop start with a count |
//! | 6 | — | Loop end |
//! | 7 | — | No effect |
//! | 8–12 | — | Undefined. End the voice (choice) |
//! | 13–127 | — | End the voice |
//!
//! Details:
//!
//! 1. **Loop count.** 0 and 1 play the body once. N ≥ 2 plays it N times.
//!    Negative counts repeat for ever.
//! 2. **Stack.** Loops and calls of one script share its 16 entries. A loop start
//!    or call on a full stack has no effect *and does not skip its operands*, so
//!    they are read as commands. Loop end on an empty stack has no effect. Return
//!    has no effect unless the newest entry is a call. The count −128 marks a
//!    call: a loop started with it can be left by Return.
//! 3. **Break** uses the outermost call of each track and removes that entry and
//!    everything above it. Tracks without an open call are not changed. A track
//!    later in the order continues at its new position in the same tick, an
//!    earlier one in the next tick.
//! 4. **Note on** sets the sample position, frequency offset, level and all
//!    instrument slides to 0, empties the instrument's stack and starts its
//!    script. The voice is silent until the script gives command 1 or 2. The
//!    track's pitch offset and slide continue.
//! 5. **Note off** empties the instrument's stack and clears its delay. It keeps
//!    the level, position, loop region and slides. It has no effect when the
//!    instrument has already ended.
//! 6. An instrument script that starts in a tick runs its first commands in that
//!    same tick, because voices follow tracks.
//! 7. A track with a negative priority cannot start a note on a free voice. The
//!    note byte is then read as the next command. The author's compiler is not
//!    known to produce such songs.
//! 8. **Protection against endless scripts** is an implementation duty: a script
//!    can loop for ever without a delay. End the script after a fixed number of
//!    commands in one tick: 65,536 here (choice). The limit is part of the model,
//!    not of wall-clock time.
//! 9. **Loop end inside a call.** When the newest entry is a call, loop end reads
//!    its count of −128 as "for ever" and jumps to the return position without
//!    closing the call. This follows from items 1 and 2, and no source states it
//!    ([U-3865]). A script that runs past the end of its chunk ends (choice).
//!
//! ## §10 Pitch
//!
//! The phase step of a voice is a signed 16.16 number of samples per output
//! frame. The parts are computed with integers:
//!
//! ```text
//! F(n)  = floor(440 × 2^((n − 69) / 12) × 65536)            note n, 16.16 Hz
//! R     = floor(Sf × 2^33 / (48000 × Bf))                   Sf, Bf as raw 16.16
//! base  = floor(F(n) × R / 2^32)                            low 32 bits, 16.16
//! step  = base + pitch offset + frequency offset            wraps at 32 bits
//! ```
//!
//! 1. R contains a factor of 2: a note plays at **twice** the frequency that the
//!    plain formula `note / Bf` gives, one octave higher. This is what the engine
//!    does, and songs are written for it. Do not correct it.
//! 2. Each tick, while the voice's instrument is active, the pitch slide is added
//!    to the pitch offset and the frequency slide to the frequency offset. This
//!    happens after the scripts and before rendering, so the first tick after a
//!    command already contains one slide step. The pitch slide stands still while
//!    the voice has no instrument.
//! 3. `Sf × 2^33` does not fit in 64 bits when `Sf` is above about 32.8 kHz. Use
//!    a 128-bit intermediate for R. R itself fits in 64 bits. Compute it once,
//!    when the pack is loaded.
//! 4. `F(n)` is a table of 128 constants. Produce it offline, with enough
//!    precision, and store it. Do not use floating point at run time.
//!
//! ## §11 Level
//!
//! All values are signed. `hi(x)` is the arithmetic shift of x right by 8, which
//! rounds toward minus infinity.
//!
//! ```text
//! side  = hi(A × pan × 2)            per track, left and right
//! level = hi(slide accumulator)      s16 with 8 fraction bits, wraps
//! scale = hi(level × side)           per voice, left and right
//! out   = sum over voices of sample × scale     wraps at 16 bits
//! ```
//!
//! 1. Command 3 sets the accumulator to level × 256. The slide is added each tick
//!    under the same rule as the frequency slides, before rendering.
//! 2. At full volume, centre pan and level 127, `side` is 126 and `scale` is 62.
//!    One voice then reaches −7,936 to 7,874, about a quarter of full scale.
//! 3. Negative pan or level inverts the waveform.
//! 4. Pan and volume changes act on a note that is already sounding.
//!
//! ## §12 Rendering one voice
//!
//! The position is an unsigned 16.16 number. For each of the 200 frames:
//!
//! 1. Read the sample at the integer part of the position. There is no
//!    interpolation and no filter. Add its product to the output.
//! 2. Add the step to the position, modulo 2^32.
//! 3. **Single shot:** if the integer part is now at or past the length, the
//!    voice stops for the rest of the tick and stays silent. Its script keeps
//!    running and can switch it on again with command 1 or 2. Those commands do
//!    not move the position. Only note on sets it to 0.
//! 4. **Loop, step ≥ 0:** while the integer part is at or past the loop end,
//!    subtract the loop length.
//! 5. **Loop, step < 0:** while the integer part is before the loop start, add
//!    the loop length.
//!
//! Edge cases:
//!
//! - Playing backward past position 0 wraps the integer part to 65,535. In a loop
//!   that starts at 0, rule 5 then never applies and the voice reads far outside
//!   the sample.
//! - A position can also be past the sample's end when a loop end is larger than
//!   the length, or when a stopped single shot is started again.
//! - Such reads return the pack bytes that follow the sample. Beyond the pack,
//!   return 0 (choice; on the cartridge it is other flash content).
//! - A loop whose end is not after its start, or with a negative bound, can hang
//!   the original engine. Silence the voice (choice).
//!
//! ## §13 Output and mix
//!
//! 1. The engine produces 16-bit stereo. The cartridge delivers **mono with 10
//!    bits**. The conversion rule is unknown ([U-3727]).
//! 2. The signal enters the console's external audio input, as a cartridge POKEY
//!    does (`a7800::sound`, "Audio mix point"). The retail board has a volume knob,
//!    and its author states that the mix differs among consoles, so there is no
//!    single correct ratio to the TIA.
//! 3. **Choice for TopEmu:** feed `left + right`, signed, as one more connector
//!    source into the existing sum. That sum is halved, so the output receives
//!    the average of both sides at unity gain, and the TIA stays at the level it
//!    has on every other cartridge. Keep 16-bit precision. Do not reduce to 10
//!    bits by default. Clamp only the final sum. There is no DC offset.
//! 4. **Choice for TopEmu:** let the device's 48 kHz frames coincide with the
//!    board's 48 kHz audio frames, starting at power-on. No resampling is needed,
//!    and the 200-frame tick is a fixed point on the board's timeline on both
//!    regions.
//! 5. A POKEY and the `BupChip` do not occur together on a known cartridge. If a
//!    header asks for both, add both.
//!
//! ## §14 State that a savestate needs
//!
//! Restoring must continue in the middle of a note. Restarting the song, as one
//! reference does, is not acceptable.
//!
//! - Port: last byte, request line level.
//! - Pending requests: stop, play with song number, volume with value.
//! - Player: paused, song active, song number.
//! - Frame index inside the current tick (0–199), and either the rendered rest of
//!   the 200 frames or the voice state to render frame by frame. Rendering frame
//!   by frame at each audio edge avoids storing a buffer.
//! - Per track: priority, position, delay, instrument, pan, volume, pitch offset
//!   and slide, stack with counts, stack depth.
//! - Per voice: instrument active, instrument number, script position, delay,
//!   stack, base step, offset and slide, level accumulator and slide, mode, loop
//!   start and end, sample number, position.
//! - Identity of the music data (hash), so that a state is refused when the
//!   companion data differs. The data itself does not go into the state.
//!
//! ## §15 Worked example
//!
//! A self-made fixture that exercises the whole path. The values were confirmed
//! by running the author's engine on it.
//!
//! - Sample pack: one sample, 64 values 0, 1, 2 … 63, `Sf` = 48,000, `Bf` = 256.
//! - Instrument 0: level 127 with slide 0, play once, delay 1, end.
//! - Song: one track, priority 1: note 69, delay 2, end (byte 13).
//!
//! `F(69)` is 440.0, `R` is 2^25 and the step is 3.4375 (`$00037000`). `scale` is
//! 62 on both sides. After Play, the first tick gives on each side:
//!
//! ```text
//! 0 186 372 620 806 1054 1240 1488 1674 1860 2108 2294 2542 2728 2976 3162
//! 3410 3596 3782, then 181 frames of 0
//! ```
//!
//! All later ticks are 0. Play followed by Stop before the tick gives the same
//! result.
//!
//! ## Evidence
//!
//! `official` here means published by the author of the device. "Engine check"
//! means the comparison described under [Model check](#model-check).
//!
//! | # | Claim | Citation | Confidence |
//! |---|-------|----------|------------|
//! | 1 | FM-3 microcontroller with a modified engine 1.2.2cz, 16 voices, stack 16 instead of 4, 48 kHz 10-bit mono, 224 KiB of data | \[5] posts of 2020-03-16 and 2020-09-04 | `official` |
//! | 2 | The port decodes `$8000–$FFFF` (SOUPER, SUBPAR) or `$8000–$BFFF` with A7 = 0 (SUBLET), A2–A0 = 7 | \[1] `souper.v:250-261`; \[2] `sublet.v:256-267`; \[3] lines 143-162; \[4] "SOUPER Cartridges" | `official` |
//! | 3 | The retail cartridges use SUBLET | \[6] | `official` |
//! | 4 | The port is write only and nothing returns to SALLY | \[3] lines 143-214; \[1] `souper.v:130-131,250-264` | `official` |
//! | 5 | Each write inverts the request line, which is high after reset; the byte resets to 0 | \[1] `souper.v:250-264`; \[2] `sublet.v:256-268` | `official` |
//! | 6 | The byte is taken on the falling edge, so a command needs two writes | \[4] "SOUPER Cartridges", audio expansion | `official` |
//! | 7 | Command codes; bit 5 unused | \[4] same section | `official` |
//! | 8 | Undefined codes in group `%00` have no effect | `ref: prosystem-libretro@8a88014:core/BupChip.c:157-189`; \[11] code at `$0200–$0218`, which acts on `$00`, `$02` and `$03` only | `consensus` |
//! | 9 | An undefined or empty song gives silence | \[4] same section; `ref: prosystem-libretro@8a88014:core/BupChip.c:122-132` | `official` |
//! | 10 | Volume 4V, plus 3 for odd V | `ref: prosystem-libretro@8a88014:core/BupChip.c:146-155`, which states that it matches the author's emulator | `single-source` |
//! | 11 | Reset stops, cancels the pause and restores full volume | `ref: prosystem-libretro@8a88014:core/BupChip.c:164-170` | `single-source` |
//! | 12 | Music continues through a console Reset | \[12] `README.md:558`, tests on the FPGA port, consistent with quirk 10 of `a7800::sound` | `single-source` |
//! | 13 | CDF layout, up to 32 songs, data optional | \[4] "Cartridge Descriptor Files" and "SOUPER Cartridges" | `official` |
//! | 14 | Appended block layout | \[12] `docs/BUPCHIP.md`, "The ARSC block" | `single-source` |
//! | 15 | 1 MiB joined image | `ref: js7800@2c1b914:src/js/prosystem/Cartridge.js:617-625` | `single-source` |
//! | 16 | 48 kHz output, 240 Hz tick, own clock, same pitch and tempo on PAL | \[7] pages 3-5; `ref: Atari7800_MiSTer@7bd1fde:rtl/bupchip_subsystem.sv:135-180`; \[12] `README.md:558` | `official` for the rates, `single-source` for PAL |
//! | 17 | Order of work in a tick, coalescing of requests, play-then-stop | `ref: prosystem-libretro@8a88014:bupboop/coretone/coretone.c:93-262,343-377`; engine check | `official` |
//! | 18 | Pack and song layouts | \[7] pages 9, 10, 12; engine check | `official` |
//! | 19 | Script encoding and commands | \[7] pages 11-13; `ref: prosystem-libretro@8a88014:bupboop/coretone/music.c:112-489` and `channel.c:258-513`; engine check | `official` |
//! | 20 | Pitch arithmetic with the factor of 2 | `ref: prosystem-libretro@8a88014:bupboop/coretone/sample.c:74-106,156-193` and `music.c:84-102`; engine check | `official` |
//! | 21 | Level arithmetic, wrapping sum | `ref: prosystem-libretro@8a88014:bupboop/coretone/music.c:405-424` and `channel.c:48-51,227-250`; engine check | `official` |
//! | 22 | Rendering rules and reads outside the sample | `ref: prosystem-libretro@8a88014:bupboop/coretone/channel.c:53-210`; engine check | `official` |
//! | 23 | The board has a volume knob; the mix differs among units and regions | \[6] topic 285896 | `official` |
//! | 24 | Conversion to 10-bit mono, level against the TIA | none, see [U-3727] | `unknown` |
//!
//! Claims 17 to 22 come from the author's released engine. The firmware in the
//! cartridge is described by its author as identical except for the stack depth
//! and the output format (claim 1), but nobody has published a capture of the
//! cartridge that proves it bit for bit.
//!
//! ## Divergences
//!
//! | Topic | Sources | Resolution |
//! |---|---|---|
//! | When a write counts | Author: falling edge, the 1st of each pair. MiSTer: the 2nd of each pair (`rtl/cart.sv:838-873`). `ProSystem`: every write (`core/Cartridge.c:432-462`) | Follow the author. Programs that write pairs of equal bytes behave the same in all three, because a repeated command within one tick has no extra effect. A program that writes once works only in `ProSystem` |
//! | Bit 5 | Author: unused. `ProSystem` and the MiSTer firmware compare the whole byte for `$00`, `$02` and `$03`, so `$20`, `$22` and `$23` do nothing | Follow the author |
//! | Volume | `ProSystem`: 4V, plus 3 for odd V. MiSTer firmware: 4V + 3 for every V | [U-3728] |
//! | Reset command | `ProSystem`: also cancels pause and restores volume. MiSTer firmware: only stops | [U-3729] |
//! | Play of a missing song | Author and `ProSystem`: silence. MiSTer firmware: the command is ignored and the old song continues | Follow the author |
//! | Tempo | Engine: 240 Hz. `ProSystem`: four ticks per video frame, stretched to the frame, so PAL plays slow and flat. js7800 renders at 31,560 Hz | 240 Hz on the device's own clock |
//! | TIA against `BupChip` | Final output of one full-scale source. `ProSystem`: TIA 30,720, `BupChip` PCM at unity (`core/Tia.c:153-203`, `core/libretro.c:146-172`). MiSTer: TIA 16,383, PCM at unity (`rtl/top.sv:594-631`). The author's emulator lowers the TIA to 2/3 when mixing (\[4], "History", v0.9.3.1) | PCM at unity in both, TIA level differs. §13 keeps TopEmu's TIA level, which equals MiSTer's ratio. [U-3727] |
//! | Savestate | `ProSystem` restarts the song (`core/BupChip.c:210-221`) | Full state, §14 |
//!
//! ## Model check
//!
//! **Check already made on this text.** A throw-away model written from §6 to
//! §12 was compared with the author's engine (stack depth 16) on random
//! self-made packs, songs and command sequences. In 110 runs, 67,589 ticks of 200
//! stereo frames, every sample was equal. In 40 more runs with backward playback
//! every sample was equal up to the first read outside the packs, where the
//! original reads memory it does not own. Not covered: undefined instrument
//! commands, full stacks, negative priorities and negative loop bounds. These
//! come from reading the source.
//!
//! # Known unknowns
//!
//! - [U-3725]: power-on delay and reset wiring of the microcontroller. Here: ready
//!   at power-on, reset only by a power cycle.
//! - [U-3726]: spacing of the two writes, command queue, firmware latency. Here:
//!   every falling edge is taken at once and acts at the next tick.
//! - [U-3727]: 10-bit mono conversion, level against TIA and POKEY. Here: the
//!   average of both sides at unity, 16 bits, with the TIA at its usual level.
//! - [U-3728]: curve of the 5-bit volume. Here: `4V`, plus 3 when V is odd.
//! - [U-3729]: scope of the Reset command and undefined codes. Here: Reset stops,
//!   cancels the pause and restores full volume. Undefined codes do nothing.
//! - [U-3865]: loop end whose newest stack entry is a call. Here: §9 item 9.
//! - [U-1833]: Souper registers in general.
//!
//! # References
//!
//! 1. Osman Celimli, `souper.v` 1.0, 2015, in
//!    [Souper.zip](http://tailchao.com/ProSystem/Souper.zip), SHA-256
//!    `09a808eba99953ee1c3631b2eba217a697bd5c3b02320faaf958a2d04f4a415f`.
//! 2. Osman Celimli, `sublet.v` 1.0, 2017-03-13, in
//!    [Sublet.zip](http://tailchao.com/ProSystem/Sublet.zip), SHA-256
//!    `e2ec5c42549dbb0e16b5f836aa821305f1415beb6de6fa602218331ecea6d5ee`.
//! 3. Osman Celimli, register include file
//!    [EQU_SOUPER.asm](http://tailchao.com/ProSystem/EQU_SOUPER.asm), SHA-256
//!    `7931b9de2f5169b1ed67de3880b1daca3f074cd484a17bcf2a213c168a543d50`.
//! 4. Osman Celimli, [`BupSystem` 0.9.6.4](http://tailchao.com/BupSystem/) help
//!    file, pages "SOUPER Cartridges", "Cartridge Descriptor Files", "History".
//!    Archive SHA-256
//!    `549062f037e59d9e57862d1846cdf2cc1b04404eb3f2f99f21e729aaee0ce813`.
//! 5. Osman Celimli in the AtariAge thread
//!    [290610, page 2](https://atariage.com/forums/topic/290610-bupchip-better-than-pokey-finally-a-new-audio-solution-for-the-7800/page/2/),
//!    posts 29 and 32.
//! 6. Osman Celimli in the AtariAge threads
//!    [285923](https://forums.atariage.com/topic/285923-souper-mapper/) and
//!    [285896](https://forums.atariage.com/topic/285896-rikki-vikki/).
//! 7. Osman Celimli, *`CoreTone` Programmer's Manual*, in
//!    [`BupBoop` 1.2.2cz](http://tailchao.com/Audio/BupBoop/BupBoop_v1-2-2cz.zip),
//!    archive SHA-256
//!    `dd6ad9ff04569fd1462421bbf06c19440a174ffbde1d3ce9e1bf693428c817f0`. The
//!    engine source in the same archive differs from the copy in \[8] only in the
//!    stack depth (4 instead of 16) and in portability changes.
//! 8. [prosystem-libretro at 8a88014287](https://github.com/libretro/prosystem-libretro/tree/8a88014287c7a01cd568067e5a557d0a2b2a051f):
//!    `core/` and `bupboop/coretone/`.
//! 9. [js7800 at 2c1b91468a](https://github.com/raz0red/js7800/tree/2c1b91468a63dc56b6a2350c5dd3e585ed10dffe).
//!    It shares its origin with \[8] and counts as the same voice.
//! 10. [Atari7800 MiSTer core at 7bd1fde6a0](https://github.com/MiSTer-devel/Atari7800_MiSTer/tree/7bd1fde6a0c17afcbff4c6a22536432bd16d7a29):
//!     `rtl/cart.sv`, `rtl/top.sv`, `rtl/bupchip_*.sv`.
//! 11. The firmware image `rtl/bupchip.hex` in \[10], its command handling only.
//!     It is a separate implementation whose source is not published, not the
//!     firmware of the cartridge.
//! 12. [openFPGA-7800 at 7e3b1bfa3d](https://github.com/Miasmark/openFPGA-7800/tree/7e3b1bfa3d1759161ac5dcfc9b90c59a7c3bcfcf):
//!     `README.md`, `docs/BUPCHIP.md`.
//!
//! [U-1833]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1833-a7800-souper-hardware.md
//! [U-3725]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-3725-a7800-bupchip-power-on.md
//! [U-3726]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-3726-a7800-bupchip-command-timing.md
//! [U-3727]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-3727-a7800-bupchip-output-level.md
//! [U-3728]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-3728-a7800-bupchip-volume-curve.md
//! [U-3729]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-3729-a7800-bupchip-reset-command.md
//! [U-3865]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-3865-a7800-bupchip-loop-end-in-call.md

mod data;
pub mod media;
mod pitch;
mod player;
#[cfg(test)]
mod tests;

pub use data::{Board, Chunk, Music, MusicError, SONGS};
pub use player::{Player, TICK_FRAMES, VoiceView};

use top_state::{Pod, file::Schema};

use crate::cart::CART_PATH;

/// Instance path of the device: it sits on the cartridge.
pub const PATH: [u8; 4] = [CART_PATH[0], 4, 0, 0];

/// The File chunk of the device.
pub const CHUNK: Schema<State> = Schema {
    tag: *b"A7BC",
    version: 1,
    previous: None,
};

/// Everything of the device that changes. The music data is media.
#[derive(Clone, Copy, Pod)]
pub struct State {
    /// The last byte written to the port.
    #[id(1)]
    byte: u8,
    /// Level of the request line, high after power-on.
    #[id(2)]
    line: bool,
    #[id(3)]
    player: Player,
    /// The frame that the device holds until the next PCM edge.
    #[id(4)]
    held: [i16; 2],
}

impl Default for State {
    fn default() -> Self {
        Self {
            byte: 0,
            line: true,
            player: Player::default(),
            held: [0; 2],
        }
    }
}

impl State {
    /// Whether a restored state can run.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.player.valid()
    }

    /// Whether the position in the tick fits a cut after `frames` PCM edges.
    #[must_use]
    pub fn valid_clock(&self, frames: u64) -> bool {
        u64::from(self.player.frame()) == frames % u64::from(TICK_FRAMES)
    }
}

/// A fitted device with its music data.
pub struct BupChip {
    music: Music,
    state: State,
}

impl BupChip {
    #[must_use]
    pub fn new(music: Music) -> Self {
        Self {
            music,
            state: State::default(),
        }
    }

    /// A granted SALLY write to the cartridge (§2). Writes at other addresses
    /// are ignored.
    pub fn write(&mut self, address: u16, data: u8) {
        if !self.music.board().selects(address) {
            return;
        }
        self.state.byte = data;
        self.state.line = !self.state.line;
        if !self.state.line {
            self.command(data);
        }
    }

    /// Take one command byte (§3).
    fn command(&mut self, byte: u8) {
        let player = &mut self.state.player;
        let operand = byte & 0x1f;
        match (byte >> 6, operand) {
            (0, 0) => {
                player.stop();
                player.pause(false);
                player.volume(player::FULL_VOLUME);
            }
            (0, 2) => player.pause(false),
            (0, 3) => player.pause(true),
            (0, _) => {}
            (1, _) => player.stop(),
            (2, song) => player.play(song),
            (_, volume) => player.volume(volume * 4 + 3 * (volume & 1)),
        }
    }

    /// One edge of the board's 48 kHz grid: hold the next output frame.
    pub fn clock(&mut self) {
        self.state.held = self.state.player.clock(&self.music);
    }

    /// The held stereo frame.
    #[must_use]
    pub const fn stereo(&self) -> [i16; 2] {
        self.state.held
    }

    /// The signed level on the connector: both sides added (§13).
    #[must_use]
    pub fn level(&self) -> i32 {
        let [left, right] = self.state.held;
        i32::from(left) + i32::from(right)
    }

    /// The player behind the port, for inspection.
    #[must_use]
    pub const fn player(&self) -> &Player {
        &self.state.player
    }

    #[must_use]
    pub const fn music(&self) -> &Music {
        &self.music
    }

    #[must_use]
    pub const fn snapshot(&self) -> State {
        self.state
    }

    pub const fn restore(&mut self, state: &State) {
        self.state = *state;
    }
}
