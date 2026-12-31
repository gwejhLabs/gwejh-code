#!/usr/bin/env python3
"""Local TLS fixture for selfhost/measure-parity.sh.

Serves one fixed page (containing "Example Domain", like the
public page examples/https.gw fetches) over TLS on 127.0.0.1
with an ephemeral port, for a fixed number of connections,
then exits. The harness generates a throwaway CA and a
localhost certificate with openssl, points both the emitted
binary and `gw run` at it through SSL_CERT_FILE, and rewrites
only the URL in a scratch copy of the example, so certificate
and hostname verification stay on and no external network is
touched. Usage: parity-https-server.py CERT KEY PORTFILE COUNT
[TIMEOUT_SECONDS]
"""
import socket
import ssl
import sys

BODY = b"<!doctype html><title>Example Domain</title>" \
    b"<h1>Example Domain</h1>\n"


def main():
    cert, key, portfile = sys.argv[1], sys.argv[2], sys.argv[3]
    count = int(sys.argv[4])
    timeout = int(sys.argv[5]) if len(sys.argv) > 5 else 120
    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx.load_cert_chain(cert, key)
    srv = socket.socket()
    srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv.bind(("127.0.0.1", 0))
    srv.listen(5)
    srv.settimeout(timeout)
    with open(portfile, "w") as f:
        f.write(str(srv.getsockname()[1]))
    done = 0
    while done < count:
        try:
            conn, _ = srv.accept()
        except socket.timeout:
            break
        try:
            tls = ctx.wrap_socket(conn, server_side=True)
            tls.settimeout(10)
            data = b""
            while b"\r\n\r\n" not in data:
                chunk = tls.recv(4096)
                if not chunk:
                    break
                data += chunk
            tls.sendall(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n"
                b"Content-Length: " + str(len(BODY)).encode() +
                b"\r\nConnection: close\r\n\r\n" + BODY)
            tls.close()
            done += 1
        except Exception as e:  # a failed handshake still counts
            print("tls error:", e, file=sys.stderr)  # as an attempt
            done += 1
    srv.close()


if __name__ == "__main__":
    main()
