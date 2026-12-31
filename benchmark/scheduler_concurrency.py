#!/usr/bin/env python3
"""Concurrency proof for the cooperative scheduler in std:http/std:ws.

Builds a small server with the given gw binary, then drives N slow
clients from one asyncio process:

  router  every client sends a partial HTTP head, holds, then
          completes it (a sequential server blocks on client 1 and
          the listen backlog drops the rest)
  simple  every client connects and stays silent, holds, then sends
          the whole request (same blocking shape for http_serve)
  ws      every client handshakes, holds, then sends one masked
          text frame and expects the echo reply

Reports success count, wall time, completion latency percentiles,
and the server peak OS thread count / RSS sampled from /proc.
The server is one process; a thread-per-connection design would
show Threads ~= N, the cooperative scheduler shows Threads == 1.
"""
import argparse
import asyncio
import base64
import os
import resource
import struct
import subprocess
import sys
import tempfile
import threading
import time

SERVERS = {
    "router": """
import "std:http"
let router = http_router_new()
router.add("GET", "/x", fn(params: {str: str}, query: {str: str},
        body: str, headers: str) -> HttpReply {
    return http_reply(200, "ok")
})
print(router.serve(PORT, CLIENTS))
""",
    "simple": """
import "std:http"
print(http_serve(PORT, fn(method: str, path: str) -> str {
    return "ok"
}, CLIENTS))
""",
    "ws": """
import "std:ws"
print(ws_serve(PORT, fn(text: str) -> str {
    return "echo:" + text
}, CLIENTS))
""",
}


def percentile(values, pct):
    if not values:
        return 0.0
    ordered = sorted(values)
    index = min(len(ordered) - 1, int(len(ordered) * pct / 100.0))
    return ordered[index]


class Sampler(threading.Thread):
    def __init__(self, pid):
        super().__init__(daemon=True)
        self.pid = pid
        self.peak_threads = 0
        self.peak_rss_kb = 0
        self.cpu_ticks = 0
        self.stop_flag = threading.Event()

    def run(self):
        while not self.stop_flag.is_set():
            try:
                with open("/proc/%d/status" % self.pid) as handle:
                    for line in handle:
                        if line.startswith("Threads:"):
                            self.peak_threads = max(
                                self.peak_threads, int(line.split()[1]))
                        elif line.startswith("VmRSS:"):
                            self.peak_rss_kb = max(
                                self.peak_rss_kb, int(line.split()[1]))
                with open("/proc/%d/stat" % self.pid) as handle:
                    fields = handle.read().rsplit(") ", 1)[1].split()
                    self.cpu_ticks = max(
                        self.cpu_ticks,
                        int(fields[11]) + int(fields[12]))
            except (OSError, IndexError, ValueError):
                break
            self.stop_flag.wait(0.02)


async def read_until_eof(reader, timeout):
    chunks = []
    while True:
        chunk = await asyncio.wait_for(reader.read(65536), timeout)
        if not chunk:
            return b"".join(chunks)
        chunks.append(chunk)


async def http_client(port, mode, hold, results, index):
    started = time.monotonic()
    try:
        reader, writer = await asyncio.wait_for(
            asyncio.open_connection("127.0.0.1", port), 20)
        if mode == "router":
            writer.write(b"GET /x HTTP/1.1\r\nHost: bench\r\n")
            await writer.drain()
            await asyncio.sleep(hold)
            sent = time.monotonic()
            writer.write(b"\r\n")
        else:
            await asyncio.sleep(hold)
            sent = time.monotonic()
            writer.write(b"GET /x HTTP/1.1\r\nHost: bench\r\n"
                         b"Connection: close\r\n\r\n")
        await writer.drain()
        data = await read_until_eof(reader, 30)
        writer.close()
        ok = data.startswith(b"HTTP/1.1 200") and data.endswith(b"ok")
        results[index] = (ok, time.monotonic() - sent,
                          time.monotonic() - started, len(data))
    except Exception as err:  # noqa: BLE001 - counted, then reported
        results[index] = (False, 0.0, time.monotonic() - started,
                          repr(err))


def ws_frame(text):
    payload = text.encode()
    mask = b"\x01\x02\x03\x04"
    masked = bytes(b ^ mask[i % 4] for i, b in enumerate(payload))
    if len(payload) < 126:
        header = bytes([0x81, 0x80 | len(payload)])
    else:
        header = bytes([0x81, 0xFE]) + struct.pack(">H", len(payload))
    return header + mask + masked


async def ws_read_frame(reader, timeout):
    head = await asyncio.wait_for(reader.readexactly(2), timeout)
    length = head[1] & 0x7F
    if length == 126:
        ext = await asyncio.wait_for(reader.readexactly(2), timeout)
        length = struct.unpack(">H", ext)[0]
    elif length == 127:
        ext = await asyncio.wait_for(reader.readexactly(8), timeout)
        length = struct.unpack(">Q", ext)[0]
    if head[1] & 0x80:
        await asyncio.wait_for(reader.readexactly(4), timeout)
    payload = await asyncio.wait_for(
        reader.readexactly(length), timeout) if length else b""
    return head[0] & 0x0F, payload


