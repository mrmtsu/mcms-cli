"""Measure fresh microcms processes on macOS or Linux using synthetic data.

Example: python3 scripts/benchmark.py --out results.json old=./previous new=./microcms
"""

import argparse
from datetime import datetime, timezone
from hashlib import sha256
import json
from math import ceil
import os
from pathlib import Path
import platform
from statistics import median
import subprocess
import sys
import tempfile
from time import perf_counter_ns

ROOT = Path(__file__).resolve().parents[1]
CASES = {
    "help": [["--help"]],
    "spec": [["spec", "--json"]],
    "list": [["content", "list", "notes", "--limit", "100", "--json"]],
    "diff": [["content", "snapshot", "diff", "before.json", "after.json", "--json"]],
    "workflow": [
        ["auth", "status", "--json"],
        ["search", "content", "--scope", "spec", "--json"],
        ["task", "suggest", "delete", "--json"],
        ["content", "list", "notes", "--json"],
        ["content", "get", "notes", "1", "--json"],
    ],
}


def fixtures(home, records):
    base = json.loads((ROOT / "tests/fixtures/analysis/saved.json").read_bytes())
    posts = next(item for item in base["contents"] if item["endpoint"] == "posts")
    scope = next(item for item in base["scope"]["endpoints"] if item["endpoint"] == "posts")
    scope["recordCount"] = records
    for side in ("before", "after"):
        posts["records"] = [
            {
                "id": str(i),
                "title": f"article {i} " + ("更新" if i % 500 == 0 and side == "after" else "original"),
                "categories": [{"id": "A" if i % 1500 or side == "before" else "C"}],
            }
            for i in range(records)
        ]
        (home / f"{side}.json").write_text(
            json.dumps(base, ensure_ascii=False, separators=(",", ":")), encoding="utf-8"
        )
    notes = {str(i): {"title": f"title-{i}"} for i in range(100)}
    (home / "store.json").write_text(json.dumps({"endpoints": {"notes": notes}}), encoding="utf-8")
    return {p.name: sha256(p.read_bytes()).hexdigest() for p in sorted(home.glob("*.json"))}


def environment(home):
    return {
        "HOME": str(home), "USERPROFILE": str(home), "PATH": "",
        "MICROCMS_CLI_CONFIG_HOME": str(home),
        "MCMS_CLI_SECURITY_COMMAND": str(home / "disabled"),
        "MICROCMS_CONTENT_API_BASE_URL": "http://127.0.0.1:1",
        "MICROCMS_MANAGEMENT_API_BASE_URL": "http://127.0.0.1:1",
        "MICROCMS_API_KEY": "synthetic-only", "MICROCMS_SERVICE_DOMAIN": "mock",
        "MICROCMS_CONTENT_MOCK_FILE": "store.json",
    }


def valid(args, raw, records):
    if args == ["--help"]:
        return b"Usage: microcms" in raw and b"content" in raw
    body = json.loads(raw)
    if body.get("ok") is not True:
        return False
    data = body["data"]
    match args:
        case ["spec", *_]:
            paths = {cmd["path"] for cmd in data["commands"]}
            return data["name"] == "microcms" and {"content list", "content snapshot diff"} <= paths
        case ["content", "snapshot", "diff", *_]:
            counts = data["summary"]
            return (data["hasDiff"] is True and counts["renamedContents"] == ceil(records / 500)
                    and counts["addedReferences"] == counts["removedReferences"] == ceil(records / 1500))
        case ["auth", "status", *_]:
            return data["serviceDomain"] == "mock" and data["apiKeySource"] == "env" and data["apiKeyAvailable"] is True
        case ["search", *_]:
            return data["scope"] == "spec" and any(hit["ref"].startswith("content ") for hit in data["hits"])
        case ["task", "suggest", *_]:
            return any(task["id"] == "content-delete" for task in data["suggestions"])
        case ["content", "list", *_]:
            count = 100 if "--limit" in args else 10
            return (data["totalCount"] == 100 and len(data["contents"]) == count
                    and all(row["title"] == "title-" + row["id"] for row in data["contents"]))
        case ["content", "get", *_]:
            return data["id"] == "1" and data["title"] == "title-1"
    raise ValueError(f"Missing result check for {args}")


