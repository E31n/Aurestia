"""Which song a file belongs to, what a song shows, and how likes travel.

Runs the SQL block of contracts/05-store.md and the rules written there, and tries the situations in which songs used to get
lost or mixed up. It is the reference: LIB-02, LIB-09 and LIB-11 must behave the same.   python plan/tools/songs.py
"""
import itertools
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
    blank = None
    LAST = "(SELECT ifnull(max(joined),0)+1 FROM track_versions WHERE track_id=?1 AND id IS NOT ?2)"

    def __init__(self):
        self.db = sqlite3.connect(":memory:", isolation_level=None)
        if Library.blank is None:                                       # the schema once, then copies of the empty database
            self.db.executescript(SCHEMA)
            Library.blank = self.db.serialize()
        self.db.deserialize(Library.blank)
        self.db.execute("PRAGMA foreign_keys=ON")

    def rows(self, sql, *args, **named): return self.db.execute(sql, named or args).fetchall()
    def one(self, sql, *args, **named): return (self.rows(sql, *args, **named) or [(None,)])[0][0]
    def add(self, sql, *args): return self.db.execute(sql, args).lastrowid

    def source(self, name, kind="local"): return self.add("INSERT INTO sources(kind,name,created_at) VALUES(?,?,0)", kind, name)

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
        here = dict(source=source, item=item, key=key, mbid=mbid, ms=ms, album=album, disc=disc, no=no)
        known, same, away, *was = (self.rows("""SELECT track_id, json_extract(meta_json,'$.key')=:key AND json_extract(meta_json,'$.mbid') IS :mbid AND album_id IS :album AND disc_no IS :disc AND track_no IS :no, missing_since IS NOT NULL,
            json_extract(meta_json,'$.key'), json_extract(meta_json,'$.mbid'), album_id, disc_no, track_no FROM track_versions WHERE source_id=:source AND item=:item""", **here) or [(None,) * 8])[0]
        here |= dict(zip(("old_key", "old_mbid", "old_album", "old_disc", "old_no"), was))
        # A comparison with a missing number is neither true nor false in SQL, hence the ifnull. A missing disc counts as disc 1.
        others = "SELECT 1 FROM track_versions v WHERE v.track_id=t.id AND v.missing_since IS NULL AND NOT (v.source_id=:source AND v.item=:item)"
        def beside(old=""): return f"EXISTS({others} AND v.source_id=:source AND v.album_id=:{old}album AND NOT ifnull(ifnull(v.disc_no,1)=ifnull(:{old}disc,1) AND v.track_no=:{old}no, 0))"
        def share(what, old=""): return f"EXISTS({others} AND json_extract(v.meta_json,'$.{what}')=:{old}{what})"
        if away and not self.one(f"SELECT 1 FROM tracks t WHERE t.id=:known AND NOT {beside()} AND (t.match_key=:old_key OR t.mbid=:old_mbid OR {share('key', 'old_')} OR {share('mbid', 'old_')})", known=known, **here):
            known = here["old_album"] = None                            # its song has become another one meanwhile, or has a neighbour of it
        if known and same:
            return known, None
        # Its own song fits when one of the two is as before, or somebody else there has it. What the song shows can be the old tags of this very item.
        named, tagged = (f"iif(t.id IS :known, ifnull(:{what}=:old_{what}, 0) OR {share(what)}, t.{column}=:{what})" for what, column in (("key", "match_key"), ("mbid", "mbid")))
        alone = known and not self.one(f"SELECT 1 FROM tracks t WHERE t.id=:known AND EXISTS({others})", known=known, **here)
        # A different file can arrive while its neighbour is away. Do not give it the absent one's likes.
        def place(extra=""): return f"EXISTS(SELECT 1 FROM track_versions v WHERE v.track_id=t.id AND v.album_id=:album AND ifnull(v.disc_no,1)=ifnull(:disc,1) AND v.track_no=:no{extra})"
        reserved = """EXISTS(SELECT 1 FROM track_versions v WHERE v.track_id=t.id AND v.source_id=:source AND v.album_id=:album
            AND v.missing_since IS NOT NULL AND v.item<>:item)"""
        fits = self.one(f"""SELECT t.id FROM tracks t WHERE (t.match_key=:key OR t.mbid=:mbid OR t.id=:known) AND t.id IS NOT :leaves AND ({named} OR {tagged}) AND instr(t.match_key,'#')=0 AND abs(t.duration_ms-:ms)<=2000 AND NOT {beside()} AND NOT {beside("old_")}
            AND (:known IS NOT NULL OR NOT {reserved} OR {place(" AND v.source_id=:source")})
            ORDER BY :known IS NOT NULL AND {named} DESC, {place()} DESC,
              t.id IS :known DESC, :known IS NULL AND ifnull(t.mbid=:mbid,0) DESC,
              :known IS NULL AND EXISTS(SELECT 1 FROM track_versions v WHERE v.track_id=t.id AND v.source_id=:source AND ifnull(v.disc_no,1)=ifnull(:disc,1) AND v.track_no=:no) DESC,
              abs(t.duration_ms-:ms), t.id LIMIT 1""", known=known, leaves=known if alone else None, **here)
        if not alone:
            return fits, None
        if fits:                                                        # its song goes along, with everything the user did
            self.unite(known, fits)
        return known, None

    def twice(self, album, key, mbid, ms):
        """A song that comes twice on an album: every place gets a song of its own. A song goes where the file goes that has been in it the longest, with everything the user did."""
        files = self.rows("""SELECT v.id, v.track_id, v.source_id, ifnull(v.disc_no,1)*10000+v.track_no, json_extract(v.meta_json,'$.key'), json_extract(v.meta_json,'$.mbid') FROM track_versions v
            WHERE v.album_id=? AND v.missing_since IS NULL AND abs(v.duration_ms-?)<=2000
              AND NOT EXISTS(SELECT 1 FROM track_pins p WHERE p.source_id=v.source_id AND p.item=v.item) ORDER BY v.id""", album, ms)
        names, before = {key, mbid} - {None}, 0
        while len(names) > before:                                      # also what is only connected through a third one
            before = len(names)
            names |= {n for *_, k, m in files if {k, m} & names for n in (k, m) if n}
        family = [f[:4] for f in files if f[3] and {f[4], f[5]} & names]
        at = {(source, place) for _, _, source, place in family}
        if len(at) == len({source for source, _ in at}):
            return                                                      # different numbers in different sources mean nothing
        neighbours = {(track, source): version for version, track, source, *_ in reversed(files) if version not in {f[0] for f in family}}
        def crowd(track, place): return [neighbours[track, source] for source, p in at if p == place and (track, source) in neighbours]     # without a number, from a source that has a file here
        def new(track): return self.add("INSERT INTO tracks(title,sort_title,duration_ms,mbid,match_key,added_at) SELECT title,sort_title,duration_ms,mbid,match_key,added_at FROM tracks WHERE id=?", track)
        order = {track: [v for (v,) in self.rows("SELECT id FROM track_versions WHERE track_id=? AND missing_since IS NULL ORDER BY joined", track)] for _, track, *_ in family}
        bound = {track: place for version, track, _, place in family if version == order[track][0]}
        home, away = {}, {}                                             # place: its song. song: {file that leaves it: where to}
        for version, track, _, place in family:
            if place not in home and track not in home.values() and bound.get(track, place) == place and all(order[track].index(version) < order[track].index(other) for other in crowd(track, place)):
                home[place] = track
        self.add("SAVEPOINT album")
        for version, track, _, place in family:
            if place not in home:
                home[place] = new(track)
            if home[place] != track:
                away.setdefault(track, {})[version] = home[place]
        heir = {track: home[place] for track, place in bound.items() if home[place] != track}
        for place, track in home.items():
            for other in crowd(track, place):
                away.setdefault(track, {})[other] = new(track)
        if any(self.differ(track, to) for track, files in away.items() for to in files.values()):
            self.add("ROLLBACK TO album"), self.add("RELEASE album")    # two texts the user wrote for one place: nobody moves
            return
        for track, files in away.items():
            for version, to in files.items():
                if to != heir.get(track):
                    self.move(version, to)
        for track in away:
            if track in heir:                                           # what goes along must not meet a neighbour there, on any album
                for (version,) in self.rows("""SELECT v.id FROM track_versions v WHERE v.track_id=? AND v.missing_since IS NULL AND EXISTS(SELECT 1 FROM track_versions w WHERE w.track_id=? AND w.source_id=v.source_id
                        AND w.album_id=v.album_id AND w.missing_since IS NULL AND NOT ifnull(ifnull(v.disc_no,1)=ifnull(w.disc_no,1) AND v.track_no=w.track_no, 0))""", track, heir[track]):
                    self.move(version, new(track))
                self.unite(heir[track], track)
            else:
                self.tidy(track)
        self.add("RELEASE album")

    def move(self, version, to):
        """To another song, which knows nothing of what this file and its server agreed on. So they meet for the first time: nothing is unliked."""
        self.add(f"UPDATE track_versions SET track_id=?1, joined={self.LAST} WHERE id=?2", to, version), self.renew(to)
        self.add("UPDATE version_state SET base=NULL WHERE version_id=?", version)      # base_at stays: a scan that looked before it is still too old

    def upsert(self, source, item, title, key, ms, album=None, disc=None, no=None, artists=(("A", "a"),), genres=(), mbid=None, codec="flac", reading="", at=0):
        meta = json.dumps({"sortTitle": title.lower(), "reading": reading, "artists": artists, "genres": genres, "mbid": mbid, "key": key})
        album = self.named("albums", album, title=album, sort_title=album, added_at=0) if album else None
        old = self.one("SELECT track_id FROM track_versions WHERE source_id=? AND item=?", source, item)
        track, pin = self.choose(source, item, key, mbid, ms, album, disc, no)
        track = track or self.add("INSERT INTO tracks(title,sort_title,duration_ms,match_key,added_at,pin) VALUES(?,?,?,?,?,?)", title, title, ms, f"{key}#{pin}" if pin else key, at, pin)
        self.add("""INSERT INTO track_versions(track_id,source_id,item,title,album_id,disc_no,track_no,duration_ms,codec,meta_json,joined) SELECT ?,?,?,?,?,?,?,?,?,?,ifnull(max(joined),0)+1 FROM track_versions WHERE track_id=?1
            ON CONFLICT(source_id,item) DO UPDATE SET track_id=excluded.track_id,title=excluded.title,album_id=excluded.album_id,disc_no=excluded.disc_no,track_no=excluded.track_no,
              duration_ms=excluded.duration_ms,codec=excluded.codec,meta_json=excluded.meta_json,missing_since=NULL""", track, source, item, title, album, disc, no, ms, codec, meta)
        self.renew(track)
        if old and old != track:
            self.move(self.one("SELECT id FROM track_versions WHERE source_id=? AND item=?", source, item), track), self.tidy(old)
        if album:
            self.twice(album, key, mbid, ms)
        return self.one("SELECT track_id FROM track_versions WHERE source_id=? AND item=?", source, item)

    def missing(self, source, items, began):
        """After a complete scan that `began` then. A file that turned up in it under another name keeps its song."""
        for item in items:
            self.add("UPDATE track_versions SET missing_since=? WHERE source_id=? AND item=? AND missing_since IS NULL", began, source, item)
        # gone: songs of which nothing is left. fresh: songs this scan started for a single file
        pairs = self.rows("""SELECT DISTINCT o.id, n.id FROM tracks o JOIN track_versions ov ON ov.track_id=o.id JOIN track_versions nv ON nv.source_id=ov.source_id AND nv.album_id IS ov.album_id JOIN tracks n ON n.id=nv.track_id
            WHERE ov.source_id=? AND ov.missing_since=? AND nv.missing_since IS NULL AND n.added_at>=? AND o.id<>n.id AND o.match_key=n.match_key AND abs(o.duration_ms-n.duration_ms)<=2000 AND n.pin IS NULL
              AND NOT EXISTS(SELECT 1 FROM track_versions x WHERE x.track_id=o.id AND x.missing_since IS NULL) AND (SELECT count(*) FROM track_versions x WHERE x.track_id=n.id)=1""", source, began, began)
        for old, new in pairs:
            if sum(old == o for o, _ in pairs) == sum(new == n for _, n in pairs) == 1:      # only when there is no doubt
                self.unite(old, new)
        for (t,) in self.rows("SELECT DISTINCT track_id FROM track_versions WHERE source_id=? AND missing_since=?", source, began):
            self.renew(t)

    def join(self, keep, gone):
        """What the user does by hand: from now on both are one song, also for items that are away just now. False is `Conflict`."""
        if not self.unite(keep, gone):
            return False
        pin = self.one("SELECT pin FROM tracks WHERE id=?", keep) or f"joined-{keep}"       # the store takes a random one
        self.add("UPDATE tracks SET pin=? WHERE id=?", pin, keep)
        self.add("INSERT INTO track_pins SELECT source_id,item,? FROM track_versions WHERE track_id=? ON CONFLICT DO UPDATE SET pin=excluded.pin", pin, keep)
        return True

    def differ(self, a, b):
        return self.one("SELECT 1 FROM lyrics a JOIN lyrics b ON b.lang=a.lang AND b.origin=a.origin AND b.body<>a.body WHERE a.origin='user' AND a.track_id=? AND b.track_id=?", a, b)

    def unite(self, keep, gone):
        """What the rules do by themselves: versions, pins and everything the user did go to `keep`. False: it would lose a text the user wrote."""
        if keep == gone or self.differ(keep, gone):
            return False
        old, pin = (self.one("SELECT pin FROM tracks WHERE id=?", t) for t in (gone, keep))
        if old:
            self.add("UPDATE tracks SET pin=NULL WHERE id=?", gone), self.add("UPDATE tracks SET pin=? WHERE id=?", pin or old, keep)
            self.add("UPDATE track_pins SET pin=? WHERE pin=?", pin or old, old)
        self.add("UPDATE track_versions SET joined=joined+? WHERE track_id=?", self.one("SELECT ifnull(max(joined),0) FROM track_versions WHERE track_id=?", keep), gone)
        for table in ("track_versions", "plays", "bookmarks", "playlist_items", "queue_items"):
            self.add(f"UPDATE {table} SET track_id=?1 WHERE track_id=?2", keep, gone)
        self.add("UPDATE OR IGNORE lyrics SET track_id=?1 WHERE track_id=?2 AND origin='user'", keep, gone)
        self.add("""INSERT INTO track_state SELECT ?1,liked,liked_at,rating,play_count,skip_count,last_played_at FROM track_state WHERE track_id=?2
            ON CONFLICT DO UPDATE SET liked=max(liked,excluded.liked), liked_at=ifnull(liked_at,excluded.liked_at), rating=ifnull(rating,excluded.rating), play_count=play_count+excluded.play_count,
              skip_count=skip_count+excluded.skip_count, last_played_at=nullif(max(ifnull(last_played_at,0),ifnull(excluded.last_played_at,0)),0)""", keep, gone)
        self.add("UPDATE tracks SET (trim_start_ms,trim_end_ms)=(SELECT trim_start_ms,trim_end_ms FROM tracks WHERE id=?2) WHERE id=?1 AND trim_start_ms=0 AND trim_end_ms IS NULL", keep, gone)
        self.add("DELETE FROM tracks WHERE id=?", gone)
        self.renew(keep)
        return True

    # ---- what a song shows ----
    def renew(self, track):
        best = self.rows(f"""SELECT v.title, v.album_id, v.year, v.duration_ms, v.cover_id, v.meta_json FROM track_versions v JOIN sources s ON s.id=v.source_id WHERE v.track_id=? AND s.enabled
            ORDER BY v.missing_since IS NOT NULL, v.missing_since DESC, s.kind='local' OR EXISTS(SELECT 1 FROM downloads d WHERE d.version_id=v.id AND d.state='done') DESC, v.codec IN {LOSSLESS} DESC, s.priority DESC, v.id LIMIT 1""", track)
        if not best:
            self.add("UPDATE tracks SET hidden=EXISTS(SELECT 1 FROM track_versions WHERE track_id=?1) WHERE id=?1", track)
            return
        title, album, year, ms, cover, meta = best[0]
        m = json.loads(meta)
        self.add("UPDATE tracks SET title=?,sort_title=?,reading=?,album_id=?,duration_ms=?,year=?,mbid=?,cover_id=?,match_key=iif(instr(match_key,'#'),match_key,?),hidden=0 WHERE id=?",
                 title, m["sortTitle"], m["reading"], album, ms, year, m["mbid"], cover, m["key"], track)
        for table in ("track_artists", "track_genres"):
            self.add(f"DELETE FROM {table} WHERE track_id=?", track)
        for i, (name, key) in enumerate(m["artists"]):
            self.add("INSERT INTO track_artists VALUES(?,?,?)", track, i, self.named("artists", key, name=name, sort_name=name))
        for genre in m["genres"]:
            self.add("INSERT OR IGNORE INTO genres(name) VALUES(?)", genre)
            self.add("INSERT INTO track_genres VALUES(?,(SELECT id FROM genres WHERE name=?))", track, genre)
        self.add("DELETE FROM tracks_fts WHERE rowid=?", track)
        self.add("INSERT INTO tracks_fts(rowid,title,artists,album,genres,reading) VALUES(?,?,?,?,?,?)", track, title, " ".join(n for n, _ in m["artists"]),
                 self.one("SELECT title FROM albums WHERE id=?", album) or "", " ".join(m["genres"]), m["reading"])

    def tidy(self, track):
        """After a version left: show the next one, or go, unless the user has touched the song."""
        if self.one("SELECT 1 FROM track_versions WHERE track_id=?", track):
            return self.renew(track)
        self.add("UPDATE tracks SET hidden=0 WHERE id=?", track)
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

    def find(self, word): return [r for (r,) in self.rows("SELECT t.id FROM tracks_fts f JOIN tracks t ON t.id=f.rowid WHERE tracks_fts MATCH ? AND NOT t.hidden", word)]


