"""Which song a file belongs to, what a song shows, and how likes travel.

Runs the SQL block of contracts/05-store.md and the rules written there, and tries the situations in which songs used to get
lost or mixed up. It is the reference: LIB-02, LIB-09 and LIB-11 must behave the same.   python plan/tools/songs.py
"""
import json
import random
import re
import sqlite3
import sys
from pathlib import Path

DOC = Path(__file__).resolve().parent.parent / "contracts" / "05-store.md"
SCHEMA = re.search(r"## Schema\s+```sql\n(.*?)```", DOC.read_text(encoding="utf-8"), re.S).group(1)
LOSSLESS = ("flac", "alac", "wav", "aiff")


class Library:
    def __init__(self):
        self.db = sqlite3.connect(":memory:", isolation_level=None)
        self.db.executescript("PRAGMA foreign_keys=ON;" + SCHEMA)

    def rows(self, sql, *args): return self.db.execute(sql, args).fetchall()
    def one(self, sql, *args): return (self.rows(sql, *args) or [(None,)])[0][0]
    def add(self, sql, *args): return self.db.execute(sql, args).lastrowid

    def source(self, name): return self.add("INSERT INTO sources(kind,name,created_at) VALUES('local',?,0)", name)

    def named(self, table, key, **more):
        cols = {"match_key": key, **more}
        return self.one(f"SELECT id FROM {table} WHERE match_key=?", key) or self.add(
            f"INSERT INTO {table}({','.join(cols)}) VALUES({','.join('?' * len(cols))})", *cols.values())

    # ---- which song an item belongs to ----
    def choose(self, source, item, key, mbid, ms, album, disc, no):
        """Returns (track or None for a new one, the pin a new one gets)."""
        pin = self.one("SELECT pin FROM track_pins WHERE source_id=? AND item=?", source, item)
        if pin:
            return self.one("SELECT id FROM tracks WHERE pin=?", pin), pin
        known = self.rows("SELECT track_id, json_extract(meta_json,'$.key') FROM track_versions WHERE source_id=? AND item=?", source, item)
        if known and known[0][1] == key:
            return known[0][0], None
        if known and self.one("SELECT count(*) FROM track_versions WHERE track_id=?", known[0][0]) == 1:
            self.add("UPDATE tracks SET match_key=? WHERE id=?", key, known[0][0])
            return known[0][0], None
        # A comparison with a missing number is neither true nor false in SQL, hence the ifnull. A missing disc counts as disc 1.
        same_place = "ifnull(ifnull(v.disc_no,1)=ifnull(?2,1) AND v.track_no=?3, 0)"
        return self.one(f"""SELECT t.id FROM tracks t WHERE (t.match_key=?4 OR (?5 IS NOT NULL AND t.mbid=?5)) AND abs(t.duration_ms-?6)<=2000
              AND NOT EXISTS(SELECT 1 FROM track_versions v WHERE v.track_id=t.id AND v.source_id=?7 AND v.item<>?8 AND v.album_id IS ?1 AND v.missing_since IS NULL AND NOT {same_place})
            ORDER BY EXISTS(SELECT 1 FROM track_versions v WHERE v.track_id=t.id AND v.album_id IS ?1 AND {same_place}) DESC, abs(t.duration_ms-?6), t.id LIMIT 1""",
                        album, disc, no, key, mbid, ms, source, item), None

    def upsert(self, source, item, title, key, ms, album=None, disc=None, no=None, artists=(("A", "a"),), genres=(), mbid=None, codec="flac", reading=""):
        meta = json.dumps({"sortTitle": title.lower(), "reading": reading, "artists": artists, "genres": genres, "mbid": mbid, "key": key})
        album = self.named("albums", album, title=album, sort_title=album, added_at=0) if album else None
        old = self.one("SELECT track_id FROM track_versions WHERE source_id=? AND item=?", source, item)
        track, pin = self.choose(source, item, key, mbid, ms, album, disc, no)
        track = track or self.add("INSERT INTO tracks(title,sort_title,duration_ms,match_key,added_at,pin) VALUES(?,?,?,?,0,?)", title, title, ms, f"{key}#{pin}" if pin else key, pin)
        self.add("""INSERT INTO track_versions(track_id,source_id,item,title,album_id,disc_no,track_no,duration_ms,codec,meta_json) VALUES(?,?,?,?,?,?,?,?,?,?)
            ON CONFLICT(source_id,item) DO UPDATE SET track_id=excluded.track_id,title=excluded.title,album_id=excluded.album_id,disc_no=excluded.disc_no,track_no=excluded.track_no,
              duration_ms=excluded.duration_ms,codec=excluded.codec,meta_json=excluded.meta_json,missing_since=NULL""", track, source, item, title, album, disc, no, ms, codec, meta)
        self.renew(track)
        if old and old != track:
            self.tidy(old)
        return track

    # ---- what a song shows ----
    def renew(self, track):
        best = self.rows(f"""SELECT v.title, v.album_id, v.year, v.duration_ms, v.cover_id, v.meta_json FROM track_versions v JOIN sources s ON s.id=v.source_id WHERE v.track_id=? AND s.enabled
            ORDER BY v.missing_since IS NOT NULL, v.codec IN {LOSSLESS} DESC, s.priority DESC, v.id LIMIT 1""", track)
        if not best:
            self.add("UPDATE tracks SET hidden=EXISTS(SELECT 1 FROM track_versions WHERE track_id=?1) WHERE id=?1", track)
            return
        title, album, year, ms, cover, meta = best[0]
        m = json.loads(meta)
        self.add("UPDATE tracks SET title=?,sort_title=?,reading=?,album_id=?,duration_ms=?,year=?,mbid=?,cover_id=?,hidden=0 WHERE id=?", title, m["sortTitle"], m["reading"], album, ms, year, m["mbid"], cover, track)
        for table in ("track_artists", "track_genres"):
            self.add(f"DELETE FROM {table} WHERE track_id=?", track)
        for i, (name, key) in enumerate(m["artists"]):
            self.add("INSERT INTO track_artists VALUES(?,?,?)", track, i, self.named("artists", key, name=name, sort_name=name))
        for genre in m["genres"]:
            self.add("INSERT OR IGNORE INTO genres(name) VALUES(?)", genre)
            self.add("INSERT INTO track_genres VALUES(?,(SELECT id FROM genres WHERE name=?))", track, genre)
        self.add("DELETE FROM tracks_fts WHERE rowid=?", track)
        self.add("INSERT INTO tracks_fts(rowid,title,artists,album,genres,reading) VALUES(?,?,?,'',?,?)", track, title, " ".join(n for n, _ in m["artists"]), " ".join(m["genres"]), m["reading"])

    def tidy(self, track):
        """After a version left: show the next one, or go, unless the user has touched the song."""
        if self.one("SELECT 1 FROM track_versions WHERE track_id=?", track):
            return self.renew(track)
        self.add("""DELETE FROM tracks WHERE id=?1 AND pin IS NULL AND trim_start_ms=0 AND trim_end_ms IS NULL
            AND NOT EXISTS(SELECT 1 FROM track_state WHERE track_id=?1 AND (liked OR rating IS NOT NULL OR play_count)) AND NOT EXISTS(SELECT 1 FROM bookmarks WHERE track_id=?1)
            AND NOT EXISTS(SELECT 1 FROM plays WHERE track_id=?1) AND NOT EXISTS(SELECT 1 FROM playlist_items WHERE track_id=?1) AND NOT EXISTS(SELECT 1 FROM queue_items WHERE track_id=?1)
            AND NOT EXISTS(SELECT 1 FROM lyrics WHERE track_id=?1 AND origin='user')""", track)

    def leave(self, sql, *args):
        tracks = [t for (t,) in self.rows(f"SELECT DISTINCT track_id FROM track_versions WHERE {sql}", *args)]
        self.add(f"DELETE FROM track_versions WHERE {sql}", *args)
        for t in tracks:
            self.tidy(t)

    def switch(self, source, on):
        self.add("UPDATE sources SET enabled=? WHERE id=?", on, source)
        for (t,) in self.rows("SELECT DISTINCT track_id FROM track_versions WHERE source_id=?", source):
            self.renew(t)

    def shown(self, track):
        return self.rows("""SELECT title, reading, hidden, (SELECT group_concat(name) FROM track_artists JOIN artists ON artists.id=artist_id WHERE track_id=tracks.id),
            (SELECT group_concat(name) FROM track_genres JOIN genres ON genres.id=genre_id WHERE track_id=tracks.id) FROM tracks WHERE id=?""", track)[0]

    def find(self, word): return [r for (r,) in self.rows("SELECT rowid FROM tracks_fts WHERE tracks_fts MATCH ?", word)]


