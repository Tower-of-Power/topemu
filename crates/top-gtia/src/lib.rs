// SPDX-License-Identifier: MPL-2.0
//! Atari GTIA / CTIA — television interface adaptor (NTSC GTIA part
//! C014805, listed in the bibliography of \[1], p. 473).
//!
//! # Used in
//!
//! - Atari 5200, four-port and two-port boards: NTSC GTIA. The service manual
//!   documents a GTIA on both, its parts lists name it, and the power-up
//!   screen treats a PAL answer as a wrong chip (official \[10], PDF pp. 14
//!   and 38). No 5200 with a CTIA is known (single-source \[1], p. 30, which
//!   places CTIA only in early computers).
//! - Atari 400/800/XL/XE computers: GTIA, or CTIA in early 400/800 units
//!   (single-source \[1], p. 30).
//!
//! This header is console-neutral. Controller multiplexing, pot power,
//! speaker wiring and address decoding belong to the board.
//!
//! # Overview
//!
//! The chip receives a 3-bit playfield code from ANTIC for every colour
//! clock, holds the player/missile graphics, resolves priority, records
//! collisions and produces colour and luminance. It also has four trigger
//! inputs and a 4-bit console port.
//!
//! A scan line has 228 colour clocks, `x` = 0..227. ANTIC machine cycle `c`
//! (0..113) covers `x = 2c` and `x = 2c + 1`, with `c` = 0 the missile DMA
//! cycle. Horizontal position registers use these `x` values directly
//! (consensus \[1], pp. 136–137; \[3]). Each colour clock has two half-clock
//! (high-resolution) pixels.
//!
//! ```text
//! x range     Region
//! 34..221     Displayable window ($22..$DD); blank outside it
//! 64..191     Narrow playfield ($40..$BF)
//! 48..207     Normal playfield ($30..$CF); centre between $7F and $80
//! 32..223     Wide playfield ($20..$DF); visible from 44 ($2C) to 221
//! ```
//!
//! Window and playfield positions are consensus (\[1], p. 137; \[4]). The
//! playfield widths are set by ANTIC, not by this chip.
//!
//! ## Inputs and outputs
//!
//! This is the contract with ANTIC and the board. Chip crates do not depend
//! on each other, so the board carries these values.
//!
//! **Playfield code**, one per colour clock. The coordinate is this chip's
//! `x`. Any pipeline delay inside ANTIC is absorbed by the sender.
//!
//! ```text
//! Code   Meaning                        Data
//! 0      Background, active             -
//! 1      Vertical sync (blanked)        -
//! 2      Blank; selects low resolution  -
//! 3      Blank; selects high resolution -
//! 4..7   Low resolution                 playfield PF0..PF3 (d = code - 4)
//! 4..7   High resolution                two half-clock bits d, bit 1 = left
//! ```
//!
//! Code values are consensus (\[1], pp. 155–156; \[4]). ANTIC sends blank
//! codes during horizontal blank and on every line of vertical blank, and
//! code 1 on the vertical sync lines. A colour clock is **active** when
//! `34 <= x < 222` and its code is 0 or 4..7. In a high-resolution line a
//! playfield pixel with both bits clear is still code 4, and only the border
//! is code 0.
//!
//! The two codes of a machine cycle arrive together. In modes 9 and 11 the
//! pixel at clock `2k` also depends on the code of the later clock `2k + 1`
//! (note 21), and the mode 9 entry transition (note 24) depends on the first
//! code of the next cycle. This is a data dependency, not a display delay:
//! each pixel still appears at its own clock, so a model must hold a clock
//! until the codes it needs have arrived. Collisions never need a later
//! code.
//!
//! **Player/missile DMA**, at most one per machine cycle: a slot (all four
//! missiles, or player 0..3), the byte that was on the data bus, and the
//! line parity (bit 0 of ANTIC's line counter). ANTIC decides which cycles
//! are slots, including cycles where it did not itself fetch; this chip
//! decides whether to load them (note 6).
//!
//! **Other inputs:** four trigger line levels (1 = released), four console
//! line levels (1 when not driven).
//!
//! **Construction options:** GTIA or CTIA; NTSC or PAL.
//!
//! **Outputs:** per colour clock, two 8-bit colour codes (left and right half;
//! hue in bits 7–4, shared by both halves; luminance in bits 3–0) and a blank
//! flag. A blanked clock emits `$00`. Vertical sync follows code 1. The chip
//! reports its console output latch whenever a write changes it. The two
//! halves carry different values only in high resolution and on the first
//! clock of a mode 9 entry.
//!
//! # Register / port map
//!
//! The chip decodes five address bits. The 5200 maps it at `$C000–$CFFF` and
//! the computers at `$D000–$D0FF`, both mirrored (board decode, \[1], p. 410).
//!
//! ```text
//! Addr     Write                               Read
//! $00-$03  HPOSP0-3  player position           M0PF-M3PF  missile/playfield
//! $04-$07  HPOSM0-3  missile position          P0PF-P3PF  player/playfield
//! $08-$0B  SIZEP0-3  player size [1:0]         M0PL-M3PL  missile/player
//! $0C      SIZEM     missile sizes             P0PL       player/player
//! $0D-$0F  GRAFP0-2  player graphics           P1PL-P3PL
//! $10      GRAFP3                              TRIG0      [0] 1 = released
//! $11      GRAFM     missile graphics          TRIG1
//! $12-$13  COLPM0-1  player/missile colour     TRIG2-TRIG3
//! $14      COLPM2                              PAL        $0F NTSC, $01 PAL
//! $15      COLPM3                              $0F
//! $16-$19  COLPF0-3  playfield colour          $0F
//! $1A      COLBK     background colour         $0F
//! $1B      PRIOR     priority and modes        $0F
//! $1C      VDELAY    DMA vertical delay        $0F
//! $1D      GRACTL    DMA and latch control     $0F
//! $1E      HITCLR    clear collisions          $0F
//! $1F      CONSOL    console output latch      console lines [3:0]
//! ```
//!
//! ```text
//! Register   Bits
//! COLxx      7-4 hue, 3-1 luminance, 0 ignored
//! SIZEPn     1-0: 00/10 single, 01 double, 11 quad (10 has a quirk, note 3)
//! SIZEM      2i+1..2i: size of missile i
//! GRAFM      2i+1..2i: graphics of missile i, higher bit is the left pixel
//! PRIOR      3-0 priority PRI3..PRI0, 4 fifth player, 5 multicolour,
//!            7-6 GTIA mode: 00 off, 01 mode 9, 10 mode 10, 11 mode 11
//! VDELAY     3-0 missiles 3-0, 7-4 players 3-0
//! GRACTL     0 missile DMA, 1 player DMA, 2 trigger latch
//! CONSOL     3-0 output latch
//! MxPF/PxPF  bit n = collision with PFn
//! MxPL/PxPL  bit n = collision with player n
//! ```
//!
//! Unused read bits of the collision and trigger registers are 0. Register
//! layout is consensus (\[1], pp. 135–158; \[3]; \[8]; \[9]).
//!
//! # Behaviour and quirks
//!
//! Where the references differ, \[2]–\[7] (and \[1] for behaviour they do not
//! model) are the contract, and the difference is stated in the note.
//!
//! ## Power-on
//!
//! 1. **State at power-on.** Write registers are zero, shift registers and
//!    their counters are zero, trigger latches hold 1 and the console latch
//!    holds `$F` (lines read 0). `MxPF` and `PxPF` are 0, every `MxPL` reads
//!    `$F`, and `P0PL`..`P3PL` read `$E`, `$D`, `$B`, `$7` (consensus \[1],
//!    p. 135; \[2]; \[9]). The chip has no reset input, so a console reset
//!    changes nothing. The console latch is reported to the board only when
//!    a write changes it, so until then the board behaves as if the port
//!    bits were 0 and bit 2 were clear (port 0, pots off), although the
//!    latch itself holds `$F` (single-source \[2], U-1927).
//!
//! ## Players and missiles
//!
//! 2. **Objects.** Four 8-bit players and four 2-bit missiles. Each has a
//!    graphics latch, a shift register (8 bits), a size field and a 2-bit
//!    size counter. A missile latch loads its pair into the top two bits.
//!    Each colour clock, on every line including blanked ones, in this order:
//!    apply register changes that are due; if `x` equals the position
//!    register, **trigger**; output bit 7 of the shift register; set the
//!    counter to `(counter + 1) AND size`, and if the result is 0 shift the
//!    register left by one (consensus \[1], pp. 148–149; \[2]).
//!    Positions 228..255 never match.
//! 3. **Trigger and size.** A trigger first, if the counter is not 0, clears
//!    the counter and shifts once. It then ORs the graphics latch into the
//!    shift register, so bits still shifting remain and merge with the new
//!    image. The player width is 8, 16, 8 or 32 colour clocks for size 0..3,
//!    and the missile width 2, 4, 2 or 8. Size 2 is single width in normal
//!    use, but if it is selected while the counter is 1 or 2 the counter
//!    sticks at 2 and the current bit repeats until the size changes or a
//!    trigger occurs (single-source \[1], p. 149; \[2]). A size write during
//!    an image keeps the counter and continues with the new rule.
//!    Atari800 and MAME draw whole objects instead, so mid-image size and
//!    position changes differ there (\[8] `DO_PLAYER`, \[9]).
//! 4. **Repositioning.** Moving a position register during a line can draw
//!    an object twice, cut it or suppress it, following note 2 with no extra
//!    rule (consensus \[1], pp. 148–149; \[2]).
//! 5. **Graphics latches.** A CPU write to `GRAFPn` or `GRAFM` sets the
//!    latch regardless of `GRACTL`. A latch keeps its value until written
//!    again, so disabling DMA leaves the last byte repeating down the screen
//!    (consensus \[1], p. 147).
//! 6. **DMA loading.** A missile slot loads all four missiles only if
//!    `GRACTL` bit 0 is set; a player slot loads that player only if bit 1
//!    is set. The bits are tested at the slot (consensus \[1], p. 147; \[2];
//!    U-1931). DMA bytes are loaded from whatever was on the bus, so the
//!    board must deliver phantom slots as ANTIC reports them (\[1], p. 86).
//! 7. **Vertical delay.** On lines with parity 0 the DMA byte is ignored for
//!    each object whose `VDELAY` bit is set; on parity 1 all enabled objects
//!    load. A set missile bit holds only that missile's pair. CPU writes are
//!    unaffected (consensus \[1], p. 147; \[2]). MAME instead displays the
//!    previous line's data, a true one-line delay (\[9]).
//!
//! ## Priority
//!
//! 8. **Priority inputs.** `P0..P3` are the player pixels. With `PRIOR` bit 4
//!    clear, missile `i` also drives `Pi`. With bit 4 set (**fifth player**),
//!    any missile pixel drives `PF3` and no `Pi`; the missiles then take
//!    `COLPF3` and PF3's priority. `PF0..PF3` come from the playfield code.
//!    `MULTI` is `PRIOR` bit 5 (consensus \[1], pp. 151–153; \[7]).
//! 9. **Priority logic.** `PRI0..PRI3` are independent bits and any number
//!    may be set; these equations cover all 16 values, including the
//!    combinations usually called illegal (consensus \[1], p. 151; \[7]):
//!
//!    ```text
//!    P01 = P0|P1      P23 = P2|P3      PF01 = PF0|PF1    PF23 = PF2|PF3
//!    PRI01 = PRI0|PRI1   PRI12 = PRI1|PRI2
//!    PRI23 = PRI2|PRI3   PRI03 = PRI0|PRI3
//!
//!    SP0 = P0 & !(PF01 & PRI23) & !(PRI2 & PF23)
//!    SP1 = P1 & !(PF01 & PRI23) & !(PRI2 & PF23) & (!P0 | MULTI)
//!    SP2 = P2 & !P01 & !(PF23 & PRI12) & !(PF01 & !PRI0)
//!    SP3 = P3 & !P01 & !(PF23 & PRI12) & !(PF01 & !PRI0) & (!P2 | MULTI)
//!    SF3 = PF3 & !(P23 & PRI03) & !(P01 & !PRI2)
//!    SF0 = PF0 & !(P23 & PRI0)  & !(P01 & PRI01) & !SF3
//!    SF1 = PF1 & !(P23 & PRI0)  & !(P01 & PRI01) & !SF3
//!    SF2 = PF2 & !(P23 & PRI03) & !(P01 & !PRI2) & !SF3
//!    SB  = !P01 & !P23 & !PF01 & !PF23
//!    ```
//!
//!    The colour is the bitwise OR of the registers of every true `S` term:
//!    `SPn` gives `COLPMn`, `SFn` gives `COLPFn`, `SB` gives `COLBK`. If no
//!    term is true the colour is `$00` (black).
//! 10. **Consequences.** With one `PRI` bit: `PRI0` puts all players over all
//!     playfields; `PRI1` orders `P0/P1`, playfields, `P2/P3`; `PRI2` puts
//!     all playfields over all players; `PRI3` orders `PF0/PF1`, players,
//!     `PF2/PF3`. With no bit set, `P0/P1` mix (OR) with `PF0/PF1`, `P2/P3`
//!     mix with `PF2/PF3`, `P0/P1` cover `PF2/PF3` and `PF0/PF1` cover
//!     `P2/P3`. Vectors for testing (objects present → result):
//!
//!     ```text
//!     PRIOR 3-0   P0+PF0   P0+PF2   P2+PF0   P2+PF2
//!     0000        P0|PF0   P0       PF0      P2|PF2
//!     0011        P0       P0       P2       black
//!     0101        black    PF2      P2       black
//!     1010        black    P0       PF0      black
//!     1111        black    PF2      P2       black
//!     ```
//! 11. **Fifth-player conflict cells.** The manual's Table 16 (p. 152)
//!     disagrees with its own equations in seven combinations that involve
//!     the fifth player together with `PF3` suppression. The equations above,
//!     which \[7] also builds, are the contract (U-1932).
//!
//! ## Collisions
//!
//! 12. **The 60 latches.** Sixteen missile/playfield, sixteen
//!     player/playfield, sixteen missile/player and twelve player/player
//!     bits. On every active colour clock, independently of priority, colour
//!     and visibility: `MiPF` bit `n` is set if missile `i` and `PFn` are
//!     both present; `MiPL` bit `j` if missile `i` and player `j` are;
//!     `PiPF` bit `n` if player `i` and `PFn` are; `PiPL` bit `j` (`j != i`)
//!     if players `i` and `j` are. Player/player hits set both directions and
//!     a player's own bit reads 0. Missiles do not collide with each other
//!     (consensus \[1], p. 150; \[2]; \[8]).
//! 13. **What counts.** Only active clocks (`34 <= x < 222`, not blanked)
//!     collide. A fifth-player missile still collides as that missile and
//!     adds no `PF3` collision. In high resolution the only playfield signal
//!     is `PF2`, present when the clock's two bits are not both 0. In modes
//!     9 and 11 there are no playfield collisions. In mode 10 only values
//!     4..7 and 12..15 collide, as `PF0..PF3`; values 0..3 look like players
//!     but never collide (consensus \[1], pp. 150, 153–155; \[2]).
//! 14. **HITCLR.** Writing any value clears all latches (at the time in note
//!     25). Objects still overlapping set them again on the next clock.
//!
//! ## High resolution
//!
//! 15. **Latch.** A line is high resolution if the last blank code before its
//!     first active clock was 3 and `PRIOR` bits 7–6 are 0 then (evaluate at
//!     `x` = 34). Selecting a GTIA mode clears it at once and it stays clear
//!     until the next line (consensus \[1], pp. 153–155; \[2]).
//! 16. **Rendering.** While latched, priority sees `PF2` for codes 4..7.
//!     Then, for each half clock whose data bit is 1, the luminance nibble
//!     of the result is replaced by that of `COLPF1`; hue is unchanged. This
//!     applies to any priority result, including players, missiles, the
//!     fifth player and black (consensus \[1], p. 153; \[7] `RenderMode8`).
//! 17. **High-resolution data during vertical blank.** A high-resolution line
//!     left running into line 248 can keep sending playfield codes there.
//!     Those codes are processed like any other active code. The sync
//!     disturbance this can cause on hardware is not modelled (\[1],
//!     pp. 138–141, U-1930).
//!
//! ## GTIA modes (9, 10, 11)
//!
//! 18. **Enabling.** `PRIOR` bits 7–6 select the mode on a GTIA. A CTIA
//!     discards these two bits (consensus \[1], p. 30; \[2]).
//! 19. **Data and pairs.** Let `a(x)` be `d` for code `4 + d` and 0 for code
//!     0, in either resolution. A pixel is two colour clocks, always an even
//!     clock `2k` and the next: `V = 4·a(2k) + a(2k+1)`. Because pairing is
//!     tied to `x`, an odd playfield shift from ANTIC mixes neighbouring
//!     pairs (consensus \[1], pp. 154–155; \[7]).
//! 20. **Mode 9 and 11 gating.** All playfield signals from the code are off;
//!     priority sees only players, missiles and, with the fifth player, the
//!     missile-driven `PF3`. The value `V` modifies the result only when no
//!     `Pi` signal is present, so it applies to `COLBK` and to the fifth
//!     player, never to players, even when they resolve to black
//!     (consensus \[1], p. 154; \[7]).
//! 21. **Mode 9** (16 luminances) shows the pair at `x = 2k, 2k+1` as
//!     `colour OR V` in bits 3–0. **Mode 11** (16 hues) shows it at the same
//!     clocks: if `V != 0`, `colour OR (V << 4)`; if `V = 0`, the colour with
//!     its luminance nibble forced to 0. The border in mode 11 is therefore
//!     the `COLBK` hue at luminance 0 (consensus \[1], p. 154; \[7]).
//! 22. **Mode 10** (nine registers) shows the pair one colour clock late, at
//!     `x = 2k+1, 2k+2`. `V` = 0..3 asserts priority input `P0..P3`
//!     (`COLPM0..3`); 4..7 and 12..15 assert `PF0..PF3`; 8..11 assert
//!     nothing. These signals combine with real players and missiles in note
//!     9. In a low-resolution line, if the code at clock `2k+1` is 0, the
//!     playfield signals of that pixel are suppressed (player signals are
//!     not). A zero border is `COLPM0` in either resolution (consensus
//!     \[1], p. 155; \[2]; \[7]).
//!
//! ## Mid-line mode changes
//!
//! 23. **Two phases.** For a `PRIOR` write in machine cycle `c`, let
//!     `p = 2c + 1`. Colour output changes behaviour from clock `p`;
//!     collision and playfield decoding change from `p + 1`. A change from
//!     one non-zero mode to another takes effect directly at those clocks
//!     (single-source \[2]\[7], U-1929).
//! 24. **Transitions** to and from off. `W = 4·a(p) + a(p+1)`.
//!
//!     ```text
//!     Change       Clocks         Colour output
//!     off -> 9     p              priority with PF0..PF2 off; left half takes
//!                                 COLPF1 luminance if W bit 3 is set, right
//!                                 half if bit 2; then OR W (gated as note 20)
//!                  p+1, p+2       mode 9 with V = 5·a(x)
//!                  p+3 on         mode 9
//!     off -> 10    p              previous (off) interpretation
//!                  p+1, p+2       mode 10 with V = 4·a(x-1) + a(x)
//!                  p+3            mode 10 with V = 5·a(x-1)
//!                  p+4 on         mode 10
//!     off -> 11    p              previous (off) interpretation
//!                  p+1 on         mode 11
//!     9/11 -> off  p, p+1         only P/M signals (no playfield,
//!                                 not even fifth-player PF3), no V
//!                  p+2 on         off
//!     10 -> off    p, p+1         mode 10
//!                  p+2 on         off
//!     ```
//!
//!     At `p` in the off -> 9 row, `PF3` still counts, whether it comes from
//!     the fifth player or from a low-resolution `PF3` code.
//!
//!     After leaving a GTIA mode on a line that ANTIC drives in high
//!     resolution, the latch of note 15 stays clear, so data pairs 00..11
//!     show as `PF0..PF3` and collide as such, with the border still
//!     background (pseudo mode E).
//!
//!     One clock is special for collisions on every exit from a GTIA mode.
//!     Clock `p + 1` is the first one decoded as off. If that decoding gives
//!     it a playfield signal, the signal is replaced by `PFn` with
//!     `n = a(p)`, the data of the clock before. If it gives none, nothing is
//!     added. Later clocks decode normally. The manual observes the same
//!     outline of transitions with machine- and temperature-dependent detail
//!     (\[1], p. 157; \[2]\[7], U-1929).
//!
//! ## Write timing
//!
//! 25. **Effect clocks.** For a write in machine cycle `c`, the first colour
//!     clock that uses the new value is `2c + d`:
//!
//!     ```text
//!     Register                                          d
//!     COLPMn, COLPFn, COLBK                             1
//!     PRIOR bits 3-0 and 5                              1
//!     PRIOR bit 4 (fifth player)                        2
//!     PRIOR bits 7-6 (note 23)                          1 output, 2 data
//!     SIZEPn, SIZEM, GRAFPn, GRAFM, HITCLR              3
//!     HPOSPn, HPOSMn (position comparator)              5
//!     VDELAY, GRACTL, CONSOL                            immediate
//!     ```
//!
//!     A DMA byte of a slot in cycle `c` reaches the latch at `2c + 3`
//!     (missiles from cycle 0 at `x` = 3; players 0..3 from cycles 2..5 at
//!     `x` = 7, 9, 11, 13). Effects that fall past `x` = 227 apply on the
//!     next line. A write in cycle `c` is applied before clock `2c + 1` is
//!     processed, and a collision read in cycle `c` includes clocks up to
//!     `2c + 1` and none later (single-source \[2]; \[3]). The manual's table
//!     (\[1], pp. 156–157) gives the colour, `PRIOR`, graphics and position
//!     effects two colour clocks earlier; the code is the contract (U-1925).
//!     Atari800 differs again (\[8]).
//!
//! ## Triggers
//!
//! 26. **TRIG0–3.** Bit 0 is 1 when the line is released and 0 when pressed.
//!     With `GRACTL` bit 2 clear a read returns the live line. When that bit
//!     goes from 0 to 1 the latches load the live levels; while it stays set,
//!     each latch is `AND`ed with every level change and reads return the
//!     latch, so a press is held until the bit is cleared (consensus \[1],
//!     p. 158; \[2]; \[8]). MAME samples buttons once per frame (\[9]).
//!     On the 5200 the lower fire button of port `n` drives `TRIGn`; two-port
//!     boards leave `TRIG2` and `TRIG3` released (\[1], p. 412; board).
//!
//! ## Console port
//!
//! 27. **CONSOL.** A write stores bits 3–0 in an output latch; a 1 bit pulls
//!     its line low. A read returns, per bit, 1 only if the line's input is
//!     high and the latch bit is 0. Unconnected lines have input 1
//!     (consensus \[1], p. 158; \[2]; \[9]).
//! 28. **5200 use of the lines** (board wiring, listed so the outputs are
//!     understood). Latch bits 1–0 select which controller port feeds the
//!     keypad and top-button circuits (official \[10], PDF p. 14; \[1],
//!     p. 411). Writing bit 2 as 1 powers the pots (`+CAV`); while it is 0,
//!     stick `POT` reads saturate at 228 (official name \[10]; value
//!     single-source \[1]). "Set" and "clear" here mean the written latch
//!     bit, not the pin level. The same control is the Trak-Ball's
//!     calibration clear line (single-source \[1], p. 411): the console
//!     holds that line low during initialisation so that no ball clocks
//!     arrive (official \[10], PDF p. 128). No input line is connected. For bit 3, the service manual pin
//!     list says "Not Used" and the console has no speaker (official \[10]),
//!     MAME wires no sound to it (\[9]), but Altirra mixes it in every mode
//!     (\[6]). The chip reports bit 3 like the others; the 5200 contract
//!     follows Altirra (U-1926).
//!
//! ## Colour
//!
//! 29. **Colour codes.** Hue 0 is grey. Luminance has 16 steps, of which
//!     registers reach the 8 even ones; mode 9 reaches all 16. Hue can change
//!     only per colour clock and luminance per half clock (consensus \[1],
//!     pp. 141–144; \[7]). The chip's output is these codes; RGB is a
//!     presentation choice.
//! 30. **NTSC presentation palette.** For code `(H, L)`:
//!     - `Y = (14161·b3 + 7553·b2 + 3941·b1 + 1808·b0) / 27463`, where `bN`
//!       is bit `N` of `L`. The ladder is a least-squares fit to 800XL
//!       output reported in \[5] (single-source); levels 7 and 8 are nearly
//!       equal.
//!     - `Y' = 1.04·Y - 0.04`.
//!     - For `H` = 0, `I = Q = 0`. For `H` = 1..15,
//!       `θ = -57° + (H - 1)·27.1°`, `I = 0.20·cos θ`, `Q = 0.20·sin θ`.
//!     - `R = Y' + 0.956·I + 0.621·Q`, `G = Y' - 0.272·I - 0.647·Q`,
//!       `B = Y' - 1.107·I + 1.704·Q`.
//!     - Colour correction: clamp at 0, raise to 2.2, multiply by the matrix
//!       rows `(1.5071, -0.3724, -0.0832)`, `(-0.0275, 0.9350, 0.0670)`,
//!       `(-0.0272, -0.0401, 1.1679)`, encode as sRGB and clamp to 0..1.
//!
//!     The chroma values, levels and matrix are \[5]'s default NTSC
//!     calibration (single-source, U-1928). Hue spacing is set by a board
//!     trimmer; the manual quotes a nominal step near 24° (\[1], p. 143).
//!     Composite artifact colour is not part of this chip model.
//!
//! 31. **Computer PAL and console pins.** The part fitted determines the
//!     PAL read at $D014 and its mirrors in the computer $D0xx page.
//!     The documented field is bits 3:1 (%000 PAL, %111 NTSC). Use the
//!     observed full values $01 and $0F respectively. PAL composite
//!     alternates chroma phase by line. ANTIC field length and the chip's
//!     digital colour codes are independent of this register.
//!     (Consensus on the returned bytes, single-source for PAL encoding.
//!     \[1], pp.61, 135–137, 144–145; \[2]; \[8]; \[9])
//!
//!     START, SELECT and OPTION drive CONSOL input bits 0–2 low. Bit 3
//!     of the output latch is the console sound source. Use the
//!     machine cycle of the write that changed bit 3, with a set latch bit
//!     selecting the low pin level. Use [`Gtia::console_output`] to
//!     recover the held level after restore. The board supplies speaker
//!     mixing and each model's trigger signals, including sense inputs
//!     (#1808). (Consensus on switch logic and sound source, single-source
//!     for model-specific sense roles. \[1], p.158; \[2]; \[6]; \[8]; \[9])
//!
//!     **Witness.** Drive matched playfield, P/M and trigger inputs with
//!     each [`Standard`]. Expect identical digital colour and collisions,
//!     with $D014 and $D034 both $01 for PAL or $0F for NTSC. Cross ANTIC
//!     and GTIA standards to verify that the register follows GTIA and
//!     the field length follows ANTIC. Initialize CONSOL to $00. Hold
//!     SELECT with all other inputs released and write $00, $08, $08,
//!     $00 to CONSOL. Expect reads $0D, $05, $05, $0D and two speaker
//!     edges after initialization. Save with bit 3 set and check the held
//!     level after restore. (Derived from note 27 and the references above.)
//!
//!     **Interface changes for the computers: none.** Use [`Config`] to
//!     select the fitted part, [`Gtia::set_console_inputs`] for the
//!     switches, [`Gtia::set_triggers`] for trigger inputs, and the latch
//!     change returned by [`Gtia::write`] for the speaker.
//!
//! # Interface
//!
//! What the board calls, and when. [`Gtia`] never touches a bus, keeps no
//! time and knows no other chip. Beam positions are the colour clock `x`
//! and the ANTIC machine cycle `c` of the overview.
//!
//! **Order within machine cycle `c`:**
//!
//! 1. [`Gtia::dma`] if ANTIC reports a player/missile slot, with `c`.
//! 2. [`Gtia::clock`] for `x = 2c` with that clock's code.
//! 3. [`Gtia::write`] with `c`, if the CPU cycle is a write.
//! 4. [`Gtia::clock`] for `x = 2c + 1`.
//! 5. [`Gtia::read`] if the CPU cycle was a read, so that collisions include
//!    clock `2c + 1` (note 25).
//!
//! `clock` must be called for **every** colour clock of every line in beam
//! order, including blanked ones: objects, write delays and mode
//! transitions count these calls. `write` and `dma` take `c` and compute
//! the effect clock of note 25 from it and from the next clock expected, so
//! a call placed before clock `2c` gives the same result. A target that has
//! already passed, or lies more than five clocks ahead, applies on the next
//! clock. Effects due on one clock apply in the order of the calls, so a
//! CPU write follows a DMA byte of the same cycle.
//!
//! **Output.** `clock` returns [`Resolved`]: at most one earlier clock that
//! was waiting (`held`), then this clock (`current`), each a [`ColourClock`]
//! carrying its own `x`. `current` is `None` when a mode 9 or 11 colour, or
//! the mode 9 entry clock, needs the next code (notes 21 and 24); the next
//! call returns it as `held`, and [`Gtia::held_clock`] names it meanwhile.
//! Blanked clocks are never held, so a line ends with nothing pending.
//! Collisions of a held clock are already latched. Iterating a `Resolved`
//! yields the clocks in beam order. Splitting a clock into its two half
//! clocks at an exclusive stop, and packing them into video words, is the
//! board's job.
//!
//! **Pins.** [`Gtia::set_triggers`] and [`Gtia::set_console_inputs`] take
//! line levels whenever they change. `write` returns the console latch when
//! a `CONSOL` write changes it.
//!
//! **State.** [`Gtia`] implements `top_state::Stateful` with chunk `GTIA`,
//! version 1 and no memory blocks. It saves everything a cut between any two
//! calls needs: objects, collisions, delayed writes, the held clock, mode
//! transition, line resolution, pin levels and the next `x`. Output already
//! returned is not kept. The construction options are part of the machine
//! identity, not of the state.
//!
//! **Readings of this crate** where the notes above leave room (U-1929):
//!
//! - In the clocks after an off to mode 10 change, collisions use the same
//!   transitional value of note 24 as the colour.
//! - Mode 10's background test (note 22) applies to the code that supplied
//!   the low half of the value, also in those transitional clocks.
//! - A second mode change during a transition starts over, with the mode
//!   just selected as the previous one.
//! - "At once" in note 15 means the clock where the data decoding changes,
//!   `p + 1` in the terms of note 23.
//!
//! # Known unknowns
//!
//! - U-1925 — Absolute colour-clock alignment of mid-line writes.
//! - U-1926 — Whether `CONSOL` bit 3 is audible on a 5200.
//! - U-1927 — Console latch and port selection before the first write.
//! - U-1928 — Measured NTSC colour calibration of a 5200.
//! - U-1929 — GTIA mode and fifth-player switching artifacts on hardware.
//! - U-1930 — High-resolution data during vertical blank.
//! - U-1931 — `GRACTL` and `VDELAY` writes at the edge of a DMA slot.
//! - U-1932 — Fifth-player priority cells where the manual table differs.
//!
//! # References
//!
//! 1. Avery Lee, *Altirra Hardware Reference Manual*, 2026-01-02 edition
//!    (printed pages; chapter 6 pp. 135–158, §4.13, chapter 13 pp. 409–413),
//!    <https://www.virtualdub.org/altirra.html>.
//! 2. Avery Lee, Altirra 4.40 source release,
//!    <https://www.virtualdub.org/altirra.html>.
//!    `src/Altirra/source/gtia.cpp:505–720, 777, 1230–1250, 2150–2163,
//!    2347–2362, 2465–2720, 3060–3300, 3486–3705` and `h/gtia.h:444`
//!    (registers, objects, collisions, triggers, console port).
//! 3. Altirra 4.40, `src/Altirra/source/antic.cpp:262–280, 526–560, 696–700,
//!    832` (DMA slot delivery, parity, line setup).
//! 4. Altirra 4.40, `src/Altirra/source/gtia.cpp:2516–2535` (displayed
//!    window) and the code table in \[1] p. 155.
//! 5. Altirra 4.40, `src/Altirra/source/gtia.cpp:157` (default NTSC preset),
//!    `src/Altirra/source/palettegenerator.cpp:71–145`,
//!    `src/Altirra/source/gtiatables.cpp:242`.
//! 6. Altirra 4.40, `src/ATAudio/source/pokey.cpp:572` (console speaker
//!    input to the mix).
//! 7. Altirra 4.40, `src/Altirra/source/gtiarenderer.cpp:105–560, 624–1246,
//!    1247` and `src/Altirra/source/gtiatables.cpp:87` (priority, high
//!    resolution, GTIA modes, transitions).
//! 8. Atari800, commit `c85992c782f0ba04133e437e7d676b9f409c9936`,
//!    <https://github.com/atari800/atari800/tree/c85992c782f0ba04133e437e7d676b9f409c9936>,
//!    `src/gtia.c:558–577, 617–624` and `src/antic.c` (comparison).
//! 9. MAME, commit `83e7f7b5b91124bb5ce351468b944e8415277726`,
//!    <https://github.com/mamedev/mame/tree/83e7f7b5b91124bb5ce351468b944e8415277726>,
//!    `src/mame/atari/gtia.cpp:269–282, 360–380, 900–905` and
//!    `src/mame/atari/atari400.cpp:1925–1938, 2050–2055, 2070–2095,
//!    2310–2338` (comparison, input bindings and speaker).
//! 10. Atari, *Model 5200 Field Service Manual* (CX5200), PDF page numbers,
//!     SHA-256 `481b7e5ddedb79c7a099709339ccd5af3f8b6fce82b21e3397a855de773875e0`,
//!     <https://www.atarimania.com/documents/Atari_5200_Field_Service_Manual.pdf>.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod chip;
mod inspect;
mod priority;

pub use chip::{
    ColourClock, Config, DmaSlot, Gtia, LINE_CLOCKS, Resolved, Standard, State, Variant,
};
pub use inspect::{Inspection, Layer, Signals, size_factor};
