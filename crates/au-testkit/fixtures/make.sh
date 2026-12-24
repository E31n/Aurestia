#!/usr/bin/env bash
# Makes the sound files in audio/. They are committed, so nobody needs this script or its tools to run the tests.
# Needs ffmpeg with libmp3lame, libopus and libvorbis, ffprobe, and Python 3.   bash crates/au-testkit/fixtures/make.sh
#
# One sine of 440 Hz lasts three seconds and is cut in the middle, after whole turns. Whoever decodes both halves one after
# the other must get the sine back: 72 000 frames each, without what an encoder adds at the start and at the end.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p audio
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

python="$(command -v python3 || command -v python)"
make() { ffmpeg -hide_banner -loglevel error -nostdin -y "$@"; }
plain=(-map_metadata -1 -fflags +bitexact -flags:a +bitexact)

make -f lavfi -i "aevalsrc='0.5*sin(2*PI*440*t)':s=48000:d=3" -c:a pcm_s16le "$work/sine.wav"
for half in 1 2; do
  from=$(((half - 1) * 72000))
  wav="$work/sine-$half.wav" to="audio/sine-$half"
  make -i "$work/sine.wav" -af "atrim=start_sample=$from:end_sample=$((from + 72000)),asetpts=N/SR/TB" -c:a pcm_s16le "$wav"
  make -i "$wav" "${plain[@]}" -c:a flac -compression_level 12 "$to.flac"
  make -i "$wav" "${plain[@]}" -c:a libmp3lame -b:a 64k -write_xing 1 -id3v2_version 3 "$to.mp3"
  make -i "$wav" "${plain[@]}" -c:a libopus -b:a 48k "$to.opus"
  make -i "$wav" "${plain[@]}" -c:a libvorbis -q:a 2 "$to.ogg"
  make -i "$wav" "${plain[@]}" -c:a aac -b:a 64k "$to.m4a"
done
make -f lavfi -i "aevalsrc='0.5*sin(2*PI*440*t)':s=96000:d=0.5" "${plain[@]}" -c:a flac -sample_fmt s32 -bits_per_raw_sample 24 -compression_level 12 audio/hires.flac

# ffmpeg says in an edit list how much of an AAC file is padding. iTunes and most shops say it in a tag called iTunSMPB,
# which ffmpeg does not write. So it is added here, and read back.
for half in 1 2; do
  file="audio/sine-$half.m4a"
  about="$(ffprobe -v error -select_streams a:0 -show_entries stream=initial_padding,duration_ts,nb_frames -of csv=p=0 "$file")"
  IFS=, read -r priming length packets <<< "$about"
  "$python" - "$file" "$priming" "$((packets * 1024 - priming - length))" "$length" <<'PY'
import struct
import sys

path, (priming, padding, length) = sys.argv[1], map(int, sys.argv[2:])
text = " 00000000 %08X %08X %016X" % (priming, padding, length) + " 00000000" * 8


def boxes(data, at, end):
    while at + 8 <= end:
        size, kind = struct.unpack(">I4s", data[at:at + 8])
        assert 8 <= size <= end - at, f"odd box {kind} at {at}"
        yield kind, at, size
        at += size


def find(data, *way):
    """Where the box at the end of this way lies, and all the boxes around it."""
    at, end, found = 0, len(data), []
    for kind in way:
        at, size = next((at, size) for k, at, size in boxes(data, at, end) if k == kind)
        found.append((at, size))
        at, end = at + (12 if kind == b"meta" else 8), at + size
    return found


def box(kind, body):
    return struct.pack(">I4s", 8 + len(body), kind) + body


data = bytearray(open(path, "rb").read())
order = [kind for kind, _, _ in boxes(data, 0, len(data))]
assert order.index(b"mdat") < order.index(b"moov"), "the sound would move, and with it every offset"
around = find(data, b"moov", b"udta", b"meta", b"ilst")
tag = box(b"----", box(b"mean", b"\0\0\0\0com.apple.iTunes") + box(b"name", b"\0\0\0\0iTunSMPB") + box(b"data", struct.pack(">II", 1, 0) + text.encode()))
end = sum(around[-1])
data[end:end] = tag
for at, size in around:
    data[at:at + 4] = struct.pack(">I", size + len(tag))
open(path, "wb").write(data)
PY
  test "$(ffprobe -v error -show_entries format_tags=iTunSMPB -of csv=p=0 "$file" | wc -w)" = 12
done

for file in audio/sine-*; do
  frames=$(($(make -i "$file" -f s16le -ac 1 - | wc -c) / 2))
  test "$frames" = 72000 || { echo "$file has $frames frames instead of 72000" >&2; exit 1; }
done
du -cb audio/* | tail -1
