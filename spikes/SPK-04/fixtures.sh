#!/usr/bin/env bash
# Build the deterministic audio fixtures for SPK-04 with ffmpeg.
# Usage: fixtures.sh <output-directory>
set -euo pipefail

out="${1:?usage: fixtures.sh <output-directory>}"
mkdir -p "$out"

ff() { command ffmpeg -hide_banner -loglevel error -nostdin -y "$@"; }
probe() { command ffprobe -v error -select_streams a:0 "$@"; }

python_bin="$(command -v python3 || command -v python || true)"
if [ -z "$python_bin" ]; then
    echo "fixtures.sh needs python3 (or python) to add the iTunSMPB atom" >&2
    exit 1
fi
if ! command -v ffmpeg >/dev/null 2>&1 || ! command -v ffprobe >/dev/null 2>&1; then
    echo "fixtures.sh needs ffmpeg and ffprobe on PATH" >&2
    exit 1
fi

sr=48000

# 1. One continuous 440 Hz sine, split at an exact sample boundary.
ff -f lavfi -i "aevalsrc=0.8*sin(2*PI*440*t):s=$sr:d=2" -c:a pcm_s24le "$out/sine_full.wav"
ff -i "$out/sine_full.wav" -af "atrim=start_sample=0:end_sample=48000,asetpts=N/SR/TB" -c:a pcm_s24le "$out/half1.wav"
ff -i "$out/sine_full.wav" -af "atrim=start_sample=48000:end_sample=96000,asetpts=N/SR/TB" -c:a pcm_s24le "$out/half2.wav"

for n in 1 2; do
    ff -i "$out/half$n.wav" -c:a flac -compression_level 5 "$out/half$n.flac"
    ff -i "$out/half$n.wav" -c:a libmp3lame -b:a 192k -write_xing 1 -id3v2_version 3 "$out/half$n.mp3"
    ff -i "$out/half$n.wav" -c:a libopus -b:a 160k -vbr on "$out/half$n.opus"
done

# 2. AAC in MP4: ffmpeg writes an edit list, not an iTunSMPB atom. Add the tag
#    ourselves, as an iTunes free-form ("----") atom, to a copy of the file.
ff -i "$out/sine_full.wav" -c:a aac -b:a 192k "$out/aac_untagged.m4a"
cp "$out/aac_untagged.m4a" "$out/aac_tagged.m4a"

nb_frames="$(probe -show_entries stream=nb_frames -of default=nw=1:nk=1 "$out/aac_untagged.m4a")"
priming="$(probe -show_entries stream=initial_padding -of default=nw=1:nk=1 "$out/aac_untagged.m4a")"
original="$(probe -show_entries stream=duration_ts -of default=nw=1:nk=1 "$out/aac_untagged.m4a")"
if [ -z "$nb_frames" ] || [ -z "$priming" ] || [ -z "$original" ]; then
    echo "fixtures.sh: ffprobe did not report AAC frame/delay/length fields" >&2
    exit 1
fi
padding=$((nb_frames * 1024 - priming - original))
if [ "$padding" -lt 0 ]; then
    echo "fixtures.sh: computed negative AAC padding ($padding)" >&2
    exit 1
fi
itunsmpb="$(printf ' %08X %08X %08X %016X %08X %08X %08X %08X %08X %08X %08X %08X' \
    0 "$priming" "$padding" "$original" 0 0 0 0 0 0 0 0)"

"$python_bin" - "$out/aac_tagged.m4a" "$itunsmpb" <<'PY'
import struct
import sys

path, text = sys.argv[1], sys.argv[2]


def boxes(data, start, end):
    off = start
    while off + 8 <= end:
        size, typ = struct.unpack(">I4s", data[off : off + 8])
        hdr = 8
        if size == 1:
            size = struct.unpack(">Q", data[off + 8 : off + 16])[0]
            hdr = 16
        elif size == 0:
            size = end - off
        if size < hdr or off + size > end:
            raise SystemExit(f"corrupt MP4 box at {off}: {typ!r} size {size}")
        yield off, size, hdr, typ
        off += size


def atom(typ, payload):
    return struct.pack(">I4s", 8 + len(payload), typ) + payload


