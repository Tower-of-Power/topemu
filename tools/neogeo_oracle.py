#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Run the Neo Geo MAME oracle on the synthetic cartridge and write its manifest.

I-NG-ORACLE0 (#831), I-NG-ORACLE1 (#1071). The qualification note is the
module header of crates/top-content/tests/neogeo_oracle.rs. This script is the
procedure it describes. It prints no region, BIOS or trace bytes, only hashes
and lengths.

BIOS-supplied block (U-2449). Both BIOS images compare 122 bytes at the
cartridge's $182 pointer with a block in their own ROM. The fixture carries a
zero-filled hole there and the block is never in the repository. For each
board the script first runs a probe that finds the block on the BIOS bus from
the compare itself, then boots a private copy of the fixture whose hole holds
that block. The copy and the block live only under --work, which the caller
deletes.

usage: neogeo_oracle.py --regions DIR --bios-dir DIR --aes-dir DIR --work DIR
           --private DIR --manifest FILE [--control-dir DIR]

  --regions      the six synthetic region files (P.bin S.bin M1.bin VA.bin
                 VB.bin C.bin), built by `make -C testroms/neogeo`
  --bios-dir     directory holding neogeo.zip
  --aes-dir      directory holding aes.zip
  --work         scratch directory, created and left for the caller to delete
  --private      private oracle directory (region dumps and traces stay here)
  --manifest     the manifest to write (hashes, lengths, byte order, revision)
  --control-dir  optional directory holding kof98.zip, for the post-transform
                 control (hashes only, nothing of it is kept)
"""
import argparse
import hashlib
import os
import re
import shutil
import subprocess
import sys
import zipfile
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
LUA = HERE / "neogeo_oracle.lua"
REGION_FILES = {"P": "p.bin", "S": "s.bin", "M1": "m1.bin", "VA": "va.bin", "VB": "vb.bin", "C": "c.bin"}
CART_TAGS = {
    "P": "maincpu", "S": "fixed", "M1": "audiocpu",
    "VA": "ymsnd:adpcma", "VB": "ymsnd:adpcmb", "C": "sprites",
}
PREFIX = ":cslot1"
STEPS_68K = 20000
STEPS_Z80 = 5000
MAME_OPTIONS = [
    "-debug", "-debugger", "none", "-video", "none", "-sound", "none",
    "-nothrottle", "-skip_gameinfo", "-seconds_to_run", "600",
    "-autoboot_delay", "0",
]


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def member(zip_path: Path, name: str) -> bytes:
    with zipfile.ZipFile(zip_path) as z:
        return z.read(name)


def softlist(name: str, desc: str, p_name: str, p_flag: str, files: dict) -> str:
    def rom(file: str, offset: str, size: int, flag: str = "") -> str:
        data = files[file]
        return (f'<rom name="{file}" offset="{offset}" size="0x{size:x}" '
                f'crc="{zlib.crc32(data):08x}" sha1="{hashlib.sha1(data).hexdigest()}"{flag}/>')
    def area(tag: str, file: str, extra: str = "") -> str:
        return f'<dataarea name="{tag}" size="0x{len(files[file]):x}"{extra}>{rom(file, "0x0", len(files[file]))}</dataarea>'
    p = files[p_name]
    return f"""	<software name="{name}">
		<description>{desc}</description>
		<year>2026</year>
		<publisher>TopEmu</publisher>
		<part name="cart" interface="neo_cart">
			<dataarea name="maincpu" width="16" endianness="big" size="0x{len(p):x}">{rom(p_name, "0x0", len(p), p_flag)}</dataarea>
			{area("fixed", "s.bin")}
			{area("audiocpu", "m1.bin")}
			{area("ymsnd:adpcma", "va.bin")}
			{area("ymsnd:adpcmb", "vb.bin")}
			{area("sprites", "c.bin")}
		</part>
	</software>
"""


def build_set(regions: Path, work: Path) -> None:
    """Write our own software list and ROM directories for the synthetic cartridge."""
    files = {name: (regions / f"{r}.bin").read_bytes() for r, name in REGION_FILES.items()}
    swapped = bytearray(files["p.bin"])
    swapped[0::2], swapped[1::2] = files["p.bin"][1::2], files["p.bin"][0::2]
    (work / "hash").mkdir(parents=True)
    xml = ('<?xml version="1.0"?>\n<!DOCTYPE softwarelist SYSTEM "softwarelist.dtd">\n'
           '<softwarelist name="neogeo" description="TopEmu synthetic Neo Geo cartridge (oracle qualification)">\n')
    for name, desc, p_name, p_flag, p_data in (
        ("tngc", "TopEmu synthetic cartridge, P member in normalized order", "p.bin", "", files["p.bin"]),
        ("tngcw", "TopEmu synthetic cartridge, P member word swapped", "p-swapped.bin",
         ' loadflag="load16_word_swap"', bytes(swapped)),
    ):
        d = work / "roms" / "neogeo" / name
        d.mkdir(parents=True)
        for n, data in files.items():
            if n != "p.bin":
                (d / n).write_bytes(data)
        (d / p_name).write_bytes(p_data)
        xml += softlist(name, desc, p_name, p_flag, {**files, p_name: p_data})
    xml += "</softwarelist>\n"
    (work / "hash" / "neogeo.xml").write_text(xml)


def hole_address(p: bytes) -> int:
    """The address the cartridge header's $182 pointer holds (the block's home)."""
    return int.from_bytes(p[0x182:0x186], "big")


def add_filled_set(regions: Path, work: Path, name: str, block: bytes) -> None:
    """Add a software entry whose P image is the fixture with the hole filled."""
    files = {fname: (regions / f"{r}.bin").read_bytes() for r, fname in REGION_FILES.items()}
    p = bytearray(files["p.bin"])
    hole = hole_address(bytes(p))
    assert p[hole:hole + HOLE_LEN] == bytes(HOLE_LEN), "the fixture hole must be zero"
    p[hole:hole + HOLE_LEN] = block
    files["p.bin"] = bytes(p)
    d = work / "roms" / "neogeo" / name
    d.mkdir(parents=True)
    for n, data in files.items():
        (d / n).write_bytes(data)
    xml_path = work / "hash" / "neogeo.xml"
    xml = xml_path.read_text()
    entry = softlist(name, "TopEmu synthetic cartridge, BIOS block filled at run time (private)", "p.bin", "", files)
    xml_path.write_text(xml.replace("</softwarelist>\n", entry + "</softwarelist>\n"))


def run_mame(out: Path, work: Path, system: str, args: list, rompath: list, mode: str, extra_env: dict = None,
             mame_options: list = None) -> dict:
    if out.exists():
        shutil.rmtree(out)
    for sub in ("regions.start", "regions.end", "bus"):
        (out / sub).mkdir(parents=True)
    # A fresh run directory per run: the BIOS keeps backup RAM and settings there,
    # and a second boot on the same files takes another path (and another time).
    run_dir = work / f"run-{out.name}"
    if run_dir.exists():
        shutil.rmtree(run_dir)
    run_dir.mkdir()
    env = dict(os.environ, ORACLE_OUT=str(out), ORACLE_MODE=mode,
               
               ORACLE_STEPS=str(STEPS_68K), ORACLE_Z80=str(STEPS_Z80), **(extra_env or {}))
    cmd = ["mame", system, *args, "-hashpath", str(work / "hash"), "-rompath", ";".join(map(str, rompath)),
           *(MAME_OPTIONS if mame_options is None else mame_options), "-homepath", str(run_dir), "-cfg_directory", str(run_dir),
           "-nvram_directory", str(run_dir), "-state_directory", str(run_dir),
           "-snapshot_directory", str(run_dir), "-autoboot_script", str(LUA)]
    subprocess.run(cmd, cwd=run_dir, env=env, check=True, timeout=1800,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    shutil.rmtree(run_dir)
    meta = {}
    regions = {}
    for line in (out / "meta.txt").read_text().splitlines():
        key, _, value = line.partition(" ")
        if key == "region":
            tag, _, rest = value.partition(" ")
            regions[tag] = dict(kv.split("=") for kv in rest.split())
        elif key == "bus":
            name, _, rest = value.partition(" ")
            meta.setdefault("bus", {})[name] = dict(kv.split("=") for kv in rest.split())
        else:
            meta[key] = value
    meta["regions"] = regions
    return meta


BOOT_BREAKPOINTS = "122 128 12e 134 200"
HOLE_LEN = 122
# SHA-1 of the block the BIOS compares, as measured on every BIOS image of the
# maintainer's pool. A guard only: the block itself is never kept in the repository.
KNOWN_BLOCK_SHA1 = "c84464d5e02e8cd7fec51f1f30095bb18b1ded80"
CART_STEPS = 20000
SETTLE_SECONDS = 5


def cut_trace(path: Path, steps: int) -> None:
    """Keep exactly the first `steps` instructions of a trace.

    The debugger may log a few more before the trace is switched off. Each
    instruction is a "T" state line followed by its disassembly line.
    """
    kept, count = [], 0
    for line in path.read_text().splitlines(keepends=True):
        if line.startswith("T "):
            count += 1
            if count > steps:
                break
        kept.append(line)
    path.write_text("".join(kept))


def boot_probe(name: str, work: Path, system: str, args: list, rompath: list, lines: list,
               private: Path = None) -> None:
    """Does the BIOS hand control to the cartridge within 60 emulated seconds?

    With `private` the cartridge's own first CART_STEPS instructions are traced
    after the hand-over and its result mailbox is read SETTLE_SECONDS later.
    """
    out = work / f"boot-{name}"
    env = {"ORACLE_BREAKPOINTS": BOOT_BREAKPOINTS, "ORACLE_SECONDS": "60"}
    if private is not None:
        env.update(ORACLE_CART_STEPS=str(CART_STEPS), ORACLE_SETTLE=str(SETTLE_SECONDS))
    meta = run_mame(out, work, system, args, rompath, "boot", extra_env=env)
    lines.append(f"boot {name} breakpoints={BOOT_BREAKPOINTS.replace(' ', ',')} result={meta['boot-result']} "
                 f"pc={meta['boot-pc']} emulated-time={meta['boot-time']}")
    if private is not None and meta["boot-result"] == "reached":
        trace = out / "cart.trace"
        cut_trace(trace, CART_STEPS)
        t = tlines(trace)
        lines.append(f"cart-trace {name} m68k instructions={len(t)} requested={meta['cart-steps']} "
                     f"first-pc={t[0].split()[1]} last-pc={t[-1].split()[1]} "
                     f"file-length={trace.stat().st_size} file-sha256={sha256(trace.read_bytes())}")
        w = [int(x, 16) for x in meta["mailbox-words"].split()]
        lines.append(f"mailbox {name} magic={w[0]:04x}{w[1]:04x} version={w[2]} stage={w[3]} status={w[4]} "
                     f"detail={w[5]} psum={w[6]:04x}{w[7]:04x} reply={w[8]:02x} reply2={w[9]:02x} "
                     f"settle-seconds={SETTLE_SECONDS}")
        (private / name).mkdir(parents=True, exist_ok=True)
        shutil.copyfile(trace, private / name / "cart.trace")
    shutil.rmtree(out)


def probe_block(name: str, work: Path, system: str, args: list, rompath: list, hole: int, lines: list) -> bytes:
    """Find the BIOS-supplied block on the BIOS bus from the header compare (U-2449)."""
    out = work / f"probe-{name}"
    meta = run_mame(out, work, system, args, rompath, "probe", extra_env={
        "ORACLE_HOLE": f"{hole:x}", "ORACLE_HOLE_LEN": str(HOLE_LEN), "ORACLE_SECONDS": "30"})
    if meta.get("probe-result") != "found":
        sys.exit(f"{name}: the BIOS did not compare the header block ({meta.get('probe-result')})")
    block = (out / "block.bin").read_bytes()
    if len(block) != HOLE_LEN:
        sys.exit(f"{name}: block length {len(block)}")
    known = hashlib.sha1(block).hexdigest() == KNOWN_BLOCK_SHA1
    lines.append(f"fill {name} hole={hole:06x} length={HOLE_LEN} source=bios-run-time located-by=compare-read "
                 f"bios-address-even={'yes' if int(meta['probe-address'], 16) % 2 == 0 else 'no'} "
                 f"block-sha1-matches-known={'yes' if known else 'no'}")
    shutil.rmtree(out)
    return block


def clocks(system: str, lines: list) -> None:
    """The clocks MAME declares for the board, from its own machine listing."""
    xml = subprocess.run(["mame", "-listxml", system], capture_output=True, text=True, check=True).stdout
    found = re.findall(r'<chip type="(?:cpu|audio)" tag="([^"]+)" name="([^"]+)" clock="(\d+)"', xml)
    pix = re.search(r'pixclock="(\d+)"', xml)
    lines.append(f"clocks {system} " + " ".join(f"{t.lstrip(':')}={c}" for t, _, c in found)
                 + (f" pixclock={pix.group(1)}" if pix else ""))


def tlines(path: Path) -> list:
    return [l for l in path.read_text().splitlines() if l.startswith("T ")]


def describe_run(name: str, out: Path, meta: dict, fixture: dict, lines: list) -> None:
    lines.append(f"run {name} mode={meta['mode']} time-at-start={meta['time-at-start']} "
                 f"m68k-pc-at-start={meta['m68k-pc-at-start']} state-at-start={meta['execution-state-at-start']}")
    for region, tag in CART_TAGS.items():
        full = f"{PREFIX}:{tag}"
        if full not in meta["regions"]:
            # A set without the area (V-B often) has no such region.
            lines.append(f"region {name} {region} tag={full} absent=yes")
            continue
        info = meta["regions"][full]
        name_on_disk = full.lstrip(":").replace(":", "_") + ".bin"
        start = (out / "regions.start" / name_on_disk).read_bytes()
        end = (out / "regions.end" / name_on_disk).read_bytes()
        lines.append(f"region {name} {region} tag={full} length={len(start)} "
                     f"width={info['width']} order={info['endian']}-endian sha256={sha256(start)} "
                     f"unchanged-at-end={'yes' if start == end else 'no'} "
                     f"matches-fixture={'yes' if sha256(start) == fixture[region] else 'no'}")
    for bus, info in sorted(meta.get("bus", {}).items()):
        data = (out / "bus" / f"{bus}.bin").read_bytes()
        lines.append(f"bus {name} {bus} first={info['first']} last={info['last']} length={len(data)} sha256={sha256(data)}")
    p_region = (out / "regions.start" / "cslot1_maincpu.bin").read_bytes()
    m1_region = (out / "regions.start" / "cslot1_audiocpu.bin").read_bytes()
    window = (out / "bus" / "m68k-fixed-window.bin").read_bytes()
    z80_bus = (out / "bus" / "z80-program.bin").read_bytes()
    lines.append(f"relation {name} m68k-fixed-window-vs-P equal-from-0x80={'yes' if window[0x80:] == p_region[0x80:len(window)] else 'no'} "
                 f"first-0x80-bytes-equal={'yes' if window[:0x80] == p_region[:0x80] else 'no'}")
    lines.append(f"relation {name} z80-program-vs-M1 first-32KiB-equal={'yes' if z80_bus[:0x8000] == m1_region[:0x8000] else 'no'}")
    if (out / "m68k.trace").exists():
        for cpu, steps in (("m68k", meta["m68k-steps"]), ("z80", meta["z80-steps"])):
            path = out / f"{cpu}.trace"
            t = tlines(path)
            lines.append(f"trace {name} {cpu} instructions={len(t)} requested={steps} "
                         f"first-pc={t[0].split()[1]} last-pc={t[-1].split()[1]} "
                         f"file-length={path.stat().st_size} file-sha256={sha256(path.read_bytes())}")


def adpcm_b_main(a) -> None:
    """The ADPCM-B tone of the synthetic-adpcmb-v1 variant on the MVS board.

    Boots the cartridge with the BIOS block filled in at run time (as in the main
    flow), lets the Z80 play command 2 and records MAME's mixed output with
    -wavwrite. The wave is private: only the measurements of
    tools/neogeo_adpcm_b.py are written to the manifest. -sound none keeps
    MAME headless and the wave is written all the same.
    """
    import neogeo_adpcm_b as model
    work = a.work
    if work.exists():
        sys.exit(f"{work} exists; give a fresh scratch directory")
    work.mkdir(parents=True)
    build_set(a.regions, work)
    fixture = {r: sha256((a.regions / f"{r}.bin").read_bytes()) for r in REGION_FILES}
    mame_version = subprocess.run(["mame", "-version"], capture_output=True, text=True, check=True).stdout.strip()
    lines = [
        "topemu-neogeo-oracle-adpcm-b 1",
        f"oracle mame {mame_version}",
        f"script neogeo_oracle.lua sha256={sha256(LUA.read_bytes())}",
        f"script neogeo_adpcm_b.py sha256={sha256((HERE / 'neogeo_adpcm_b.py').read_bytes())}",
        "options " + " ".join(MAME_OPTIONS) + " -wavwrite <private wave> -hashpath <own softlist dir> -rompath <bios dir>;<set dir>",
        "fixture recipe=synthetic-adpcmb-v1 " + " ".join(f"{r}={h}" for r, h in fixture.items()),
    ]
    sets = [work / "roms"]
    hole = hole_address((a.regions / "P.bin").read_bytes())
    block = probe_block("adpcmb-mvs", work, "neogeo", ["tngc", "-bios", "euro"], [a.bios_dir, *sets], hole, lines)
    add_filled_set(a.regions, work, "tngcf", block)
    private = a.private
    private.mkdir(parents=True, exist_ok=True)
    wav = private / "adpcmb-mvs.wav"
    out = work / "boot-adpcmb"
    env = {"ORACLE_BREAKPOINTS": BOOT_BREAKPOINTS, "ORACLE_SECONDS": "60",
           "ORACLE_CART_STEPS": "100", "ORACLE_SETTLE": str(SETTLE_SECONDS)}
    meta = run_mame(out, work, "neogeo", ["tngcf", "-bios", "euro"], [a.bios_dir, *sets], "boot", extra_env=env,
                    mame_options=MAME_OPTIONS + ["-wavwrite", str(wav)])
    w = [int(x, 16) for x in meta["mailbox-words"].split()]
    lines.append(f"boot adpcmb-mvs result={meta['boot-result']} emulated-time={meta['boot-time']} "
                 f"mailbox-status={w[4]} stage={w[3]} reply2={w[9]:02x}")
    lines.append(f"wave-file sha256={sha256(wav.read_bytes())}")
    lines.extend(model.compare(wav, (a.regions / "VB.bin").read_bytes()[:256]))
    # A second boot must write the same wave.
    again = work / "boot-adpcmb-again"
    wav2 = work / "adpcmb-again.wav"
    run_mame(again, work, "neogeo", ["tngcf", "-bios", "euro"], [a.bios_dir, *sets], "boot", extra_env=env,
             mame_options=MAME_OPTIONS + ["-wavwrite", str(wav2)])
    lines.append(f"repeat adpcmb-mvs runs=2 identical={'yes' if wav.read_bytes() == wav2.read_bytes() else 'no'}")
    a.manifest.write_text("\n".join(lines) + "\n")
    print("wrote", a.manifest)


def eval_set_main(a) -> None:
    """Dump post-transform per-region SHA-256 hashes for one catalogue set.

    Reuses `run_mame(..., mode="regions")` so I-NG-QUAL (#925) compares every
    normalized region against the pinned MAME build without forking the oracle
    script. Writes hashes and lengths only — never ROM bytes.
    """
    work = a.work
    if work.exists():
        sys.exit(f"{work} exists; give a fresh scratch directory")
    work.mkdir(parents=True)
    set_name = a.eval_set.strip().lower()
    mame_bin = shutil.which("mame")
    if not mame_bin:
        sys.exit("mame not found on PATH")
    mame_version = subprocess.run([mame_bin, "-version"], capture_output=True, text=True, check=True).stdout.strip()
    lines = [
        "topemu-neogeo-oracle-eval-set 1",
        f"oracle mame {mame_version}",
        f"mame-binary-sha256 {sha256(Path(mame_bin).read_bytes())}",
        f"script neogeo_oracle.lua sha256={sha256(LUA.read_bytes())}",
        f"set {set_name}",
    ]
    out = work / f"eval-{set_name}"
    meta = run_mame(out, work, set_name, [], [a.set_dir, a.bios_dir], "regions")
    for region, tag in CART_TAGS.items():
        full = f"{PREFIX}:{tag}"
        if full not in meta["regions"]:
            lines.append(f"region {set_name} {region} tag={full} absent=yes")
            continue
        info = meta["regions"][full]
        name_on_disk = full.lstrip(":").replace(":", "_") + ".bin"
        data = (out / "regions.start" / name_on_disk).read_bytes()
        mirror_note = ""
        if region == "M1" and len(data) >= 0x20000 and (
            data[:0x10000] == data[0x10000:0x20000] or data[:0x10000] == b"\x00" * 0x10000
        ):
            data = data[0x10000:]
            mirror_note = " m1_mirror_stripped=yes"
        lines.append(
            f"region {set_name} {region} tag={full} length={len(data)} "
            f"width={info['width']} order={info['endian']}-endian sha256={sha256(data)}{mirror_note}"
        )
    shutil.rmtree(out)
    a.manifest.write_text("\n".join(lines) + "\n")
    print("wrote", a.manifest)


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for a in ("regions", "bios-dir", "aes-dir", "work", "private", "manifest"):
        ap.add_argument(f"--{a}", type=Path)
    ap.add_argument("--control-dir", type=Path)
    ap.add_argument("--eval-set", type=str,
                    help="dump post-transform region hashes for one catalogue set (I-NG-QUAL)")
    ap.add_argument("--set-dir", type=Path,
                    help="directory holding the catalogue set archive(s) for --eval-set")
    ap.add_argument("--adpcm-b", action="store_true",
                    help="only the ADPCM-B tone run on the MVS board (needs --regions of the synthetic-adpcmb-v1 variant)")
    a = ap.parse_args()
    if a.eval_set:
        needed = ["set_dir", "bios_dir", "work", "manifest"]
        missing = [n for n in needed if getattr(a, n) is None]
        if missing:
            ap.error("missing --" + ", --".join(n.replace("_", "-") for n in missing))
        eval_set_main(a)
        return
    needed = ["regions", "bios_dir", "work", "private", "manifest"] + ([] if a.adpcm_b else ["aes_dir"])
    missing = [n for n in needed if getattr(a, n) is None]
    if missing:
        ap.error("missing --" + ", --".join(n.replace("_", "-") for n in missing))
    if a.adpcm_b:
        adpcm_b_main(a)
        return
    work = a.work
    if work.exists():
        sys.exit(f"{work} exists; give a fresh scratch directory")
    work.mkdir(parents=True)
    build_set(a.regions, work)
    fixture = {r: sha256((a.regions / f"{r}.bin").read_bytes()) for r in REGION_FILES}
    fixture_p = (a.regions / "P.bin").read_bytes()

    mame_bin = shutil.which("mame")
    if not mame_bin:
        sys.exit("mame not found on PATH")
    mame_version = subprocess.run([mame_bin, "-version"], capture_output=True, text=True, check=True).stdout.strip()
    lines = [
        "topemu-neogeo-oracle 1",
        f"oracle mame {mame_version}",
        f"mame-binary-sha256 {sha256(Path(mame_bin).read_bytes())}",
        "mame-for-ai 38d342ae00aeed50494d00697b8ca14d56c7bdc1 (reference only: its MCP surface has no region read)",
        f"script neogeo_oracle.lua sha256={sha256(LUA.read_bytes())}",
        "options " + " ".join(MAME_OPTIONS) + " -hashpath <own softlist dir> -rompath <bios dir>;<set dir>",
        "fixture recipe=synthetic-oracle1-v1 " + " ".join(f"{r}={h}" for r, h in fixture.items()),
        "",
    ]
    private = a.private
    private.mkdir(parents=True, exist_ok=True)
    bios_zip = a.bios_dir / "neogeo.zip"
    aes_zip = a.aes_dir / "aes.zip"
    sets = [work / "roms"]

    def inputs(name: str, zips: dict) -> None:
        for zpath, names in zips.items():
            for n in names:
                data = member(zpath, n)
                lines.append(f"input {name} {n} length={len(data)} sha1={hashlib.sha1(data).hexdigest()}")
        lines.append(f"input-note {name} partial=yes (the firmware members this run reads; not the whole set)")

    # 1. Synthetic cartridge on the MVS board, both CPUs traced from reset. Twice,
    # to prove the capture repeats byte for byte.
    out = private / "synthetic-mvs"
    meta = run_mame(out, work, "neogeo", ["tngc", "-bios", "euro"], [a.bios_dir, *sets], "reset")
    lines.append("run-args synthetic-mvs neogeo tngc -bios euro")
    inputs("synthetic-mvs", {bios_zip: ["sp-s2.sp1", "sm1.sm1", "sfix.sfix", "000-lo.lo"]})
    describe_run("synthetic-mvs", out, meta, fixture, lines)
    again = work / "repeat"
    meta2 = run_mame(again, work, "neogeo", ["tngc", "-bios", "euro"], [a.bios_dir, *sets], "reset")
    same = all((out / f).read_bytes() == (again / f).read_bytes()
               for f in ("m68k.trace", "z80.trace", "meta.txt")) and \
        all((out / "regions.start" / f.name).read_bytes() == f.read_bytes()
            for f in (again / "regions.start").iterdir()) and \
        all((out / "bus" / f.name).read_bytes() == f.read_bytes() for f in (again / "bus").iterdir())
    mvs_hole = hole_address(fixture_p)
    block = probe_block("synthetic-mvs", work, "neogeo", ["tngc", "-bios", "euro"], [a.bios_dir, *sets], mvs_hole, lines)
    add_filled_set(a.regions, work, "tngcf", block)
    boot_probe("synthetic-mvs", work, "neogeo", ["tngcf", "-bios", "euro"], [a.bios_dir, *sets], lines, private)
    # The cartridge trace must repeat byte for byte too.
    first_cart = (private / "synthetic-mvs" / "cart.trace").read_bytes()
    again_lines = []
    boot_probe("synthetic-mvs-again", work, "neogeo", ["tngcf", "-bios", "euro"], [a.bios_dir, *sets], again_lines, private)
    second_cart = (private / "synthetic-mvs-again" / "cart.trace").read_bytes()
    shutil.rmtree(private / "synthetic-mvs-again")
    cart_same = first_cart == second_cart
    lines.append(f"repeat synthetic-mvs runs=2 identical={'yes' if same else 'no'}")
    lines.append(f"repeat synthetic-mvs-cart runs=2 identical={'yes' if cart_same else 'no'}")
    shutil.rmtree(again)
    shutil.rmtree(out / "regions.end")
    clocks("neogeo", lines)
    clocks("aes", lines)
    lines.append("")

    # 2. Same cartridge, P member stored word swapped and loaded with the swap flag.
    out2 = private / "synthetic-mvs-wordswap"
    meta = run_mame(out2, work, "neogeo", ["tngcw", "-bios", "euro"], [a.bios_dir, *sets], "regions")
    lines.append("run-args synthetic-mvs-wordswap neogeo tngcw -bios euro")
    describe_run("synthetic-mvs-wordswap", out2, meta, fixture, lines)
    shutil.rmtree(out2 / "regions.end")
    lines.append("")

    # 3. Synthetic cartridge on the AES board.
    out3 = private / "synthetic-aes"
    meta = run_mame(out3, work, "aes", ["-cart", "tngc", "-bios", "asia"], [a.aes_dir, a.bios_dir, *sets], "reset")
    lines.append("run-args synthetic-aes aes -cart tngc -bios asia")
    inputs("synthetic-aes", {aes_zip: ["neo-epo.bin"], bios_zip: ["000-lo.lo"]})
    describe_run("synthetic-aes", out3, meta, fixture, lines)
    shutil.rmtree(out3 / "regions.end")
    aes_block = probe_block("synthetic-aes", work, "aes", ["-cart", "tngc", "-bios", "asia"],
                            [a.aes_dir, a.bios_dir, *sets], mvs_hole, lines)
    if aes_block != block:
        sys.exit("the MVS and AES BIOS images gave different blocks")
    boot_probe("synthetic-aes", work, "aes", ["-cart", "tngcf", "-bios", "asia"],
               [a.aes_dir, a.bios_dir, *sets], lines, private)
    lines.append("")

    # 4. Post-transform control: a real set whose P member is scrambled at load.
    if a.control_dir:
        zpath = a.control_dir / "kof98.zip"
        ctl = work / "control"
        meta = run_mame(ctl, work, "kof98", [], [a.control_dir, a.bios_dir], "regions")
        info = meta["regions"][":cslot1:maincpu"]
        region = (ctl / "regions.start" / "cslot1_maincpu.bin").read_bytes()
        raw = bytearray(len(region))
        for zip_member, offset in (("242-p1.p1", 0), ("242-p2.sp2", 0x200000)):
            data = member(zpath, zip_member)
            raw[offset:offset + len(data)] = data
        for i in range(0, len(raw) - 1, 2):
            raw[i], raw[i + 1] = raw[i + 1], raw[i]
        first = next((i for i in range(len(region)) if region[i] != raw[i]), None)
        blocks = [i // 0x100000 for i in range(0, len(region), 0x100000)
                  if region[i:i + 0x100000] != bytes(raw[i:i + 0x100000])]
        block_list = ",".join(str(b) for b in blocks)
        lines.append("run-args control-kof98 kof98 (arcade set, cartridge regions under the slot)")
        lines.append(f"control control-kof98 P tag=:cslot1:maincpu length={len(region)} width={info['width']} "
                     f"order={info['endian']}-endian region-sha256={sha256(region)} "
                     f"members-word-swapped-sha256={sha256(bytes(raw))} differs-from-members={'yes' if first is not None else 'no'} "
                     f"first-difference={first} differing-1MiB-blocks={block_list} "
                     f"member-sha1s={'/'.join(hashlib.sha1(member(zpath, m)).hexdigest() for m in ('242-p1.p1', '242-p2.sp2'))}")
        lines.append(f"control control-kof98 other-regions " + " ".join(
            f"{t}={meta['regions'][t]['size']}" for t in sorted(meta["regions"])))
        shutil.rmtree(ctl)
        boot_probe("control-kof98", work, "kof98", [], [a.control_dir, a.bios_dir], lines)
    a.manifest.write_text("\n".join(lines) + "\n")
    print("wrote", a.manifest)


main()
