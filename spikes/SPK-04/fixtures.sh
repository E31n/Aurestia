#!/usr/bin/env bash
# Build the deterministic audio fixtures for SPK-04 with ffmpeg and Python.
# Usage: fixtures.sh <output-directory>
set -euo pipefail

out="${1:?usage: fixtures.sh <output-directory>}"
mkdir -p "$out"

ff() { command ffmpeg -hide_banner -loglevel error -nostdin -y "$@"; }
probe() { command ffprobe -v error -select_streams a:0 "$@"; }

python_bin="$(command -v python3 || command -v python || true)"
if [ -z "$python_bin" ]; then
    echo "fixtures.sh needs python3 (or python) to add the iTunSMPB atom and generate music/speech" >&2
    exit 1
fi
if ! command -v ffmpeg >/dev/null 2>&1 || ! command -v ffprobe >/dev/null 2>&1; then
    echo "fixtures.sh needs ffmpeg and ffprobe on PATH" >&2
    exit 1
fi

sr=48000

# 1. One continuous 2 s mono waveform with two distinct halves (440 Hz then 660 Hz).
#    Both halves start and end at zero at the split, so the joins are valid audio.
ff -f lavfi -i "aevalsrc='0.8*sin(2*PI*440*t)*lt(t\,1)+0.45*sin(2*PI*660*t)*gte(t\,1)':s=$sr:d=2" -c:a pcm_s24le "$out/sine_full.wav"
ff -i "$out/sine_full.wav" -af "atrim=start_sample=0:end_sample=48000,asetpts=N/SR/TB" -c:a pcm_s24le "$out/half1.wav"
ff -i "$out/sine_full.wav" -af "atrim=start_sample=48000:end_sample=96000,asetpts=N/SR/TB" -c:a pcm_s24le "$out/half2.wav"

for n in 1 2; do
    ff -i "$out/half$n.wav" -c:a flac -compression_level 5 "$out/half$n.flac"
    ff -i "$out/half$n.wav" -c:a libmp3lame -b:a 192k -write_xing 1 -id3v2_version 3 "$out/half$n.mp3"
    ff -i "$out/half$n.wav" -c:a libopus -b:a 160k -vbr on "$out/half$n.opus"
done
ff -i "$out/sine_full.wav" -c:a flac -compression_level 5 "$out/full.flac"
ff -i "$out/sine_full.wav" -c:a libmp3lame -b:a 192k -write_xing 1 -id3v2_version 3 "$out/full.mp3"
ff -i "$out/sine_full.wav" -c:a libopus -b:a 160k -vbr on "$out/full.opus"
# A chained Ogg Opus file: two complete logical streams back to back.
cat "$out/half1.opus" "$out/half2.opus" > "$out/chained.opus"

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

# 3. 60 s stereo Opus: an intentionally VBR fixture whose payload averages ~250 kbps
#    (CELT only) despite the -b:a 160k target; used to compare decoders.
left="0.2*sin(2*PI*220*t)+0.15*sin(2*PI*440*t)+0.1*sin(2*PI*1320*t)+0.08*sin(2*PI*3520*t)"
right="0.2*sin(2*PI*330*t)*(0.6+0.4*sin(2*PI*1.5*t))+0.15*sin(2*PI*660*t)+0.1*sin(2*PI*990*t)+0.08*sin(2*PI*2200*t)"
ff -f lavfi -i "aevalsrc='$left|$right':s=$sr:d=60" -c:a libopus -b:a 160k -vbr on "$out/opus_60s.opus"

# 4. Stretching fixtures: steady 440 Hz tone, click every 0.5 s, and a made-up stereo piece.
ff -f lavfi -i "aevalsrc=0.5*sin(2*PI*440*t):s=$sr:d=5" -c:a pcm_f32le "$out/tone440.wav"
ff -f lavfi -i "aevalsrc='0.9*sin(2*PI*1000*t)*exp(-200*mod(t+0.25\,0.5))*lt(mod(t+0.25\,0.5)\,0.04)':s=$sr:d=6" -c:a pcm_f32le "$out/clicks.wav"
ff -f lavfi -i "aevalsrc='0.5*sin(2*PI*440*t)|0.5*cos(2*PI*440*t)':s=$sr:d=2" -c:a pcm_f32le "$out/stereo_phase.wav"

# 5. Speech-like formant synthesis for Opus SILK and hybrid coverage.
"$python_bin" - "$out/speech.wav" <<'PY'
import math
import struct
import sys
import wave

sr = 48000
dur = 6.0
n = int(sr * dur)
state = 7


def noise():
    global state
    state = (1103515245 * state + 12345) & 0x7FFFFFFF
    return state / 0x3FFFFFFF - 1.0


formants = [(700, 0.94, 1.0), (1220, 0.92, 0.6), (2600, 0.90, 0.35), (3400, 0.88, 0.2)]
coeff = []
for f, r, g in formants:
    a = 2 * r * math.cos(math.tau * f / sr)
    b = r * r
    coeff.append((a, b, g, 0.0, 0.0))

