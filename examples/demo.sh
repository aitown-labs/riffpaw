#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
mkdir -p output
bin=./target/release/riffpaw
if [ -x ./bin/riffpaw ]; then bin=./bin/riffpaw; fi
test -x "$bin" || { echo "Build riffpaw in release mode first." >&2; exit 1; }
if [ ! -e output/tone.wav ]; then
    ffmpeg -nostdin -v error -n -f lavfi -i 'aevalsrc=if(between(t\,1\,3)\,0\,0.25*sin(880*PI*t)):d=4:s=48000' output/tone.wav
fi
if [ ! -e output/demo.mp4 ]; then
    ffmpeg -nostdin -v error -n -f lavfi -i 'testsrc2=size=320x180:rate=25:duration=4' \
        -i output/tone.wav -c:v libx264 -c:a aac output/demo.mp4
fi
"$bin" inspect output/demo.mp4
for job in pauses audio; do
    out=output/short.mp4
    if [ "$job" = audio ]; then out=output/edited.wav; fi
    if [ -e "$out" ]; then
        echo "Existing file, inspecting only: $out" >&2
        "$bin" inspect "$out"
    else
        "$bin" plan "examples/$job.json"
        "$bin" render "examples/$job.json"
    fi
done
