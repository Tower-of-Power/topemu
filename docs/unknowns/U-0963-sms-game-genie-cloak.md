---
system: sms
component: "Game Genie codes"
question: "What rule checks the cloak digit, and does the device reject a mismatch?"
impact: low
impact_note: "a typo'd compare group is accepted silently"
---
# U-0963 — Master System / Game Gear Game Genie cloak digit

**Question.** What is the exact rule the 8-bit Game Genie uses to check
digit `H` (the middle digit of the third group) of a nine-digit code,
and does a real device reject a code whose check digit does not match?

**Why it matters.** The cheats panel validates user-entered codes. If
the rule were enforced wrongly, real published codes would be refused;
if it is not enforced at all, a typo in the compare group is accepted
and a patch silently targets the wrong compare byte.

**What the references say.** The SMS Power development wiki ("Game
Genie", indexed text retrieved 2026-12-13, medium confidence) gives
the address formula and a `cloak = ((code >> 8) ^ (code >> 4)) & 0xf`
term feeding a "reference" value, but the retrieved text is truncated
mid-formula. Pan Docs ("Gamegenie/Shark Cheats", high confidence for
the Game Boy device) describes the digit only as an unknown checksum.
A hobbyist write-up of the Game Boy variant states the check nibble
equals the compare high nibble XOR 0x8 (low confidence, and the Game
Boy and Master System devices may differ).

**How it could be settled.** Recover the full SMS Power page or
Maxim's `par.txt` when reachable, and cross-check every published
Master System / Game Gear code in the games index against the
candidate rules. Real-hardware entry of a deliberately miscoded check
digit settles the rejection behaviour.

**Current implementation choice.** `top-cheats` parses digit `H` but
does not enforce any rule; the compare byte is decoded from digits
`G` and `I` per the formula both sources agree on.
