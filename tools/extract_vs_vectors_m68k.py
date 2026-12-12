# SPDX-License-Identifier: MPL-2.0
"""MC68000 operand selection and bus trace projection for extract_vs_vectors."""
import struct
from functools import lru_cache
from typing import NamedTuple


class Registers(NamedTuple):
    d: tuple
    a: tuple
    usp: int
    ssp: int
    sr: int
    au: int
    opcode: int
    irc: int

    @property
    def sp(self):
        return self.ssp if self.sr & 0x2000 else self.usp


def mcases(raw):
    # Fixed layout from top-vectors/corpus.rs. Caller verifies the file digest.
    pos = 8
    for _ in range(struct.unpack_from("<I", raw, 4)[0]):
        size, = struct.unpack_from("<I", raw, pos)
        name = pos + 8
        state = name + struct.unpack_from("<I", raw, name)[0]
        fields = struct.unpack_from("<21I", raw, state + 8)
        regs = Registers(fields[:8], fields[8:15], *fields[15:])
        count, = struct.unpack_from("<I", raw, state + 92)
        start = state + 96
        ram = dict(struct.iter_unpack("<IH", raw[start:start + 6 * count]))
        final = state + struct.unpack_from("<I", raw, state)[0]
        trace = final + struct.unpack_from("<I", raw, final)[0] + 8
        clocks, count = struct.unpack_from("<II", raw, trace)
        trace += 8
        rows = []
        for _ in range(count):
            kind, length = struct.unpack_from("<BI", raw, trace)
            trace += 5
            if kind:
                fc, addr, _, upper, lower = struct.unpack_from("<5I", raw, trace)
                trace += 20
                rows.append((kind, length, fc, addr, upper * 2 + lower))
            else:
                rows.extend([(0, 2, 0, 0, 0)] * (length // 2))
        pos += size
        if pos != trace or sum(row[1] for row in rows) != clocks:
            raise ValueError("malformed MC68000 trace")
        yield regs, ram, rows


def signed(value, bits):
    sign = 1 << (bits - 1)
    return (value & (sign - 1)) - (value & sign)


def divide_idle(signed_op, dividend, divisor):
    if signed_op:
        a, b = signed(dividend, 32), signed(divisor, 16)
        if abs(a) >> 16 >= abs(b):
            return 6 + (a < 0)
        q = abs(a) // abs(b)
        base = (63 if b >= 0 else 62) if a < 0 else (60 if b >= 0 else 61)
        return base - 2 + 15 - (q >> 1).bit_count()
    if dividend >> 16 >= divisor:
        return 3
    partial, threshold, idle = dividend, divisor << 16, 6
    for _ in range(15):
        carry = partial >> 31
        partial = (partial << 1) & 0xffffffff
        subtract = carry or partial >= threshold
        idle += 2 if carry else 3 if subtract else 4
        if subtract:
            partial = (partial - threshold) & 0xffffffff
    return idle


class Operands:
    def __init__(self, regs, ram, size):
        self.regs = regs
        self.ram = ram
        self.a = [*regs.a, regs.sp]
        self.pc = regs.au - 2
        self.size = {"B": 1, "W": 2, "L": 4}.get(size, 2)

    def extension(self):
        pc = self.pc
        self.pc += 2
        return self.regs.irc if pc == self.regs.au - 2 else self.ram.get(pc & 0xffffff, 0)

    def address(self, mode, reg):
        base = self.a[reg]
        step = max(2, self.size) if reg == 7 else self.size
        if mode == "pre":
            self.a[reg] -= step
            return self.a[reg]
        if mode == "post":
            self.a[reg] += step
        if mode in ("post", "ind"):
            return base
        if mode in ("idx", "disp", "pcIdx", "pcDisp"):
            if mode.startswith("pc"):
                base = self.pc
            ext = self.extension()
            if mode in ("disp", "pcDisp"):
                return base + signed(ext, 16)
            idx = ext >> 12 & 7
            offset = self.a[idx] if ext & 0x8000 else self.regs.d[idx]
            return base + signed(ext, 8) + (offset if ext & 0x800 else signed(offset, 16))
        if mode == "absW":
            return signed(self.extension(), 16)
        if mode == "absL":
            return self.extension() << 16 | self.extension()
        if mode == "imm":
            self.extension()
            if self.size == 4:
                self.extension()
        return None


def operands(name, form, regs, ram):
    op, group = regs.opcode, name.split(".")[0]
    ea = Operands(regs, ram, form["size"])
    src, dst = op & 7, op >> 9 & 7
    if group in ("ADDI", "ANDI", "SUBI", "ORI", "EORI", "CMPI"):
        ea.address("imm", 0)
    elif group.startswith("MOVEM") or group in ("BCLR-imm", "BCHG-imm", "BTST-imm", "BSET-imm"):
        ea.extension()
    mode = form.get("ea")
    if group.startswith("MOVEP"):
        mode = "disp"
    if group.endswith("-pre") or group == "CMPM":
        mode = "post" if group == "CMPM" else "pre"
    addr = ea.address(mode, src)
    target = addr
    if "dst" in form:
        target = ea.address(form["dst"], dst)
    elif group.endswith("-pre") or group == "CMPM":
        target = ea.address(mode, dst)
    if mode == "Dn":
        value = regs.d[src]
    elif mode == "imm":
        value = regs.irc
    elif addr is not None:
        # A faulted operand has no value. Its normal suffix is replaced at the fault.
        value = ram.get(addr & 0xfffffe, 0)
    else:
        value = 0
    return addr, target, value & 65535


def mpath(name, form, regs, value):
    sr, op, imm = regs.sr, regs.opcode, regs.irc
    dest = op >> 9 & 7
    dividend = regs.d[dest]
    counter = form.get("count")
    k = 0
    if counter in ("divsIdle", "divuIdle") and value:
        k = divide_idle(counter == "divsIdle", dividend, value)
    elif counter == "mask":
        k = imm.bit_count()
    elif counter == "regShift":
        k = dividend & 63
    elif counter == "immShift":
        k = dest or 8
    elif counter == "pop":
        k = value.bit_count()
    elif counter == "transitions":
        k = ((value ^ value << 1) & 65535).bit_count()
    paths = form["paths"]
    if len(paths) == 1:
        return next(iter(paths.values())), k
    n, z, v, c = (bool(sr & bit) for bit in (8, 4, 2, 1))
    cc = op >> 8 & 15
    positive = (True, not c and not z, not c, not z, not v, not n, n == v, not z and n == v)
    condition = positive[cc >> 1] != bool(cc & 1)
    if "condition" in paths:
        path = "condition" if condition else "branch" if regs.d[op & 7] & 65535 else "expired"
    elif "taken" in paths:
        path = "taken" if condition else "fallthrough"
    elif "true" in paths:
        path = "true" if condition else "false"
    elif "nonzero" in paths:
        path = "nonzero" if value else "zero"
    elif "chkUpper" in paths:
        delta = signed(value, 16) - signed(dividend, 16)
        path = "chkUpper" if delta < 0 or delta > 32767 else "chkNegative" if dividend & 32768 else "inRange"
    elif "trapV" in paths:
        path = "trapV" if v else "V=0"
    else:
        bit = imm if "-imm" in name else dividend
        path = "bit>=16" if bit & 16 else "bit<16"
    return paths[path], k


@lru_cache(None)
def atoms(sequence, count):
    result = []
    for term in sequence.replace("!", "").split():
        body, _, n = term.partition("*")
        result.extend(body.split("+") * (count if n == "k" else int(n or 1)))
    return tuple(result)


def prefetch_addresses(name, form, regs, addr, ram, seq, stream):
    """Program reads before an exception, including discarded refills."""
    au, op, ext = regs.au, regs.opcode, regs.irc
    count = sum(token in ("p", "ps") for token in stream)
    group = name.split(".")[0]
    if group in ("JMP", "JSR"):
        return ([au] if form["ea"] == "absL" else []) + [addr, addr + 2]
    if group in ("RTR", "RTE", "RTS"):
        sp = regs.sp
        pc_slot = sp if group == "RTS" else sp + 2
        target = (ram.get(pc_slot & 0xffffff, 0) << 16) | ram.get((pc_slot + 2) & 0xffffff, 0)
        return [target, target + 2]
    if group in ("BRA", "BSR", "DBcc") or group.startswith("Bcc"):
        displacement = signed(ext, 16) if form["size"] == "W" else signed(op, 8)
        target = au - 2 + displacement
        paths = form["paths"]
        if group in ("BSR", "BRA") or seq in (paths.get("taken"), paths.get("branch")):
            return [target, target + 2]
        if seq == paths.get("expired"):
            return [target, au, au + 2]
    addresses = [au + 2 * j for j in range(count)]
    if group.endswith(("-SR", "-CCR")) and group != "FROM-SR":
        addresses[-2:] = [a - 2 for a in addresses[-2:]]
    return addresses


def mcheck(case, spec, table):
    regs, ram, rows = case
    sr, op, imm = regs.sr, regs.opcode, regs.irc
    name = table["base", op]
    form = spec["forms"][name]
    addr, target, value = operands(name, form, regs, ram)
    supervisor = bool(sr & 0x2000)
    if form.get("privileged") and not supervisor:
        seq, k = spec["entries"]["privilege"], 0
    else:
        seq, k = mpath(name, form, regs, value)
    stream = atoms(seq, k)
    fetches = iter(prefetch_addresses(name, form, regs, addr, ram, seq, stream))
    # Status-writing instructions fetch the final two words in the new mode.
    new_sr = {"RTE.-": ram.get(regs.ssp & 0xffffff, 0), "ANDI-SR.W": sr & imm,
              "ORI-SR.W": sr | imm, "EORI-SR.W": sr ^ imm}.get(name, sr)
    if name.startswith("TO-SR."):
        new_sr = value
    stack_offsets = {"wPCl": 0, "wSR": -4, "wPCh": -2, "wIR": -6, "wAL": -8,
                     "wSSW": -12, "wAH": -10}
    if form.get("privileged") and not regs.sr & 0x2000:
        vector = 8
    elif name == "TRAP.-":
        vector = 32 + (op & 15)
    else:
        vector = {"TRAPV": 7, "DIVS": 5, "DIVU": 5, "CHK": 6, "ILLEGAL": 4,
                  "lineA": 10, "lineF": 11}.get(name.split(".")[0])
    stack = None
    pending = {}
    operand_reads = operand_writes = 0
    tas_split = None
    i = 0
    while i < len(stream):
        token = stream[i]
        if i >= len(rows):
            return name, (i, token, "end")
        kind, length, fc, actual_addr, lanes = rows[i]
        if stack is None and i >= len(stream)-2 and token == "p" and supervisor:
            supervisor = bool(new_sr & 0x2000)
        direction = 1 if token.startswith("w") else 2
        width = 3
        duration = 4
        expected_fc = 1 + 4 * supervisor
        if token == "i":
            direction, duration, expected_fc, width = 0, 2, 0, 0
        elif token == "tas":
            direction, duration = 3, 10
        elif token in ("p", "ps") or token.startswith("f"):
            expected_fc = 6 if token == "ps" else 2 + 4 * supervisor
        elif token in stack_offsets or token in ("rs", "vh", "vl"):
            expected_fc = 5
        if token in ("p", "ps"):
            pc = next(fetches, None)
            if pc is None or actual_addr != pc & 0xfffffe or bool(pc & 1) != (kind == 4):
                return name, (i, token, "prefetch address/order")
        if token in ("vh", "vl") and (vector is None or actual_addr != 4 * vector + 2 * (token == "vl")):
            return name, (i, token, "exception vector address/order")
        if token == "vh":
            handler = (ram[actual_addr] << 16) | ram[(actual_addr + 2) & 0xffffff]
            fetches = iter((handler, handler + 2))
        if token == "rs" and actual_addr != (regs.ssp + 2 * i) & 0xffffff:
            return name, (i, token, "RTE stack order")
        if token == "wPCl":
            supervisor = True
            stack = actual_addr
        if token in stack_offsets and (stack is None or actual_addr != (stack + stack_offsets[token]) & 0xffffff):
            return name, (i, token, "frame word order")
        if token in ("rb", "rw", "rl", "rh", "fb", "fw", "fh", "fl",
                     "wb", "ww", "wl", "wh", "tas"):
            write = token.startswith("w")
            count = operand_writes if write else operand_reads
            operand_addr = target if write else addr
            if name in ("RTS.-", "RTR.-"):
                operand_addr = regs.sp + (2 if name == "RTR.-" and token != "rw" else 0)
            elif name == "UNLK.L":
                operand_addr = regs.a[op & 7] if op & 7 != 7 else regs.sp
            if name.startswith(("JSR", "PEA", "BSR", "LINK")) and write:
                operand_addr = regs.sp - 4
            if name.startswith("MOVEM"):
                if form["ea"] == "pre":
                    operand_addr += (2 if form["size"] == "L" else 0) - 2 * count
                else:
                    operand_addr += 2 * count
            elif name.startswith("MOVEP"):
                operand_addr += 2 * count
            else:
                dual = name.startswith(("CMPM.", "ABCD-pre", "SBCD-pre", "ADDX-pre", "SUBX-pre"))
                if dual and not write and count >= (2 if form["size"] == "L" else 1):
                    operand_addr = target
                if operand_addr is not None and token in ("rl", "wl", "fl"):
                    operand_addr += 2
            if token in ("rb", "fb", "wb", "tas"):
                width = 1 if operand_addr & 1 else 2
            if operand_addr is not None:
                if actual_addr != operand_addr & 0xfffffe:
                    return name, (i, token, "operand address/order")
                if bool(operand_addr & 1 and width == 3) != (kind in (4, 5)):
                    return name, (i, token, "address error")
            operand_reads += not write
            operand_writes += write
        # Recognize only the documented split-lock encoding. Continue checking
        # the remaining events and total duration before classifying the case.
        if token == "tas" and rows[i:i+3] == [
                (2, 4, expected_fc, actual_addr, width), (0, 2, 0, 0, 0),
                (1, 4, expected_fc, actual_addr, width)]:
            tas_split = (i, "tas", "split TAS read/idle/write")
            rows = rows[:i] + [(3, 10, expected_fc, actual_addr, width)] + rows[i+3:]
            kind, length = 3, 10
        actual_kind = {4: 2, 5: 1}.get(kind, kind)
        expected = direction, duration, expected_fc, width
        actual = actual_kind, length, fc, lanes
        if expected != actual:
            return name, (i, f"{token}{expected}", str(actual))
        if token in ("wh", "wl", "rh", "rl", "fh", "fl", "vh", "vl"):
            # Long transfers can straddle a prefetch. Compare both word addresses.
            key = token[0]
            base = (actual_addr - (2 if token.endswith("l") else 0)) & 0xffffff
            if key in pending:
                if pending.pop(key) != base:
                    return name, (i, token, "long word order")
            else:
                pending[key] = base
        if kind in (4, 5):
            if width != 3:
                return name, (i, token, "byte address error")
            stream = stream[:i+1] + atoms(spec["entries"]["addressError"], 0)
            vector = 3
            pending.clear()
            stack = None
        i += 1
    return name, tas_split if i == len(rows) else (i, "end", str(rows[i][:3]))
