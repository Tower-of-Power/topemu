<!-- SPDX-License-Identifier: MPL-2.0 -->
# SH-4 instruction timing and exception priority (R-02)

[Instruction forms and timing](sh4-timing.tsv) · [Exception and interrupt sources](sh4-exceptions.tsv) · [Dreamcast research](README.md#processor)

Both files are UTF-8 TSV with a header. A dash means no applicable field.
A question mark means unverified. References give table number, printed
page and, for timing, row number in these editions of the Hitachi SH-4 manuals.

- **H** — Renesas, [SH7750, SH7750S, SH7750R Group User's Manual: Hardware](https://www.renesas.com/en/document/mah/sh7750-sh7750s-sh7750r-group-users-manual-hardware),
  R01UH0456EJ0702, rev. 7.02, 24 September 2013.
- **S** — Renesas, [SH-4 Software Manual](https://www.renesas.com/en/document/mas/sh-4-software-manual),
  REJ09B0318-0600, rev. 6.00, 13 September 2006.

`official` means high confidence for the **original SH7750**. H §8 p231
warns that timing varies by implementation. Applying it to the Dreamcast's
SH7091 is a working assumption ([U-5203](../../unknowns/U-5203-dc-sh7091-version-and-differences.md)).
No console measurements enter these tables.

## Decode comparison

Each timing row joins one encoding from S §A.1 tables A.2–A.23 pp410–422
to H §8.3 table 8.3 pp249–256 by instruction and operands. Match a word
with `(word & mask) == value`, then select the indicated FPSCR bit and value
(`PR0`, `PR1`, `SZ0`, `SZ1`). A dash needs no mode selection. SZ and PR
both set is reserved (S §6.3.2 p125, §7.1 p143). `Rb_BANK` selects banked
register 0–7. The `op` column names the corresponding
[decoder](../../../crates/top-sh7750/src/decode.rs) entry.

All 234 documented forms have a match. They reduce to 207 decoder entries
after merging the 11 double variants that share an arithmetic, comparison
or conversion opcode and the 16 paired FMOV variants of seven transfers.
The decoder defers precision and size selection. For example, the n and m
fields of double FADD (`Fnm0`) must select even registers, while a low
bit of one in a paired FMOV floating register field selects XD.
S §9.38 p287 heads the XD forms with PR. The table uses SZ for transfer
size as specified by S §6.3.2 p125, §9.37 p283 and H §6.6.2 pp196–197.
The pair holds two singles. In little-endian mode the manual prescribes
two 32-bit transfers for a double.

Two printed operand labels need care (high confidence from S §9.38 p287).

- S table A.15 p419 repeats DRn for the indexed load with bit 8 set.
  The bits and H row 227 select XDn.
- H row 229 prints the predecrement address as Rm. S table A.12 p418
  and §9.38 give Rn, with m selecting the XD source.

### The 4,096 words starting with F

Count words before applying mode restrictions. A lowercase letter below
stands for a hexadecimal digit. The counts follow from the cited masks.

| Words | Count | Interpretation | Evidence | Confidence |
|---|---:|---|---|---|
| Last digit 0–C or E | 3,584 | Binary arithmetic, compares, transfers and FMAC | S A.4 pp413–414, A.8 p416, A.10 p417, A.12 p418, A.15 p419 | official |
| Fn0D–Fn6D, Fn8D, Fn9D, FnED | 160 | Unary operations, FPUL transfers, constants and FIPR | S A.3 p411, A.4–A.6 pp414–415, A.21 p422 | official |
| FnAD, FnBD with n even | 16 | FCNVSD and FCNVDS | S A.5–A.6 pp414–415 | official |
| F1FD, F5FD, F9FD, FDFD, F3FD, FBFD | 6 | Four FTRV selections, FSCHG and FRCHG | S A.2 p410, A.4 p414 | official |
| FnFD with n even, Fn7D | 24 | Extra decoder entries FSCA and FSRRA. Neither manual supplies timings. | Decoder masks, U-5201, U-5203, U-5204 | unknown |
| `FxyF`, FnCD, FnDD, odd FnAD/FnBD, F7FD | 305 | No decoder entry. See FD conflict below. | S §5.6.2 pp107–110, U-5202 | unknown |
| FFFD | 1 | Illegal instruction even with FD set | H §5.6.2 pp172–175 | official |

**FD set.** H §5.6.2 pp174–175 and S §5.6.2 pp109–110 count every
F-prefix word except FFFD as an FPU instruction. They also include the
eight LDS/STS forms for FPUL and FPSCR (`official`). The FPU summaries (H §6.5 p193, S §6.5
p127) call the exception illegal. The dedicated descriptions and H table
5.2 p152 distinguish disable from illegal. Applying the explicit FD rule
to the 305 unmatched words predicts `0x800` or `0x820` in a slot. The
[CPU](../../../crates/top-sh7750/src/cpu.rs) instead rejects a failed
lookup before testing FD and raises `0x180` or `0x1A0` in a slot.

**Limit of that prediction.** H §5.6.2 pp172–173 and S §5.6.2 pp107–108
exclude undefined words other than FFFD from the guarantee for illegal
instructions. With FD clear there is no specified result for those words.
With FD set the broad disclaimer leaves the prefix rule to be checked on
silicon. [U-5202](../../unknowns/U-5202-dc-sh4-undefined-fpu-encodings.md)
covers both cases, odd double registers and unsupported modes.

## Reading the timing data

`issue` measures spacing to the next issue, `latency` time to a result, both
in core clocks. Branch latency runs to target fetch. Neither column includes
stalls or freezes. The [timing module](../../../crates/top-sh7750/src/timing.rs)
exposes the full per-op data table (`TIMING_TABLE`) and the 6×6 dual-issue
pairing matrix (`PAIRING_MATRIX`) as structured constants, with `timing::of`
providing O(1) lookup for the interpreter. The TSV additionally preserves
per-encoding forms and individual stage locks (H §8.3 pp242–244, 256–257,
`official`).

| Latency notation | Interpretation | Source | Confidence |
|---|---|---|---|
| `2\|1` | Conditional branch with nonzero or zero displacement respectively | H 8.3 pp256–257 notes 3–4 | official |
| `3-7` | Inclusive range, also used for lock durations | H 8.3 p250 rows 40–44 | official |
| `1/2` | Updated address register then transferred value, e.g. postincrement load | H 8.3 p256 note 2 | official |
| `2/2/4/4`, `4/4` | MAC gives Rm, Rn, MACH, MACL. Multiply gives the two MAC timing slots. | H 8.3 p257 notes 7–8 | official |
| `3/4` on FADD single | Result then FPSCR. For FCMP the first result is T. | H 8.3 pp255–256 note 2 | official |
| `7,8/9` | Double result in FR[n+1], FR[n], then FPSCR | H 8.3 p257 note 5 | official |
| `5,5,6,7/8` | FTRV writes FR[n] through FR[n+3] in ascending order, then FPSCR | H 8.3 p257 note 6 | official |

For example, double FDIV can issue in one clock, writes the two halves at
24 and 25 and updates FPSCR at 26. Its three locks show why another operation
can still stall. In `locks`, each comma-separated `stage@start+duration`
counts from the first decode cycle as 1 (H 8.3 pp255, 257, notes 10–12).
A zero latency such as register MOV still has an issue interval.

### Pairing and stages

A one allows a pair subject to dependencies and resource availability.
The row is the first instruction. MT includes compares and register MOV,
EX integer execution, BR direct branches, LS loads, stores and simple FP
operations, FE floating computation and CO instructions issued alone
(H §8.2 table 8.1 pp238–241, `official`).

| First | MT | EX | BR | LS | FE | CO | Source | Confidence |
|---|---:|---:|---:|---:|---:|---:|---|---|
| MT | 1 | 1 | 1 | 1 | 1 | 0 | H 8.2 p242 | official |
| EX | 1 | 0 | 1 | 1 | 1 | 0 | H 8.2 p242 | official |
| BR | 1 | 1 | 0 | 1 | 1 | 0 | H 8.2 p242 | official |
| LS | 1 | 1 | 1 | 0 | 1 | 0 | H 8.2 p242 | official |
| FE | 1 | 1 | 1 | 1 | 0 | 0 | H 8.2 p242 | official |
| CO | 0 | 0 | 0 | 0 | 0 | 0 | H 8.2 p242 | official |

`pattern` indexes H §8.1 figure 8.2 pp233–237. Every path starts with
fetch (I) and decode, issue and register read (D). The table groups paths
by stages used. Repeated and overlapping passes are drawn in the cited
figure. Stage count alone cannot predict issue rate.

| Pattern | Stages after I and D | Source | Confidence |
|---|---|---|---|
| 1, 4, 8, 9, 13, 30 | EX execution, NA without data memory, S write-back | H figs 8.1–8.2 pp232–235 | official |
| 2, 7, 10–12, 31 | EX, MA memory access, S. TAS.B also uses NA. | H figs 8.1–8.2 pp232–234, 236 | official |
| 3, 5–6, 20–23, 26–27 | SX special execution, NA or MA, S | H figs 8.1–8.2 pp232–233, 235 | official |
| 14–19, 24–25 | EX, NA or MA, S with SX work | H fig 8.2 pp234–235 | official |
| 28–29, 32–35 | EX, NA or MA, S with F1 use. Multiply and MAC can overlap their own f1 stages. | H fig 8.2 pp235–237 | official |
| 36, 38–40 | F1, F2, FS computation and write-back | H fig 8.2 pp236–237 | official |
| 37, 41 | F1, F2, FS with multicycle F3 for divide or square root | H fig 8.2 pp236–237 | official |
| 42–43 | F0, F1, F2, FS for inner product and transform | H fig 8.2 p237 | official |

### Adjacent instructions

Apply these to the relevant dependency, keeping issue and latency separate.
The numbers identify the exceptions under H table 8.3 on p257.

| # | Producer followed by consumer | Effect | Source | Confidence |
|---|---|---|---|---|
| 1 | FP computation → FMOV store or STS/STS.L from FPUL | Reduce latency by one | H p257 | official |
| 2 | Load → SHAD or SHLD using that shift count | Add one to load latency | H p257 | official |
| 3 | LS → double FP, FIPR or FTRV | Floor of three clocks in the table and figure, two in the prose | H pp243, 246, 257 | unknown (U-5204) |
| 4 | MAC/MUL/DMUL → STS.L from MACH or MACL | Five clocks | H p257 | official |
| 5 | Consecutive MAC/MUL/DMUL | Two clocks | H p257 | official |
| 6 | LDS to MACH or MACL → STS.L from MAC | Four clocks | H p257 | official |
| 7 | LDS to MACH or MACL → MAC/MUL/DMUL | One clock | H p257 | official |
| 8 | FSCHG or FRCHG → LS touching FP registers | No pairing | H p257 | official |
| 9 | Single FTRC → STS FPUL,Rn | One clock for this specific pair | H pp247, 257 | official |

## Selecting an exception

Use `event` as the key. Several events share a code. The following rules
are `official` for the SH7750.

1. For simultaneous requests the lowest `level` wins, then the lowest
   `order` where present (H §5.4 table 5.2 pp152–154). General exceptions
   across instructions follow program order even if detected out of order.
   The five decode events at (2,4) are mutually exclusive (H §5.5.2 pp156–157).
2. A reset takes the absolute target. User breaks take DBR when BRCR.UBDE
   is set, otherwise VBR+0x100 (H §5.4 p154 note 1). TRAPA puts the immediate
   times four in TRA separately from EXPEVT (S table A.23 p422).
3. Among maskable interrupts the **highest** `irq_priority` wins. A number
   is fixed. `IPRC.8` means bits 11–8 of IPRC, and likewise for each 4-bit
   field. These fields reset to zero, which masks the source. The chosen
   level must exceed SR.IMASK. Equal levels take the smallest `tie`, a
   relative rank assigned here. `tie_confidence` is `inferred-high` for
   this numeric encoding. The module and source order is official in H
   §19.2.4 table 19.5 pp832–835 (see also §19.3.1 pp835–836, §19.4.1 p843).
   For example, DMTE0 beats TUNI0 at equal levels despite its higher code.
4. Use only `IRL=v` with ICR.IRLM clear. Hexadecimal v gives level 15−v,
   with F idle. With IRLM set use the four independent active-low IRL0–3
   rows. The original part has fixed levels. IPRD on S/R and extra timer
   and DMA channels on R are outside this table (H §19.2.2 pp829–831,
   table 19.5 pp833–835).
5. In normal execution SR.BL holds maskable requests pending. NMI can bypass
   BL with ICR.NMIB set. An ordinary general exception with BL set takes the
   manual-reset path, with separate rules for user breaks (H §5.5.3 p158,
   §§19.2.1, 19.3.2 pp828, 837–838). Post-reset state remains
   [U-5200](../../unknowns/U-5200-dc-sh4-exception-while-blocked.md).
   A late flag change can give INTEVT zero (H §19.2.3 pp831–832).
   This is a race during acceptance and has no priority row of its own.

The [exception model](../../../crates/top-sh7750/src/exception.rs) exposes
these rows as structured data tables (`EXCEPTION_TABLE`, `INTERRUPT_TABLE`,
`IRL_ENCODED_TABLE`, `IRL_SEPARATE_TABLE`), including `semantics`
(`reset`, `re-execution`, `completion`) and `maskability` (`unmaskable`,
`reset-on-bl`, `masked-by-bl`, `bl-unless-nmib`, `bl-and-imask`), and the
[interrupt controller](../../../crates/top-sh7750/src/intc.rs) agrees on the
codes, priority pairs and tie order. The tables describe the processor.
Board routing is covered under [system bus](README.md#system-bus).
