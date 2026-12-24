#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Write vectors.txt from exact rational arithmetic.

An oracle that shares nothing with the crate: every operand becomes a
Fraction, every result is the exact rational rounded by definition, by
choosing between its two neighbours in the target format. Square roots
are compared through squares. Output is deterministic.

Line: op source target rounding tininess a b c result flags
with bits in hex, `-` for an absent operand, and the five IEEE flags as
the crate numbers them (inexact 1, underflow 2, overflow 4, divide 8,
invalid 16).
"""
import random
import sys
from fractions import Fraction as Q
from math import isqrt

FORMATS = {"s": (23, 8), "d": (52, 11)}
MODES = "nzud"
INF = "inf"
NAN = "nan"


def two(e):
    return Q(2) ** e


def value(f, bits):
    frac, ex = FORMATS[f]
    sign = bits >> (frac + ex) & 1
    e = bits >> frac & (1 << ex) - 1
    m = bits & (1 << frac) - 1
    bias = (1 << ex - 1) - 1
    if e == (1 << ex) - 1:
        return sign, NAN if m else INF
    if e == 0:
        return sign, m * two(1 - bias - frac)
    return sign, (m + (1 << frac)) * two(e - bias - frac)


def top(f):
    frac, ex = FORMATS[f]
    return ((1 << ex) - 1) << frac


def nan(f):
    return top(f) | 1 << FORMATS[f][0] - 1


def signed(f, sign, magnitude_bits):
    frac, ex = FORMATS[f]
    return sign << (frac + ex) | magnitude_bits


def floor_log2(q):
    e = q.numerator.bit_length() - q.denominator.bit_length()
    return e if two(e) <= q else e - 1



class Root:
    """The square root of a positive rational."""

    def __init__(self, square):
        self.square = square


def multiple(x, unit):
    """floor(x / unit), and the comparison of the rest with half a unit and with zero."""
    if isinstance(x, Root):
        r = x.square / (unit * unit)
        n = isqrt(r.numerator // r.denominator)
        half = (Q(n) + Q(1, 2)) ** 2
        return n, (r > half) - (r < half), r != n * n
    r = x / unit
    n = r.numerator // r.denominator
    rest = r - n
    return n, (rest > Q(1, 2)) - (rest < Q(1, 2)), rest != 0


def round_unit(x, sign, unit, mode):
    n, half, inexact = multiple(x, unit)
    if mode == "n":
        up = half > 0 or half == 0 and n & 1
    else:
        up = inexact and (mode == "u" and not sign or mode == "d" and sign)
    return n + bool(up), inexact


def round_to(f, x, sign, mode, after):
    frac, ex = FORMATS[f]
    emin = 2 - (1 << ex - 1)
    if isinstance(x, Root):
        e = floor_log2(x.square) // 2
    else:
        e = floor_log2(x)
    tiny = e < emin
    if tiny and after:
        n, _ = round_unit(x, sign, two(e - frac), mode)
        tiny = n * two(e - frac) < two(emin)
    unit = two(max(e, emin) - frac)
    n, inexact = round_unit(x, sign, unit, mode)
    flags = 1 if inexact else 0
    if tiny and inexact:
        flags |= 2
    largest = ((1 << frac + 1) - 1) * two(-emin + 1 - frac)
    if n * unit > largest:
        away = mode == "n" or mode == "u" and not sign or mode == "d" and sign
        return signed(f, sign, top(f) - (0 if away else 1)), 5
    q = n * unit
    if q < two(emin):
        return signed(f, sign, int(q / two(emin - frac))), flags
    e = floor_log2(q)
    m = int(q / two(e - frac)) - (1 << frac)
    return signed(f, sign, (e - emin + 1) << frac | m), flags


def total(s, d, terms, mode, after):
    """Sum of (sign, magnitude) pairs, infinities included."""
    infinite = {sign for sign, m in terms if m == INF}
    if len(infinite) == 2:
        return nan(d), 16
    if infinite:
        return signed(d, infinite.pop(), top(d)), 0
    t = sum((-m if sign else m) for sign, m in terms)
    if t == 0:
        signs = {sign for sign, _ in terms}
        return signed(d, signs.pop() if len(signs) == 1 else int(mode == "d"), 0), 0
    return round_to(d, abs(t), int(t < 0), mode, after)


def times(a, b):
    sign = a[0] ^ b[0]
    if INF in (a[1], b[1]):
        return None if 0 in (a[1], b[1]) else (sign, INF)
    return sign, a[1] * b[1]


def evaluate(op, s, d, mode, after, a, b, c):
    x = [value(s, v) for v in (a, b, c) if v is not None]
    if op == "add":
        return total(s, d, x, mode, after)
    if op == "sub":
        return total(s, d, [x[0], (1 - x[1][0], x[1][1])], mode, after)
    if op == "mul" or op == "fma":
        p = times(x[0], x[1])
        if p is None:
            return nan(d), 16
        if op == "fma":
            return total(s, d, [p, x[2]], mode, after)
        if p[1] == INF or p[1] == 0:
            return signed(d, p[0], top(d) if p[1] == INF else 0), 0
        return round_to(d, p[1], p[0], mode, after)
    if op == "div":
        sign = x[0][0] ^ x[1][0]
        m, n = x[0][1], x[1][1]
        if m == n and m in (0, INF):
            return nan(d), 16
        if m == INF or n == 0:
            return signed(d, sign, top(d)), 0 if m == INF else 8
        if m == 0 or n == INF:
            return signed(d, sign, 0), 0
        return round_to(d, m / n, sign, mode, after)
    sign, m = x[0]
    if op == "sqrt" and sign and m != 0:
        return nan(d), 16
    if m == INF or m == 0:
        return signed(d, sign, top(d) if m == INF else 0), 0
    return round_to(d, Root(m) if op == "sqrt" else m, sign, mode, after)


def operand(rng, f):
    """Random bits biased to the places where rounding goes wrong."""
    frac, ex = FORMATS[f]
    top_e = (1 << ex) - 1
    bias = top_e >> 1
    kind = rng.randrange(10)
    if kind == 0:
        e = rng.choice([0, 0, 1, 2, top_e - 1, top_e - 2])
    elif kind < 7:
        e = bias + rng.randint(-3, 3)
    elif kind == 7:
        e = bias // 2 + rng.randint(-frac, frac // 2)
    elif kind == 8:
        e = rng.choice([bias + bias // 2, 0]) + rng.randint(0, 3)
    else:
        e = rng.randrange(top_e)
    m = rng.choice([
        rng.getrandbits(frac),
        rng.getrandbits(frac),
        0,
        1,
        (1 << frac) - 1,
        1 << rng.randrange(frac),
        (1 << frac) - (1 << rng.randrange(frac)),
    ])
    if rng.randrange(25) == 0:
        e, m = top_e, 0
    return signed(f, rng.getrandbits(1), e << frac | m)


def neighbour(rng, f, bits):
    """A value close to `bits` with either sign: cancellation."""
    frac, ex = FORMATS[f]
    m = bits & (1 << frac + ex) - 1
    return signed(f, rng.getrandbits(1), min(max(m + rng.randint(-2, 2), 0), top(f)))


def main():
    rng = random.Random(603)
    out = ["# Generated by generate_vectors.py. Do not edit."]
    for s, d in (("s", "s"), ("d", "d"), ("d", "s")):
        for op, arity, count in (("add", 2, 500), ("sub", 2, 250), ("mul", 2, 500),
                                 ("div", 2, 500), ("fma", 3, 900), ("sqrt", 1, 250),
                                 ("cvt", 1, 250)):
            for i in range(count):
                v = [operand(rng, s) for _ in range(arity)]
                if arity > 1 and i % 4 == 0:
                    v[-1] = neighbour(rng, s, v[0])
                if op == "fma" and i % 3 == 0:
                    # The addend cancels the leading bits of the product.
                    p, _ = evaluate("mul", s, s, rng.choice(MODES), 0, v[0], v[1], None)
                    if value(s, p)[1] != NAN:
                        v[2] = neighbour(rng, s, p)
                if op == "sqrt" and i % 8:
                    v[0] &= ~(1 << sum(FORMATS[s]))
                v += [None] * (3 - arity)
                mode, after = MODES[i % 4], rng.getrandbits(1)
                r, flags = evaluate(op, s, d, mode, after, *v)
                text = " ".join("-" if x is None else f"{x:x}" for x in v)
                out.append(f"{op} {s} {d} {mode} {after} {text} {r:x} {flags:x}")
    out.append("")
    with open(sys.argv[1] if len(sys.argv) > 1 else "vectors.txt", "w") as file:
        file.write("\n".join(out))


if __name__ == "__main__":
    main()
