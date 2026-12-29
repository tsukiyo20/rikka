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
            raise RuntimeError(output[-6000:])

        try:
            connected = r"P1_CONNECTED (\d+) (true|false)"
            if env.get("P3_SLOW_ACK"):
                assert env.get("P2_LOGIN")
                time.sleep(2)
                ports = udp(p.pid)
                seen = set()
                for i in range(1, 13):
                    if i != 2:
                        send("files")
                    pid, _ = wait(connected, i)
                    assert pid not in seen
                    seen.add(pid)
                    wait("P3_CLOSING", i)
                    if i == 1:
                        # Queue a genuine reopen while the stale receipt drains.
                        # The new request must survive exactly once.
                        send("open")
                    wait("P3_ACK " + str(i) + r"\b")
                    if i == 1:
                        wait(r"P2_REAP true Some\(Open\)")
                    else:
                        wait("P2_REAP true None", i - 1)
                    assert udp(p.pid) == ports
                time.sleep(1)
                send("windows")
                wait("P2_WINDOWS 0 0 true")
                send("quit")
                assert p.wait(timeout=6) == 0
                output = os.pread(log.fileno(), 100000, 0).decode(errors="replace")
                assert output.count("P1_CONNECTED") == len(seen), output
                assert "panicked" not in output and output.count("Some(") == 1, output
                assert output.index("P1_CLOSE") < output.index("P3_ACK"), output
                print("Delayed ACK cycles passed", len(seen))
                return
            if env.get("P2_LOGIN"):
                time.sleep(2)
                send("windows")
                wait("P2_WINDOWS 0 0 true")
                a = sample(p.pid)
                time.sleep(10)
                b = sample(p.pid)
                print("Login idle", b[2], "MiB", 100*(b[1]-a[1])/(b[0]-a[0]), "CPU%", flush=True)
                send("open")
            child, value = wait(connected)
            time.sleep(1)
            print("Both open", sample(p.pid)[2], sample(int(child))[2], "MiB", flush=True)
            ports = udp(p.pid)
            assert int(child) != p.pid
            wait("P1_CLOSE")
            time.sleep(1)
            send("status")
            wait(r"P1_STATUS 0 " + value + " [1-9]")
            print("Core after close", p.pid, sample(p.pid)[2], "MiB", flush=True)
            send("windows")
            wait("P2_WINDOWS 0 0 true", 1 + int(bool(env.get("P2_LOGIN"))))
            send("open")
            send("files")
            wait("P2_PAGE Files")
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
            send("island")
            time.sleep(1)
            send("windows")
            wait("P2_WINDOWS 0 1 true")
            send("island")
            time.sleep(1)
            send("windows")
            wait("P2_WINDOWS 0 0 true", 2 + int(bool(env.get("P2_LOGIN"))))
            a = sample(p.pid)
            time.sleep(10)
            b = sample(p.pid)
            print("Core after island", b[2], "MiB", 100*(b[1]-a[1])/(b[0]-a[0]), "CPU%")
            send("restart")
            wait("P1_RESTART_READY")
            assert p.wait(timeout=6) == 0
            lock, = pathlib.Path(home).rglob("session.lock")
            assert lock.stat().st_size == 0
            output = os.pread(log.fileno(), 100000, 0).decode(errors="replace")
            assert "panicked" not in output and output.count("P1_CONNECTED") == 3, output
            print("Lifecycle passed", child, second, third, ports)
        finally:
            if p.poll() is None:
                os.killpg(p.pid, signal.SIGKILL)
                p.wait(timeout=5)


if __name__ == "__main__":
    smoke()