def measure(command, sequence, home, env, buf, records):
    elapsed = peak = 0
    for args in sequence:
        buf.seek(0)
        buf.truncate()
        start = perf_counter_ns()
        proc = subprocess.Popen([*command, *args], cwd=home, env=env,
                                stdin=subprocess.DEVNULL, stdout=buf, stderr=buf)
        _, status, usage = os.wait4(proc.pid, 0)
        elapsed += perf_counter_ns() - start
        proc.returncode = os.waitstatus_to_exitcode(status)
        peak = max(peak, usage.ru_maxrss)
        buf.seek(0)
        if proc.returncode or not valid(args, buf.read(), records):
            raise RuntimeError(f"Unexpected result for {args} (exit {proc.returncode})")
    # A workflow sums subprocess durations and reports the largest individual RSS.
    return {"ms": elapsed / 1e6, "rssBytes": peak * (1 if sys.platform == "darwin" else 1024)}


def summary(samples):
    result = {}
    for key in samples[0]:
        values = sorted(sample[key] for sample in samples)
        result[key] = {"median": median(values), "p95": values[ceil(.95 * len(values)) - 1]}
    return result


def executable(path):
    path = Path(path)
    info = {"binarySha256": sha256(path.read_bytes()).hexdigest(), "binaryBytes": path.stat().st_size}
    source = path.with_name("SOURCE")
    if source.is_file() and source.stat().st_size == 41:
        info["sourceSha"] = source.read_text(encoding="ascii").strip()
    return info


def benchmark(commands, *, runs=50, records=10_000, warmups=5):
    if sys.platform not in ("darwin", "linux"):
        raise SystemExit("This benchmark requires macOS or Linux for wait4 peak RSS.")
    if not commands or runs < 1 or records < 1 or warmups < 0:
        raise ValueError("Provide a command, positive runs and records, and non-negative warmups.")
    labels = list(commands)
    result = {
        "startedUtc": datetime.now(timezone.utc).isoformat(),
        "host": platform.platform(),
        "cpu": platform.processor() or platform.machine(),
        "executables": {name: executable(cmd[0]) for name, cmd in commands.items()},
        "recordsPerSnapshot": records + 5, "mockRecords": 100,
        "order": "Rotate executables left by case index plus round index, both zero-based",
        "warmups": warmups, "runs": runs, "cases": CASES,
        "first": {}, "samples": {}, "summary": {},
    }
    with tempfile.TemporaryDirectory() as tmp, tempfile.TemporaryFile() as buf:
        home = Path(tmp)
        result["dataSha256"] = fixtures(home, records)
        env = environment(home)
        for case_index, (case, sequence) in enumerate(CASES.items()):
            first = {}
            samples = {label: [] for label in labels}
            for i in range(1 + warmups + runs):
                shift = (case_index + i) % len(labels)
                for label in labels[shift:] + labels[:shift]:
                    try:
                        sample = measure(commands[label], sequence, home, env, buf, records)
                    except (RuntimeError, ValueError, KeyError) as exc:
                        raise RuntimeError(f"{label}, {case}, round {i}: {exc}") from exc
                    if i == 0:
                        first[label] = sample
                    elif i > warmups:
                        samples[label].append(sample)
            result["first"][case] = first
            result["samples"][case] = samples
            result["summary"][case] = {key: summary(vals) for key, vals in samples.items()}
            print(case, result["summary"][case], flush=True)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executables", nargs="+", metavar="[LABEL=]PATH")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--runs", type=int, default=50)
    parser.add_argument("--records", type=int, default=10_000)
    args = parser.parse_args()
    commands = {}
    for target in args.executables:
        label, _, path = target.rpartition("=")
        label = label or Path(path).name
        if label in commands:
            parser.error("Duplicate executable label. Use unique LABEL=PATH arguments.")
        binary = Path(path).resolve(strict=True)
        if binary == args.out.resolve():
            parser.error("Output path matches an executable.")
        commands[label] = [str(binary)]
    result = benchmark(commands, runs=args.runs, records=args.records)
    args.out.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
