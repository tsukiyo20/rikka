"""Interleave default and mac-split ignored wake tests on macOS."""
import os
import random
import re
import subprocess
import sys

binaries = sys.argv[1:]
if len(binaries) != 2:
    sys.exit("usage: python3 experiments/wake.py DEFAULT_TEST SPLIT_TEST")
rng = random.Random(3)
for i in range(int(os.getenv("ROUNDS", "12"))):
    order = [(binary, qos) for binary in binaries for qos in ("default", "interactive")]
    rng.shuffle(order)
    for binary, qos in order:
        env = os.environ.copy()
        env.pop("RIKKA_WAKE_INTERACTIVE", None)
        if qos == "interactive":
            env["RIKKA_WAKE_INTERACTIVE"] = "1"
        result = subprocess.run([binary, "measure_mac_handoff_wake", "--ignored",
                                 "--nocapture"], env=env, capture_output=True, text=True)
        if result.returncode or "500 wake samples" not in result.stderr:
            sys.exit(result.stderr or result.stdout)
        times = list(map(int, re.findall(r"loop_return=(\d+)", result.stderr)))
        print(i, binaries.index(binary), qos, len(times),
              result.stderr.strip().splitlines()[-1], flush=True)
        for line in result.stderr.splitlines():
            if line.startswith("wake #"):
                print(line, flush=True)