phase = 0.0
fr = 3200.0
frr = 0.95
fa = 2 * frr * math.cos(math.tau * fr / sr)
fb = frr * frr
fy1 = fy2 = 0.0
out = []
for i in range(n):
    t = i / sr
    f0 = 140.0 + 25.0 * math.sin(math.tau * 0.55 * t) + 12.0 * math.sin(math.tau * 2.1 * t) + 8.0 * math.sin(math.tau * 3.7 * t)
    phase += math.tau * f0 / sr
    if phase >= math.tau:
        phase -= math.tau
    x = 2.0 * (phase / math.tau) - 1.0 + 0.25 * math.sin(2.0 * phase)
    y = 0.0
    nf = []
    for a, b, g, y1, y2 in coeff:
        v = x + a * y1 - b * y2
        nf.append((a, b, g, v, y1))
        y += g * v
    coeff = nf
    ny = noise() + fa * fy1 - fb * fy2
    fy2, fy1 = fy1, ny
    cyc = (t * 2.5) % 1.0
    env = math.sin(math.pi * cyc / 0.72) ** 0.5 if cyc < 0.72 else 0.0
    fric = 0.18 * ny if 0.62 < cyc < 0.78 else 0.0
    out.append((0.12 * y + fric) * env)
peak = max(abs(v) for v in out) or 1.0
scale = 0.6 / peak
with wave.open(sys.argv[1], "wb") as w:
    w.setnchannels(1)
    w.setsampwidth(2)
    w.setframerate(sr)
    w.writeframes(b"".join(struct.pack("<h", max(-32768, min(32767, int(v * scale * 32767)))) for v in out))
PY

# SILK only: 16 kHz input (WB) + VOIP; hybrid: 48 kHz VOIP at 16 kbps chooses hybrid.
ff -i "$out/speech.wav" -ar 16000 -c:a libopus -application voip -b:a 16k -vbr off "$out/speech_silk.opus"
ff -i "$out/speech.wav" -ar 48000 -c:a libopus -application voip -b:a 16k -vbr off "$out/speech_hybrid.opus"

# 6. Made-up stereo music: sustained voice-like tone (first 1.5 s alone), sustained tone
#    throughout, bass/pad, and 12 beat transients from 2.0 s every 0.5 s.
"$python_bin" - "$out/music.wav" <<'PY'
import math
import struct
import sys
import wave

sr = 48000
dur = 8.0
n = int(sr * dur)
left = [0.0] * n
right = [0.0] * n

# Sustained voice-like tone: 220 Hz fundamental with mild harmonics (monotonic phase keeps
# zero-crossing pitch measurement unambiguous) and 5 Hz, +-7 cent vibrato.
phase = 0.0
for i in range(n):
    t = i / sr
    f0 = 220.0 * (1.0 + 0.004 * math.sin(math.tau * 5.0 * t))
    phase += math.tau * f0 / sr
    v = math.sin(phase) + 0.22 * math.sin(2 * phase) + 0.10 * math.sin(3 * phase) + 0.04 * math.sin(4 * phase)
    env = 0.32 * (0.85 + 0.15 * math.sin(math.tau * 0.25 * t))
    s = v * env
    left[i] += s
    right[i] += s

# Music from 1.5 s: bass alternating 110 / 146.83 Hz; stereo pads on different notes.
for i in range(n):
    t = i / sr
    if t < 1.5:
        continue
    fade = min(1.0, (t - 1.5) / 0.15)
    beat = int((t - 2.0) * 2.0) if t >= 2.0 else -1
    bf = 110.0 if (max(beat, 0) % 2 == 0) else 146.83
    bass = 0.16 * math.sin(math.tau * bf * t) * fade
    pad_l = 0.10 * math.sin(math.tau * 329.63 * t) * fade
    pad_r = 0.10 * math.sin(math.tau * 493.88 * t + 0.7) * fade
    left[i] += bass + pad_l
    right[i] += bass + pad_r

state = 123456789


def noise():
    global state
    state = (1103515245 * state + 12345) & 0x7FFFFFFF
    return state / 0x3FFFFFFF - 1.0


beats = [2.0 + 0.5 * k for k in range(12)]
for bt in beats:
    start = int(round(bt * sr))
    for j in range(int(0.18 * sr)):
        i = start + j
        if i >= n:
            break
        dt = j / sr
        f = 55.0 + 70.0 * math.exp(-30.0 * dt)
        s = 0.65 * math.sin(math.tau * f * dt) * math.exp(-16.0 * dt)
        left[i] += s
        right[i] += s
    for j in range(int(0.03 * sr)):
        i = start + j
        if i >= n:
            break
        dt = j / sr
        tick = 0.55 * math.sin(math.tau * 3000.0 * dt) * math.exp(-110.0 * dt)
        nz = 0.12 * noise() * math.exp(-140.0 * dt)
        left[i] += 0.3 * (tick + nz)
        right[i] += tick + nz

peak = max(max(abs(v) for v in left), max(abs(v) for v in right)) or 1.0
scale = 0.8 / peak
pcm = bytearray()
for l, r in zip(left, right):
    li = max(-32768, min(32767, int(l * scale * 32767)))
    ri = max(-32768, min(32767, int(r * scale * 32767)))
    pcm += struct.pack("<hh", li, ri)
with wave.open(sys.argv[1], "wb") as w:
    w.setnchannels(2)
    w.setsampwidth(2)
    w.setframerate(sr)
    w.writeframes(pcm)
PY

# 7. Broken input: empty files, wrong headers, truncated files, format changes.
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