def songs():
    lib = Library()
    a, b = lib.source("A"), lib.source("B")
    # A source goes off: the other one speaks for itself, down to artists, genres and search.
    t = lib.upsert(a, "a1", "Yoru (Deluxe)", "yoru|x", 200000, "Deluxe", 1, 11, (("Yoasobi", "yoasobi"), ("Guest", "guest")), ("J-Pop",), reading="yoru deluxe")
    yield "the same song from two sources is one", lib.upsert(b, "b1", "Yoru", "yoru|x", 201000, "Original", 1, 1, (("YOASOBI", "y2"),), ("Anime",), codec="mp3", reading="yoru") == t
    lib.switch(a, 0)
    yield "one source off: the other one speaks for itself", lib.shown(t) == ("Yoru", "yoru", 0, "YOASOBI", "Anime") and lib.find("anime") == [t] and not lib.find("deluxe")
    lib.switch(b, 0)
    yield "both off: hidden, also from the search", lib.shown(t)[2] == 1 and not lib.find("anime")
    lib.switch(a, 1), lib.switch(b, 1)
    yield "both back: as before", lib.shown(t) == ("Yoru (Deluxe)", "yoru deluxe", 0, "Yoasobi,Guest", "J-Pop") and lib.find("deluxe") == [t]
    h = lib.source("Server", "subsonic")
    s = lib.upsert(h, "h1", "Online", "online|x", 100000, "Quagga Album", 1, 1)
    lib.upsert(lib.source("Small", "jellyfin"), "h2", "Saved", "online|x", 100000, "Quagga Album", 1, 1, codec="mp3")
    yield "found by its album", lib.find("quagga") == [s] and lib.shown(s)[0] == "Online"
    lib.add("INSERT INTO downloads(version_id,state,quality,created_at) SELECT id,'done','original',0 FROM track_versions WHERE item='h2'"), lib.renew(s)
    yield "a downloaded MP3 speaks before a FLAC on a server", lib.shown(s)[0] == "Saved"
    lib.add("INSERT INTO track_state(track_id,liked) VALUES(?,1)", s)
    lib.add("UPDATE sources SET enabled=0 WHERE name IN ('Server','Small')"), lib.renew(s)
    lib.leave("track_id=?", s)
    yield "a liked song whose switched off sources are removed is still there", lib.shown(s)[2] == 0 and lib.find("quagga") == [s]

    # A song that comes twice on an album.
    def scan(): return [lib.upsert(a, "r1", "Interlude", "inter|a", 60000, "Album", 1, 1), lib.upsert(a, "r11", "Interlude", "inter|a", 60000, "Album", 1, 11), lib.upsert(b, "rb", "Interlude", "inter|a", 60500, "Album", None, 1, codec="mp3")]
    first, second, other = scan()
    yield "twice on an album: two songs, another source joins the right one", first != second and other == first
    yield "scanned again: nothing moves", scan() == [first, second, first]
    album = lib.one("SELECT id FROM albums WHERE title='Album'")
    yield "the album page has both, once each, with their numbers", lib.rows("SELECT track_id, min(track_no) FROM track_versions WHERE album_id=? GROUP BY track_id ORDER BY 2", album) == [(first, 1), (second, 11)]
    yield "FLAC and MP3 of one place are one song", lib.upsert(a, "r1.mp3", "Interlude", "inter|a", 60010, "Album", 1, 1, codec="mp3") == first
    for sources, places in ((2, (1, 11)), (3, (1, 11)), (2, (1, 11, 12))):
        same = kept = True
        for order in itertools.permutations([(s, n) for s in range(sources) for n in places]):
            two = Library()
            ids, first = [two.source(str(s)) for s in range(sources)], {}
            for s, n in order:
                track = two.upsert(ids[s], str(n), "Interlude", "inter|a", 60000 + 300 * s, "Album", 1, n)
                if track not in first:                                  # the item that started this song, and the user likes it at once
                    first[track] = (ids[s], str(n))
                    two.add("INSERT INTO track_state(track_id,liked) VALUES(?,1) ON CONFLICT DO NOTHING", track)
                kept &= all(two.one("SELECT track_id FROM track_versions WHERE source_id=? AND item=?", *i) == t for t, i in first.items())
            same &= sorted(two.rows("SELECT group_concat(DISTINCT track_no), count(*) FROM track_versions GROUP BY track_id")) == [(str(n), sources) for n in sorted(places, key=str)]
        yield f"{len(places)} times on an album in {sources} sources: the same songs in every order", same
        yield f"{len(places)} times on an album in {sources} sources: a like stays with the one that was liked", kept
    same = kept = True                                                  # B calls it differently, and only C connects the two names
    for order in itertools.permutations([(0, 1, "x|a", None), (0, 11, "x|a", None), (1, 1, "y|a", "id"), (2, 1, "x|a", "id")]):
        two = Library()
        ids = [two.source(str(s)) for s in range(3)]
        for s, n, key, mbid in order:
            track = two.upsert(ids[s], str(n), "X", key, 60000, "Album", 1, n, mbid=mbid)
            if s == 1: two.add("INSERT INTO track_state(track_id,liked) VALUES(?,1) ON CONFLICT DO UPDATE SET liked=1", track)
        same &= sorted(two.rows("SELECT group_concat(DISTINCT track_no), count(*) FROM track_versions GROUP BY track_id")) == [("1", 3), ("11", 1)]
        kept &= two.rows("SELECT v.track_no FROM track_state s JOIN track_versions v ON v.track_id=s.track_id AND v.source_id=? WHERE s.liked", ids[0]) == [(1,)]
    yield "connected only through a third source: one song in every order", same
    yield "connected only through a third source: the like comes along", kept
    yield "another numbering in another source: still one song", lib.upsert(a, "m1", "Many", "many|a", 90000, "Box", 2, 3) == lib.upsert(b, "m1", "Many", "many|a", 90000, "Box", None, 15)
    u1, u2 = (lib.upsert(a, i, "Untitled", "untitled|a", ms, "Loose") for i, ms in (("u1", 4000), ("u2", 9000)))
    yield "no numbers: they stay apart", u1 != u2 and lib.upsert(a, "u3", "Untitled", "untitled|a", 4100, "Loose") not in (u1, u2)
    r = [lib.upsert(s, i, "Reprise", "reprise|a", 50000, "Suite", 1, no) for s, i, no in ((a, "p0", None), (a, "p1", 1), (b, "p2", 2), (a, "p2", 2))]
    yield "three times on an album, once without a number: that one is not mixed up with the others", len({r[0], r[1], r[3]}) == 3
    apart = True
    for order in itertools.permutations([(0, "a0", None), (0, "a1", 1), (1, "b1", 1), (1, "b2", 2)]):
        two = Library()
        ids, first = [two.source(str(s)) for s in range(2)], {}
        for s, item, no in order:
            track = two.upsert(ids[s], item, "Skit", "skit|a", 60000, "Album", 1, no)
            if track not in first:
                first[track] = (ids[s], item)
                two.add("INSERT INTO track_state(track_id,liked) VALUES(?,1) ON CONFLICT DO NOTHING", track)
        apart &= {two.one("SELECT track_id FROM track_versions WHERE source_id=? AND item=?", *i) for i in first.values()} == {t for (t,) in two.rows("SELECT track_id FROM track_state")}
    yield "one of them without a number: in every order a like stays with the one that was liked", apart
    o1 = lib.upsert(a, "o1", "Coda", "coda|a", 50000, "Suite")
    lib.missing(a, ["o1"], 30)
    o2 = lib.upsert(a, "o2", "Coda", "coda|a", 50000, "Suite")
    yield "one of two without numbers was away while the other came: two songs, as in one scan", lib.upsert(a, "o1", "Coda", "coda|a", 50000, "Suite") != lib.one("SELECT track_id FROM track_versions WHERE item='o2'")
    for numbers in ((1, 11), (None, None)):
        two = Library()
        src = two.source("A")
        def add(item, no, at):
            return two.upsert(src, item, "Intro", "intro|a", 60000, "Album", 1, no, at=at)
        old = add("first", numbers[0], 1)
        two.add("INSERT INTO track_state(track_id,liked) VALUES(?,1)", old)
        two.missing(src, ["first"], 2)
        add("later", numbers[1], 3)
        back = add("first", numbers[0], 4)
        liked = two.rows("SELECT item FROM track_versions v JOIN track_state s ON s.track_id=v.track_id WHERE s.liked")
        yield f"returning after a neighbour appeared at {numbers}: the oldest keeps the like", back == old and liked == [("first",)]
    for ids in (False, True):
        two = Library()
        src = two.source("A")
        def renamed(album, no, at):
            return two.upsert(src, f"{album}/{no}", "Theme", "theme|a", 60000, album, 1, no, mbid=str(no) if ids else None, at=at)
        first, last = (renamed("Old", n, 0) for n in (1, 11))
        two.add("INSERT INTO track_state(track_id,liked) VALUES(?,1)", last)
        renamed("New", 11, 1), renamed("New", 1, 1)
        two.missing(src, ["Old/1", "Old/11"], 1)
        seen = two.rows("SELECT track_no,track_id FROM track_versions WHERE missing_since IS NULL ORDER BY track_no")
        yield f"renamed album and files in reverse order, recording ids {ids}: no swapped likes", seen == [(1, first), (11, last)]
    lookup = lib.rows("EXPLAIN QUERY PLAN SELECT id FROM tracks WHERE match_key=? OR mbid=? OR id=?", "theme|a", "recording", None)
    yield "looking up a song by key or recording id does not scan the library", not any("SCAN tracks" in row[-1] for row in lookup)
    stay = True
    for editions in (("Suite", "Suite Deluxe"), ("Suite Deluxe", "Suite")):
        two = Library()
        ids = [two.source(str(s)) for s in range(2)]
        t = [two.upsert(ids[0], i, "Ode", "ode|a", 50000, "Suite", 1, no) for i, no in (("d1", 5), ("d2", 6))] + [two.upsert(ids[1], e, "Ode (x)", "ode x|a", 50000, e, 1, 5, mbid="ode") for e in editions]
        for track, text in ((t[0], "mine"), (t[2], "also mine")): two.add("INSERT INTO lyrics(track_id,origin,format,body,fetched_at) VALUES(?,'user','plain',?,0)", track, text)
        two.upsert(ids[0], "d1", "Ode", "ode|a", 50000, "Suite", 1, 5, mbid="ode")
        stay &= [t for (t,) in two.rows("SELECT track_id FROM track_versions ORDER BY id")] == t
    yield "two texts the user wrote for one place: all files stay where they are", stay
    two = Library()
    ids = [two.source(str(s)) for s in range(4)]
    for s, item, key, m, album, no in ((1, "h", "x|a", "m", "Album", 1), (1, "h2", "x|a", "m", "Album", 2), (0, "r", "x|a", None, "Best", 2), (2, "a", "y|a", None, "Album", 1), (0, "s", "y|a", None, "Best", 1), (3, "c", "y|a", "m", "Album", 1)):
        two.upsert(ids[s], item, "X", key, 50000, album, 1, no, mbid=m)
    t = dict(two.rows("SELECT item, track_id FROM track_versions"))
    yield "a song that goes to its place leaves behind who would meet a neighbour there, also on another album", t["h"] == t["a"] == t["c"] == t["r"] and len(set(t.values())) == 3
    yield "without an album two copies are one song", lib.upsert(a, "x/l", "Single", "single|a", 90000) == lib.upsert(a, "y/l", "Single", "single|a", 90000)
    w = lib.upsert(a, "w", "Waltz", "waltz|a", 80000, "Tape")
    lib.add("INSERT INTO track_state(track_id,liked) VALUES(?,1)", w)
    new = lib.upsert(a, "new/w", "Waltz", "waltz|a", 80000, "Tape", at=50)
    lib.add("INSERT INTO track_state(track_id,rating) VALUES(?,4)", new), lib.add("INSERT INTO bookmarks(track_id,start_ms,label,created_at) VALUES(?,1,'here',0)", new)      # the user is quicker than the scan
    lib.missing(a, ["w"], 50), lib.missing(a, ["w"], 70)
    yield "a renamed file without a number keeps its song", lib.one("SELECT track_id FROM track_versions WHERE item='new/w'") == w and lib.one("SELECT count(*) FROM tracks WHERE match_key='waltz|a'") == 1
    yield "and what the user did with it meanwhile", lib.rows("SELECT liked, rating FROM track_state WHERE track_id=?", w) == [(1, 4)] and lib.one("SELECT track_id FROM bookmarks") == w
    yield "missing since the first time, not the last", lib.one("SELECT missing_since FROM track_versions WHERE item='w'") == 50
    v = lib.upsert(a, "v", "Vals", "vals|a", 80000, "Tape")
    for i in ("v1", "v2"): lib.upsert(a, i, "Vals", "vals|a", 80000, "Tape", at=60)
    lib.missing(a, ["v"], 60)
    yield "two new files for one that is gone: nobody guesses", lib.one("SELECT count(*) FROM track_versions WHERE track_id=?", v) == 1

    # Split by hand, gone, expired, back again.
    main = lib.upsert(a, "s1", "Same", "same|a", 100000, "X", 1, 1, mbid="m")
    lib.upsert(b, "s2", "Same", "same|a", 100000, "Y", 1, 1, mbid="m")
    lib.add("INSERT INTO track_pins VALUES(?,'s2','p1')", b)
    own = lib.upsert(b, "s2", "Same", "same|a", 100000, "Y", 1, 1, mbid="m")
    yield "split by hand: a song of its own", own != main
    c = lib.source("C")
    yield "a third source joins the main one", lib.upsert(c, "c1", "Same", "same|a", 100000, "Y", 1, 1, mbid="m") == main
    lib.leave("item='s2'")
    yield "gone, expired and back: still the split one", lib.upsert(b, "s2", "Same", "same|a", 100000, "Y", 1, 1, mbid="m") == own
    lib.join(main, own)
    lib.leave("item='s1'")
    yield "joined by hand: stays so after a scan, an absence and new tags", {lib.upsert(b, "s2", "Same", "same|a", 100000, "Y", 1, 1, mbid="m"), lib.upsert(a, "s1", "Now Different", "different|a", 170000, "X", 1, 1)} == {main}
    q = [lib.upsert(a, i, i, i + "|a", 100000) for i in ("q1", "q2", "q3", "q4")]
    lib.join(q[0], q[1]), lib.join(q[2], q[3]), lib.leave("item='q4'"), lib.join(q[0], q[2])
    yield "two joined ones joined again: also what is away just now", {lib.upsert(a, i, i, i + "|a", 100000) for i in ("q1", "q2", "q3", "q4")} == {q[0]}
    x, y = (lib.upsert(a, i, i, i + "|a", 100000, "X", 1, n) for i, n in (("x", 7), ("y", 8)))
    for track, text in ((x, "mine"), (y, "also mine")): lib.add("INSERT INTO lyrics(track_id,origin,format,body,fetched_at) VALUES(?,'user','plain',?,0)", track, text)
    yield "two texts the user wrote: nothing is joined, nothing is lost", not lib.join(x, y) and not lib.join(x, x) and lib.one("SELECT count(*) FROM lyrics") == 2

    # New tags.
    k = lib.upsert(a, "k1", "Old", "old|a", 90000, "K", 1, 1)
    lib.add("INSERT INTO track_state(track_id,liked) VALUES(?,1)", k)
    yield "new tags in a file keep its likes", lib.upsert(a, "k1", "New", "new|a", 90000, "K", 1, 1) == k and lib.shown(k)[0] == "New"
    lib.add("INSERT INTO downloads(version_id,state,quality,created_at) SELECT id,'done','original',0 FROM track_versions WHERE item='k1'")
    lib.upsert(a, "k2", "New", "new|a", 90000, "K", 1, 1, at=80), lib.missing(a, ["k1"], 80)
    yield "also when the file was renamed shortly before", lib.upsert(a, "k2", "Newer", "newer|a", 90000, "K", 1, 1) == k and lib.shown(k)[0] == "Newer"
    last = True
    for left, first in itertools.product((0, 1), (0, 1)):               # both files of a song were away. The one that stayed longer had become another song by then
        two = Library()
        ids = [two.source("A"), two.source("B")]
        t = [two.upsert(i, "1", "Old", "old|a", 60000) for i in ids][0]
        two.missing(ids[left], ["1"], 10), two.upsert(ids[1 - left], "1", "New", "new|a", 60000), two.missing(ids[1 - left], ["1"], 20)
        back = {f: two.upsert(ids[f], "1", *(("Old", "old|a") if f == left else ("New", "new|a")), 60000) for f in (first, 1 - first)}
        last &= back[1 - left] == t != back[left]
    yield "both were away: whoever comes back first, the song stays with the file it belonged to last", last
    yield "the old name turns up again with the old tags: a song of its own, with what was downloaded", lib.upsert(a, "k1", "New", "new|a", 90000, "K", 1, 1) != k and lib.one("SELECT count(*) FROM downloads JOIN track_versions v ON v.id=version_id WHERE v.item='k1'")
    lib.upsert(b, "k3", "Newer", "newer|a", 90000, "K", 1, 1)
    n = [lib.upsert(s, i, "Best", "best|a", 90000, "K", 1, 1) for s, i in ((a, "k2"), (b, "k3"))]
    yield "a file and its copy on a server get new tags one after the other: still one song, still liked", n[1] == k and lib.rows("SELECT track_id FROM track_versions WHERE item IN ('k2','k3')") == [(k,)] * 2
    lib.add("INSERT INTO track_state(track_id,liked) VALUES(?,1)", lib.upsert(a, "h1", "Hana", "hana|a", 90000, "K", 1, 5, mbid="hana")), lib.upsert(b, "h2", "Hana", "hana|a", 90000, "K", 1, 5, codec="mp3")
    n = [lib.upsert(s, i, "Hanabi", "hanabi|a", 90000, "K", 1, 5, mbid=m, codec=c) for s, i, m, c in ((a, "h1", "hana", "flac"), (b, "h2", None, "mp3"))]
    yield "the same when only the first of them has a MusicBrainz id", n[0] == n[1] and lib.one("SELECT liked FROM track_state WHERE track_id=?", n[0]) == 1
    n = [lib.upsert(s, i, "Yuki", key, 90000, "L", 1, 1, mbid=m) for s, i, key, m in ((a, "l1", "yuki|a", None), (b, "l2", "yuki|a b", "yuki"), (a, "l1", "yuki|a", "yuki"))]
    yield "a MusicBrainz id that is added later brings two songs together", n[0] != n[1] and lib.rows("SELECT DISTINCT track_id FROM track_versions WHERE item IN ('l1','l2')") == [(n[2],)]
    n = [lib.upsert(s, i, "Sora", key, 90000, mbid=m, codec=c) for s, i, key, m, c in ((a, "o1", "sora|a", "sora", "mp3"), (b, "o2", "sora|a b", "sora", "mp3"), (a, "o3", "sora|a", None, "flac"))]
    lib.missing(b, ["o2"], 90)
    yield "known by its id only, away and back: nothing changes, though the best file has no id", {*n, lib.upsert(b, "o2", "Sora", "sora|a b", 90000, mbid="sora", codec="mp3")} == {n[0]}
    e = lib.upsert(a, "07 Encore", "Encore", "encore|a", 60000, "Live", 1, 7)
    lib.add("INSERT INTO track_state(track_id,liked) VALUES(?,1)", e)
    lib.upsert(a, "09 Encore", "Encore", "encore|a", 60000, "Live", 1, 9, at=95), lib.missing(a, ["07 Encore"], 95)
    yield "a tagger corrects the number and renames the file with it: still the same song", lib.one("SELECT track_id FROM track_versions WHERE item='09 Encore'") == e
    yield "a second format at the new number still joins", lib.upsert(a, "09 Encore.mp3", "Encore", "encore|a", 60000, "Live", 1, 9, codec="mp3", at=96) == e
    lives = [life(seed) for seed in range(300)]
    yield "300 random lives: nothing the user did is left behind on a song without files", "left behind" not in lives
    yield "300 random lives: no song swallows its neighbour on an album", "swallowed" not in lives
    wrong = {w for seed in range(600, 1200) for w in real(seed)}          # among these is a case for every part of the rules
    for what in ("two songs became one", "a song fell apart", "a like is gone", "a like went to another song"):
        yield f"600 times real songs get new titles, albums and ids, one file after the other: never '{what}'", what not in wrong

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


