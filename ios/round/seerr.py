# A made-up Seerr on 127.0.0.1:8126 (https: 8444). Key: good
import json, re, time, datetime
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlsplit, parse_qs
FAIL = [None, 500, 0]; LOG = open(__import__("os").environ["ROUND"] + "/seerr.log", "a", buffering=1)
def mv(i): return {"id": i, "mediaType": "movie", "title": f"Lighthouse {i - 549}", "releaseDate": ("2027-01-02" if i == 551 else "2027-01-03" if i == 552 else f"20{i % 30:02d}-10-15"), "overview": "A made-up film.", "voteAverage": 7.1, "genres": [{"id": 1, "name": "Drama"}], "runtime": 101, "credits": {"cast": [{"id": 287, "name": "Ann Lee", "character": "The Keeper"}], "crew": []}}
def tv(i): return {"id": i, "mediaType": "tv", "name": {1399: "Test Harbour", 1400: "Paper Lantern"}.get(i, f"Coast {i}"), "firstAirDate": "2027-01-02" if i == 1500 else "2026-01-02", "overview": "A made-up show.", "voteAverage": 8.4, "genres": [{"id": 1, "name": "Drama"}], "numberOfSeasons": 3, "nextEpisodeToAir": {"id": 5, "seasonNumber": 1, "episodeNumber": 1, "name": "First Light", "airDate": "2026-12-30"} if i == 1500 else None, "seasons": [{"id": n, "airDate": "2026-12-30" if n == 1 and i == 1500 else None, "seasonNumber": n, "name": f"Season {n}", "episodeCount": 6} for n in (1, 2, 3)], "credits": {"cast": [{"id": 287, "name": "Ann Lee", "character": "The Keeper"}], "crew": []}, **({"mediaInfo": {"status": 4, "tmdbId": i, "seasons": [{"seasonNumber": 1, "status": 5}], "requests": []}} if i in (1399, 1400) else {})}
REQ = [{"id": n, "type": "movie", "status": 1 + n % 2, "createdAt": "2026-12-20T10:00:00.000Z", "requestedBy": {"id": 7, "displayName": "Mia"}, "media": {"tmdbId": 549 + n, "mediaType": "movie", "status": 2 + n % 2}} for n in (1, 2, 3)]
REQ.append({**REQ[0], "id": 4, "type": "tv", "status": 2, "seasons": [{"seasonNumber": 1, "status": 2}], "media": {"tmdbId": 1500, "mediaType": "tv", "status": 3}})
def rq(n, kind, tmdb, status, media, seasons=()):
    return {"id": n, "type": kind, "status": status, "createdAt": f"2026-12-2{n % 10}T10:00:00.000Z", "requestedBy": {"id": 7, "displayName": "Mia"}, "seasons": [{"id": 100 * n + x, "seasonNumber": x, "status": status} for x in seasons], "media": {"tmdbId": tmdb, "mediaType": kind, "status": media}}
REQ += [rq(20, "tv", 1501, 2, 3, [1]), rq(21, "tv", 1501, 2, 3, [2]), rq(22, "tv", 1501, 4, 3, [3]), rq(23, "movie", 553, 1, 2), rq(24, "movie", 554, 4, 3), rq(26, "movie", 556, 5, 3), rq(27, "movie", 556, 2, 3)]
REQ += [rq(40 + n, "tv", 1504, 5 if n % 2 else 2, 4, [n]) for n in range(1, 16)]
REQ += [rq(30, "tv", 1502, 2, 3, [1]), rq(31, "tv", 1503, 2, 3, [4])]
if __import__("os").path.exists(__import__("os").environ["ROUND"] + "/rq/far"): REQ += [rq(100 + k, "movie", 700 + k, 2, 3) for k in range(1, 30)]  # one film a week, far ahead
if __import__("os").path.exists(__import__("os").environ["ROUND"] + "/rq/c219"): REQ += [rq(50, "tv", 73223, 2, 4, [1, 2] if __import__("os").path.exists(__import__("os").environ["ROUND"] + "/rq/asked2") else [1])]  # season 1 was asked for; rq/asked2: season 2 as well
_mv, _tv = mv, tv
def media(x, kind):
    mine = [r for r in REQ if r["type"] == kind and r["media"]["tmdbId"] == x["id"]]
    if mine: x["mediaInfo"] = {"id": x["id"], "tmdbId": x["id"], "status": mine[0]["media"]["status"], "seasons": [{"id": n, "seasonNumber": n, "status": 5 if n % 2 else 3} for n in range(1, 16)] if x["id"] == 1504 else [], "requests": mine}
    return x
