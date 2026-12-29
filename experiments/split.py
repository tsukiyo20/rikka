"""Run from the repository root on a Mac with an interactive desktop."""
import os
import pathlib
import re
import signal
import subprocess
import tempfile
import time

from idle import sample


def udp(pid):
    lines = subprocess.check_output(
        ["lsof", "-nP", "-a", "-p", str(pid), "-iUDP"], text=True)
    ports = set(re.findall(r"127\.0\.0\.1:(\d+)", lines))
    assert ports, lines
    return ports


def smoke():
    binary = pathlib.Path("target/release/nsh-app-rikka")
    if b"P1_CONNECTED" not in binary.read_bytes():
        raise RuntimeError("Build the isolated split probe first")
    with tempfile.TemporaryDirectory() as home, tempfile.TemporaryFile() as log:
        env = dict(os.environ, HOME=home, P1_SMOKE="1")
        p = subprocess.Popen([binary], env=env, stdin=subprocess.PIPE,
                             stderr=log, stdout=log, start_new_session=True)

        def send(command):
            p.stdin.write((command + "\n").encode())
            p.stdin.flush()

        def wait(pattern, n=1):
            for _ in range(120):
                output = os.pread(log.fileno(), 100000, 0).decode(errors="replace")
                results = re.findall(pattern, output)
                if len(results) >= n:
                    return results[n-1]
                if p.poll() is not None and pattern != "P1_RESTART_READY":
                    break
                time.sleep(.1)
            raise RuntimeError(output[-1800:])

        try:
            connected = r"P1_CONNECTED (\d+) (true|false)"
            child, value = wait(connected)
            ports = udp(p.pid)
            assert int(child) != p.pid
            wait("P1_CLOSE")
            time.sleep(1)
            send("status")
            wait(r"P1_STATUS 0 " + value + " [1-9]")
            print("Core after close", p.pid, sample(p.pid)[2], "MiB", flush=True)
            send("open")
            send("open")
            second, changed = wait(connected, 2)
            assert child != second and value != changed
            children = subprocess.check_output(["pgrep", "-P", str(p.pid)], text=True).split()
            assert children == [second], children
            os.kill(int(second), signal.SIGSTOP)
            if wake := os.getenv("WAKE_TEST"):
                subprocess.run([wake, "measure_mac_handoff_wake", "--ignored", "--nocapture"], check=True)
                subprocess.run([wake, "bidirectional_crossing_and_stop_preserves_quic_connection"], check=True)
            send("change")
            wait("P1_CHANGED " + value)
            send("change")
            wait("P1_CHANGED " + changed)
            assert udp(p.pid) == ports
            os.kill(int(second), signal.SIGKILL)
            time.sleep(1)
            send("status")
            wait(r"P1_STATUS 0 " + changed + " [1-9]")
            send("open")
            third, restored = wait(connected, 3)
            assert third != second and restored == value
            assert ports == udp(p.pid)
            wait("P1_CLOSE", 2)
            time.sleep(1)
            send("status")
            wait(r"P1_STATUS 0 " + restored + " [1-9]", 2)
            a = sample(p.pid)
            time.sleep(10)
            b = sample(p.pid)
            print("Core after reopen", b[2], "MiB", 100*(b[1]-a[1])/(b[0]-a[0]), "CPU%")
            send("restart")
            wait("P1_RESTART_READY")
            assert p.wait(timeout=6) == 0
            lock, = pathlib.Path(home).rglob("session.lock")
            assert lock.stat().st_size == 0
            print("Lifecycle passed", child, second, third, ports)
        finally:
            if p.poll() is None:
                os.killpg(p.pid, signal.SIGKILL)
                p.wait(timeout=5)


if __name__ == "__main__":
    smoke()