def life(seed, steps=14):
    """One song in up to four sources: scans, new tags, renamed files, and a user who likes it and writes lyrics. Says what went wrong, if anything."""
    rng, lib = random.Random(seed), Library()
    sources = [lib.source(str(s)) for s in range(rng.randrange(1, 5))]
    playable = "SELECT track_id FROM track_versions WHERE missing_since IS NULL"
    for step in range(steps):
        before, (source, item) = {t for (t,) in lib.rows(playable)}, (rng.choice(sources), str(rng.randrange(4)))
        what = rng.randrange(8)
        if what < 5 or not before:
            lib.upsert(source, item, "X", rng.choice(["x|a", "x|a", "y|a"]), 60000, "Album", 1, rng.choice([None, 1, 1, 2]), mbid=rng.choice([None, None, "m"]), at=step)
            if before & {t for (t,) in lib.rows(f"SELECT id FROM tracks WHERE id NOT IN ({playable})")}:
                return "left behind"                                    # its files are there, but belong to another song now
        elif what == 5:
            lib.missing(source, [item], step - rng.randrange(3))        # with what the last steps started, that can be a new name
        else:
            track = rng.choice(sorted(before))
            if what == 6: lib.add("INSERT INTO track_state(track_id,liked) VALUES(?,1) ON CONFLICT DO UPDATE SET liked=1", track)
            else: lib.add("INSERT INTO lyrics(track_id,origin,format,body,fetched_at) VALUES(?1,'user','plain',?2,0) ON CONFLICT DO UPDATE SET body=?2", track, f"text {step}")
        if lib.one("""SELECT 1 FROM track_versions a JOIN track_versions b ON b.track_id=a.track_id AND b.source_id=a.source_id AND b.album_id=a.album_id AND b.track_no<>a.track_no
                WHERE a.missing_since IS NULL AND b.missing_since IS NULL"""):
            return "swallowed"


