#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Small assembler for Atari Jaguar GPU (JRISC) code.

Encodings come from the shared Jaguar RISC decoder in
crates/top-jrisc/src/decode.rs and crates/top-jrisc/src/alu.rs.
"""

from __future__ import annotations

import argparse
import pathlib
import re
import struct
import sys

# Condition codes for JUMP / JR (crates/top-jrisc/src/alu.rs::condition).
CONDITIONS: dict[str, int] = {
    "t": 0,
    "ne": 1,
    "nz": 1,
    "eq": 2,
    "z": 2,
    "cc": 4,
    "hs": 4,
    "hi": 5,
    "cs": 8,
    "lo": 8,
    "pl": 20,
    "gt": 21,
    "mi": 24,
}

# Two-register instructions: op rS, rD (a = S, b = D).
RR_OPS: dict[str, int] = {
    "add": 0,
    "addc": 1,
    "sub": 4,
    "subc": 5,
    "and": 9,
    "or": 10,
    "xor": 11,
    "mult": 16,
    "imult": 17,
    "imultn": 18,
    "imacn": 20,
    "div": 21,
    "sh": 23,
    "sha": 26,
    "ror": 28,
    "cmp": 30,
    "move": 34,
    "moveta": 36,
    "movefa": 37,
    "mtoi": 55,
    "normi": 56,
}

# Single-register instructions: op rD (a = 0, b = D).
R_OPS: dict[str, int] = {
    "neg": 8,
    "not": 12,
    "resmac": 19,
    "abs": 22,
    "sat8": 32,
    "sat16": 33,
    "sat24": 62,
}

# Quick 1..=32 instructions (a = 0 encodes 32): op #n, rD.
QUICK_OPS: dict[str, int] = {
    "addq": 2,
    "addqt": 3,
    "subq": 6,
    "subqt": 7,
    "shrq": 25,
    "sharq": 27,
    "rorq": 29,
}

# Unsigned 0..=31 immediate instructions: op #n, rD.
U5_OPS: dict[str, int] = {
    "btst": 13,
    "bset": 14,
    "bclr": 15,
    "moveq": 35,
}

# Indirect loads: op (rS), rD (a = S, b = D).
LOAD_OPS: dict[str, int] = {
    "loadb": 39,
    "loadw": 40,
    "load": 41,
    "loadp": 42,
}

# Indirect stores: op rD, (rS) (a = S, b = D).
STORE_OPS: dict[str, int] = {
    "storeb": 45,
    "storew": 46,
    "store": 47,
    "storep": 48,
}

REG_RE = re.compile(r"^r([0-9]+)$", re.IGNORECASE)
IDENT_RE = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*$")


class AsmError(Exception):
    """Raised on syntax, range or symbol errors."""


def strip_comment(line: str) -> str:
    for mark in (";", "|"):
        idx = line.find(mark)
        if idx != -1:
            line = line[:idx]
    return line.strip()


def split_operands(text: str) -> list[str]:
    if not text.strip():
        return []
    return [part.strip() for part in text.split(",")]


def parse_reg(token: str) -> int:
    m = REG_RE.match(token.strip())
    if not m:
        raise AsmError(f"expected register, got {token!r}")
    num = int(m.group(1))
    if not 0 <= num <= 31:
        raise AsmError(f"register out of range: {token!r}")
    return num


def parse_ind_reg(token: str) -> int:
    tok = token.strip()
    if not (tok.startswith("(") and tok.endswith(")")):
        raise AsmError(f"expected indirect register (rN), got {token!r}")
    return parse_reg(tok[1:-1])


def eval_expr(expr: str, symbols: dict[str, int]) -> int:
    """Evaluate a simple constant expression (+, -, unary -, hex $/0x, symbols)."""
    s = expr.strip()
    if s.startswith("#"):
        s = s[1:].strip()
    tokens: list[tuple[str, str]] = []
    i = 0
    while i < len(s):
        ch = s[i]
        if ch.isspace():
            i += 1
        elif ch in "+-()":
            tokens.append(("OP", ch))
            i += 1
        elif ch == "$":
            j = i + 1
            while j < len(s) and s[j] in "0123456789abcdefABCDEF":
                j += 1
            if j == i + 1:
                raise AsmError(f"bad hex literal in {expr!r}")
            tokens.append(("NUM", str(int(s[i + 1 : j], 16))))
            i = j
        elif ch.isdigit():
            j = i
            if s[i : i + 2].lower() == "0x":
                j += 2
                while j < len(s) and s[j] in "0123456789abcdefABCDEF":
                    j += 1
                tokens.append(("NUM", str(int(s[i:j], 16))))
            else:
                while j < len(s) and s[j].isdigit():
                    j += 1
                tokens.append(("NUM", str(int(s[i:j], 10))))
            i = j
        elif ch.isalpha() or ch == "_":
            j = i
            while j < len(s) and (s[j].isalnum() or s[j] == "_"):
                j += 1
            tokens.append(("ID", s[i:j]))
            i = j
        else:
            raise AsmError(f"unexpected character {ch!r} in {expr!r}")

    pos = 0

    def parse_add() -> int:
        nonlocal pos
        val = parse_atom()
        while pos < len(tokens) and tokens[pos] in (("OP", "+"), ("OP", "-")):
            op = tokens[pos][1]
            pos += 1
            rhs = parse_atom()
            val = val + rhs if op == "+" else val - rhs
        return val

    def parse_atom() -> int:
        nonlocal pos
        if pos >= len(tokens):
            raise AsmError(f"unexpected end of expression {expr!r}")
        kind, text = tokens[pos]
        if kind == "OP" and text == "-":
            pos += 1
            return -parse_atom()
        if kind == "OP" and text == "+":
            pos += 1
            return parse_atom()
        if kind == "OP" and text == "(":
            pos += 1
            val = parse_add()
            if pos >= len(tokens) or tokens[pos] != ("OP", ")"):
                raise AsmError(f"unmatched '(' in {expr!r}")
            pos += 1
            return val
        if kind == "NUM":
            pos += 1
            return int(text)
        if kind == "ID":
            pos += 1
            if text not in symbols:
                raise AsmError(f"undefined symbol {text!r}")
            return symbols[text]
        raise AsmError(f"unexpected token {text!r} in {expr!r}")

    val = parse_add()
    if pos != len(tokens):
        raise AsmError(f"trailing tokens in expression {expr!r}")
    return val


def encode(op: int, a: int, b: int) -> int:
    assert 0 <= op <= 63 and 0 <= a <= 31 and 0 <= b <= 31
    return (op << 10) | (a << 5) | b


def assemble(source: str) -> bytes:
    """Two-pass assembly of JRISC source into big-endian bytes."""
    items: list[tuple[int, str, list[str]]] = []
    symbols: dict[str, int] = {}

    for lineno, raw in enumerate(source.splitlines(), start=1):
        line = strip_comment(raw)
        if not line:
            continue
        while True:
            m = re.match(r"^([A-Za-z_][A-Za-z0-9_]*):(.*)$", line)
            if not m:
                break
            label = m.group(1)
            items.append((lineno, ".label", [label]))
            line = m.group(2).strip()
        if not line:
            continue
        parts = line.split(None, 1)
        mnem = parts[0].lower()
        ops = split_operands(parts[1]) if len(parts) > 1 else []
        items.append((lineno, mnem, ops))

    # Pass 1: assign addresses and constants.
    pc = 0
    for lineno, mnem, ops in items:
        try:
            if mnem == ".label":
                name = ops[0]
                if name in symbols:
                    raise AsmError(f"duplicate label {name!r}")
                symbols[name] = pc
            elif mnem == ".equ":
                if len(ops) != 2 or not IDENT_RE.match(ops[0]):
                    raise AsmError(".equ requires NAME, VALUE")
                symbols[ops[0]] = eval_expr(ops[1], symbols)
            elif mnem == ".word":
                pc += 2 * len(ops)
            elif mnem == ".long":
                pc += 4 * len(ops)
            elif mnem == ".align":
                align = eval_expr(ops[0], symbols)
                if align <= 0 or (align & (align - 1)) != 0:
                    raise AsmError(f"alignment must be power of two: {align}")
                pc = (pc + align - 1) & ~(align - 1)
            elif mnem == "movei":
                pc += 6
            else:
                pc += 2
        except AsmError as exc:
            raise AsmError(f"line {lineno}: {exc}") from exc

    # Pass 2: emit bytes.
    out = bytearray()
    for lineno, mnem, ops in items:
        at = len(out)
        try:
            if mnem in (".label", ".equ"):
                continue
            elif mnem == ".word":
                for op in ops:
                    v = eval_expr(op, symbols) & 0xFFFF
                    out.extend(struct.pack(">H", v))
            elif mnem == ".long":
                for op in ops:
                    v = eval_expr(op, symbols) & 0xFFFFFFFF
                    out.extend(struct.pack(">I", v))
            elif mnem == ".align":
                align = eval_expr(ops[0], symbols)
                while len(out) % align != 0:
                    out.append(0)
            elif mnem == "nop":
                if ops:
                    raise AsmError("nop takes no operands")
                out.extend(struct.pack(">H", encode(57, 0, 0)))
            elif mnem == "move" and len(ops) == 2 and ops[0].lower() == "pc":
                out.extend(struct.pack(">H", encode(51, 0, parse_reg(ops[1]))))
            elif mnem in RR_OPS:
                if len(ops) != 2:
                    raise AsmError(f"{mnem} requires 2 operands")
                out.extend(
                    struct.pack(">H", encode(RR_OPS[mnem], parse_reg(ops[0]), parse_reg(ops[1])))
                )
            elif mnem in R_OPS:
                if len(ops) != 1:
                    raise AsmError(f"{mnem} requires 1 operand")
                out.extend(struct.pack(">H", encode(R_OPS[mnem], 0, parse_reg(ops[0]))))
            elif mnem in QUICK_OPS:
                if len(ops) != 2:
                    raise AsmError(f"{mnem} requires 2 operands")
                imm = eval_expr(ops[0], symbols)
                if not 1 <= imm <= 32:
                    raise AsmError(f"{mnem} immediate out of range (1..32): {imm}")
                a = 0 if imm == 32 else imm
                out.extend(struct.pack(">H", encode(QUICK_OPS[mnem], a, parse_reg(ops[1]))))
            elif mnem == "shlq":
                if len(ops) != 2:
                    raise AsmError("shlq requires 2 operands")
                imm = eval_expr(ops[0], symbols)
                if not 1 <= imm <= 32:
                    raise AsmError(f"shlq immediate out of range (1..32): {imm}")
                out.extend(struct.pack(">H", encode(24, 32 - imm, parse_reg(ops[1]))))
            elif mnem == "cmpq":
                if len(ops) != 2:
                    raise AsmError("cmpq requires 2 operands")
                imm = eval_expr(ops[0], symbols)
                if not -16 <= imm <= 15:
                    raise AsmError(f"cmpq immediate out of range (-16..15): {imm}")
                out.extend(struct.pack(">H", encode(31, imm & 31, parse_reg(ops[1]))))
            elif mnem in U5_OPS:
                if len(ops) != 2:
                    raise AsmError(f"{mnem} requires 2 operands")
                imm = eval_expr(ops[0], symbols)
                if not 0 <= imm <= 31:
                    raise AsmError(f"{mnem} immediate out of range (0..31): {imm}")
                out.extend(struct.pack(">H", encode(U5_OPS[mnem], imm, parse_reg(ops[1]))))
            elif mnem == "movei":
                if len(ops) != 2:
                    raise AsmError("movei requires 2 operands")
                imm = eval_expr(ops[0], symbols) & 0xFFFFFFFF
                reg = parse_reg(ops[1])
                # JRISC MOVEI stores the low 16-bit halfword first, then the high halfword.
                out.extend(struct.pack(">HHH", encode(38, 0, reg), imm & 0xFFFF, imm >> 16))
            elif mnem in LOAD_OPS:
                if len(ops) != 2:
                    raise AsmError(f"{mnem} requires 2 operands")
                out.extend(
                    struct.pack(
                        ">H", encode(LOAD_OPS[mnem], parse_ind_reg(ops[0]), parse_reg(ops[1]))
                    )
                )
            elif mnem in STORE_OPS:
                if len(ops) != 2:
                    raise AsmError(f"{mnem} requires 2 operands")
                out.extend(
                    struct.pack(
                        ">H", encode(STORE_OPS[mnem], parse_ind_reg(ops[1]), parse_reg(ops[0]))
                    )
                )
            elif mnem == "jump":
                if len(ops) == 1:
                    cc, reg = 0, parse_ind_reg(ops[0])
                elif len(ops) == 2:
                    cc_name = ops[0].lower()
                    if cc_name not in CONDITIONS:
                        raise AsmError(f"unknown condition {ops[0]!r}")
                    cc, reg = CONDITIONS[cc_name], parse_ind_reg(ops[1])
                else:
                    raise AsmError("jump requires [cc,] (rS)")
                out.extend(struct.pack(">H", encode(52, reg, cc)))
            elif mnem == "jr":
                if len(ops) == 1:
                    cc, target_expr = 0, ops[0]
                elif len(ops) == 2:
                    cc_name = ops[0].lower()
                    if cc_name not in CONDITIONS:
                        raise AsmError(f"unknown condition {ops[0]!r}")
                    cc, target_expr = CONDITIONS[cc_name], ops[1]
                else:
                    raise AsmError("jr requires [cc,] target")
                target = eval_expr(target_expr, symbols)
                delta = target - (at + 2)
                if delta % 2 != 0:
                    raise AsmError(f"jr target must be even: {delta}")
                words = delta // 2
                if not -16 <= words <= 15:
                    raise AsmError(f"jr target out of range (-16..15 words): {words}")
                out.extend(struct.pack(">H", encode(53, words & 31, cc)))
            else:
                raise AsmError(f"unknown instruction {mnem!r}")
        except AsmError as exc:
            raise AsmError(f"line {lineno}: {exc}") from exc

    return bytes(out)


def format_gas_inc(data: bytes, label: str) -> str:
    lines = [
        "| Generated by jrisc_asm.py; do not edit by hand.",
        "        .balign 4",
        f"{label}:",
    ]
    for i in range(0, len(data), 16):
        chunk = data[i : i + 16]
        hex_bytes = ", ".join(f"0x{b:02x}" for b in chunk)
        lines.append(f"        .byte   {hex_bytes}")
    lines.append(f"{label}_end:")
    lines.append("")
    return "\n".join(lines)


def self_test() -> None:
    # Verify key encodings against crates/top-jrisc/src/decode.rs.
    prog = """
        .equ BASE, $F02100
    start:
        movei   #BASE, r28
        load    (r28), r29
        bclr    #3, r29
        bset    #10, r29
        addq    #32, r31
        subqt   #4, r31
        cmpq    #-1, r22
        store   r29, (r30)
        jr      ne, start
        jump    t, (r28)
        nop
    """
    raw = assemble(prog)
    words = [struct.unpack(">H", raw[i : i + 2])[0] for i in range(0, len(raw), 2)]
    assert words[0] == (38 << 10 | 28), hex(words[0])
    assert words[1] == 0x2100, hex(words[1])
    assert words[2] == 0x00F0, hex(words[2])
    assert words[3] == (41 << 10 | 28 << 5 | 29)
    assert words[4] == (15 << 10 | 3 << 5 | 29)
    assert words[5] == (14 << 10 | 10 << 5 | 29)
    assert words[6] == (2 << 10 | 0 << 5 | 31)  # quick 32 encodes as 0
    assert words[7] == (7 << 10 | 4 << 5 | 31)
    assert words[8] == (31 << 10 | 31 << 5 | 22)  # -1 in 5-bit signed
    assert words[9] == (47 << 10 | 30 << 5 | 29)  # store r29, (r30)
    # jr at byte offset 20, pc+2 = 22, target = 0 -> delta = -22 -> -11 words -> 21
    assert words[10] == (53 << 10 | ((-11) & 31) << 5 | 1)
    assert words[11] == (52 << 10 | 28 << 5 | 0)
    assert words[12] == (57 << 10)

    # Out-of-range JR must fail.
    bad = "a:\n" + "nop\n" * 20 + "jr t, a\n"
    try:
        assemble(bad)
    except AsmError:
        pass
    else:
        raise AssertionError("expected AsmError for out-of-range jr")


def main() -> int:
    parser = argparse.ArgumentParser(description="Assemble Jaguar GPU (JRISC) source.")
    parser.add_argument("input", nargs="?", type=pathlib.Path)
    parser.add_argument("-o", "--output", type=pathlib.Path)
    parser.add_argument("--gas-label", help="emit GNU as .byte include with this label")
    parser.add_argument("--max-bytes", type=int, help="fail if output exceeds this many bytes")
    parser.add_argument("--self-test", action="store_true", help="run encoder self-tests")
    args = parser.parse_args()

    if args.self_test:
        self_test()
        print("jrisc_asm: self-test ok")
        return 0

    if not args.input or not args.output:
        parser.error("INPUT and -o OUTPUT are required unless --self-test is given")

    data = assemble(args.input.read_text(encoding="utf-8"))
    if len(data) % 4 != 0:
        data += b"\x00" * (4 - len(data) % 4)
    if args.max_bytes is not None and len(data) > args.max_bytes:
        raise SystemExit(
            f"{args.input}: assembled to {len(data)} bytes, exceeds limit {args.max_bytes}"
        )

    if args.gas_label:
        args.output.write_text(format_gas_inc(data, args.gas_label), encoding="utf-8")
    else:
        args.output.write_bytes(data)
    return 0


if __name__ == "__main__":
    sys.exit(main())
