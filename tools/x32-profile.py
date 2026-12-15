#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Nine paired, native 32X PMU runs. Uses md-profile's checked Linux counters.

Build: cargo build --release -p top-bench --features x32-bench --bin x32-bench
Scratch/target must be private, and corpus files are addressed only by decoded
SHA-1 under TOP_X32_CORPUS. No private anchors or media are written by this tool.
"""
import argparse
import contextlib
import fcntl
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import platform
import statistics
import subprocess
import sys
import tempfile
import time

spec = importlib.util.spec_from_file_location("md_profile", Path(__file__).with_name("md-profile.py"))
md = importlib.util.module_from_spec(spec)
spec.loader.exec_module(md)
RUNS = 9


def cpu_stat():
    rows={}
    for line in Path("/proc/stat").read_text().splitlines():
        parts=line.split()
        if parts and parts[0].startswith("cpu") and parts[0][3:].isdigit():
            values=list(map(int,parts[1:9]))
            rows[int(parts[0][3:])]=(sum(values),values[3]+values[4])
    return rows


def busy(before,after,cpus):
    result={}
    for cpu in sorted(cpus):
        total=after[cpu][0]-before[cpu][0]
        idle=after[cpu][1]-before[cpu][1]
        result[str(cpu)]=100*(total-idle)/total if total else 0
    return result


def siblings(cpu):
    result=set()
    for part in Path(f"/sys/devices/system/cpu/cpu{cpu}/topology/thread_siblings_list").read_text().strip().split(","):
        ends=part.split("-")
        result.update(range(int(ends[0]),int(ends[-1])+1))
    return result


def choose_cpu(affinity):
    before=cpu_stat()
    time.sleep(3)
    after=cpu_stat()
    loads=busy(before,after,affinity)
    pairs={tuple(sorted(siblings(cpu)&affinity)) for cpu in affinity}
    pair=min(pairs,key=lambda pair:(sum(loads[str(cpu)] for cpu in pair),max(loads[str(cpu)] for cpu in pair),pair))
    return min(pair,key=lambda cpu:(loads[str(cpu)],cpu)),{ "sample_seconds":3,"busy_percent":loads,"selected_pair":pair}


def identity(binary):
    return {"sha256": hashlib.sha256(Path(binary).read_bytes()).hexdigest(),
            "compiler": subprocess.check_output(["rustc", "-Vv"], text=True),
            "commit": subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip(),
            "dirty": bool(subprocess.check_output(["git", "status", "--porcelain"], text=True)),
            "release": {"lto": os.environ.get("CARGO_PROFILE_RELEASE_LTO","fat"), "codegen_units": os.environ.get("CARGO_PROFILE_RELEASE_CODEGEN_UNITS","1")},
            "rustflags":os.environ.get("RUSTFLAGS",""),"cargo_encoded_rustflags":os.environ.get("CARGO_ENCODED_RUSTFLAGS","")}


@contextlib.contextmanager
def environment(changes):
    old = dict(os.environ)
    try:
        for key in ("TOP_X32_COUNTERS", "TOP_X32_VALIDATE", "TOP_X32_EXACT", "TOP_X32_NO_DIGEST", "TOP_X32_RESTORE", "TOP_X32_PROFILE"):
            os.environ.pop(key, None)
        os.environ.update(changes)
        yield
    finally:
        os.environ.clear()
        os.environ.update(old)


class NativeHold(md.Hold):
    def finish(self):
        # Diagnostics deliberately run after DONE and outside the PMU. Nine
        # rewind trials can take longer than md-bench's 30-second exit grace.
        self.child.stdin.write("\n")
        self.child.stdin.flush()
        try:
            code=self.child.wait(timeout=self.timeout)
        except subprocess.TimeoutExpired as error:
            raise md.ProfileError("native diagnostics did not finish") from error
        if code:
            raise md.ProfileError(f"native benchmark exited with status {code}")


def task_cpu_seconds(pid):
    fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")


def run(binary, row, fields, cpu, directory, *, counted=False, validate=False, digest=True, exact=False, restore=False, profile=False, pmu=True):
    report = Path(directory) / "run.json"
    changes = {"TOP_X32_REPORT": str(report)}
    for key, enabled in (("COUNTERS", counted), ("VALIDATE", validate), ("NO_DIGEST", not digest), ("EXACT", exact), ("RESTORE", restore), ("PROFILE", profile)):
        if enabled:
            changes["TOP_X32_" + key] = "1"
    fds = []
    # Hold handles affinity, timeout, malformed protocol, child kill/reap and
    # descriptor ownership. Its third positional is forwarded verbatim; this
    # binary deliberately interprets it as completed fields, not seconds.
    with environment(changes), NativeHold(binary, row, fields, cpu) as hold:
        try:
            pid = hold.ready()
            if pmu:
                fds = [md.perf_open(pid, md.INSTRUCTIONS), md.perf_open(pid, md.CYCLES)]
                for fd in fds:
                    fcntl.ioctl(fd, md.RESET, 0)
                    fcntl.ioctl(fd, md.ENABLE, 0)
            task_before=task_cpu_seconds(pid)
            before=cpu_stat()
            load_before=os.getloadavg()
            start = time.perf_counter()
            hold.run()
            wall = time.perf_counter() - start
            task_seconds=task_cpu_seconds(pid)-task_before
            after=cpu_stat()
            load_after=os.getloadavg()
            if fds:
                for fd in fds:
                    fcntl.ioctl(fd, md.DISABLE, 0)
                instructions = md.read_count(fds[0])
                cycles = md.read_count(fds[1])
            else:
                instructions = None
                cycles = None
            hold.finish()
            diagnostic_after=cpu_stat()
        finally:
            for fd in fds:
                os.close(fd)
    result = json.loads(report.read_text())
    result.update(instructions=instructions,cycles=cycles, protocol_wall=wall,cpu=cpu,
                  task_cpu_seconds=task_seconds,task_cpu_share=task_seconds/wall,
                  cpu_busy_percent=busy(before,after,siblings(cpu)),
                  diagnostic_cpu_busy_percent=busy(after,diagnostic_after,siblings(cpu)),load_before=load_before,load_after=load_after,
                  wall_qualification="indicative (shared host)")
    return result


def work(row):
    return tuple(json.dumps(row[key], sort_keys=True) for key in
                 ("identities_sha1", "warmup_fields", "fields", "start", "end", "ticks", "pcm_frames", "retirements", "final_hash"))


def equivalent(a, b):
    if work(a) != work(b):
        raise md.ProfileError("different guest work, native interval or canonical state")
    if a["field_hashes"] != b["field_hashes"] or a["native_media"] != b["native_media"] or a["pcm_sha1"] != b["pcm_sha1"]:
        raise md.ProfileError("counter/exact native dual-raster, PCM or per-field state mismatch")


def summarize(rows):
    counts = [r["instructions"] / r["fields"] for r in rows]
    wall = [r["wall"] / r["fields"] for r in rows]
    return {"instructions_per_field": statistics.median(counts),
            "fields_per_second": 1 / statistics.median(wall),
            "wall_ms_per_field": 1000 * statistics.median(wall),
            "instruction_range": [min(counts), max(counts)],
            "wall_range_ms": [1000 * min(wall), 1000 * max(wall)],
            "wall_qualification":"indicative (shared host); no wall threshold"}


def restore_summary(trials):
    groups={}
    for depth in (1,2,8):
        rows=[row for row in trials if row["depth"]==depth]
        if len(rows)!=RUNS:
            raise md.ProfileError("restore requires nine identical-anchor trials per depth")
        keys=("rewind_restore_ns","rewind_first_field_ns","speculative_reload_ns","speculative_first_field_ns","speculative_fields_ns","speculative_amortized_total_ns_per_field")
        groups[str(depth)]={key:{"median":statistics.median(r[key] for r in rows),
                                "range":[min(r[key] for r in rows),max(r[key] for r in rows)]} for key in keys}
    return {"frequency_fields":1,"by_depth":groups,"trials":trials,
            "shipping_run_ahead":"unavailable for S32x; speculative reload prerequisite measured",
            "cold_descriptor_rebuild":"no descriptors before PR 9; existing rebuild included in restore"}


def campaign(binary, counter_binary, row, fields, cpu, directory):
    validate = run(binary, row, fields, cpu, directory, validate=True, pmu=False)
    counted = run(counter_binary, row, fields, cpu, directory, validate=True, counted=True, pmu=False)
    equivalent(validate, counted)
    structural = counted["structural"]["counts"]
    for key in ("pair.grants", "pair.waits", "master.retired", "slave.retired", "md.cart_posts", "x.outward_posts", "sh.return.dormant", "master.silent_retired", "slave.silent_retired"):
        if not structural.get(key):
            raise md.ProfileError(f"missing structural coverage {key}")
    ordinary, disabled, instrumented = [], [], []
    for index in range(RUNS):
        print(f"{row}: paired PMU run {index+1}/{RUNS}",file=sys.stderr,flush=True)
        # Alternate order to limit systematic thermal/load drift in digest price.
        pair = {}
        for digest in ((True, False) if index % 2 == 0 else (False, True)):
            pair[digest] = run(binary, row, fields, cpu, directory, digest=digest)
            if work(pair[digest]) != work(validate):
                raise md.ProfileError("PMU replay differs from validation anchor")
        ordinary.append(pair[True])
        disabled.append(pair[False])
        instrumented.append(run(counter_binary, row, fields, cpu, directory, counted=True))
        if work(instrumented[-1]) != work(validate):
            raise md.ProfileError("counted PMU replay differs")
    differences = [(a["instructions"] - b["instructions"]) / fields for a, b in zip(ordinary, disabled)]
    walls = [(a["wall"] - b["wall"]) * 1000 / fields for a, b in zip(ordinary, disabled)]
    restored = run(binary, row, fields, cpu, directory, restore=True, pmu=False)
    profiled = run(binary, row, fields, cpu, directory, profile=True, pmu=False)
    if work(profiled) != work(validate):
        raise md.ProfileError("profiled replay differs")
    raw_buckets=profiled["profile"]["buckets"]
    if any(bucket["instructions"] is None for bucket in raw_buckets.values()):
        raise md.ProfileError("profile PMU unavailable or multiplexed")
    raw_total=sum(bucket["instructions"] for bucket in raw_buckets.values())
    clean_total=statistics.median(r["instructions"] for r in ordinary)
    reconciliation={"clean_whole_instructions":clean_total,"raw_profile_whole_instructions":raw_total,
                    "profile_perturbation_and_unassigned_difference":raw_total-clean_total,
                    "raw_presentation_unassigned":raw_buckets["Presentation"]["instructions"],
                    "status":"raw diagnostic brackets; overhead retained; no optimization cost credit"}
    return {"ordinary": summarize(ordinary), "counted": summarize(instrumented),
            "profile": profiled["profile"],"reconciliation":reconciliation,
            "digest_price": {"instructions_per_field": statistics.median(differences),
                             "wall_ms_per_field": statistics.median(walls), "paired_instructions": differences, "paired_wall_ms": walls},
            "runs": {"ordinary": ordinary, "digest_disabled": disabled, "counted": instrumented},
            "validation": validate, "structural": counted["structural"], "restore": restore_summary(restored["restore"])}


def shared_campaign(binary, row, fields, cpu, directory):
    rows = [run(binary, row, fields, cpu, directory) for _ in range(RUNS)]
    for result in rows[1:]:
        for key in ("payload_sha1","mounted_media","profile","start","end","ticks","fields","pcm_frames","pixels","final_hash","native_digests"):
            if result[key] != rows[0][key]:
                raise md.ProfileError(f"shared-runtime replay changed {key}")
    return {"ordinary":summarize(rows),"runs":rows}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True)
    parser.add_argument("--counter-binary", required=True)
    parser.add_argument("--row", choices=("synthetic", "after-burner", "chaotix", "brutal", "md", "pbc", "mode1", "mode1-active"), default="synthetic")
    parser.add_argument("--fields", type=int, default=8)
    parser.add_argument("--cpu", type=int, help="default: least-loaded physical pair after a 3-second /proc/stat sample")
    parser.add_argument("--json", required=True)
    parser.add_argument("--append", action="store_true", help="add this row to a baseline with the same two binary hashes")
    args = parser.parse_args()
    affinity=os.sched_getaffinity(0)
    if args.cpu is None:
        args.cpu,selection=choose_cpu(affinity)
    else:
        selection={"explicit_cpu":args.cpu}
    if args.fields <= 0 or args.cpu not in affinity:
        parser.error("positive fields and an available CPU are required")
    binary = str(Path(args.binary).resolve())
    counter_binary = str(Path(args.counter_binary).resolve())
    affinity=os.sched_getaffinity(0)
    sibling_path=Path(f"/sys/devices/system/cpu/cpu{args.cpu}/topology/thread_siblings_list")
    pair=siblings(args.cpu)
    helper_cpus=affinity-pair
    if helper_cpus:
        os.sched_setaffinity(0,helper_cpus)
    with tempfile.TemporaryDirectory(prefix="x32-profile-", dir=os.environ.get("TMPDIR")) as directory:
        result = {"schema": 1,"captured_at":time.strftime("%Y-%m-%dT%H:%M:%SZ",time.gmtime()),
                  "workload_source_sha256":{name:hashlib.sha256(Path(name).read_bytes()).hexdigest() for name in (
                      "testroms/x32/bench.rs","testroms/x32/bench.sha1","testroms/shared-bench.sha1",
                      "testroms/mcd/bench.cue.in","testroms/mcd/main.s","testroms/mcd/sub.s",
                      "testroms/mcd/active-main.s","testroms/mcd/active-sub.s","testroms/mcd/SHA256SUMS")},
                  "protocol": {"runs": RUNS, "metric": "retired user instructions; no multiplexing", "cpu": args.cpu,"selection":selection,"qualifying_metric":"user instructions","wall":"indicative (shared host); no wall threshold"},
                  "binary": identity(binary), "counter_binary": identity(counter_binary), "host": {"platform": platform.platform(), "load": os.getloadavg(),
                  "cpu_model":next(line.split(":",1)[1].strip() for line in Path("/proc/cpuinfo").read_text().splitlines() if line.startswith("model name")),
                  "smt_siblings": Path(f"/sys/devices/system/cpu/cpu{args.cpu}/topology/thread_siblings_list").read_text().strip()},
                  "rows": {args.row: campaign(binary, counter_binary, args.row, args.fields, args.cpu, directory) if args.row not in ("md","pbc","mode1","mode1-active") else shared_campaign(binary,args.row,args.fields,args.cpu,directory)},
                  "corpus": {name: "unavailable; private SHA-1-addressed files optional" for name in ("after-burner", "chaotix", "brutal") if name != args.row}}
        result["rows"][args.row]["affinity_selection"]={"cpu":args.cpu,"pair":sorted(pair),"selection":selection,"wall":"indicative (shared host)"}
        destination=Path(args.json)
        if args.append and destination.exists():
            previous=json.loads(destination.read_text())
            for key in ("binary","counter_binary"):
                if previous[key]["sha256"]!=result[key]["sha256"]:
                    raise md.ProfileError("cannot combine baselines from different binaries")
            previous["rows"].update(result["rows"])
            result=previous
        result["corpus"]={name:("measured" if name in result["rows"] else "unavailable; private SHA-1-addressed files optional") for name in ("after-burner","chaotix","brutal")}
        result["unavailable"]={"mcd-disc":"no shipping disc-boot constructor in this revision (design stage 5g)",
                               "s32x-run-ahead":"no shipping native S32x run-ahead; fixed-depth reload prerequisite measured"}
        destination.write_text(json.dumps(result, indent=2) + "\n")


if __name__ == "__main__":
    main()
