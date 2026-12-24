<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0074 — Screen overlay: a user image over the picture

- Status: Accepted, 2026-12-24, by the architecture guardian under the owner's
  delegation
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: #3316; [ADR-0005](0005-presentation-enhancement-integrity.md) §8;
  [ADR-0006](0006-frontend-core-contract-and-video-backends.md) §3.4;
  [ADR-0043](0043-graphics-packs-and-content-overlays.md);
  [ADR-0047](0047-magnavox-odyssey-family.md);
  [ADR-0066](0066-content-identity-and-media-list.md) §2.4;
  the [Odyssey plan](../research/odyssey/plan.md), decision D11 and ticket T15

## Context

The games of the Magnavox Odyssey (1972) were played with a translucent
printed sheet on the television. The console draws a few white shapes on a
dark background, and the sheet is the playing field. Without it a player sees
squares that mean nothing.

The desktop has no way to put an image over the machine picture. The overlays
of ADR-0043 replace content that the guest reads. The picture of the on-screen
keypad sits above the keys, not over the game.

## Decision

1. **Name.** The feature is the *screen overlay*: "Screen overlay" in the
   interface, `screen_overlay` in code and settings. The overlays of ADR-0043
   stay *content overlays*. One image is a *sheet*.
2. **The player supplies it.** The program ships no sheet, no scan and no
   tracing of one. It refers to the file where it lies and never copies, hashes
   or sends it. Version 1 reads PNG only, and says so in the file dialog and in
   the error text.
3. **Final presentation.** The overlay is final presentation in the sense of
   ADR-0005 §8: a function of the finished picture alone. It is not in a
   savestate, a movie or a digest. These read the source frame, and so never
   see it: a native screenshot, the picture of a save slot, the debugger, the
   frames of the compare view, and the light a light gun or rifle sees. A real
   sheet does dim what a rifle sees. Leaving that out is a simplification.
4. **Any family.** An entry of any family can have overlays. No machine crate
   and nothing in `top-core` knows about them.
5. **Settings.** They live in the game's own options, under the key of
   ADR-0066. A slot `n` is 1 to 8, because one Odyssey card serves several
   games and each game has a sheet.

   | Option | Value | Default |
   |---|---|---|
   | `screen_overlay` | the slot shown | absent: nothing is drawn |
   | `screen_overlay.n` | the path of the file | absent |
   | `screen_overlay.n.place` | left, top, width and height, in thousandths of the picture | `0 0 1000 1000` |
   | `screen_overlay.n.opacity` | percent | 100 |
   | `screen_overlay.n.room` | room light, percent | 35 |

6. **Two terms.** With `picture` and `sheet` on the encoded values from 0 to 1,
   and `a` the alpha of the file times the opacity:

   ```text
   out = picture * lerp(1, sheet, a)  +  sheet * a * room
   ```

   The first term is the light of the tube through the film. The second is the
   film lit from the front by the room. The first alone would hide the playing
   field wherever the picture is black. Ordinary alpha blending would cover the
   picture: a white shape under a red area would not shine red. Each channel
   stops at full brightness.
7. **Two passes.** The first term is a new blend of the graphics backends,
   `Blend::Multiply`: `dst * (src + 1 - src.a)` with a premultiplied source.
   The second is the existing `Blend::Premultiplied` with the alpha of the
   vertices at zero, which adds. Every other draw keeps its blend.
8. **Where.** The presenter draws the sheet after the picture and its shader
   and before the interface. The place is relative to the rectangle of the
   picture, after aspect, scaling and rotation, and never to the window. The
   sheet is cut at that rectangle. So every scaling mode, full screen and the
   two sides of a split screen need no case of their own. Each side shows the
   overlay of its own game. The debugger's palette preview shows none.

## Consequences

- With no overlay chosen nothing is drawn, and every picture stays byte-equal.
- Savestate identity, determinism and the speed of the machine: none.
- An overlay costs two textured rectangles in each presented frame.
- A backend added later has to implement `Multiply` and pass the film scene.

Not in version 1: other file formats, the separate windows of linked
handhelds, setting an overlay from the library without a running game, and a
default place per family.

## Alternatives considered

- **Alpha blending.** It covers the picture and makes dark areas glow.
- **Multiplication alone.** The sheet disappears on a black picture.
- **Blending into the source frame.** The sheet would have the resolution of
  the machine, pass through the shader, and reach screenshots and tools.
- **The interface toolkit's images.** They have one blend, `Premultiplied`.
- **One blend with both terms.** Fixed-function blending has one source colour
  and one alpha. It cannot carry both terms in one pass.

## Acceptance tests

- `film_scene` in `top-gfx`: over black the sheet shows at the room light, over
  white it shows at full colour, and an area with no film changes nothing.
- SDL and GL give the bytes of the reference where the arithmetic has no
  fraction (`FILM_EXACT`). In between (`FILM_ROUNDED`) they may differ by 1
  level of 255 in each pass, because graphics drivers round a blend themselves.
  A sheet is two passes, so the tolerance of a test is 2 levels per channel.
  The reference renderer is exact: a test on it has a tolerance of 0.
- The sheet covers the right pixels with fitted and integer scaling, with a
  rotated picture, and on both sides of a split screen.
- A white square under a red area comes out red, and a native screenshot is
  the same with and without a sheet.
- With no overlay chosen the existing golden pictures do not change.

## Unverified and open questions

- Each game had its sheet in two sizes, for different televisions. No source we
  have gives those sizes or the part of the picture a sheet covered.
  So the sheet starts on the whole picture, and the player moves it.
- How bright a real sheet was in a lit room was not measured. The default room
  light of 35 percent is a choice.
- The hardware renderers behind SDL were not compared with the reference. The
  test runs SDL's software renderer.
