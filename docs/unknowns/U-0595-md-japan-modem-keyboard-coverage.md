---
system: md
component: "Japanese modem input"
question: "What are the Ten Key Pad timings and which other clients or Japanese keyboards existed?"
impact: low
impact_note: "Japanese modem software"
filed_from: "MD keyboard survey on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0595 — Japanese Mega Modem keyboard coverage and Ten Key Pad timing

- **Question** — Beyond the documented Mega Anser Ten Key Pad, did any
  Japanese Mega Modem title use the keypad or a full-size keyboard? What
  are the keypad's physical settling time, reset behavior and exact
  labels for the two unverified command keys?
- **Why it matters** — Mega Anser is an evidenced native MD input target.
  Confusing the separate EXT modem and front controller attachment would
  misidentify compatible software.
- **What the references say** — [Sega's catalog](https://www.sega.jp/history/hard/megadrive/devices.html)
  lists Mega Anser's 24-key keypad and the Mega Modem's other software
  separately (official). [Plutiedev](https://plutiedev.com/ten-key-pad) gives
  the ten-byte polling sequence (single-source technical reference).
  [KtJ Dragon](https://ktjdragon.com/nb/misc/atari_megaanser) identifies the
  setup as port 1 for the keypad, port 2 for the printer and EXT for the modem
  (single-source for that assignment here). The [Sega Mega-CD header table](https://segaretro.org/images/archive/a/a5/20190509114738%21Mega-CD_Disc_Format_Specifications.pdf#page=22)
  reserves the ASCII category `K` (official) without identifying a product.
  [Sega’s launch-era interview](https://mdshock.com/2018/07/15/the-mega-drive-has-launched/)
  describes a network keyboard prototype in the January 1989 issue of
  *Beep!* (manufacturer statement in translation). Its connector, wire
  protocol and retail history are still open.
- **How it could be settled** — Check Game Toshokan, Pro Baseball VAN and
  modem title manuals or input probes for a positive peripheral reference.
  Capture all keypad states and first-read behavior on power-on and at
  progressively shorter TH/TR intervals. Check labels against a clear
  unit photo or the original manual.
- **Current implementation choice** — The ten-byte model is documented in
  the [MD I/O spec](../../crates/top-io/src/keyboard.rs). No new
  attachment or hack in this research change.