async def ws_client(port, hold, results, index):
    started = time.monotonic()
    try:
        reader, writer = await asyncio.wait_for(
            asyncio.open_connection("127.0.0.1", port), 20)
        key = base64.b64encode(os.urandom(16)).decode()
        writer.write(("GET / HTTP/1.1\r\nHost: bench\r\n"
                      "Upgrade: websocket\r\nConnection: Upgrade\r\n"
                      "Sec-WebSocket-Key: %s\r\n"
                      "Sec-WebSocket-Version: 13\r\n\r\n" % key).encode())
        await writer.drain()
        head = b""
        while b"\r\n\r\n" not in head:
            chunk = await asyncio.wait_for(reader.read(4096), 20)
            if not chunk:
                raise ConnectionError("handshake EOF: %r" % head[:80])
            head += chunk
        if b"101" not in head.split(b"\r\n", 1)[0]:
            raise ConnectionError("handshake refused: %r" % head[:80])
        await asyncio.sleep(hold)
        sent = time.monotonic()
        writer.write(ws_frame("hello"))
        await writer.drain()
        opcode, payload = await ws_read_frame(reader, 30)
        writer.close()
        ok = opcode == 1 and payload == b"echo:hello"
        results[index] = (ok, time.monotonic() - sent,
                          time.monotonic() - started, len(payload))
    except Exception as err:  # noqa: BLE001
        results[index] = (False, 0.0, time.monotonic() - started,
                          repr(err))


async def drive(port, mode, clients, hold):
    results = [None] * clients
    if mode == "ws":
        tasks = [asyncio.create_task(ws_client(port, hold, results, i))
                 for i in range(clients)]
    else:
        tasks = [asyncio.create_task(
            http_client(port, mode, hold, results, i))
            for i in range(clients)]
    await asyncio.gather(*tasks)
    return results


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--gw", required=True)
    parser.add_argument("--mode", choices=sorted(SERVERS), required=True)
    parser.add_argument("--clients", type=int, default=2000)
    parser.add_argument("--hold", type=float, default=1.0)
    parser.add_argument("--port", type=int, default=18099)
    args = parser.parse_args()

    soft, hard = resource.getrlimit(resource.RLIMIT_NOFILE)
    resource.setrlimit(resource.RLIMIT_NOFILE,
                       (min(hard, max(soft, args.clients + 1024)), hard))

    source = (SERVERS[args.mode]
              .replace("PORT", str(args.port))
              .replace("CLIENTS", str(args.clients)))
    with tempfile.TemporaryDirectory(prefix="gw-sched-bench-") as tmp:
        src = os.path.join(tmp, "server.gw")
        exe = os.path.join(tmp, "server")
        with open(src, "w") as handle:
            handle.write(source)
        build = subprocess.run(
            [args.gw, "build", src, "-o", exe],
            capture_output=True, text=True, timeout=180)
        if build.returncode != 0:
            print("BUILD FAILED\n%s\n%s" % (build.stdout, build.stderr))
            return 2
        server = subprocess.Popen(
            [exe], stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
            text=True)
        sampler = Sampler(server.pid)
        sampler.start()
        try:
            time.sleep(0.5)
            if server.poll() is not None:
                print("SERVER EXITED EARLY rc=%s out=%s"
                      % (server.returncode, server.stdout.read()))
                return 2
            started = time.monotonic()
            results = asyncio.run(
                drive(args.port, args.mode, args.clients, args.hold))
            wall = time.monotonic() - started
            try:
                out, _ = server.communicate(timeout=20)
                served = out.strip()
            except subprocess.TimeoutExpired:
                server.kill()
                out, _ = server.communicate()
                served = "timeout, out=%r" % out.strip()
        finally:
            sampler.stop_flag.set()
            if server.poll() is None:
                server.kill()
    ok = [r for r in results if r and r[0]]
    failed = [r for r in results if not r or not r[0]]
    lat = [r[1] * 1000 for r in ok]
    print("mode=%s clients=%d hold=%.2fs ok=%d failed=%d wall=%.2fs"
          % (args.mode, args.clients, args.hold, len(ok), len(failed),
             wall))
    print("latency_ms p50=%.1f p95=%.1f max=%.1f"
          % (percentile(lat, 50), percentile(lat, 95),
             max(lat) if lat else 0.0))
    print("server peak_threads=%d peak_rss=%.1fMiB cpu=%.2fs served=%s"
          % (sampler.peak_threads, sampler.peak_rss_kb / 1024.0,
             sampler.cpu_ticks / os.sysconf("SC_CLK_TCK"), served))
    if failed:
        print("sample failures: %s" % (failed[:3],))
    return 0 if len(ok) == args.clients else 1


if __name__ == "__main__":
    sys.exit(main())
