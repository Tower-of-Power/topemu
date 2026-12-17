<!-- SPDX-License-Identifier: MPL-2.0 -->
# MAME NGPC vector producer

The `mame-ngpc-v1` TLCS-900/H vector suite ([format](../specs/CPU-VECTOR-FORMAT.md))
is captured from one specific MAME executable. This page pins that build, says
how to obtain it again and how to regenerate and verify the suite. MAME is used
only as an **oracle** that produces data. Nothing from MAME is linked into
TopEmu or copied into the repository.

## Pin

| Item | Value |
|---|---|
| Executable | member `usr/lib/mame/mame` of the Arch Linux package `mame` 0.289-1 (x86_64) |
| Executable SHA-256 | `fcb54790e1837ed653020dc25a4e51d9ba7288d789cf556299d5d4d2cf2f3bc1` |
| `mame -version` | `0.289 (mame0289-dirty)` |
| Package archive | <https://archive.archlinux.org/packages/m/mame/mame-0.289-1-x86_64.pkg.tar.zst> (94 434 483 bytes, with a detached `.sig` next to it) |
| Package build | 2026-07-31T06:25:03Z, packager Antonio Rojas (`pacman -Qi mame`; size from the archive's HTTP `content-length`) |
| Patches applied by this project | none |
| MAME-for-ai | not used by the generator |
| Capture script | `tools/tlcs900h_mame.lua`, SHA-256 `0f1019722da0f4f2022e67e8b82a5260605f083af30c07639b371ed547973750` |
| Reference BIOS | NGPC World (En,Ja), 65 536 bytes, SHA-1 `edc13192054a59be49c6d55f83b70e2510968e86` |

How the pin was established (2026-12-17, #996):

- The pinned digest equals `/usr/lib/mame/mame` on the generating workstation,
  which `pacman -Q mame` reports as `0.289-1` and `pacman -Qkk mame` reports
  with no altered files. The distribution therefore built and shipped exactly
  these bytes. The `-dirty` suffix is part of that package's version string,
  not a patch by this project.
- The seed run drove this executable directly (`tools/generate_tlcs900h_vectors.py`
  runs `mame ngpc ... -autoboot_script tools/tlcs900h_mame.lua`). The MAME-for-ai
  harness (`github.com/paulomanrique/mame-for-ai`, HEAD `38d342ae00aeed50494d00697b8ca14d56c7bdc1` on 2026-12-17)
  is an MCP wrapper around the same packaged MAME, was not part of the
  capture, and is recorded as `null` in the provenance rather than guessed.
- Re-running the unchanged generator against this executable reproduced the
  committed seed bodies byte for byte. Only the header gained the build fields.
- The package archive checksum was not recorded: the 94 MB archive was not
  downloaded for this pin. The executable SHA-256 above is the authority.

The vector header carries the same facts under `provenance.options.build`
(`distribution`, `package_archive`, `package_member`, `package_build_date`,
`patches`, `mame_for_ai`, `recipe`) and `provenance.options.lua_sha256`.
The generator also refuses to run if `mame -version` differs from the pin.

## Obtain the executable

On Arch Linux, `pacman -Q mame` must print `mame 0.289-1`. A later upgrade
replaces the file and the digest check below will fail. In that case, or on any
other machine, extract the pinned member from the archive:

```sh
set -e   # stop before the cleanup if the digest check fails
mkdir -p "$HOME/.cache/mame-ngpc-0.289" && cd "$HOME/.cache/mame-ngpc-0.289"
base=https://archive.archlinux.org/packages/m/mame
curl --fail --location -O "$base/mame-0.289-1-x86_64.pkg.tar.zst" \
     -O "$base/mame-0.289-1-x86_64.pkg.tar.zst.sig"
# Optional: gpg --verify mame-0.289-1-x86_64.pkg.tar.zst.sig (archlinux-keyring)
bsdtar -xOf mame-0.289-1-x86_64.pkg.tar.zst usr/lib/mame/mame > mame
chmod +x mame
echo 'fcb54790e1837ed653020dc25a4e51d9ba7288d789cf556299d5d4d2cf2f3bc1  mame' | sha256sum --strict -c -
./mame -version   # 0.289 (mame0289-dirty)
rm mame-0.289-1-x86_64.pkg.tar.zst mame-0.289-1-x86_64.pkg.tar.zst.sig
```

`bsdtar` (libarchive) must be installed with zstd support. The digest identifies the MAME code only. The executable links the system
libraries named in the package's `depends` (expat, flac, fontconfig, libgcc,
glibc, libglvnd, libjpeg-turbo, libpulse, libstdc++, libutf8proc, libx11,
libxi, lua, portaudio, portmidi, pugixml, qt6-base, sdl2, sdl2_ttf, sqlite,
zlib, zstd); install them on a non-Arch host. The run is headless (`-video none
-sound none`) and opens no window.

## Regenerate and verify

```sh
export TOP_CORPUS_DIR=...   # private corpus root, outside the repository
export MAME_BIN="$HOME/.cache/mame-ngpc-0.289/mame"   # or /usr/lib/mame/mame
export NGPC_BIOS=...        # raw 64 KiB NGPC BIOS, SHA-1 above
python3 tools/generate_tlcs900h_vectors.py
(cd "$TOP_CORPUS_DIR/oracles/tlcs900h" && sha256sum --check "$OLDPWD/corpus/oracles/tlcs900h.sha256")
```

The generator verifies the executable SHA-256, `mame -version` and the BIOS
SHA-1 before it captures anything. Its output is deterministic: repeated runs produced identical bytes.

If the executable ever has to change, that is a new suite version (a new
`mame-ngpc-v2.jsonl` with its own manifest row), not an in-place update of
this pin.
