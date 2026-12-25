<!-- SPDX-License-Identifier: MPL-2.0 -->
# Nintendo Virtual Boy: colour in the presentation

- **Date:** 2026-12-25
- **Status:** research note. Nothing here describes the console: it makes red light only. It describes how a presentation can colour the picture.
- **Source read:** VBoyColor \[1] at commit `9d1e5178`, its documentation and its source. It is GPL-3.0. This note is in our own words, and the implementation is written from it ([CLEAN-ROOM.md](../../process/CLEAN-ROOM.md)). None of its code, palettes or packs is in this repository.
- **Confidence:** `read` means read in that source. `ours` is a decision of this project. No game was run for this note.

## 1. What the console gives

The frame buffer keeps two bits a dot: the backdrop level and three drawn
levels. Three brightness registers and the column table set how long each level
is lit, so a level has no fixed brightness. Games fade by changing the
registers. Two levels can have the same brightness, so a presentation that wants
to tell levels apart needs the level and not only the light. (`top-vip`,
behaviours 4 and 5.)

## 2. Four ways to colour

| Way | A dot's colour comes from | Needs | Confidence |
|---|---|---|---|
| Tint | its brightness times one colour | light | `read` |
| Gradient | its brightness, looked up on a row of colours | light | `read` |
| Palette | its level, one colour each; the brightness only dims all of them | level | `read` |
| By origin | what drew it: layer, palette, character, map cell | origin | `read` |

The first three show at most four hues at a time. The fourth is what makes a
picture look coloured. A colour pack is its hand-made form.

### 2.1 Fades

A palette keeps its hues while a game fades. The dimming is one factor for the
whole picture: the light of level 3 in that column, relative to the light at
which the colours are meant to be seen, through the display's transfer curve.
Colours move towards the background colour. A level whose light is zero shows the
background, because games hide a layer that way. (`read`)

The light the colours are meant for is the pack's reference level if there is a
pack, and otherwise the brightest that level 3 has been. (`read`)

## 3. The origin of a dot

While a block is drawn, each dot keeps the character, the pixel inside it before
any flip, the palette, the world, and the map cell or object that placed it.
The records are double-buffered as the frame buffer is. When the drawing pass
starts, the characters are hashed as they are then, because games move their
characters about in memory. (`read`)

A processor write to the frame buffer makes a record wrong. VBoyColor watches
those writes and forgets the records. We keep the level in the record and
compare it with the level that is shown, which also covers a loaded state
(`ours`). A write that leaves the level as it was keeps the record; that is
harmless in most pictures and is not detected.

A transparent background pixel can leave a record too, if nothing else is drawn
there. A pack may colour it: a surface between its painted speckles. The
farthest such pixel wins. (`read`)

## 4. Automatic colours

For a game without a pack (`read`):

- **Backgrounds** by depth. World 31 is drawn first and lies farthest back. The
  worlds a game has used so far are spread over a row of colour ramps, cool at
  the back and warm in front. A ramp has a colour for each drawn level.
- **Objects** by palette number, in stronger colours, so that figures stand out.
- **Small worlds.** Some games draw a figure as a background of its own. A world
  that stays within 128 dots each way is coloured like an object, by palette.
- **Dots without a record**, which the processor drew: by the distance between
  their places in the two eyes. Near is warm, far is cool. It takes a block
  match between the two pictures, smoothed over neighbours and over time.

Our colour ramps are our own (`ours`).

## 5. Colour packs

A pack gives colours to pixels of characters. It names a character by a hash of
its 16 bytes and holds no graphics of the game. The file format is described
where it is read, in the header of the reader's module. For one dot, the first
of these that has a colour is used (`read`):

1. the **map cell** the dot was fetched from, if the palette and the character
   there are the ones the pack expects. A cell can also say that the pixel has no
   colour on purpose;
2. the **context**: a character that several figures share has the colours of the
   figure whose marker character was drawn close by, in this frame or the last
   two. A marker within one block of 8 by 8 dots goes before one within four;
3. the **palette** in which the character is drawn;
4. the **world** that drew it;
5. the **character** itself.

A dot that none of them colours keeps the colour of the active mode: automatic,
or the palette.

Two further rules (`read`):

- **Flash.** Games make a hit figure flash by giving it a palette with three
  equal levels. Painted colours would hide that, so they are drawn towards the
  grey of that level.
- **Ambiguous characters.** A plain character that a figure uses in two colours
  takes the colour that the same level has next to it, up to eight dots away in
  the same world.

## 6. Two eyes

Both eyes have to show one thing in one colour. A world that both eyes draw and
an object that both eyes show agree by themselves. Some games draw a separate
world for each eye. Then the right eye takes the layer colours of its left
partner, and characters that only the right picture has take the colour that the
left picture shows at the matching place, found by the distance between the two
pictures in each block of 8 by 8 dots. (`read`)

## 7. What we do

| Topic | Choice |
|---|---|
| Where | In the session. The machine only tells what drew each dot, and only when it is asked. |
| Saved states, movies, digests | None of this is in them. |
| Class | Tints, palettes and gradients are final presentation. Colours by origin and packs are informed presentation, refused in integrity mode (ADR-0043). |
| Default | The red of the console. If the player has a pack for the game, its colours. |
| Packs | The player's own files, read as they are ([ADR-0043](../../adr/0043-graphics-packs-and-content-overlays.md), amendment of 2026-12-25). |
| Not planned | Making packs: capture and import of paintings. |

## References

1. VBoyColor, <https://github.com/yuk27/VBoyColor>, commit
   `9d1e5178a913d7244cd8d9ae0c3054f79915fc62`, read on 2026-12-25:
   `docs/COLOR_PACKS.md`, `core/emu/vbgo_tiletrack.h`,
   `core/emu/ColorPackRenderer.{h,cpp}`, `core/emu/TileColorPack.{h,cpp}`,
   `core/emu/AutoColors.h`, `core/emu/ShadeColorizer.cpp`,
   `core/emu/DepthColors.h`.
2. `crates/top-vip/src/lib.rs` and `draw.rs`: the video chip.