def itunsmpb_atom(text):
    value = text.encode("utf-8")
    data = struct.pack(">I4sII", 16 + len(value), b"data", 1, 0) + value
    mean = atom(b"mean", b"\x00\x00\x00\x00com.apple.iTunes")
    name = atom(b"name", b"\x00\x00\x00\x00iTunSMPB")
    return atom(b"----", mean + name + data)


def find(data, start, end, typ):
    return next(((o, s, h) for o, s, h, t in boxes(data, start, end) if t == typ), None)


raw = bytearray(open(path, "rb").read())
moov = find(raw, 0, len(raw), b"moov")
if not moov:
    raise SystemExit("no moov box")
moff, msize, mhdr = moov
udta = find(raw, moff + mhdr, moff + msize, b"udta")
if not udta:
    raise SystemExit("no moov/udta box")
uoff, usize, uhdr = udta
meta = find(raw, uoff + uhdr, uoff + usize, b"meta")
if not meta:
    raise SystemExit("no moov/udta/meta box")
meoff, mesize, mehdr = meta
ilst = find(raw, meoff + mehdr + 4, meoff + mesize, b"ilst")
entry = itunsmpb_atom(text)
if ilst:
    ioff, isize, _ = ilst
    raw[ioff + isize : ioff + isize] = entry
    raw[ioff : ioff + 4] = struct.pack(">I", isize + len(entry))
    delta = len(entry)
else:
    new_ilst = atom(b"ilst", entry)
    raw[meoff + mesize : meoff + mesize] = new_ilst
    delta = len(new_ilst)
raw[meoff : meoff + 4] = struct.pack(">I", mesize + delta)
raw[uoff : uoff + 4] = struct.pack(">I", usize + delta)
raw[moff : moff + 4] = struct.pack(">I", msize + delta)
open(path, "wb").write(raw)
PY

# 3. 60 s stereo Opus at 160 kbps, multi-tone with slow amplitude movement.
left="0.2*sin(2*PI*220*t)+0.15*sin(2*PI*440*t)+0.1*sin(2*PI*1320*t)+0.08*sin(2*PI*3520*t)"
right="0.2*sin(2*PI*330*t)*(0.6+0.4*sin(2*PI*1.5*t))+0.15*sin(2*PI*660*t)+0.1*sin(2*PI*990*t)+0.08*sin(2*PI*2200*t)"
ff -f lavfi -i "aevalsrc='$left|$right':s=$sr:d=60" -c:a libopus -b:a 160k -vbr on "$out/opus_60s.opus"

# 4. Stretching fixtures: a steady 440 Hz tone and a click every 0.5 s.
ff -f lavfi -i "aevalsrc=0.5*sin(2*PI*440*t):s=$sr:d=5" -c:a pcm_f32le "$out/tone440.wav"
ff -f lavfi -i "aevalsrc='0.9*sin(2*PI*1000*t)*exp(-200*mod(t+0.25\,0.5))*lt(mod(t+0.25\,0.5)\,0.04)':s=$sr:d=6" -c:a pcm_f32le "$out/clicks.wav"

# 5. Broken input: empty files, wrong headers, truncated files, format changes.
for ext in flac mp3 opus m4a; do
    : > "$out/broken_empty.$ext"
    printf 'this is not an audio file\n' > "$out/broken_bad_header.$ext"
done
for src in half1.flac half1.mp3 half1.opus aac_tagged.m4a; do
    base="${src%.*}"
    ext="${src##*.}"
    size="$(wc -c < "$out/$src" | tr -d ' ')"
    head -c $((size / 2)) "$out/$src" > "$out/broken_truncated_$base.$ext"
done
cat "$out/half1.mp3" "$out/half1.flac" > "$out/broken_mixed.mp3"
cat "$out/half1.opus" "$out/half1.mp3" > "$out/broken_mixed.opus"
cat "$out/half1.flac" "$out/half2.mp3" > "$out/broken_mixed.flac"
size="$(wc -c < "$out/aac_tagged.m4a" | tr -d ' ')"
head -c $((size / 2)) "$out/aac_tagged.m4a" > "$out/broken_mixed.m4a"
cat "$out/half1.wav" >> "$out/broken_mixed.m4a"

echo "fixtures written to $out"
