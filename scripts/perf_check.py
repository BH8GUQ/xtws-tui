#!/usr/bin/env python3
"""Runs the release decode benchmark and enforces regression thresholds.

Usage:
    python3 scripts/perf_check.py [path/to/perf_probe] [--log existing.log]

Thresholds can be overridden with environment variables:
    PERF_MAX_FT8_MS=2000        mean single-signal FT8 decode time
    PERF_MAX_FT4_MS=2000        mean FT4 decode time (wall)
    PERF_MAX_CROWDED_MS=6000    mean 5-signal FT8 decode time
    PERF_MAX_RSS_MB=256         peak resident memory
    PERF_MIN_SENS_DB=-19        FT8 50% sensitivity must be at or below this SNR
    PERF_MIN_FT4_SENS_DB=-16    FT4 50% sensitivity must be at or below this SNR
"""

import os
import re
import subprocess
import sys


def fail(message):
    print(f"PERF FAIL: {message}")
    return False


def num(pattern, text, name):
    match = re.search(pattern, text)
    if not match:
        raise SystemExit(f"missing probe output: {name}")
    return float(match.group(1))


def main():
    args = sys.argv[1:]
    log_path = None
    binary = "target/release/examples/perf_probe"
    if "--log" in args:
        index = args.index("--log")
        log_path = args[index + 1]
        args = args[:index] + args[index + 2 :]
    if args:
        binary = args[0]

    if log_path:
        text = open(log_path, encoding="utf-8").read()
    else:
        env = os.environ.copy()
        env.setdefault("PROBE_TRIALS", "10")
        env.setdefault("PROBE_RUNTIME", "10")
        env.setdefault("PROBE_FT4_RUNTIME", "5")
        result = subprocess.run(
            [binary], env=env, capture_output=True, text=True, timeout=600
        )
        print(result.stdout, end="")
        if result.stderr:
            print(result.stderr, file=sys.stderr, end="")
        if result.returncode != 0:
            raise SystemExit(f"perf_probe exited with {result.returncode}")
        text = result.stdout

    ft8_ms = num(r"PROBE ft8_runtime .* mean_ms=([\d.]+)", text, "ft8 mean")
    ft4_ms = num(r"PROBE ft4_runtime .* mean_ms=([\d.]+)", text, "ft4 mean")
    crowded_ms = num(
        r"PROBE crowded_runtime .* mean_ms=([\d.]+)", text, "crowded mean"
    )
    crowded_rows = num(
        r"PROBE crowded_runtime .* decoded_rows_avg=([\d.]+)", text, "crowded rows"
    )
    hwm_kb = num(r"PROBE memory_final .* hwm_kb=(\d+)", text, "peak memory")
    sens50 = num(
        r"PROBE sensitivity_summary .* threshold_50_db=(-?[\d.]+)", text, "ft8 sens"
    )
    ft4_sens50 = num(
        r"PROBE ft4_sensitivity_summary .* threshold_50_db=(-?[\d.]+)",
        text,
        "ft4 sens",
    )

    max_ft8 = float(os.environ.get("PERF_MAX_FT8_MS", "2000"))
    max_ft4 = float(os.environ.get("PERF_MAX_FT4_MS", "2000"))
    max_crowded = float(os.environ.get("PERF_MAX_CROWDED_MS", "6000"))
    max_rss_mb = float(os.environ.get("PERF_MAX_RSS_MB", "256"))
    min_sens = float(os.environ.get("PERF_MIN_SENS_DB", "-19"))
    min_ft4_sens = float(os.environ.get("PERF_MIN_FT4_SENS_DB", "-16"))
    hwm_mb = hwm_kb / 1024.0

    checks = [
        (ft8_ms <= max_ft8, f"FT8 mean {ft8_ms:.1f} ms <= {max_ft8:.0f} ms"),
        (ft4_ms <= max_ft4, f"FT4 mean {ft4_ms:.1f} ms <= {max_ft4:.0f} ms"),
        (
            crowded_ms <= max_crowded,
            f"crowded FT8 mean {crowded_ms:.1f} ms <= {max_crowded:.0f} ms",
        ),
        (
            crowded_rows >= 4.0,
            f"crowded decode rows {crowded_rows:.1f} >= 4.0",
        ),
        (hwm_mb <= max_rss_mb, f"peak RSS {hwm_mb:.1f} MiB <= {max_rss_mb:.0f} MiB"),
        (
            sens50 <= min_sens,
            f"FT8 50% sensitivity {sens50:.0f} dB <= {min_sens:.0f} dB",
        ),
        (
            ft4_sens50 <= min_ft4_sens,
            f"FT4 50% sensitivity {ft4_sens50:.0f} dB <= {min_ft4_sens:.0f} dB",
        ),
    ]

    ok = True
    for passed, description in checks:
        print(f"PERF {'PASS' if passed else 'FAIL'}: {description}")
        ok = ok and passed

    if not ok:
        raise SystemExit(1)
    print("PERF PASS: all performance checks passed")


if __name__ == "__main__":
    main()
