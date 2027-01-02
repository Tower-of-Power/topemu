# Compatibility

These tables describe automated observations, not a complete catalogue of supported games.
Titles identify the exact editions tested; the SHA-1 column shows the first 12 hexadecimal characters of each input hash in the historical MD table; 32X uses full hashes.
No ROM data, captures, private indexes or local library paths are published.

| System | Results |
| --- | --- |
| Mega Drive / Genesis | [USA and Aftermarket sweep](mega-drive.md) |
| 32X | [Retail regional-edition sweep](32x.md) |
| Mega CD / Sega CD | [No sweep yet](mega-cd.md) |
| Master System | [No sweep yet](master-system.md) |
| Game Gear | [No sweep yet](game-gear.md) |
| NES / Famicom / Famicom Disk System | [No sweep yet](nes.md) |
| Super Nintendo / Super Famicom | [No sweep yet](snes.md) |
| PlayStation | [No sweep yet](playstation.md) |
| Saturn | [No-disc BIOS observations](saturn.md) |
| Dreamcast | [No sweep yet](dreamcast.md) |
| Virtual Boy | [No sweep yet](virtual-boy.md) |
| Nintendo 64 | [No sweep yet](nintendo-64.md) |
| Atari 2600 | [Comparison with the Stella core](atari-2600.md) |
| Atari 5200 | [No sweep yet](atari-5200.md) |
| Atari 7800 | [No sweep yet](atari-7800.md) |
| Atari Lynx | [No sweep yet](atari-lynx.md) |
| Game Boy Advance | [No sweep yet](gba.md) |
| Neo Geo Pocket / Pocket Color | [No sweep yet](neo-geo-pocket.md) |
| Neo Geo (AES / MVS) | [No sweep yet; per-revision qualification](neo-geo.md) |
| ColecoVision | [No sweep yet](coleco.md) |
| Mattel Intellivision | [No sweep yet](intellivision.md) |
| Tiger Game.com | [No sweep yet](gamecom.md) |
| Fairchild Channel F | [No sweep yet](channelf.md) |
| Magnavox Odyssey (1972) | [Does not apply: no programs](magnavox-odyssey.md) |
| Apple Pippin | [No sweep yet](pippin.md) |
| FM Towns Marty | [No sweep yet](marty.md) |

“Runs” means the game ran 2,700 automated fields (~45 s) with a picture and audio.
It does **not** mean it is fully playable or verified. The sweep uses scripted input;
it can miss later failures or flag a legitimate menu, pause or transition.
Audio detection does not establish that the sound is correct.

The Mega Drive results use build `fec6b405`, early NTSC, with no initial save.
This snapshot is **stale** and will be regenerated after the current fixes.
Statuses preserve that build's primary classification even where later control runs
show an input-sensitive flag. Only the USA and Aftermarket sets listed here were swept.

| Status | Meaning |
| --- | --- |
| Runs | Completed the budget with picture and audio; sweep class `hypotheses` or `ok`. |
| Stops (VDP) | Execution stopped on a device condition. |
| Stuck at boot | Automated stuck-loop detector and Start probe flagged the run; it may already have reached a menu. |
| No picture | No non-backdrop picture was detected during the run. |
| Black screen | Picture appeared, followed by a sustained backdrop-only tail. |
| Load error | The input could not be loaded; no execution occurred. |
| Needs board profile | Loader needs additional cartridge hardware information. |
| Not run | Skipped without a retained executed result. |

Notes list registered hacks needed by the strict replay, including on failing runs,
and link problem classes to their tracking issues. `HACK-0004`, `HACK-0006` and
`HACK-0009` correspond to `U-0292`, `U-0109` and `U-0003` in this historical report;
see the [hack ledger](../hacks/). reference 369 links identify input-sensitive black flags
cleared by idle controls, not confirmed fixes or new playability results.

To regenerate this snapshot from the private local journals, run from the repository root:

```sh
python3 -I tools/compat-sweep/render-compat.py \
  --build fec6b405 \
  --set USA "$HOME/.cache/top-compat/full-usa-fec6b405/results.jsonl" \
    "$HOME/.cache/top-compat/full-usa-fec6b405/private-index.jsonl" \
  --set Aftermarket "$HOME/.cache/top-compat/full-aftermarket-fec6b405/results.jsonl" \
    "$HOME/.cache/top-compat/full-aftermarket-fec6b405/private-index.jsonl" \
  --output docs/compatibility/mega-drive.md
```

The generator uses only Python's standard library. Repeat `--set LABEL RESULTS PRIVATE_INDEX`
for more inputs. Duplicate hashes produce one row, with all set memberships; counts
within each set are distinct hashes, and the total counts each hash once. A real result
wins over a duplicate skip; conflicting real results fail instead of silently choosing one.
Aliases use the alphabetically first indexed title. Unknown classes or replay hypotheses
also fail so their public labels can be reviewed. Update the documented budget and
historical mappings when adapting the generator to a new sweep configuration.

## 32X evidence states

The [32X table](32x.md) uses `nothing`, `loads` and `intro`, independent of
its observed failure classes. `nothing` means no spatially varying native
picture; `loads` means an image signal. `intro` additionally requires a native
picture change after Start that is absent from a control omitting that press.
The six-field Start presses begin at input fields 300 and 900, with a 60-field
response window each. Controls branch from the same RAM-only savestate
immediately before each press; the main branch continues after restoration. Automatic animation alone cannot establish intro.

These are automated evidence labels; they do not prove a correct title screen,
menu, gameplay, audio, or playability. The sweep never claims ingame or higher.
The normal pass runs 1,200 fields without an input response, or up to 1,800
with one, and records both adapter boot hypotheses
when fired. A separate strict probe records its first stop within 60 fields with hypotheses
disabled. Up to three cartridges run concurrently; observed fields per host
second include probe and capture overhead. A host deadline is labelled
`timeout (host)` and preserves only prior checkpoint evidence. The per-cartridge CRC32/MD5/SHA-1/size index and captures stay private.
See [the runner documentation](../../tools/compat-sweep/README.md#32x-cartridges)
for reproduction and report details.

## Owner-verified results

No owner-verified results recorded yet. Future entries should identify the tested
edition/hash, build, progress reached, input method and observed picture/audio issues.

## Neo Geo per-revision qualification report

The Neo Geo compatibility table ([`neo-geo.md`](neo-geo.md)) and machine-readable
system labels ([`neo-geo-labels.json`](neo-geo-labels.json)) are generated from
I-NG-QUAL outputs rather than a compatibility sweep. Regenerate them with
`python3 -I tools/neogeo_compat.py generate` (or verify freshness with `check`).