def songs():
    lib = Library()
    a, b = lib.source("A"), lib.source("B")
    # A source goes off: the other one speaks for itself, down to artists, genres and search.
    t = lib.upsert(a, "a1", "Yoru (Deluxe)", "yoru|x", 200000, "Deluxe", 1, 11, (("Yoasobi", "yoasobi"), ("Guest", "guest")), ("J-Pop",), reading="yoru deluxe")
    yield "the same song from two sources is one", lib.upsert(b, "b1", "Yoru", "yoru|x", 201000, "Original", 1, 1, (("YOASOBI", "y2"),), ("Anime",), codec="mp3", reading="yoru") == t
    lib.switch(a, 0)
    yield "one source off: the other one speaks for itself", lib.shown(t) == ("Yoru", "yoru", 0, "YOASOBI", "Anime") and lib.find("anime") == [t] and not lib.find("deluxe")
    lib.switch(b, 0)
    yield "both off: hidden", lib.shown(t)[2] == 1
    lib.switch(a, 1), lib.switch(b, 1)
    yield "both back: as before", lib.shown(t) == ("Yoru (Deluxe)", "yoru deluxe", 0, "Yoasobi,Guest", "J-Pop") and lib.find("deluxe") == [t]

    # A song that comes twice on an album.
    def scan(): return [lib.upsert(a, "r1", "Interlude", "inter|a", 60000, "Album", 1, 1), lib.upsert(a, "r11", "Interlude", "inter|a", 60000, "Album", 1, 11), lib.upsert(b, "rb", "Interlude", "inter|a", 60500, "Album", None, 1, codec="mp3")]
    first, second, other = scan()
    yield "twice on an album: two songs, another source joins the right one", first != second and other == first
    yield "scanned again: nothing moves", scan() == [first, second, first]
    album = lib.one("SELECT id FROM albums WHERE title='Album'")
    yield "the album page has both, once each, with their numbers", lib.rows("SELECT track_id, min(track_no) FROM track_versions WHERE album_id=? GROUP BY track_id ORDER BY 2", album) == [(first, 1), (second, 11)]
    yield "FLAC and MP3 of one place are one song", lib.upsert(a, "r1.mp3", "Interlude", "inter|a", 60010, "Album", 1, 1, codec="mp3") == first
    u1, u2 = (lib.upsert(a, i, "Untitled", "untitled|a", 4000, "Loose") for i in ("u1", "u2"))
    yield "no numbers: they stay apart", u1 != u2
    lib.add("UPDATE track_versions SET missing_since=1 WHERE item='u1'")
    yield "a renamed file without a number keeps its song", lib.upsert(a, "u1-new", "Untitled", "untitled|a", 4000, "Loose") == u1

    # Split by hand, gone, expired, back again.
    main = lib.upsert(a, "s1", "Same", "same|a", 100000, "X", 1, 1)
    lib.upsert(b, "s2", "Same", "same|a", 100000, "Y", 1, 1)
    lib.add("INSERT INTO track_pins VALUES(?,'s2','p1')", b)
    own = lib.upsert(b, "s2", "Same", "same|a", 100000, "Y", 1, 1)
    yield "split by hand: a song of its own", own != main
    c = lib.source("C")
    yield "a third source joins the main one", lib.upsert(c, "c1", "Same", "same|a", 100000, "Y", 1, 1) == main
    lib.leave("item='s2'")
    yield "gone, expired and back: still the split one", lib.upsert(b, "s2", "Same", "same|a", 100000, "Y", 1, 1) == own
    k = lib.upsert(a, "k1", "Old", "old|a", 90000, "K", 1, 1)
    lib.add("INSERT INTO track_state(track_id,liked) VALUES(?,1)", k)
    yield "new tags in a file keep its likes", lib.upsert(a, "k1", "New", "new|a", 90000, "K", 1, 1) == k and lib.shown(k)[0] == "New"

    # Ids never come back, and search rows go along.
    d = lib.source("D")
    z = lib.upsert(d, "d1", "Zebra", "zebra|d", 50000, "Z", 1, 1)
    lib.leave("source_id=?", d), lib.add("DELETE FROM sources WHERE id=?", d)
    yield "an untouched song goes, with its search row", not lib.find("zebra") and not lib.one("SELECT 1 FROM tracks WHERE id=?", z)
    e = lib.source("E")
    yield "ids are never used twice", e > d and lib.upsert(e, "e1", "Other", "other|e", 50000, "Z", 1, 1) > z
    try:
        lib.add("INSERT INTO plays(track_id,started_at,played_ms,completed,device) VALUES(?,0,0,1,'pc')", z)
        yield "late history of a gone song is refused", False
    except sqlite3.IntegrityError:
        yield "late history of a gone song is refused", True


