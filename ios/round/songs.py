# Stand-in for the song names (AnimeThemes): on http://127.0.0.1:8129, made-up songs for whatever is asked. The app goes there with KURAGARI_ANIMETHEMES_URL. $ROUND/songs: ok | long | away | none
import json, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
def theme(kind, seq, title, artist, eps):
    return {"type": kind, "sequence": seq, "group": None, "entries": [{"episodes": e} for e in eps],
            "song": {"title": {"romaji": title, "native": None}, "staff": [{"role": "Performance", "artist": {"name": {"main": a}}} for a in artist]}}
class H(BaseHTTPRequestHandler):
    def do_POST(self):
        ids = json.loads(self.rfile.read(int(self.headers["Content-Length"])))["variables"]["ids"]
        try: mode = open(__import__("os").environ["ROUND"] + "/songs").read().strip()
        except OSError: mode = "ok"
        print(time.strftime("%H:%M:%S"), "songs", ids, mode, flush=True)
        if mode == "away": self.send_response(503); self.end_headers(); return
        long = mode == "long"
        found = []
        for i in ids:
            t = [theme("OP", 1, "The Lighthouse Keeper's Very Long Farewell to the Winter Sea" if long else "Paper Lanterns", ["The Harbour Street Philharmonic", "Ann Lee"] if long else ["Ann Lee"], ["1-12"]),
                 theme("OP", 2, "North of Everything", ["Tide Tables Band"], ["13-"]),
                 theme("ED", 1, "Slow Boats", ["Mira Holt"], ["1-12"]),
                 theme("IN", None, "Bell Buoy", [], ["3"])]
            found.append({"title": {"romaji": f"Test Anime {i}", "english": None}, "resourcesV2": [{"site": "ANILIST", "externalId": i}], "themes": [] if mode == "none" else t})
        b = json.dumps({"data": {"filterAnimeByExternalSite": found}}).encode()
        self.send_response(200); self.send_header("Content-Type", "application/json"); self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def log_message(self, *a): pass
ThreadingHTTPServer(("127.0.0.1", 8129), H).serve_forever()
