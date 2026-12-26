# Mega LD replay check

[ADR-0017 T3](../adr/0017-mega-ld-composition.md#consequences-and-known-risks)
targets a scripted segment of US *Pyramid Patrol*. The
[runtime test](../../crates/top-runtime/src/mld/tests/t3.rs) measures response
to input and reproducibility across a portable save. Retail qualification is
pending.

## Owner-media run

Use a machine with a verified US Sega PAC BIOS and a US Mega LD MMI. Set
`TOP_MLD_BIOS` and `TOP_MLD_MMI` to their paths. Use a disk-backed temporary
directory with space for the uncompressed members if the archive is deflated.
The test starts on the first side with default settings and fresh backup RAM.
It keeps the portable state in memory and never writes a player save.
As on the desktop, a Japanese region tag selects a different board and
conflicts with this run. An absent or unrecognized tag falls back to the
selected US profile and prints a reminder to verify the release by hash.

Set `TOP_MLD_BOOT` to a JSON array of `[field count, held buttons]` pairs for
the first pad. Each pair replaces the whole pad. Use the host button names
from [Button](../../crates/top-runtime/src/input.rs). Host Y, B and A map to
Mega Drive A, B and C. Use `[]` to probe immediately. A boot script can use
up to 3,599 fields.

The following example waits 300 fields, holds Start for four, then releases
it for 120. These timings only illustrate the syntax. Choose the prefix from
observed play so that the probe starts in gameplay.

```sh
TOP_MLD_BOOT='[[300,[]],[4,["Start"]],[120,[]]]' \
  cargo test --release -p top-runtime --lib mld::tests::t3::us_mega_ld_replay \
  -- --ignored --exact --nocapture
```

## Reading the result

1. Two sessions run the same boot script and must agree at every checkpoint.
   One then holds Right for 30 fields and Left for 30, repeating, with B held
   for the first five fields of each 15. The other releases all buttons.
   A different resolved RGB digest or different PCM samples must appear by
   field 3,600 from power-on. A change to the pad latch alone cannot pass.
2. The responding session saves at that cut, restarts the input pattern and
   runs 600 more fields. A fresh session with a cold picture cache loads the
   file, checks the cut and state hash, and repeats those inputs. Both runs
   must request LaserDisc video during the segment.
3. Every field must match in cut, state hash, MLD1, AUD1, resolved RGB digest
   and delivered stereo samples. A missing track, decode fault or stopped
   field fails the run. The one-time host notice for a 32X search is
   independent of the emulated state and can occur on just one pass.

Record the commit, printed BIOS and ordered-set hashes, boot script, first
response field and endpoint checkpoints. Confirm separately that the hashes
identify the target release and that the observed response is in gameplay.
A menu can respond to input too. Keep media, captures and saves private.

CI runs the same comparison over a short authored fixture with a pad-controlled
tone and synthetic disc video. A second fixture ignores the pad and must time
out even though its machine state changes. The owner-media test is ignored
unless selected explicitly.