class Likes:
    """One song, `items` of it on servers. `seen` and `base` as in version_state; `out` is the outbox."""

    def __init__(self, items):
        self.server, self.changed = {i: False for i in items}, {i: 0 for i in items}
        self.cursor = {i[0]: -1 for i in items}
        self.local, self.seen, self.base, self.base_at, self.out = False, {}, {}, {}, {}
        self.clock = self.entry = 0

    def tick(self):
        self.clock += 1
        return self.clock

    def outgoing(self, value, items):
        for i in items:                                                 # to every server, also when we think it has that: somebody may have changed it there
            self.entry += 1
            self.out[i] = (self.entry, value)                           # replaces a waiting one, with a new id

    def user(self, value):
        self.tick(), self.outgoing(value, self.server)                               # one transaction
        self.local = value

    def elsewhere(self, item, value):
        self.server[item], self.changed[item] = value, self.tick()

    def send(self, item):
        if item in self.out:
            entry, value = self.out[item]
            self.elsewhere(item, value)
            return item, entry, value                                   # the answer, which may come late or never

    def confirmed(self, item, entry, value):
        if self.out.get(item, (None,))[0] == entry:
            del self.out[item]
        self.base[item], self.base_at[item] = value, self.tick()

    def look(self, source):
        """What the server says has changed since the last scan. The first time that is everything."""
        return self.tick(), source, {i: v for i, v in self.server.items() if i[0] == source and self.changed[i] > self.cursor[source]}

    def scanned(self, started, source, found):
        unclear = {i for i in found if i in self.out or self.base_at.get(i, 0) >= started}
        if not unclear:                                                 # else the next scan asks for the same time again
            self.cursor[source] = started
        for i, seen in found.items():                                   # only what this scan has written, not every row
            self.seen[i] = seen
            if i in unclear:
                continue                                                # our own change is under way, or was confirmed after the scan looked
            if i not in self.base:                                      # first contact: unite, nothing is unliked
                self.base[i], self.base_at[i] = seen, self.tick()
                if seen and not self.local:
                    self.local = True
                    self.outgoing(True, set(self.server) - {i})
                elif self.local and not seen:
                    self.outgoing(True, [i])
            elif seen != self.base[i]:                                  # changed over there
                self.base[i], self.base_at[i], self.local = seen, self.tick(), seen
                self.outgoing(seen, set(self.server) - {i})
            elif self.local != seen:
                self.outgoing(self.local, [i])

    def settle(self):
        for _ in range(4):
            for source in {i[0] for i in self.server}:
                self.scanned(*self.look(source))
            for i in list(self.out):
                self.confirmed(*self.send(i))


