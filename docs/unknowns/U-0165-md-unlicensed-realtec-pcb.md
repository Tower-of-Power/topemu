---
system: md
component: "Unlicensed mappers"
question: "Which bits and which 8 KiB boot slice do Realtec and the other unlicensed families use on the PCB?"
impact: medium
impact_note: each family boots from a different slice
---
# U-0165 — Realtec and other unlicensed cartridge PCB maps

- System: `md`
- Component: Unlicensed mappers
- Impact: **medium** — each family boots from a different slice and latch
- Source keys: Genesis-Plus-GX `mapper_realtec_*` and the multicart handlers; PicoDrive `carthw_realtec_*` and the SF/Radica handlers (`single-source`). Related: U-0017.

## Question

On the real PCBs, which address and data bits form the Realtec, Radica, X-in-1, 1800-in-1, Golden Mega, WD1601 and SF-001/002/004 latches, what do they return on a read, and which 8 KiB is the Realtec boot slice?

## Why it matters

Genesis Plus GX copies the 8 KiB at file offset `$7E000` eight times and maps that after the image. PicoDrive copies the last 8 KiB of the loaded image. Those are the same bytes only when the image is exactly `$80000` long. Genesis Plus GX also pulses a CPU-only reset on the first read of `$100` and marks that pulse as unconfirmed. The two Realtec register models use different fields. The other families in the cartridge spec are the same kind of single-emulator map.

## What the references say

- **Genesis Plus GX** — file offset `$7E000`, one-shot D0 lock, two force bits, provisional `/VRES` pulse (`single-source`).
- **PicoDrive** — last 8 KiB, live span/base update (`single-source`).
- **No PCB trace** was available for this review (`unknown`). U-0017 still covers protection devices whose response is only an emulator stand-in.

## How it could be settled

Capture pins and decoded read masks on one board of each family, before and after reset, including a zero span and an out-of-range base. Compare the boot window with a known 8 KiB tag at `$7E000` and another tag in the last 8 KiB.

## Current implementation choice

- The Realtec span profile maps the repeated boot slice when the selected
  span is zero or extends beyond the loaded image.
- The Realtec pin profile omits the reference's unconfirmed CPU-only reset
  pulse on the first read of `$100`. Reads sample the boot slice without an
  output change.
- The loader never infers these boards. The Cartridge board menu offers each
  model by name, so an image can be tried on it.
