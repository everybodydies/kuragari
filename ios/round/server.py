# A made-up Jellyfin on 127.0.0.1:8134: two libraries with a show each; every episode has an English (440 Hz, default)
# and a Japanese (880 Hz) track and subtitles inside. Conversions are really made with ffmpeg. State in memory.
import base64, hashlib, datetime, json, os, re, subprocess, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlsplit, parse_qs
D = os.environ["ROUND"]; VID = open(D + "/fs24/two.mkv", "rb").read(); SUR = open(D + "/fs15/surround.mkv", "rb").read(); STYLED = ("e2", "m3")
def pad(i):  # rq/newer: "<id> <bytes more>" a line, the server's file is another one
    try: return next((int(l.split()[1]) for l in open(D + "/rq40/newer") if l.split()[:1] == [i]), 0)
    except OSError: return 0
def vids():  # rq/vids: "<id> <file in vt> <seconds> <codec> <range>" a line, another video for that title
    try: return {l.split()[0]: l.split()[1:] for l in open(D + "/rq40/vids") if l.split()}
    except OSError: return {}
CACHE = {}
def vid(i):
    if (v := vids().get(i)): return CACHE.setdefault(v[0], open(f"{D}/vt/{v[0]}", "rb").read())
    return (SUR if i in STYLED else VID) + b"\0" * pad(i)
LONGNAME = "Test.Harbour.2026.S01E02.The.Extraordinarily.Long.and.Winding.Pier.1080p.WEB-DL.DDP5.1.H.264.Multi-Subs.Proper.REPACK-MadeUpGroup"
SRT = open(D + "/fs9/en.srt", "rb").read(); SRT2 = open(D + "/fs9/long.srt", "rb").read(); PS = [0]; RUN = {}
RT = 900 * 10**7; LOG = open(D + "/rq40/log", "a", buffering=1)
L = os.path.exists(D + "/rq40/long")
SHOWS = {"s": (L and "The Extraordinarily Long and Winding Chronicle of the Lighthouse Keeper's Second Daughter" or "Test Harbour", L and "The Night the Last Ferry Never Came Back and Nobody on the Pier Would Say Why, Part" or "Pier", "lib", "e", 6), "t": (L and "Donaudampfschifffahrtsgesellschaftskapitänswitwe" or "Paper Lantern", L and "The Second Lantern on the Far Side of the Harbour Wall, Part" or "Lantern", "lib2", "f", 3)}
SHOWS["t"] = ("Quiet Signal", *SHOWS["t"][1:]); SHOWS["v"] = ("Quiet Signal", "Signal", "lib", "v", 3); SHOWS["w"] = ("Slow River", "Bend", "lib", "w", 3); SHOWS["z"] = ("Tide Tables", "Tide", "lib", "z", 6)
if os.path.exists(D + "/rq40/many"): SHOWS["q"] = ("Endless Harbour", "Tide Call", "lib", "q", int(open(D + "/rq40/many").read()))  # rq/many: a show with that many episodes in one season
if L: SHOWS["w"] = ("Slow River and the Extraordinarily Long Way down to the Lighthouse at the End of the World", "The Bend Where Everybody Waits for the Ferry That Never Comes before the Snow", *SHOWS["w"][2:])
LIBS = {"lib": "Shows", "lib2": "Anime", "lib3": "Collections", "lib4": "Movies"}
FILMS = {"m4": "Late Film", "m5": "Later Film", "m1": "Film With Trailer", "m2": "Film With Link", "m3": "Plain Film"}
# extras: id -> (name, ExtraType, owner, has a picture)
X = {"x1": ("The missing hour", "DeletedScene", "s", True), "x2": ("Notes", "Unknown", "s", False), "x3": ("Creditless opening", "Clip", "s-1", True), "x4": (L and "A Conversation With Everyone Who Ever Stood on the Pier and Waited for the Last Ferry" or "Talking on the pier", "Interview", "s-1", True), "x5": ("Drawing the harbour", "BehindTheScenes", "s-0", True), "x6": ("Interview", "Interview", "m1", True), "tr1": ("Official Trailer", "Trailer", "m1", True), "tr2": ("Teaser", "Trailer", "m1", True)}
def feats(o): return [i for i, v in X.items() if v[2] == o and v[1] != "Trailer"]
def trails(o): return [i for i, v in X.items() if v[2] == o and v[1] == "Trailer"]
LOGOS = ("z", "j", "w", "m3")
def LT(): return open(D + "/rq40/logotag").read().strip() if os.path.exists(D + "/rq40/logotag") else ""  # another one: a logo the app has not seen
FAIL = [None, 500, 0]
EP = {f"{c}{n}": (k, n) for k, (_, _, _, c, m) in SHOWS.items() for n in range(1, m + 1)}
EP["e0"] = ("s", 0); EP = {i: EP[i] for i in sorted(EP)}
data = {i: {"PlaybackPositionTicks": 0, "Played": False, "PlayCount": 0} for i in EP}
for i in (*FILMS, *X): data[i] = {"PlaybackPositionTicks": 0, "Played": False, "PlayCount": 0}
ME = threading.local()
def me(): return getattr(ME, "u", "mara")
ALL = {"mara": data, "jonas": json.loads(json.dumps(data))}
class Own:  # the same as a dictionary, of whoever asks
    def d(s): return ALL[me()]
    def __getitem__(s, k): return s.d()[k]
    def __setitem__(s, k, v):
        for a in ALL.values(): a[k] = dict(v)
    def __contains__(s, k): return k in s.d()
    def __iter__(s): return iter(list(s.d()))
    def get(s, k, o=None): return s.d().get(k, o)
data = Own()
PASS = {"mara": "harbour", "jonas": "lantern"}; IDS = {"mara": "u", "jonas": "u2"}
SOCKS = []; SOCKET = ["ok"]
def frame(x):
    b = json.dumps(x).encode(); n = len(b)
    return bytes([0x81]) + (bytes([n]) if n < 126 else b"\x7e" + n.to_bytes(2, "big") if n < 65536 else b"\x7f" + n.to_bytes(8, "big")) + b
def tell(i, who="mara"):
    ME.u = who
    # As Jellyfin: gathers for half a second, then tells every device, the one that did it included.
    time.sleep(.5)
    if i not in EP:
        x = frame({"MessageType": "UserDataChanged", "MessageId": "m", "Data": {"UserId": IDS[who], "UserDataList": [ud(i)]}})
        for s in SOCKS[:]:
            try: s.sendall(x)
            except OSError: SOCKS.remove(s)
        return
    k = EP[i][0]
    x = frame({"MessageType": "UserDataChanged", "MessageId": "m", "Data": {"UserId": IDS[who], "UserDataList": [ud(i)] + [ud(f) for f in (k + "-1", k)]}})
    for s in SOCKS[:]:
        try: s.sendall(x)
        except OSError: SOCKS.remove(s)
    LOG.write(f"{time.strftime('%H:%M:%S')} >>> told {len(SOCKS)} open sockets about {i}\n")
