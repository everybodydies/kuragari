#!/usr/bin/env python3
"""A bad connection between Kuragari and a test server.

    flaky.py 9096 localhost:8096        the app signs in to http://localhost:9096

Type one of these while it runs, or write it into the file named with --from:

    ok              pass everything on
    slow 3000       hold each answer back for 3000 ms
    trickle 50      pass on 50 kB a second
    refuse 503      answer everything with this number
    cut 20000       hang up once 20000 bytes have come back on a connection
    silent          take the request and never answer
    off             hang up at once, as if the server had gone

A change ends the connections that are open, so it counts for the next request.
It only speaks http and only listens on this computer. Each request is printed without what
stands after "?", which may hold a token.
"""

import argparse
import asyncio
import re
import sys
import threading
from pathlib import Path

MODES = {"ok": 0, "slow": 1, "trickle": 1, "refuse": 1, "cut": 1, "silent": 0, "off": 0}
now = ("ok", 0)
open_ones = set()


def change(text):
    global now
    word, *number = text.split() or ["?"]
    if word not in MODES or len(number) != MODES[word] or any(not n.isdigit() for n in number):
        return print(f"Not one of {', '.join(MODES)}, or the number is wrong: {text.strip()}", flush=True)
    new = (word, int(number[0]) if number else 0)
    if new == now:
        return
    now = new
    for writer in list(open_ones):
        writer.close()
    print(f"-- {text.strip()}", flush=True)


async def carry(reader, writer, mode, amount, answer, asked):
    """Passes on what comes, the answers as badly as asked for."""
    sent = 0
    try:
        while data := await reader.read(16384):
            for line in re.findall(rb"^([A-Z]+ [^ ?\r\n]+)\S* HTTP/1", data, re.M) if not answer else ():
                print(line.decode(errors="replace"), flush=True)
            if not answer:
                asked.set()
            # Only before the first part: a big answer comes in many.
            elif mode == "slow" and asked.is_set():
                asked.clear()
                await asyncio.sleep(amount / 1000)
            elif answer and mode == "trickle":
                await asyncio.sleep(len(data) / 1000 / max(amount, 1))
            elif answer and mode == "cut" and sent + len(data) > amount:
                writer.write(data[:amount - sent])
                await writer.drain()
                return
            writer.write(data)
            await writer.drain()
            sent += len(data)
    except (ConnectionError, asyncio.IncompleteReadError):
        pass


async def serve(reader, writer, host, port):
    mode, amount = now
    open_ones.add(writer)
    server = None
    try:
        if mode in ("refuse", "silent"):
            head = await reader.readuntil(b"\r\n\r\n")
            print(f"{head.split(b' HTTP')[0].split(b'?')[0].decode(errors='replace')} ({mode})", flush=True)
            if mode == "silent":
                await reader.read()
            else:
                writer.write(f"HTTP/1.1 {amount} Made up\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".encode())
                await writer.drain()
        elif mode != "off":
            back, server = await asyncio.open_connection(host, port)
            open_ones.add(server)
            asked = asyncio.Event()
            both = [asyncio.create_task(carry(reader, server, mode, amount, False, asked)),
                    asyncio.create_task(carry(back, writer, mode, amount, True, asked))]
            await asyncio.wait(both, return_when=asyncio.FIRST_COMPLETED)
            for task in both:
                task.cancel()
    except (OSError, asyncio.IncompleteReadError, asyncio.LimitOverrunError) as e:
        print(f"-- {type(e).__name__}: {e}", flush=True)
    finally:
        for w in (writer, server):
            if w:
                open_ones.discard(w)
                w.close()


async def follow(path):
    last = None
    while True:
        text = path.read_text() if path.exists() else ""
        if text.strip() and text != last:
            change(text)
        last = text
        await asyncio.sleep(0.05)


async def main():
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument("port", type=int)
    ask.add_argument("server", help="host:port")
    ask.add_argument("--from", dest="file", type=Path)
    given = ask.parse_args()
    host, _, port = given.server.rpartition(":")
    server = await asyncio.start_server(lambda r, w: serve(r, w, host, int(port)), "127.0.0.1", given.port)
    if given.file:
        await follow(given.file)
    loop = asyncio.get_running_loop()

    def typed():
        for line in sys.stdin:
            loop.call_soon_threadsafe(change, line)

    # In a thread: a loop can't wait for every kind of input, such as /dev/null.
    threading.Thread(target=typed, daemon=True).start()
    await server.serve_forever()


if __name__ == "__main__":
    try:
        asyncio.run(main())
    except KeyboardInterrupt:
        pass