MARSH = ["Marsh Light", "Marsh Light at Dusk", "Marsh Light at Dawn X", "Marsh Lights at Dawn XI", "Marsh Lights at Dawn XII", "Marsh Lights Over the Dunes", "Marsh Lights Over the Long Dunes of the North and What the Keeper Never Told Anyone"]
def mv(i):
    x = media(_mv(i), "movie")
    if 600 <= i < 600 + len(MARSH): x["title"] = MARSH[i - 600]; x["releaseDate"] = "2025-10-15"
    if 700 <= i < 740: x["title"] = f"Far Shore {i - 700}"; x["releaseDate"] = str(datetime.date.today() + datetime.timedelta(days=7 * (i - 700) + 3))
    return x
def tv(i):
    x = _tv(i)
    if i in (1502, 1503): x["numberOfSeasons"] = 4; x["nextEpisodeToAir"] = {"id": 9, "seasonNumber": 4, "episodeNumber": 2, "airDate": "2026-12-31", "name": "Part 2"}
    if i in (1501, 1502, 1503): x["numberOfSeasons"] = 4; x["seasons"] = [{"id": n, "airDate": f"202{n}-01-02", "seasonNumber": n, "name": f"Season {n}", "episodeCount": 6} for n in (1, 2, 3, 4)]
    if i == 1504: x["name"] = "Coast of Many Winters"; x["numberOfSeasons"] = 22; x["seasons"] = [{"id": n, "airDate": f"{2000 + n}-01-02", "seasonNumber": n, "name": f"Season {n}", "episodeCount": 10} for n in range(1, 23)]
    if i == 1501 and __import__("os").path.exists(__import__("os").environ["ROUND"] + "/rq/nextep"): x["nextEpisodeToAir"] = {"id": 9, "seasonNumber": 4, "episodeNumber": 11, "airDate": "2027-01-05", "name": "Low Water"}
    if i == 73223: x.update(name="Quiet Signal", numberOfSeasons=2, nextEpisodeToAir={"id": 9, "seasonNumber": 2, "episodeNumber": 14, "airDate": str(datetime.date.today() + datetime.timedelta(days=1)), "name": "Next 14"}, seasons=[{"id": n, "airDate": f"202{n + 4}-04-02", "seasonNumber": n, "name": f"Season {n}", "episodeCount": 24} for n in (1, 2)])
    f = __import__("os").environ["ROUND"] + "/rq/full"  # rq/full: Tide Tables has that many seasons, and Seerr knows of no files and no requests
    if i == 1501 and __import__("os").path.exists(f):
        m = int(open(f).read()); x["numberOfSeasons"] = m; x["seasons"] = x["seasons"][:m]; x["mediaInfo"] = {"id": i, "tmdbId": i, "status": 2, "seasons": [], "requests": []}; return x
    return media(x, "tv") if i not in (1399, 1400) else x