AWAY = [False]; SRV = [None]; BAD = [""]; SLOW = [0]; VM = ["ok"]; ROW = [""]; SEG = [[("Preview", 15, 22), ("Intro", 22, 250), ("Outro", 780, 890)]]
def segs():  # rq/seg: "none" no intro, "start" one from the first second
    w = open(D + "/rq40/seg").read().strip() if os.path.exists(D + "/rq40/seg") else ""
    return [("Outro", 780, 890)] if w == "none" else [("Intro", 0, 60), ("Outro", 780, 890)] if w == "start" else [("Intro", 112, 160), ("Outro", 780, 890)] if w == "mid" else SEG[0]
def now(): return datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%S.%f0Z")
def clock(t): return f"{t // 600000000}:{t // 10000000 % 60:02d}"
FAV = {"box1": False}; SAVED = {}; ADDED = {}; START = time.time()
# "z" has two Specials and two seasons of two
TWO2 = lambda: os.path.exists(D + "/rq40/two2")  # rq/two2: season 2 of the anime "t" has a file (f3)
def sn(e): return 2 if e == "f3" and TWO2() else 0 if e == "e0" else [0, 0, 1, 1, 2, 2][EP[e][1] - 1] if EP[e][0] == "z" else 1
def seasons(k): return [f"{k}-{n}" for n in ((0, 1, 2) if k == "z" else (0, 1) if k == "s" else (1, 2) if k == "t" and TWO2() else (1,))]
def of(i): return [e for e in EP if (EP[e][0] == i if i in SHOWS else f"{EP[e][0]}-{sn(e)}" == i)] if i in SHOWS or i[1:] in ("-0", "-1", "-2") else []
def ud(i):
    if es := of(i):
        n = sum(not data[e]["Played"] for e in es); return {"IsFavorite": FAV.get((me(), i), False), "Key": i, "ItemId": i, "PlaybackPositionTicks": 0, "PlayCount": 0, "Played": n == 0, "UnplayedItemCount": n}
    return {"IsFavorite": FAV.get((me(), i), False), "Key": i, "ItemId": i, **data.get(i, {"PlaybackPositionTicks": 0, "Played": False, "PlayCount": 0})}
def streams(i, files=False):
    a = lambda n, l, t, d: {"Index": n, "Type": "Audio", "Codec": "aac", "Language": l, "Title": t, "DisplayTitle": f"{t} - AAC - Stereo", "IsDefault": d, "Channels": 2, "ChannelLayout": "stereo", "BitRate": 128000}
    sub = {"Index": 3, "Type": "Subtitle", "Codec": "subrip", "Language": "eng", "Title": L and "English signs and songs, for the hard of hearing" or "English signs", "DisplayTitle": (L and "English signs and songs, for the hard of hearing" or "English signs") + " - SUBRIP", "IsDefault": False, "IsForced": False, "IsExternal": False, "IsTextSubtitleStream": True, "DeliveryMethod": "Embed"}
    sub2 = {**sub, "Index": 4, "Language": "ger", "Title": "German", "DisplayTitle": "German - SUBRIP"}
    if i in ("f1","f2","f3","e1"): sub2.update(IsExternal=True, DeliveryMethod="External", DeliveryUrl=f"/Videos/{i}/{i}/Subtitles/4/0/Stream.srt?ApiKey=x", SupportsExternalStream=True, Path=f"/m/{i}.de.srt")
    if files:
        for x in (sub, sub2): x.update(DeliveryMethod="External", DeliveryUrl=f"/Videos/{i}/{i}/Subtitles/{x['Index']}/0/Stream.srt?ApiKey=x", IsExternalUrl=False)
    return [{"Index": 0, "Type": "Video", "Codec": "h264", "Width": 640, "Height": 360, "BitRate": 7800000, "IsDefault": False, "VideoRange": "SDR", "VideoRangeType": "SDR"},
            a(1, "eng", L and "English, Audio Description for the Blind and Partially Sighted" or "English", True), a(2, "jpn", L and "Japanese, Original Theatrical Mix with Director's Commentary" or "Japanese", False), sub, sub2]
def src(i, files=False):
    x = {"Id": i, "Name": i, "Path": f"/m/{i}.mkv", "Protocol": "File", "Type": "Default", "Container": "mkv", "Size": len(VID) + pad(i), "Bitrate": 8000000, "SupportsDirectPlay": True, "SupportsDirectStream": True, "SupportsTranscoding": True, "RunTimeTicks": RT, "MediaStreams": streams(i, files), "DefaultAudioStreamIndex": 1}
    if i in STYLED:
        x.update(Path=f"/media/Shows/Test Harbour/Season 1/{LONGNAME}.mkv", Name=LONGNAME, Size=len(SUR) + pad(i))
        x["MediaStreams"][1].update(Title="English 5.1", DisplayTitle="English 5.1 - AAC - 5.1", Channels=6, ChannelLayout="5.1", BitRate=256000)
        x["MediaStreams"][3].update(Codec="ass", Title="Styled signs", DisplayTitle="Styled signs - ASS")
    if (v := vids().get(i)):
        x.update(Size=len(vid(i)), RunTimeTicks=int(v[1]) * 10**7); x["MediaStreams"][0].update(Codec=v[2], Width=1280, Height=720, VideoRange="HDR" if v[3] != "SDR" else "SDR", VideoRangeType=v[3])
    return x
