<!-- SPDX-License-Identifier: MPL-2.0 -->
# 3DO boot components: disc survey

- **Date:** 2026-12-23
- **Tracking:** [#905](https://github.com/Tower-of-Power/topemu/issues/905), cut T2 of the [design note](tdo-open-firmware.md). Results are used by the [boot specification](../specs/3do-open-firmware-boot.md).
- **Status:** complete for the 623 dumps in the maintainer's private set.

**Provenance.** The author has read archived vendor source and must not implement the open ROM. No title, file name, disc content or address inside a kernel image is recorded here. Discs are named by the SHA-1 of the dump's data. Kernels are named by the first 10 digits of the SHA-1 of the stored image.

## Method

- **Static:** the volume label, the boot record table and the two system components were read from the start of each dump.
- **Runs:** one image of each distinct kernel was run alone in a small ARM interpreter written for this survey, for 3 million instructions. All components were in place, with an 11-slot stub service table at `0x200`. Memory size and the line counter had plausible values, and other device reads returned 0.
- **Limits:** no console ROM and no emulator core was used. No kernel reached the start of its operator within the limit. A run therefore shows the kernel's first steps, not that a disc boots.

## Label and record table

All 623 dumps were read, and 622 of them have a label. No two dumps are the same.

| Item | Result |
| --- | --- |
| Label position | First block of track 1, in all 622 |
| Volume flags | 0 in all 622. No disc is marked as a data disc |
| Tracks | One, in all 622 |
| Table terminator | Present, in all 622 |
| Records `0x07`, `0x0D`, `0x02` | On every disc |
| Records `0x05`, `0x0C` | 621 discs |
| Record `0x10` (helper code) | 619 discs |
| Record `0x0F` only (old form) | 3 discs |
| Record `0x14` (splash picture) | 166 discs |
| Record `0x17` (device permissions) | None |

One dump has no label: `f4b71c242d7fd92c1e2358c7e7fa9f0de5cf421f`. The three old-form discs are `fa146deb9afab1676ce3f835e0a2f073e03710d7`, `52669e4457942429613d63e9756dd04b8549bd26` and `51bd310e28dd2ccfaad853d03777332da864ffd3`.

## Kernels

Nine kernel images cover all 622 discs.

| Version in header | Version in record | Image | Discs | Relocatable | R6 and R7 it accepts | Calls the helper code through R8 |
| --- | --- | --- | --- | --- | --- | --- |
| 0.0 (empty) | 0.16 | `da45cdd114` | 66 | No | `0x100`, label | No |
| 0.0 (empty) | 0.16 | `05fe81deec` | 2 | No | `0x100`, label | No |
| 20.20 | 0.16 | `60932f98a4` | 1 | No | `0x100`, label | Yes |
| 20.21 | 0.16 | `b18e947f80` | 56 | No | `0x100`, label | Yes |
| 21.10 | 0.16 | `a3a3a4d9a5` | 191 | No | `0x100`, label | No |
| 23.10 | 23.10 | `1ace650d45` | 94 | Yes | `0x100`, label | Yes |
| 23.10 | 23.10 | `fc232611d3` | 1 | Yes | `0x100`, label | Yes |
| 24.225 | 24.225 | `1c919c6006` | 210 | Yes | `0x101`, boot data | Yes |
| 24.226 | 24.226 | `0aea606021` | 1 | Yes | `0x101`, boot data | Yes |

Seen in every run:

- The image unpacks itself in place, and needs a valid stack in R13 to do so.
- It wrote nothing between `0x200` and `0xC000`, apart from the stack that the run gave it.
- It sets both video gates in `MCTL`, keeps the other bits, and does not write the display list pointer.
- 24.225 leaves the volume name out when entered with `0x100`. The images `05fe81deec`, 20.20 and 23.10 (`fc232611d3`) were also entered with `0x101`, and leave it out then.

"No" in the last column means that the kernel did not enter the helper code during the run. All three old-form discs carry kernel 0.0, the same image as 63 discs with record `0x10`.

Load addresses stored in front of the files, in the order kernel, operator, filesystem, helper code:

| Kernels | Addresses | Discs |
| --- | --- | --- |
| Not relocatable | `0x10000`, `0x20000`, `0x28000`, `0x1E000` | 316 (three without helper code) |
| Relocatable | `0x18000`, `0x28000`, `0x38000`, `0x14000` | 306 |

The runs used these addresses.

## ROM kernels in the firmware pool

A record table with the ROM-side layout was searched for in the 13 pooled images. Only the FZ-10E Anvil image (SHA-256 `bf83957563970804…`) and its patched variant have one. It lists a kernel for titles with version 22.10. On that model stock therefore replaces the kernel of every disc whose record says 0.16, which is 316 of 622.

No table was found in the other images. Either they hold no replacement kernel or they store it in another form. This is not a proof of the first.

## Classes for the go or no-go decision

Classes are those of the boot specification, §11.

| Class | Discs |
| --- | --- |
| Own kernel, relocatable, record `0x10` | 306 |
| Own kernel, fixed address, record `0x10` | 313 |
| Old helper form only | 3 |
| Needs ROM files, the second ROM or a ROM kernel | Not visible in static data. Not counted |
