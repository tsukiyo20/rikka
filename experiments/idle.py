"""macOS P0 only. Build with RIKKA_MAC_PROFILE=test RIKKA_P0=1 cargo build --locked --release -p nsh-app-rikka --bin nsh-app-rikka."""
import ctypes as c
import os, pathlib, statistics, subprocess, sys, tempfile, time

lib = c.CDLL("/usr/lib/libSystem.B.dylib")
tb = (c.c_uint32 * 2)()
if lib.mach_timebase_info(tb):
    raise RuntimeError("mach timebase unavailable")


def sample(pid):
    info = (c.c_uint64 * 12)()
    if lib.proc_pid_rusage(pid, 0, c.byref(info)):
        raise RuntimeError("process unavailable")
    return time.monotonic(), (info[2]+info[3])*tb[0]/tb[1]/1e9, info[9]/2**20


def run(mode):
    binary = pathlib.Path("target/release/nsh-app-rikka")
    if b"P0_READY" not in binary.read_bytes():
        raise RuntimeError("build P0 first")
    with tempfile.TemporaryDirectory() as home, tempfile.TemporaryFile() as log:
        env = dict(os.environ, HOME=home, P0_MODE=mode)
        p = subprocess.Popen([binary], env=env, stderr=log, stdout=log)
        try:
            time.sleep(8)
            data = os.pread(log.fileno(), 65536, 0)
            if (p.poll() is not None or b"P0_READY" not in data
                    or (b"P0_NSH" in data) != (mode != "core")
                    or (mode == "warm" and b"P0_CLOSED" not in data)
                    or not list(pathlib.Path(home).rglob("session.lock"))):
                raise RuntimeError(data[-1500:])
            samples = [sample(p.pid)]
            for _ in range(20):
                time.sleep(1)
                samples.append(sample(p.pid))
            a, b = samples[0], samples[-1]
            print(mode, "MiB", round(statistics.median(x[2] for x in samples), 2),
                  "CPU%", round(100*(b[1]-a[1])/(b[0]-a[0]), 3), flush=True)
            if os.getenv("WAKE_TEST"):
                subprocess.run([os.environ["WAKE_TEST"], "measure_mac_handoff_wake",
                                "--ignored", "--nocapture"], check=True)
        finally:
            p.terminate()
            p.wait(timeout=5)


if __name__ == "__main__":
    for mode in sys.argv[1:] or ["core", "hidden", "hidden", "core"]:
        run(mode)