def item(i):
    if i == "pn1": return {"Id": "pn1", "Name": "Ann Lee", "Type": "Person", "Overview": "A made-up person.", "ProviderIds": {"Tmdb": "287"}, "ImageTags": {}, "BackdropImageTags": [], "UserData": ud("pn1")}
    if i in ("box1", "box2"): return {"Id": i, "Name": L and "The Complete Collected Tales of the Sea, the Harbour and Everything That Never Came Back" or "Sea Tales", "Type": "BoxSet", "Overview": L and "Two made-up shows, told at far greater length than either of them deserves, with everyone who ever stood on the pier and waited. " * 3 or "Two made-up shows.", "ChildCount": 2, "Genres": ["Anime", "Animation"], "ProductionLocations": ["Japan"], "ImageTags": {}, "BackdropImageTags": [], "UserData": ud("box1")}
    x = item0(i)
    if i in () and x: x["ProviderIds"] = (item0("t") or {}).get("ProviderIds") or item("t").get("ProviderIds") or {}
    if i == "lib4": x["CollectionType"] = "movies"
    if x: x.update(SpecialFeatureCount=len(feats(i)), LocalTrailerCount=len(trails(i)))
    if i in ("m2", "t"): x["RemoteTrailers"] = [{"Url": "http://127.0.0.1:8134/page/teaser", "Name": "Teaser"}, {"Url": "http://127.0.0.1:8134/page/trailer", "Name": "Official Trailer"}]
    if i == "lib3": x["CollectionType"] = "boxsets"
    if x and x["Type"] == "Series": x.update(People=[{"Id": "pn1", "Name": "Ann Lee", "Role": "The Keeper", "Type": "Actor"}], ProviderIds=({"Tmdb": "1399", "AniList": "1"} if i == "s" else {"AniList": {"t": "102", **ADDED}.get(i, "101")} if i != "z" else {"Tmdb": "1501"}), Genres=["Drama"])
    if x and x["Type"] == "Series": x["ImageTags"] = {"Primary": "p2"}; x["BackdropImageTags"] = ["b2"]; x["ChildCount"] = 2 if i == "s" else 1
    if x and i in ("w", "m3", "y"): x["ProviderIds"] = {"Tmdb": {"w": "990002", "m3": "990003", "y": "990020"}[i]}  # also among the own files (ownm.sh)
    if i == "e0": x.update(Name="Harbour Special", SeasonId="s-0", SeasonName="Specials", ParentId="s-0", ParentIndexNumber=0, IndexNumber=1, PremiereDate="2025-12-24T00:00:00Z")
    if i in EP and EP[i][0] == "z": x.update(SeasonId=f"z-{sn(i)}", ParentId=f"z-{sn(i)}", SeasonName=f"Season {sn(i)}" if sn(i) else "Specials", ParentIndexNumber=sn(i), IndexNumber=2 - EP[i][1] % 2 )
    if x and x["Type"] == "Episode": x.update(SeriesPrimaryImageTag="p2", ParentBackdropItemId=x["SeriesId"], ParentBackdropImageTags=["b2"])
    W = open(D + "/rq40/white").read().strip() if os.path.exists(D + "/rq40/white") else ""  # rq/white: white large pictures (its words: a new tag)
    if x and W:
        if x.get("BackdropImageTags"): x["BackdropImageTags"] = ["bw" + W]
        if x.get("ParentBackdropImageTags"): x["ParentBackdropImageTags"] = ["bw" + W]
    if x and x["Type"] == "Series" and os.path.exists(D + "/rq40/html"):  # rq/html: descriptions with tags in them
        x["Overview"] = "In a harbour where everyone is born with a light, <i>Ada</i> has none.<br><br>\nShe wants to become the keeper&mdash;the &quot;Light King&quot;&#33;<br>\nHer rival <b>Ben</b> wants the same.<br />\n<br>(Source: Made Up)"; x["Taglines"] = ["Never <i>give up</i>!<br>"]
    if i in ("t", "v") and os.path.exists(D + "/rq40/two"): x["ProviderIds"] = {"Tmdb": "1429", "AniList": "16498"}  # rq/two: an anime with a second season (its ids are a real one's, for the lists of ids)
    if x and i == "z": x.update(Status="Continuing", AirDays=["Tuesday"])
    if x and i == "t" and os.path.exists(D + "/rq40/c219"): x["ProviderIds"] = {"Tvdb": "331753", "Tmdb": "73223"}  # rq/c219: an anime with a second season, known by its ids only
    if x and i == "f3" and TWO2(): x.update(SeasonId="t-2", ParentId="t-2", SeasonName="Season 2", ParentIndexNumber=2, IndexNumber=1)
    if x and i in LOGOS: x["ImageTags"] = {**x["ImageTags"], "Logo": "l" + i + LT()}
    if x and x["Type"] == "Episode" and x["SeriesId"] in LOGOS: x.update(ParentLogoItemId=x["SeriesId"], ParentLogoImageTag="l" + x["SeriesId"] + LT())
    return x
def item0(i):
    x = item1(i)
    if x and (i in SHOWS or i in FILMS): x['ImageTags'] = {'Primary': 'r' + i}
    return x
def item1(i):
    if i in FILMS or i in X:
        base = {"Id": i, "MediaType": "Video", "RunTimeTicks": RT, "CanDownload": True, "UserData": ud(i), "MediaSources": [src(i)], "MediaStreams": streams(i), "ImageTags": {"Primary": "p2"}, "BackdropImageTags": [], "LocationType": "FileSystem"}
        if i in FILMS: return {**base, "Name": FILMS[i], "Type": "Movie", "ProductionYear": 2026, "Overview": "A made-up film.", "ParentId": "lib4", "BackdropImageTags": ["b2"]}
        n, k, _, pic = X[i]; return {**base, "Name": n, "Type": "Trailer" if k == "Trailer" else "Video", "ExtraType": k, **({} if pic else {"ImageTags": {}})}
    if i in EP:
        k, n = EP[i]; name, word, lib, _, _ = SHOWS[k]
        return {"Id": i, "Name": f"{word} {n}", "Type": "Episode", "MediaType": "Video", "SeriesId": k, "SeriesName": name, "SeasonId": k + "-1", "SeasonName": "Season 1", "ParentId": k + "-1", "IndexNumber": n, "ParentIndexNumber": 1, "RunTimeTicks": RT, "CanDownload": True, "Overview": "A made-up episode.", "UserData": ud(i), "MediaSources": [src(i)], "MediaStreams": streams(i), "ImageTags": {"Primary": "u"+i}, "BackdropImageTags": [], **({"Trickplay": {i: {"320": {"Width": 320, "Height": 180, "TileWidth": 10, "TileHeight": 10, "ThumbnailCount": 270, "Interval": 10000, "Bandwidth": 9000}}}} if n < 4 else {}), "LocationType": "FileSystem", "PremiereDate": f"{datetime.date(2020, 1, 1) + datetime.timedelta(days=7 * n)}T00:00:00Z" if k == "q" else f"2026-01-0{n}T00:00:00Z"}
    if i in SHOWS: return {"Id": i, "CanDelete": i == "y", "Name": SHOWS[i][0], "Type": "Series", "ParentId": SHOWS[i][2], "ProductionYear": 2026, "Overview": "A made-up show.", "UserData": ud(i), "ChildCount": 1, "RecursiveItemCount": SHOWS[i][4], "ImageTags": {}, "BackdropImageTags": []}
    if i[1:] == "-1" and i[0] != "z" and i[0] in SHOWS: return {"Id": i, "Name": "Season 1", "Type": "Season", "SeriesId": i[0], "SeriesName": SHOWS[i[0]][0], "IndexNumber": 1, "UserData": ud(i), "ImageTags": {}, "BackdropImageTags": []}
    if i in ("z-0", "z-1", "z-2"): return {"Id": i, "Name": f"Season {i[2]}" if i[2] != "0" else "Specials", "Type": "Season", "SeriesId": "z", "SeriesName": SHOWS["z"][0], "IndexNumber": int(i[2]), "UserData": ud(i), "ImageTags": {}, "BackdropImageTags": []}
    if i == "t-2": return {"Id": i, "Name": "Season 2", "Type": "Season", "SeriesId": "t", "SeriesName": SHOWS["t"][0], "IndexNumber": 2, "UserData": ud(i), "ImageTags": {}, "BackdropImageTags": []}
    if i == "s-0": return {"Id": i, "Name": "Specials", "Type": "Season", "SeriesId": "s", "SeriesName": SHOWS["s"][0], "IndexNumber": 0, "UserData": ud(i), "ImageTags": {}, "BackdropImageTags": []}
    if i in LIBS: return {"Id": i, "Name": LIBS[i], "Type": "CollectionFolder", "CollectionType": "tvshows", "ImageTags": {}, "BackdropImageTags": [], "UserData": ud(i)}
