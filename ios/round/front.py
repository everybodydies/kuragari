# HTTPS in front of the made-up Jellyfin (server.py), with the certificates from start.sh.
# $ROUND/cert-8443 (and cert-8444, for the made-up Seerr) names the one it has now: another name closes every open connection, as a
# server that was started anew does. $ROUND/tls.log: each connection, and each request without its query.
import os, re, select, socket, ssl, sys, threading, time
D = os.environ["ROUND"]; LOG = open(D + "/tls.log", "a", buffering=1); TO = {8443: 8134, 8444: 8126}; OPEN = {p: set() for p in TO}; N = [0]
def say(*a): t = time.time(); LOG.write(time.strftime("%H:%M:%S", time.localtime(t)) + f".{int(t % 1 * 1000):03d} " + " ".join(map(str, a)) + "\n")
def name(port):
    try: return open(f"{D}/cert-{port}").read().strip()
    except OSError: return "a"
def serve(c, port, n):
    cert = name(port); ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); ctx.load_cert_chain(f"{D}/certs/{cert}.pem", f"{D}/certs/{cert}.key"); ctx.set_alpn_protocols(["http/1.1"])
    up = None; asked = 0
    try:
        c.settimeout(20); t = ctx.wrap_socket(c, server_side=True); OPEN[port].add(t)
        try:
            first = t.recv(65536)
        except (ssl.SSLError, OSError) as e: return say(f"{port} #{n} {cert}: REFUSED by the app, no request ({getattr(e, 'reason', None) or type(e).__name__})")
        if not first: return say(f"{port} #{n} {cert}: closed by the app, no request")
        up = socket.create_connection(("127.0.0.1", TO[port])); t.settimeout(None)
        data, back = first, {t: up, up: t}
        while True:
            for m in re.finditer(rb"(?:^|\r\n\r\n|\})(GET|POST|DELETE|PUT|HEAD) (\S+) HTTP/1", data): asked += 1; say(f"{port} #{n} {cert}: {m[1].decode()} {m[2].decode(errors='replace').split('?')[0]}")
            up.sendall(data); data = b""
            while not data:
                if not t.pending(): r = select.select([t, up], [], [])[0]
                else: r = [t]
                if up in r:
                    b = up.recv(262144)
                    if not b: return
                    t.sendall(b)
                if t in r:
                    data = t.recv(65536)
                    if not data: return
    except (ssl.SSLError, OSError, ValueError) as e:
        if up is None: say(f"{port} #{n} {cert}: REFUSED by the app in the handshake, no request ({getattr(e, 'reason', None) or type(e).__name__})")
    finally:
        for x in (up, c): 
            try: x and x.close()
            except OSError: pass
        try: OPEN[port].discard(t); t.close()
        except (OSError, NameError, UnboundLocalError): pass
def listen(port, family, host):
    l = socket.socket(family); l.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1); l.bind((host, port)); l.listen(128)
    while True: c, _ = l.accept(); N[0] += 1; threading.Thread(target=serve, args=(c, port, N[0]), daemon=True).start()
def swap(port):
    was = name(port)
    while True:
        time.sleep(.1); now = name(port)
        if now != was:
            was = now; say(f"--- {port} now has {now}, {len(OPEN[port])} open connections closed")
            for t in list(OPEN[port]):
                try: t.shutdown(2)
                except OSError: pass
for p in TO:
    for f, h in ((socket.AF_INET, "127.0.0.1"), (socket.AF_INET6, "::1")): threading.Thread(target=listen, args=(p, f, h), daemon=True).start()
    threading.Thread(target=swap, args=(p,), daemon=True).start()
say("--- up"); time.sleep(float(sys.argv[1]) if len(sys.argv) > 1 else 7000)
