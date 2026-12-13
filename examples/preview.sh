#!/bin/sh
# Generate four different synthetic shots. No personal media is read.
set -eu
cd "$(dirname "$0")/.."
mkdir -p output
bin=./target/release/riffpaw
if [ -x ./bin/riffpaw ]; then bin=./bin/riffpaw; fi
test -x "$bin" || { echo 'Build riffpaw in release mode first.' >&2; exit 1; }
if test -e output/shots.mp4 || test -e output/shots.jpg; then
    echo 'Demo outputs already exist. Leave them intact or choose new paths.' >&2
    exit 1
fi
ffmpeg -nostdin -v error -n \
    -f lavfi -i 'smptebars=size=480x270:rate=25:duration=1' \
    -f lavfi -i 'mandelbrot=size=480x270:rate=25,trim=duration=1' \
    -f lavfi -i 'testsrc2=size=480x270:rate=25:duration=1' \
    -f lavfi -i 'gradients=size=480x270:rate=25:duration=1:c0=0x13153f:c1=0x4bd1a7:seed=7' \
    -filter_complex '[0:v][1:v][2:v][3:v]concat=n=4:v=1:a=0,format=yuv420p[v]' \
    -map '[v]' -r 25 -c:v libx264 output/shots.mp4
"$bin" preview output/shots.mp4 output/shots.jpg --scenes --frames 4