def real(seed):
    """Real songs in the files of up to three sources, some with the same title on one album. Titles, albums, ids and file names change one file at a time.
    At the end every real song must be one song here, and exactly the liked ones liked. Says what went wrong."""
    rng, lib = random.Random(seed), Library()
    sources, same = [lib.source(str(s)) for s in range(rng.choice([1, 2, 2, 3]))], rng.random() < .5
    songs, ids = range(rng.choice([2, 2, 3])), rng.choice([0, .5, 1])
    files = {}                                                          # (source, item): [song, key, id, album, number, length, codec]
    for s, i, copy in itertools.product(sources, songs, "abc"):         # b: a second format. c: on another album
        if copy == "a" and s == sources[0] or rng.random() < (.75 if copy == "a" else .2) and not (same and copy == "c"):
            place = ("Best", 20 + i) if copy == "c" else ("Album", (1, 2, 11)[i])
            files[s, f"{i}{copy}"] = [i, "same|a" if same else f"{i}|a", f"id{i}" if rng.random() < ids else None, *place, 60000 + rng.choice([0, 300, 900]), rng.choice(["flac", "mp3"])]
    def scan(names, at=0):
        for f in names: lib.upsert(*f, "X", files[f][1], files[f][5], files[f][3], 1, files[f][4], mbid=files[f][2], codec=files[f][6], at=at)
    def holds(): return {(files[s, i][0], t) for s, i, t in lib.rows("SELECT source_id, item, track_id FROM track_versions WHERE missing_since IS NULL")}
    scan(rng.sample(list(files), len(files)))
    if len({i for i, _ in holds()}) < len(holds()) or len({t for _, t in holds()}) < len(holds()): return ()       # not clear from the start
    liked = {i for i in songs if rng.random() < .5}
    for i, t in holds():
        if i in liked: lib.add("INSERT INTO track_state(track_id,liked) VALUES(?,1)", t)
    for turn in range(1, 3):
        what, which = rng.choice(["title", "album", "ids", "title album", "names"]), set(songs) if same or rng.random() < .3 else {rng.choice(songs)}
        order = rng.sample(list(files), len(files))
        turns = [None] if rng.random() < .4 else rng.sample(sources, len(sources))          # everywhere at once, or one source after the other
        # Or the others never hear of it. Two names for an album that has a title twice, and then a new title: nobody could tell which is which.
        for s in turns[:1] if (what == "ids" or what == "album" and (turn == 2 or not same)) and rng.random() < .5 else turns:
            changed = [f for f in order if s in (None, f[0])]
            if what == "names":                                         # a whole scan finds files under new names and misses the old ones
                for f in changed: files[f[0], f[1] + "'"] = files.pop(f)
                scan([(f[0], f[1] + "'") for f in changed], turn)
                for source in {f[0] for f in changed}: lib.missing(source, [f[1] for f in changed if f[0] == source], turn)
                continue
            for f in changed:
                file = files[f]
                if "title" in what and file[0] in which: file[1] = f"new{turn}|a" if same else f"new{turn} {file[0]}|a"
                if "album" in what: file[3] += "!"
                if what == "ids": file[2] = f"id{file[0]}"
                scan([f])
    scan(files), scan(files)
    found, likes = holds(), {t for (t,) in lib.rows("SELECT track_id FROM track_state WHERE liked")}
    return [what for what, wrong in {"two songs became one": len({t for _, t in found}) < len(found), "a song fell apart": len({i for i, _ in found}) < len(found),
                                     "a like is gone": any(i in liked and t not in likes for i, t in found), "a like went to another song": any(i not in liked and t in likes for i, t in found)}.items() if wrong]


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
        if self.out.get(item, (None,))[0] == entry:                     # an answer to anything older says nothing
            del self.out[item]
            self.base[item], self.base_at[item] = value, self.tick()
            if value != self.local:                                     # the file belongs to another song since: they have not agreed on anything
                del self.base[item]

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
    s = Likes(["A1"])
    s.user(True)
    old = s.send("A1")
    s.user(False)
    s.confirmed(*s.send("A1")), s.confirmed(*old), s.elsewhere("A1", True), s.settle()
    yield "likes: a very late answer does not undo a like from elsewhere", s.local and s.server["A1"]
    s = Likes(["A1", "B1"])
    s.server["B1"] = s.local = True
    s.settle()
    yield "likes: the first contact unites", s.local and all(s.server.values())
    lib = Library()                                                     # the file on the server gets new tags before the local one, and a song of its own
    a, h = lib.source("A"), lib.source("H", "subsonic")
    lib.upsert(a, "1", "Old", "old|a", 60000), lib.upsert(h, "A1", "Old", "old|a", 60000)
    lib.add("INSERT INTO version_state(version_id,field,seen,base,base_at) SELECT id,'liked',1,1,7 FROM track_versions WHERE item='A1'")
    lib.upsert(h, "A1", "New", "new|a", 60000)
    (base, base_at), moved = lib.rows("SELECT base, base_at FROM version_state")[0], True
    for waiting in (False, True):                                       # confirmed long ago, or the answer comes only now
        s = Likes(["A1"])
        s.user(True)
        answer = s.send("A1")
        if not waiting: s.confirmed(*answer)
        s.local = False                                                 # a new song, nobody has liked it here
        s.base = {} if base is None else {"A1": base}
        if waiting: s.confirmed(*answer)
        s.settle()
        moved &= s.local and s.server["A1"]
    yield "likes: a file that gets a song of its own keeps its like on the server", moved
    s = Likes(["A1", "B1"])
    s.user(True), s.settle(), s.elsewhere("A1", True)
    old = s.look("A")
    s.user(False), s.confirmed(*s.send("A1"))                           # then the old scan is worked in, and moves the file
    if base is None: del s.base["A1"]
    if base_at is None: del s.base_at["A1"]
    s.scanned(*old)
    yield "likes: a scan that looked before the server confirmed brings nothing back, also when it moves the file", not s.local and s.out["B1"][1] is False


if __name__ == "__main__":
    bad = 0
    for part in (songs(), likes()):
        for name, ok in part:
            print("ok  " if ok else "FAIL", name)
            bad += not ok
    sys.exit(bool(bad))