def lst(x): x = list(x); return {"Items": x, "TotalRecordCount": len(x), "StartIndex": 0}
import zlib, struct, colorsys, random
WORDS = "Amber Birch Cove Dune Ember Fjord Grove Heath Iris Jetty Kelp Lagoon Marsh North Orchard Pine Quarry Ridge Shore Thorn Umber Vale Willow Xenon Yarrow Zephyr".split()
BIG = {f"z{n}": f"{WORDS[n * 26 // 260]} {n + 1}" for n in range(260)}
def sharp(n):
    """A picture with edges, so that a blurred one looks different."""
    rgb = bytes(int(v * 255) for v in colorsys.hsv_to_rgb(n * 0.381966 % 1, .6, .85)); w, h = 320, 180; dark = bytes(v // 3 for v in rgb)
    raw = b"".join(b"\0" + b"".join(b"\xf4\xf4\xf4" if (x - 160) ** 2 + (y - 80) ** 2 < 1600 else dark if (x // 40 + y // 30) % 2 else rgb for x in range(w)) for y in range(h)); k = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
    return b"\x89PNG\r\n\x1a\n" + k(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + k(b"IDAT", zlib.compress(raw)) + k(b"IEND", b"")
def tile(n):
    r = random.Random(n); rgb = bytes(int(v * 255) for v in colorsys.hsv_to_rgb(n * 0.381966 % 1, .6, .85)); w, h = 40, 60
    raw = b"".join(b"\0" + (rgb if y < 45 else bytes(v // 2 for v in rgb)) * w for y in range(h)); k = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
    return b"\x89PNG\r\n\x1a\n" + k(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + k(b"IDAT", zlib.compress(raw)) + k(b"IEND", b"")
FAVS = {i for i in BIG if int(i[1:]) % 4 == 1}; SEENS = {i for i in BIG if int(i[1:]) % 3 == 0}
def bigitem(i):
    n = int(i[1:]); return {"Id": i, "Name": BIG[i], "Type": "Movie", "MediaType": "Video", "ProductionYear": 1980 + n % 45, "RunTimeTicks": RT, "ParentId": "lib4", "DateCreated": f"2026-{n % 12 + 1:02d}-{n % 28 + 1:02d}T00:00:00Z", "CommunityRating": 5 + n % 50 / 10, "Genres": [["Drama", "Comedy", "Mystery"][n % 3]], "ImageTags": {"Primary": "p2"}, "BackdropImageTags": [], "LocationType": "FileSystem", "UserData": {"IsFavorite": i in FAVS, "Played": i in SEENS, "PlayCount": 0, "PlaybackPositionTicks": 0, "Key": i, "ItemId": i}}
def big(q):
    q = {k.lower(): v[0].lower() for k, v in q.items()}; x = list(BIG if q.get("parentid") != "box1" else list(BIG)[:40]); f = q.get("filters", "")
    if "isfavorite" in f or q.get("isfavorite") == "true": x = [i for i in x if i in FAVS]
    if "isunplayed" in f or q.get("isplayed") == "false": x = [i for i in x if i not in SEENS]
    elif "isplayed" in f or q.get("isplayed") == "true": x = [i for i in x if i in SEENS]
    if "isresumable" in f: x = []
    if v := q.get("namelessthan"): x = [i for i in x if BIG[i].lower() < v]
    if v := q.get("namestartswith"): x = [i for i in x if BIG[i].lower().startswith(v)]
    if g := q.get("genres"): x = [i for i in x if bigitem(i)["Genres"][0].lower() in re.split("[|,]", g)]
    if "date" in q.get("sortby", "") : x.sort(key=lambda i: bigitem(i)["DateCreated"])
    if "rating" in q.get("sortby", "") : x.sort(key=lambda i: bigitem(i)["CommunityRating"])
    if q.get("sortorder", "").startswith("desc"): x.reverse()
    s, n = int(q.get("startindex", 0)), int(q.get("limit", 1000)); return {"Items": [bigitem(i) for i in x[s:s + n]], "TotalRecordCount": len(x), "StartIndex": s}
class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(self, *a): pass
    def send(self, code, body=b"", ctype="application/json", extra=()):
        self.send_response(code); self.send_header("Content-Type", ctype); self.send_header("Content-Length", str(len(body)))
        for k, v in extra: self.send_header(k, v)
        self.end_headers()
        if self.command != "HEAD": self.wfile.write(body)
    def js(self, x): self.send(200, json.dumps(x).encode())
    def video(self, i=""):
        VID = vid(i)
        r = re.match(r"bytes=(\d+)-(\d*)", self.headers.get("Range") or "")
        a = int(r[1]) if r else 0; b = min(int(r[2]) if r and r[2] else len(VID) - 1, len(VID) - 1)
        if a >= len(VID): return self.send(416, extra=[("Content-Range", f"bytes */{len(VID)}")])
        if VM[0] == "broken": return self.send(500)
        if VM[0] == "cut": self.send_response(200); self.send_header("Content-Type", "video/x-matroska"); self.send_header("Content-Length", str(len(VID))); self.end_headers(); self.wfile.write(VID[:300000]); self.wfile.flush(); self.close_connection = True; return
        if VM[0] == "slow":
            self.send_response(206 if r else 200); self.send_header("Content-Type", "video/x-matroska"); self.send_header("Content-Length", str(b + 1 - a)); self.send_header("Accept-Ranges", "bytes")
            if r: self.send_header("Content-Range", f"bytes {a}-{b}/{len(VID)}")
            self.end_headers(); sent = 0
            while a + sent <= b and VM[0] == "slow":
                c = VID[a + sent:min(a + sent + 8192, b + 1)]; self.wfile.write(c); sent += len(c)
                if sent > 200000: time.sleep(.65)
            self.close_connection = True; return
        if "/Download" in self.path and os.path.exists(D + "/rq40/slowdl"):
            rate = float(open(D + "/rq40/slowdl").read() or 1); self.send_response(206 if r else 200); self.send_header("Content-Type", "video/x-matroska"); self.send_header("Content-Length", str(b + 1 - a)); self.send_header("Accept-Ranges", "bytes"); self.send_header("ETag", '"v1"')
            if r: self.send_header("Content-Range", f"bytes {a}-{b}/{len(VID)}")
            self.end_headers(); at = a
            while at <= b: c = VID[at:min(at + int(rate * 100000), b + 1)]; self.wfile.write(c); at += len(c); time.sleep(.1)
            return
        self.send(206 if r else 200, VID[a:b + 1], "video/x-matroska", [("Accept-Ranges", "bytes"), ("ETag", f'"v{pad(i)}"')] + ([("Content-Range", f"bytes {a}-{b}/{len(VID)}")] if r else []))
    def convert(self, q):
        # As Jellyfin does: the asked audio track, else the default one; no subtitles; no length known.
        n = int(q.get("audioStreamIndex", ["1"])[0])
        v = q.get("videoBitRate", ["1000000"])[0]; w = q.get("maxWidth", ["1280"])[0]
        p = subprocess.Popen(["ffmpeg", "-nostdin", "-v", "error", "-i", D + "/fs/long.mkv", "-map", "0:0", "-map", f"0:{n}", "-sn", "-vf", f"scale='min({w},iw)':-2", "-c:v", "h264_videotoolbox", "-b:v", v, "-c:a", "aac", "-ac", "2", "-b:a", "192k", "-f", "matroska", "-"], stdout=subprocess.PIPE)
        self.send_response(200); self.send_header("Content-Type", "video/x-matroska"); self.send_header("Transfer-Encoding", "chunked"); self.end_headers()
        try:
            while c := p.stdout.read(65536): self.wfile.write(b"%x\r\n" % len(c) + c + b"\r\n")
            self.wfile.write(b"0\r\n\r\n")
        finally: p.kill()
    def go(self):
        u = urlsplit(self.path); p = u.path.rstrip("/"); q = parse_qs(u.query)
        body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        try: body = json.loads(body or b"{}")
        except ValueError: body = {}
        self.about = (body.get("ItemId") or "").replace("-", "") if isinstance(body, dict) else None
        other = self.server.server_port == 8135
        said = str(self.headers.get("Authorization", "")) + str(self.headers.get("X-Emby-Token", "")) + self.path
        ME.u = "jonas" if "made-up-jonas" in said else "mara"
        open_ = ("/System/Info/Public", "/Users/AuthenticateByName", "/QuickConnect/Enabled", "/Users/Public", "/Branding/Configuration")
        if not other and "made-up-" not in said and p not in open_ and "/Images/" not in p and not p.startswith(("/Videos", "/Audio", "/videos", "/page")): LOG.write(f"   401 {p}\n"); return self.send(401)
        if other and p == "/_away": AWAY[0] = True; SRV[0].shutdown(); SRV[0].server_close(); LOG.write(f"{time.strftime('%H:%M:%S')} --- server away\n"); return self.js("away")
        if other and p == "/_back": AWAY[0] = False; opens(); LOG.write(f"{time.strftime('%H:%M:%S')} --- server back\n"); return self.js("back")
        if other and p == "/_bad": BAD[0] = q.get("i", [""])[0]; LOG.write(f"--- 500 for {BAD[0] or None}\n"); return self.js(BAD[0])
        if other and p == "/_row": ROW[0] = q.get("m", [""])[0]; LOG.write(f"--- row {ROW[0] or None} fails\n"); return self.js(ROW[0])
        if other and p == "/_vid": VM[0] = q["m"][0]; LOG.write(f"--- video {VM[0]}\n"); return self.js(VM[0])
        if other and p == "/_seg": SEG[0] = [tuple(x) for x in json.loads(q["d"][0])]; return self.js(SEG[0])
        if other and p == "/_slow": SLOW[0] = float(q["s"][0]); return self.js(SLOW[0])
        if other and p == "/_add":
            k = q.get("i", ["y"])[0]; SHOWS[k] = (q["n"][0], "Part", "lib", k, 2); SAVED[k] = SAVED[k + "-1"] = time.time()
            for n in (1, 2): EP[f"{k}{n}"] = (k, n); SAVED[f"{k}{n}"] = time.time(); data[f"{k}{n}"] = {"PlaybackPositionTicks": 0, "Played": False, "PlayCount": 0}
            ADDED[k] = q["a"][0]; return self.js("added")
        if other and p == "/_del":
            k = q["i"][0]; SHOWS.pop(k, None)
            for e in [e for e in EP if EP[e][0] == k]: EP.pop(e)
            return self.js("deleted")
        if other and p == "/_set": data[q["i"][0]].update(json.loads(q["d"][0])); json.dump(ud(q["i"][0]), open(f"{D}/st40/{q['i'][0]}.json", "w")); return self.js(ud(q["i"][0]))
        if other and p == "/_all": return self.js(data)
        if other and p == "/_fail": FAIL[:] = [q.get("p", [None])[0], int(q.get("c", ["500"])[0]), float(q.get("s", ["0"])[0])]; LOG.write(f"--- fails: {FAIL}\n"); return self.js(FAIL)
        if other and p == "/_run": return self.js(RUN)
        if other and p == "/_socket":
            SOCKET[0] = q["m"][0]
            for s in SOCKS[:]:
                try: s.shutdown(2)
                except OSError: pass
            SOCKS.clear(); return self.js(SOCKET[0])
        if AWAY[0] and not other: self.close_connection = True; self.connection.close(); return
        if not other and os.path.exists(D + "/rq40/mute"):  # silent: takes the request, never answers
            LOG.write(f"{time.strftime('%H:%M:%S')} (silent) {self.command} {p}\n"); t = time.time()
            while os.path.exists(D + "/rq40/mute") and time.time() - t < 120: time.sleep(.2)
            self.close_connection = True; self.connection.close(); return
        shown = "&".join(f"{k}={v[0]}" for k, v in q.items() if k.lower() not in ("apikey", "api_key", "deviceid", "userid"))
        what = {k: (clock(v) if k.endswith("PositionTicks") and v is not None else v) for k, v in body.items() if k in ("ItemId", "PositionTicks", "PlaybackPositionTicks", "Played", "LastPlayedDate", "PlayCount", "IsPaused")} if self.command == "POST" else ""
        LOG.write(f"{time.strftime('%H:%M:%S')} {'OTHER DEVICE ' if other else ''}{self.command} {p}? {what or ''} {''}?{shown}{' range ' + self.headers['Range'] if self.headers.get('Range') else ''}\n")
        if self.command == "DELETE" and re.fullmatch(r"/Items/\w+", p):
            k = p.split("/")[-1]
            if k != "y": LOG.write("   -> refused, only y may go\n"); return self.send(403)
            SHOWS.pop(k, None)
            for e in [e for e in EP if EP[e][0] == k]: EP.pop(e)
            return self.send(204)
        if p == "/socket":
            if SOCKET[0] != "ok": return self.send(int(SOCKET[0]))
            a = base64.b64encode(hashlib.sha1((self.headers["Sec-WebSocket-Key"] + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()).decode()
            self.send_response(101); self.send_header("Upgrade", "websocket"); self.send_header("Connection", "Upgrade"); self.send_header("Sec-WebSocket-Accept", a); self.end_headers(); self.wfile.flush()
            self.connection.sendall(frame({"MessageType": "ForceKeepAlive", "Data": 60})); SOCKS.append(self.connection)
            try:
                while self.connection.recv(4096): LOG.write(f"{time.strftime('%H:%M:%S')} keepalive\n"); self.connection.sendall(frame({"MessageType": "KeepAlive"}))
            except OSError: pass
            if self.connection in SOCKS: SOCKS.remove(self.connection)
            LOG.write(f"{time.strftime('%H:%M:%S')} socket closed\n"); self.close_connection = True; return
        if FAIL[0] and not other and re.search(FAIL[0], self.path):
            time.sleep(FAIL[2])
            if FAIL[1]: LOG.write(f"   -> {FAIL[1]}\n"); return self.send(FAIL[1])
        if os.path.exists(D + "/rq40/srvlag"): time.sleep(3)
        if SLOW[0] and not other and p.endswith("/PlaybackInfo"): time.sleep(SLOW[0]); LOG.write(f"{time.strftime('%H:%M:%S')}    answered late: {p}\n")
        if BAD[0] and not other and (BAD[0] in p.split("/") or self.about == BAD[0]): LOG.write("   -> 500\n"); return self.send(500)
        if ROW[0] and not other and ROW[0] in p: LOG.write("   -> 500\n"); return self.send(500)
        if m := re.fullmatch(r"/Items/(\w+)/Images/Logo(/\d+)?", p):  # rq/logo: after how many ms, or a status
            how = open(D + "/rq40/logo").read().strip() if os.path.exists(D + "/rq40/logo") else "0"
            if how == "404" or m[1] not in LOGOS: return self.send(404)
            time.sleep(int(how) / 1000); LOG.write(f"{time.strftime('%H:%M:%S')}    logo of {m[1]} sent\n")
            return self.send(200, open(f"{D}/fs/logo-{m[1]}.png", "rb").read(), "image/png")
        if "/Images/Backdrop" in p:
            if os.path.exists(D + "/rq40/bdms"): time.sleep(int(open(D + "/rq40/bdms").read()) / 1000)
            if os.path.exists(D + "/rq40/white"):
                raw = (b"\0" + b"\xff" * 960) * 180; k = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
                return self.send(200, b"\x89PNG\r\n\x1a\n" + k(b"IHDR", struct.pack(">IIBBBBB", 320, 180, 8, 2, 0, 0, 0)) + k(b"IDAT", zlib.compress(raw)) + k(b"IEND", b""), "image/png")
        if m := re.fullmatch(r"/Items/(z\d+)/Images/\w+(/\d+)?", p): return self.send(200, tile(int(m[1][1:])), "image/png")
        if (m := re.fullmatch(r"/Items/(\w+)/Images/\w+(/\d+)?", p)) and (m[1] in EP or m[1] in SHOWS or m[1] in FILMS): return self.send(200, sharp(sum(map(ord, m[1])) * 7 % 97), "image/png")
        if re.fullmatch(r"/Items/\w+/Images/\w+(/\d+)?", p): return self.send(200, open(D + "/fs/poster.jpg", "rb").read(), "image/jpeg")
        if p == "/Users/AuthenticateByName":
            who = str(body.get("Username", "")).lower()
            if PASS.get(who) != body.get("Pw"): LOG.write("   -> 401\n"); return self.send(401)
            ME.u = who
        user = {"Id": IDS[me()], "Name": me().title(), "ServerId": "s1", "HasPassword": True, "Policy": {"EnableContentDownloading": True, "EnableMediaPlayback": True}, "Configuration": {}}
        if p == "/System/Info/Public": return self.js({"ServerName": open(D + "/rq40/name").read().strip(), "Version": "10.10.0", "Id": "s1", "StartupWizardCompleted": True})
        if p == "/Users/AuthenticateByName": return self.js({"AccessToken": "made-up-" + me(), "ServerId": "s1", "User": user})
        if p == "/Users/Me": return self.js(user)
        if p == "/QuickConnect/Enabled": return self.js(False)
        if p == "/UserViews": return self.js(lst(map(item, LIBS)))
        if os.path.exists(D + "/rq40/empty") and (p in ("/UserItems/Resume", "/Shows/NextUp") or p == "/Items" and "IsUnplayed" in str(q.get("filters"))): return self.js(lst([]))
        if p == "/UserItems/Resume": return self.js(lst(item(i) for i in sorted([i for i in (*EP, *FILMS) if data.get(i, {}).get("PlaybackPositionTicks")], key=lambda i: data[i].get("LastPlayedDate") or "", reverse=True)))
        if p == "/Shows/NextUp":
            k = q.get("seriesId", [None])[0]
            return self.js(lst(item(next(i for i in EP if EP[i][0] == s and EP[i][1])) for s in SHOWS if k in (None, s)))
        if m := re.fullmatch(r"/Shows/(\w+)/Seasons", p): return self.js(lst(item(x) for x in seasons(m[1])))
        if (m := re.fullmatch(r"/Shows/(\w+)/Episodes", p)) and m[1] == "q":
            LOG.write(f"{time.strftime('%H:%M:%S')} EPISODES of q asked, season {q.get('seasonId')}\n")
            if os.path.exists(D + "/rq40/eplag"): time.sleep(float(open(D + "/rq40/eplag").read()))
        if m := re.fullmatch(r"/Shows/(\w+)/Episodes", p): return self.js(lst(item(i) for i in (EP if m[1] != "q" else sorted(EP, key=lambda e: EP[e][1])) if EP[i][0] == m[1] and q.get("seasonId", [item(i)["SeasonId"]])[0] in (item(i)["SeasonId"], "s-1" if i == "e0" else "")))
        if m := re.fullmatch(r"/Items/([\w-]+)/PlaybackInfo", p):
            subs = (body.get("DeviceProfile") or {}).get("SubtitleProfiles") or []
            files = not any(x.get("Method") == "Embed" for x in subs)
            x = src(m[1], files); PS[0] += 1; ps = f"p{PS[0]}"
            if not body.get("EnableDirectPlay", True) or (body.get("MaxStreamingBitrate") or 10**9) < 8000000:
                n = body.get("AudioStreamIndex") or 1; RUN[ps] = n
                x.update(SupportsDirectPlay=False, SupportsDirectStream=False, DefaultAudioStreamIndex=n, TranscodingUrl=f"/videos/{m[1]}/master.m3u8?AudioStreamIndex={n}&PlaySessionId={ps}", TranscodingSubProtocol="hls", TranscodingContainer="ts")
                LOG.write(f"{time.strftime('%H:%M:%S')} === conversion {ps}, audio {n}\n")
            return self.js({"MediaSources": [x], "PlaySessionId": ps})
        if p == "/Videos/ActiveEncodings":
            LOG.write(f"{time.strftime('%H:%M:%S')} === told to end {q.get('playSessionId')}\n"); RUN.pop(q.get("playSessionId", [""])[0], None); return self.send(204)
        if m := re.fullmatch(r"/videos/[\w-]+/(master\.m3u8|a\d_\d+\.ts)", p):
            if "m3u8" in m[1]:
                t = open(f"{D}/hls9/a{q['AudioStreamIndex'][0]}.m3u8").read().replace(".ts", f".ts?ps={q['PlaySessionId'][0]}")
                return self.send(200, t.encode(), "application/vnd.apple.mpegurl")
            return self.send(200, open(f"{D}/hls9/{m[1]}", "rb").read(), "video/mp2t")
        if m := re.fullmatch(r"/Items/([\w-]+)/(SpecialFeatures|LocalTrailers)", p): return self.js([item(i) for i in (feats if m[2][0] == "S" else trails)(m[1])])
        if p.startswith("/page/"): return self.send(200, f"<html><meta name=viewport content='width=device-width'><h1>Made-up page: {p}</h1></html>".encode(), "text/html")
        if p == "/Items" and set(q.get("includeItemTypes", [""])[0].split(",")) == {"Season", "Episode"} and q.get("parentId", [""])[0] in SHOWS:
            k = q["parentId"][0]; return self.js(lst([item(x) for x in [*seasons(k), *(e for e in EP if EP[e][0] == k)]]))
        if p == "/Items" and q.get("includeItemTypes") == ["Season"] and q.get("parentId", [""])[0] in SHOWS:
            k = q["parentId"][0]; return self.js(lst(item(x) for x in seasons(k)))
        if p == "/GetUtcTime":
            t = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%S.%f0Z"); return self.js({"RequestReceptionTime": t, "ResponseTransmissionTime": t})
        if p == "/Items" and "parentId" not in q and "searchTerm" not in q and q.get("recursive") == ["true"] and "personIds" not in q and "ids" not in q and set(q.get("includeItemTypes", [""])[0].split(",")) in ({"Series", "Movie", "Season", "Episode"}, {"Season"}, {"Series", "Movie"}):
            kinds = q["includeItemTypes"][0].split(","); al = ([*SHOWS, *FILMS] if "Movie" in kinds else []) + ([x for k in SHOWS for x in seasons(k)] if "Season" in kinds else []) + ([*EP] if "Episode" in kinds else [])
            if v := q.get("minDateLastSaved"):
                since = datetime.datetime.fromisoformat(v[0].replace("Z", "+00:00")).timestamp(); al = [i for i in al if SAVED.get(i, 0) >= since]
            if "IsFavorite" in q.get("filters", [""])[0]: al = [i for i in al if FAV.get((me(), i))]
            LOG.write(f"{time.strftime('%H:%M:%S')} ### library {'+'.join(k[0:2] for k in kinds)} limit {q.get('limit')} since {bool(q.get('minDateLastSaved'))} filters {q.get('filters')} -> {len(al)}\n")
            if q.get("limit") == ["0"]: return self.js({"Items": [], "TotalRecordCount": len(al), "StartIndex": 0})
            return self.js(lst(map(item, al)))
        if p == "/Items" and "IsFavorite" in q.get("filters", [""])[0] and "parentId" not in q: return self.js(lst([item(i) for i in [*SHOWS, *FILMS] if FAV.get((me(), i))]))
        if p == "/Items" and q.get("includeItemTypes") == ["Series,Movie"] and "parentId" not in q and "searchTerm" not in q: return self.js(lst(map(item, [*SHOWS, *FILMS])))
        if p == "/Items" and "searchTerm" not in q and (q.get("parentId") in (["lib4"], ["box1"]) or q.get("includeItemTypes") == ["Movie"]): return self.js(big(q))
        if p == "/Items" and "searchTerm" not in q and "personIds" not in q and (q.get("parentId") == ["lib4"] or q.get("includeItemTypes") == ["Movie"]): return self.js(lst(map(item, FILMS)))
        if m := re.fullmatch(r"/Items/(m\d|x\d|tr\d)/Ancestors", p): return self.js([item("lib4"), {"Id": "root", "Name": "Media Folders", "Type": "AggregateFolder"}])
        if m := re.fullmatch(r"/Items/([\w-]+)/Ancestors", p):
            k = EP[m[1]][0] if m[1] in EP else m[1][0]
            up = [item(k + "-1")] * (m[1] in EP) + [item(k)] * (m[1] != k) + [item(SHOWS[k][2]), {"Id": "root", "Name": "Media Folders", "Type": "AggregateFolder"}]
            return self.js(up)
        if m := re.fullmatch(r"/Items/([\w-]+)/Download", p): return self.video(m[1])
        if m := re.fullmatch(r"/Videos/([\w-]+)/stream(\.mkv)?", p):
            return self.convert(q) if q.get("static") == ["false"] else self.video(m[1])
        if m := re.fullmatch(r"/Videos/([\w-]+)/Trickplay/320/(\d+)\.jpg", p):
            f = f"{D}/tp/{m[2]}.jpg"
            return self.send(200, open(f, "rb").read(), "image/jpeg") if os.path.exists(f) and EP[m[1]][1] < 4 else self.send(404)
        if k := re.search(r"/Subtitles/([34])/", p): return self.send(200, SRT if k[1] == "3" else open(D + "/rq40/sub.srt", "rb").read(), "application/x-subrip")
        if m := re.fullmatch(r"/(?:UserFavoriteItems|Users/\w+/FavoriteItems)/([\w-]+)", p):
            FAV[(me(), m[1])] = self.command == "POST"; return self.js(ud(m[1]))
        if p.startswith("/UserPlayedItems/"):
            i = p.split("/")[-1]; on = self.command == "POST"
            for k in ([i] if i in data else [e for e in EP if (item(e)["SeasonId"] == i if "-" in i else EP[e][0] == i)]): data[k].update(Played=on, PlaybackPositionTicks=0, PlayCount=int(on), **({"LastPlayedDate": q["datePlayed"][0] if q.get("datePlayed") else data[k].get("LastPlayedDate") or now()} if on else {}))
            return self.js(ud(i))
        if p.startswith("/Sessions"):
            if body.get("PlaySessionId"): LOG.write(f"         === {p.split('/')[-1]} {body['PlaySessionId']} audio {body.get('AudioStreamIndex')} {body.get('PlayMethod')}\n")
            if p.endswith("Stopped"): RUN.pop(body.get("PlaySessionId"), None)
            i = (body.get("ItemId") or "").replace("-", ""); ticks = body.get("PositionTicks")
            if d := data.get(i):
                if p == "/Sessions/Playing": d.update(PlayCount=d["PlayCount"] + 1, LastPlayedDate=now(), Played=False)
                elif ticks is not None:
                    if ticks > RT * .9: d.update(Played=True, PlaybackPositionTicks=0)
                    else: d.update(PlaybackPositionTicks=0 if ticks < RT * .05 else ticks)
            return self.send(204)
        if m := re.fullmatch(r"/(?:UserItems|Users/\w+/Items)/([\w-]+)/UserData", p):
            if self.command == "POST" and m[1] in data: data[m[1]].update({k: v for k, v in body.items() if v is not None and k in ("PlaybackPositionTicks", "Played", "LastPlayedDate", "PlayCount")})
            return self.js(ud(m[1]))
        if m := re.fullmatch(r"/Items/([\w-]+)/Collections", p): return self.js(lst([item("box1")] if m[1] in SHOWS else []))
        if m := re.fullmatch(r"/Items/([\w-]+)/Similar", p): return self.js(lst(item(k) for k in SHOWS if k != m[1]))
        if p == "/Shows/Upcoming" and os.path.exists("rq/c219"):  # jf: next episodes without files, from Jellyfin; none: Jellyfin knows of none
            d = datetime.date.today(); v = lambda i, k, sh, se, n, day: {**item(k), "Id": i, "Name": f"Next {n}", "SeriesId": sh, "SeriesName": SHOWS[sh][0], "SeasonId": None, "ParentIndexNumber": se, "IndexNumber": n, "MediaSources": [], "LocationType": "Virtual", "UserData": {"Played": False, "PlaybackPositionTicks": 0, "PlayCount": 0, "IsFavorite": False, "Key": i, "ItemId": i}, "PremiereDate": f"{d + datetime.timedelta(days=day)}T00:00:00Z"}
            return self.js(lst([v("nx1", "f1", "t", 2, 14, 1), v("nx2", "z1", "z", 3, 1, 2)] if open("rq/c219").read().strip() == "jf" else []))
        if p == "/Shows/Upcoming":
            d = datetime.date.today(); return self.js(lst({**item(i), "PremiereDate": f"{d + datetime.timedelta(days=n)}T18:00:00Z"} for n, i in ((-9, "e3"), (-1, "e4"), (0, "e5"), (1, "f3"), (2, "e6"), *((7 * k + 3, f"e{k}") for k in (range(1, 45) if os.path.exists("rq/far") else ()))) if i in data))
        if p == "/Items":
            if "minPremiereDate" in q and os.path.exists("rq/years"):  # an episode every week, 30 weeks each way
                d = datetime.date.today(); lo, hi = q["minPremiereDate"][0][:10], q["maxPremiereDate"][0][:10]
                all_ = [{**item("e5"), "Id": f"wk{n}", "Name": f"Week {n}" + open("rq/years").read().rstrip("\n"), "IndexNumber": n + 100, "PremiereDate": f"{d + datetime.timedelta(days=7 * n + 1)}T18:00:00Z"} for n in range(-30, 31)]
                all_ = [i for i in all_ if lo <= i["PremiereDate"][:10] <= hi]
                if q.get("limit") == ["1"]: all_ = all_[-1:] if q.get("sortOrder") == ["Descending"] else all_[:1]
                return self.js(lst(all_))
            if "minPremiereDate" in q and q.get("limit") != ["1"]: return self.js(lst([]))
            if q.get("parentId") == ["lib3"] or q.get("includeItemTypes") == ["BoxSet"]: return self.js(lst([item("box1"), item("box2")]))
            if q.get("parentId") in (["box1"], ["box2"]) or q.get("personIds"): return self.js(lst(item(k) for k in ([*SHOWS, "m1"] if q.get("parentId") else SHOWS)))
            if w := q.get("searchTerm"):
                w = w[0].lower(); kinds = q.get("includeItemTypes", [""])[0].split(",")
                return self.js(lst(x for x in [item(i) for i in [*SHOWS, *EP, *FILMS, "pn1", "box1"]] if x["Type"] in kinds and w in x["Name"].lower()))
            t = q.get("includeItemTypes", [""])[0]; par = q.get("parentId", [None])[0]
            if ids := q.get("ids"): return self.js(lst(filter(None, map(item, ids[0].split(",")))))
            if "IsPlayed" in q.get("filters", [""])[0]: return self.js(lst(item(i) for i in [*EP, *FILMS] if data[i]["Played"] and (i in EP or "Movie" in t)))
            if "Series" in t or par in LIBS: return self.js(lst(item(k) for k in SHOWS if par in (None, SHOWS[k][2])))
            if "Episode" in t: return self.js(lst(item(i) for i in EP if par in (None, EP[i][0], EP[i][0] + "-1", SHOWS[EP[i][0]][2])))
            return self.js(lst([]))
        if m := re.fullmatch(r"(?:/Users/\w+)?/Items/([\w-]+)", p):
            if x := item(m[1]): return self.js(x)
        if p == "/Items/Latest" : return self.js([item(k) for k in SHOWS])
        if p.startswith("/MediaSegments/"): return self.js(lst([{"Id": f"o{n}", "ItemId": p.split("/")[-1], "Type": k, "StartTicks": int(a * 10**7), "EndTicks": int(b * 10**7)} for n, (k, a, b) in enumerate(segs())]))
        if p.startswith("/Items/") and p.count("/") == 3 or p.startswith(("/MediaSegments", "/Shows/")): return self.js(lst([]))
        LOG.write(f"   404 {p}\n"); self.send(404)
    def handle_one_request(self):
        super().handle_one_request()
        if self.server.server_port in (8134, 8135) and getattr(self, "command", None) in ("POST", "DELETE"):
            p = urlsplit(self.path).path
            if m := re.search(r"/(?:UserPlayedItems|UserItems|UserFavoriteItems)/(\w+)", p): changed = m[1]
            elif p in ("/Sessions/Playing", "/Sessions/Playing/Stopped"): changed = getattr(self, "about", None)
            else: changed = None
            if changed in data: threading.Thread(target=tell, args=(changed, me()), daemon=True).start()
    do_GET = do_POST = do_DELETE = do_HEAD = go
WHO = ["tester"]
ThreadingHTTPServer.allow_reuse_address = True; ThreadingHTTPServer.request_queue_size = 128
def opens():
    SRV[0] = ThreadingHTTPServer(("127.0.0.1", 8134), H); threading.Thread(target=SRV[0].serve_forever, daemon=True).start()
if os.path.exists(D + "/rq40/pos"):  # "w1 770": that episode was left at 770 s
    for l in open(D + "/rq40/pos"):
        if l.split(): data[l.split()[0]]["PlaybackPositionTicks"] = int(l.split()[1]) * 10**7
if "away" in __import__("sys").argv: AWAY[0] = True
else: opens()
ThreadingHTTPServer(("127.0.0.1", 8135), H).serve_forever()