def likes(rounds=3000):
    rng = random.Random(7)
    same = last = mine = True
    for _ in range(rounds):
        s = Likes(["A1", "A2", "B1"])                                   # two items on one server, one on another
        late, looks, by_user = [], [], None
        for _ in range(rng.randrange(1, 14)):
            what, item = rng.randrange(6), rng.choice(list(s.server))
            if what == 0:
                by_user = rng.random() < .5
                s.user(by_user)
            elif what == 1:
                by_user = None
                s.elsewhere(item, rng.random() < .5)
            elif what == 2 and (answer := s.send(item)) and rng.random() < .8: late.append(answer)
            elif what == 3 and late: s.confirmed(*late.pop(rng.randrange(len(late))))
            elif what == 4 and all(l[1] != item[0] for l in looks): looks.append(s.look(item[0]))      # a scan looks now and is worked in later
            elif what == 5 and looks: s.scanned(*looks.pop(0))
            mine &= by_user in (None, s.local)                          # at every moment, nothing flickers
        for answer in late: s.confirmed(*answer)
        for found in looks: s.scanned(*found)
        mine &= by_user in (None, s.local)
        s.settle()
        same &= not s.out and {s.local, *s.server.values()} == {s.local}
        mine &= by_user in (None, s.local)
        if rng.random() < .5:                                           # a change that just arrived everywhere, without a scan since
            s.user(not s.local)
            for i in list(s.out): s.confirmed(*s.send(i))
        wish = rng.random() < .5                                        # everything agrees: one single change must win everywhere
        s.user(wish) if rng.random() < .5 else s.elsewhere(rng.choice(list(s.server)), wish)
        s.settle()
        last &= {s.local, *s.server.values()} == {wish}
    yield f"likes: {rounds} random orders with late answers and old scans end the same everywhere", same
    yield "likes: when the user changed it last, that is what stays", mine
    yield "likes: a single change afterwards wins everywhere", last
    s = Likes(["A1"])
    s.user(True)
    first = s.send("A1")
    s.user(False), s.confirmed(*first)
    yield "likes: an unlike is not lost behind a late answer", s.out["A1"][1] is False
    s = Likes(["A1", "B1"])
    s.server["B1"] = s.local = True
    s.settle()
    yield "likes: the first contact unites", s.local and all(s.server.values())


if __name__ == "__main__":
    bad = 0
    for part in (songs(), likes()):
        for name, ok in part:
            print("ok  " if ok else "FAIL", name)
            bad += not ok
    sys.exit(bool(bad))