class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(self, *a): pass
    def js(self, x, code=200):
        b = json.dumps(x).encode() if x is not None else b""; self.send_response(code); self.send_header("Content-Type", "application/json"); self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def go(self):
        u = urlsplit(self.path); p = u.path.removeprefix("/api/v1"); q = parse_qs(u.query); self.body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        if p == "/_fail": FAIL[:] = [q.get("p", [None])[0], int(q.get("c", ["500"])[0]), float(q.get("s", ["0"])[0])]; return self.js(FAIL)
        LOG.write(f"{time.strftime('%H:%M:%S')} {self.command} {p}?{u.query}\n")
        if FAIL[0] and re.search(FAIL[0], self.path):
            time.sleep(FAIL[2])
            if FAIL[1]: LOG.write(f"   -> {FAIL[1]}\n"); return self.js({"message": "made to fail"}, FAIL[1])
        if p == "/status": return self.js({"version": "2.7.3"})
        if self.headers.get("X-Api-Key") != "good": return self.js({"status": 403, "error": "You do not have permission to access this endpoint"}, 403)
        page = lambda x: {"page": 1, "totalPages": 1, "totalResults": len(x), "results": x}
        if p == "/auth/me": return self.js({"id": 1, "displayName": "mika", "permissions": int(open(__import__("os").environ["ROUND"] + "/rq/perm").read()) if __import__("os").path.exists(__import__("os").environ["ROUND"] + "/rq/perm") else 2})
        if p == "/request/count": return self.js({"pending": 2, "total": 3})
        if p == "/request" and self.command == "GET": return self.js({"pageInfo": {"results": len(REQ), "pages": 1, "page": 1}, "results": [] if __import__("os").path.exists(__import__("os").environ["ROUND"] + "/rq/noreq") else REQ})
        if m := re.fullmatch(r"/request/(\d+)(?:/(\w+))?", p):
            r = next((r for r in REQ if r["id"] == int(m[1])), None)
            if not r: return self.js({"message": "Request not found."}, 404)
            if self.command == "DELETE": REQ.remove(r); return self.js(None, 204)
            if self.command == "POST":
                if r["id"] == 23: r["status"] = 2; r["media"]["status"] = 3; return self.js({"message": "Only pending requests can be approved or declined."}, 409)
                if r["id"] == 24: r["status"] = 2; return self.js({"message": "Only failed requests can be retried."}, 409)
                r["status"] = {"approve": 2, "decline": 3, "retry": 2}[m[2]]
            return self.js(r)
        if p == "/request" and b"555" in self.body: return self.js({"message": "This media is blocklisted."}, 403)
        if p == "/request":
            j = json.loads(self.body or b"{}"); n = max(r["id"] for r in REQ) + 1; r = rq(n, j["mediaType"], int(j["mediaId"]), 1, 2, j.get("seasons") if isinstance(j.get("seasons"), list) else []); REQ.append(r); return self.js(r, 201)
        if m := re.fullmatch(r"/movie/(\d+)", p): return self.js(mv(int(m[1])))
        if m := re.fullmatch(r"/tv/(\d+)", p): return self.js(tv(int(m[1])))
        if re.fullmatch(r"/tv/1501/season/\d+", p) and __import__("os").path.exists(__import__("os").environ["ROUND"] + "/rq/ends"):  # rq/ends: <Simkl's day> <season> <episode> <TMDB's day>
            _, se, ep, day = open(__import__("os").environ["ROUND"] + "/rq/ends").read().split(); return self.js({"id": 1, "seasonNumber": int(se), "name": "Season", "episodes": [{"id": 100 + n, "episodeNumber": n, "seasonNumber": int(se), "name": f"Part {n}", "airDate": day if n == int(ep) else None} for n in range(1, int(ep) + 1)]})
        if m := re.fullmatch(r"/tv/(\d+)/season/(\d+)", p): return self.js({"id": 1, "seasonNumber": int(m[2]), "name": f"Season {m[2]}", "episodes": [{"id": 100 + n, "episodeNumber": n, "seasonNumber": int(m[2]), "name": f"Part {n}", "airDate": None} for n in range(1, 7)]})
        if p == "/search": return self.js(page([x for x in [*(mv(i) for i in [*range(550, 558), *range(600, 600 + len(MARSH))]), tv(1500), tv(1501), tv(1502), tv(1504)] if q["query"][0].lower() in (x.get("title") or x["name"]).lower()]))
        if p.startswith("/discover"): return self.js(page([mv(i) for i in range(550, 560)] if "movie" in p else [tv(i) for i in range(1500, 1510)] if "tv" in p else [mv(550), tv(1500), mv(551)]))
        if re.fullmatch(r"/person/\d+/combined_credits", p): return self.js({"cast": [mv(550), tv(1500)], "crew": []})
        if p in ("/service/radarr", "/service/sonarr"): return self.js([{"id": 0, "name": "Made up", "is4k": False, "isDefault": True, "activeProfileId": 4}])
        if re.fullmatch(r"/service/(radarr|sonarr)/0", p):
            all_ = [{"id": 4, "name": "HD-1080p"}] if "radarr" in p else [{"id": 4, "name": "HD-1080p"}, {"id": 5, "name": "Ultra-HD"}]
            return self.js({"server": {"id": 0, "is4k": False, "isDefault": True, "activeProfileId": 4}, "profiles": all_})
        self.js({"message": "not found"}, 404)
    do_GET = do_POST = do_DELETE = do_PUT = go
ThreadingHTTPServer(("127.0.0.1", 8126), H).serve_forever()
