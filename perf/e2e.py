#!/usr/bin/env python3
"""Black-box end-to-end performance check against the compiled xtws-tui binary.

Builds nothing itself; CI builds target/release/xtws-tui and the wav_gen example,
then this script feeds synthetic WAV slots into the real binary via --wav and
measures wall time, CPU time, peak child RSS and decoded message counts.
"""

import os
import resource
import subprocess
import sys
import tempfile
import time
from pathlib import Path


def run_decode(binary, wav, config, timeout=60):
    env = os.environ.copy()
    env["XTWS_CONFIG"] = str(config)
    usage_before = resource.getrusage(resource.RUSAGE_CHILDREN)
    start = time.perf_counter()
    result = subprocess.run(
        [str(binary), "--wav", str(wav)],
        env=env,
        capture_output=True,
        text=True,
        timeout=timeout,
    )
    wall_ms = (time.perf_counter() - start) * 1000.0
    usage_after = resource.getrusage(resource.RUSAGE_CHILDREN)
    cpu_s = (usage_after.ru_utime + usage_after.ru_stime) - (
        usage_before.ru_utime + usage_before.ru_stime
    )
    rss_kb = usage_after.ru_maxrss
    if result.returncode != 0:
        raise SystemExit(
            f"xtws-tui --wav failed ({result.returncode}): {result.stderr.strip()}"
        )
    decoded = len([line for line in result.stdout.splitlines() if line.strip()])
    return decoded, wall_ms, cpu_s * 1000.0, rss_kb


def main():
    if len(sys.argv) != 3:
        raise SystemExit("usage: e2e.py <xtws-tui> <wav_gen>")
    binary = Path(sys.argv[1]).resolve()
    wav_gen = Path(sys.argv[2]).resolve()
    repo = Path(__file__).resolve().parent.parent
    example_config = repo / "config" / "config.toml.example"
    if not binary.exists() or not wav_gen.exists():
        raise SystemExit("missing compiled binary or wav_gen example")

    with tempfile.TemporaryDirectory(prefix="xtws-perf-") as tmp:
        work = Path(tmp)
        config = work / "config.toml"
        config.write_text(
            example_config.read_text(encoding="utf-8")
            .replace('callsign = "N0CALL"', 'callsign = "N0CALL"'),
            encoding="utf-8",
        )

        cases = []
        single = work / "single.wav"
        subprocess.run([str(wav_gen), str(single), "1", "0"], check=True)
        decoded, wall_ms, cpu_ms, rss_kb = run_decode(binary, single, config)
        print(
            f"PERF_E2E single signals=1 decoded={decoded} wall_ms={wall_ms:.1f} "
            f"cpu_ms={cpu_ms:.1f} maxrss_kb={rss_kb}"
        )
        cases.append(("single", decoded >= 1, wall_ms <= 5000.0, "decoded>=1"))

        crowd = work / "crowd.wav"
        subprocess.run([str(wav_gen), str(crowd), "5", "0"], check=True)
        decoded, wall_ms, cpu_ms, rss_kb = run_decode(binary, crowd, config)
        print(
            f"PERF_E2E crowd signals=5 decoded={decoded} wall_ms={wall_ms:.1f} "
            f"cpu_ms={cpu_ms:.1f} maxrss_kb={rss_kb}"
        )
        cases.append(("crowd", decoded >= 4, wall_ms <= 10000.0, "decoded>=4"))

        ok = True
        for name, decoded_ok, wall_ok, description in cases:
            passed = decoded_ok and wall_ok
            print(f"PERF_E2E {'PASS' if passed else 'FAIL'}: {name} {description} and wall within budget")
            ok = ok and passed
        if rss_kb > 300 * 1024:
            print(f"PERF_E2E FAIL: maxrss {rss_kb} KB > 300 MiB")
            ok = False
        if not ok:
            raise SystemExit(1)
        print(f"PERF_E2E PASS: compiled xtws-tui end-to-end check passed (maxrss={rss_kb} KB)")


if __name__ == "__main__":
    main()
