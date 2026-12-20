#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Assemble synthetic DSPP fixtures from crates/top-dspp/src/lib.rs, section 1.

Each line emits one word, with optional labels and ';' comments. Operand
words follow their instruction on separate lines. The assembler encodes fields
explicitly because NUM_OPS=0 and the dynamic shift depend on runtime OP_MASK.

    op_mask 0
    alu 3 mult acc transfer 0 mult2
    imm_hi 2048
    imm_hi 2048
    addr 0x3fe
    sleep

alu COUNT A B ASEL BSEL [mult2] takes the raw two-bit COUNT field.
imm_hi takes the signed 13-bit field before the left shift, just like imm.
addr ADDRESS [indirect] [wb] emits a format D operand.
regs R1 [R2 [R3]] emits E or F in field order. Prefix @ to dereference and
suffix ! for write-back. The DSPP consumes the registers in reverse order.
branch MODE SELECT MASK TARGET exposes every Appendix I branch encoding.
"""

import argparse
from pathlib import Path
import re
import sys


CONTROL = {
    "nop": (0x8000, 0), "bac": (0x8080, 0), "rbase": (0x8100, 6),
    "rmap": (0x8180, 3), "rts": (0x8200, 0), "op_mask": (0x8280, 5),
    "sleep": (0x8380, 0), "jump": (0x8400, 10), "jsr": (0x8800, 10),
    "bfm": (0x8C00, 10), "movd": (0x9800, 10), "movi": (0x9C00, 10),
    "beq": (0xB400, 10), "bcs": (0xB800, 10), "bvc": (0xC400, 10),
    "bpl": (0xC800, 10), "bne": (0xD400, 10), "bcc": (0xD800, 10),
    "blt": (0xE000, 10), "ble": (0xE400, 10), "bge": (0xE800, 10),
    "bgt": (0xEC00, 10), "bhi": (0xF000, 10), "bls": (0xF400, 10),
    "bxs": (0xF800, 10), "bxc": (0xFC00, 10),
}
MUX = {name: index for index, name in enumerate(("acc", "alu1", "alu2", "mult"))}
ASEL = {name: index for index, name in enumerate((
    "transfer", "neg", "add", "addc", "sub", "subb", "inc", "dec",
    "logical", "not", "and", "nand", "or", "nor", "xor", "xnor",
))}
LABEL = re.compile(r"[a-z_][a-z_0-9]*")
REGISTER = re.compile(r"(@?)r([0-9]+)(!?)")


def field(token, bits, labels, signed=False):
    """Parse a number or label and range-check the encoded field."""
    value = labels[token] if token in labels else int(token, 0)
    lower = -(1 << (bits - 1)) if signed else 0
    upper = 1 << (bits - int(signed))
    if not lower <= value < upper:
        raise ValueError(f"{token} does not fit in the {bits}-bit field")
    return value & ((1 << bits) - 1)


def register(token):
    match = REGISTER.fullmatch(token)
    if not match:
        raise ValueError(f"invalid register {token!r}")
    indirect, index, writeback = match.groups()
    if int(index) > 15:
        raise ValueError(f"invalid register {token!r}")
    return int(index) | (16 if indirect else 0), bool(writeback)


def encode_regs(args):
    if not 1 <= len(args) <= 3:
        raise ValueError("regs expects one, two, or three registers")
    regs = [register(arg) for arg in args]
    word = sum(value << (5 * index) for index, (value, _) in enumerate(regs))
    writes = sum(wb for _, wb in regs)
    if writes > 1 or (len(regs) == 3 and writes):
        raise ValueError("write-back needs one marked register in format E")
    if len(regs) == 3:
        return word
    writeback = sum(wb << (11 + index) for index, (_, wb) in enumerate(regs))
    return 0xA000 | ((len(regs) - 1) << 10) | writeback | word


def encode_alu(args, labels):
    count, a, b, operation, shift, *extra = args
    if extra not in ([], ["mult2"]):
        raise ValueError("expected optional mult2 selector")
    return (
        (field(count, 2, labels) << 13)
        | (bool(extra) << 12)
        | (MUX[a] << 10)
        | (MUX[b] << 8)
        | (ASEL[operation] << 4)
        | field(shift, 4, labels)
    )


def encode(op, args, labels):
    if op in CONTROL:
        base, bits = CONTROL[op]
        if bits:
            (target,) = args
            return base | field(target, bits, labels)
        if args:
            raise ValueError(f"{op} takes no operands")
        return base
    if op in ("word", "imm", "imm_hi"):
        (value,) = args
        if op == "word":
            return field(value, 16, labels)
        base = 0xC000 if op == "imm" else 0xE000
        return base | field(value, 13, labels, signed=True)
    if op == "addr":
        target, *flags = args
        if len(set(flags)) != len(flags) or set(flags) - {"indirect", "wb"}:
            raise ValueError("addr flags are indirect and wb")
        return (0x8000 | field(target, 10, labels)
                | (("indirect" in flags) << 10) | (("wb" in flags) << 11))
    if op == "regs":
        return encode_regs(args)
    if op == "movreg":
        (target,) = args
        value, writeback = register(target)
        if writeback:
            raise ValueError("movreg does not take a write-back flag")
        return 0x9000 | value
    if op == "alu":
        return encode_alu(args, labels)
    if op == "branch":
        mode, select, mask, target = args
        mode = field(mode, 2, labels)
        if mode == 0:
            raise ValueError("branch mode must be 1, 2 or 3")
        return (0x8000 | (mode << 13) | (field(select, 1, labels) << 12)
                | (field(mask, 2, labels) << 10) | field(target, 10, labels))
    raise ValueError(f"unknown instruction or operand format {op!r}")


def assemble(source):
    """Return a list of encoded words, with forward label references resolved."""
    labels = {}
    pending = []
    for line_no, line in enumerate(source.splitlines(), 1):
        code = line.partition(";")[0].strip().lower()
        if ":" in code:
            label, _, code = code.partition(":")
            label = label.strip()
            if not LABEL.fullmatch(label) or label in labels:
                raise ValueError(f"line {line_no}: invalid or duplicate label {label!r}")
            labels[label] = len(pending)
        if code.strip():
            op, *args = code.replace(",", " ").split()
            pending.append((line_no, op, args))
    if len(pending) > 512:
        raise ValueError("program exceeds physical N-memory (512 words)")
    words = []
    for line_no, op, args in pending:
        try:
            words.append(encode(op, args, labels))
        except (ValueError, KeyError) as error:
            raise ValueError(f"line {line_no}: {op}: {error}") from error
    return words


def self_test():
    vectors = [
        ("start: rbase 63\nrmap 7\nop_mask 31\nsleep", [0x813F, 0x8187, 0x829F, 0x8380]),
        ("jump end\nbfm start\nstart: bac\nend: rts", [0x8403, 0x8C02, 0x8080, 0x8200]),
        ("branch 1 0 0 dest\nbranch 2 1 0 dest\nbge dest\ndest: nop",
         [0xA003, 0xD003, 0xE803, 0x8000]),
        ("alu 2 mult acc transfer 8 mult2\nimm -4096\nimm_hi 2048\nimm 31",
         [0x5C08, 0xD000, 0xE800, 0xC01F]),
        ("addr 0x3fe indirect wb\nregs @r1 r12!\nregs r1 @r2 @r15\nmovreg @r7",
         [0x8FFE, 0xB591, 0x7E41, 0x9017]),
        ("movi 0x200\naddr 0x7c\njsr 0x3ff\nword 0xffff",
         [0x9E00, 0x807C, 0x8BFF, 0xFFFF]),
    ]
    for source, expected in vectors:
        actual = assemble(source)
        if actual != expected:
            raise AssertionError(f"{source!r}: {actual!r} != {expected!r}")
    invalid = ["imm 4096", "addr 1024", "regs r1! r2!", "jump missing",
               "loop: nop\nloop: sleep", "branch 0 0 0 0", "movreg r16"]
    for source in invalid:
        try:
            assemble(source)
        except ValueError:
            continue
        raise AssertionError(f"invalid source accepted: {source!r}")
    print(f"DSPP assembler self-test passed ({len(vectors)} encoding vectors, "
          f"{len(invalid)} rejection vectors).")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", nargs="?", type=Path, help="assembly source (default: stdin)")
    parser.add_argument("--self-test", action="store_true", help="run synthetic encoding tests")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return
    try:
        source = args.source.read_text(encoding="utf-8") if args.source else sys.stdin.read()
        print(", ".join(f"0x{word:04x}" for word in assemble(source)))
    except (OSError, ValueError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
