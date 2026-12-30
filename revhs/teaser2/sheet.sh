#!/bin/sh
# sheet.sh <出力> <列> <行> <秒…>: 仕上がりから、その時刻の絵を並べる
cd "$(dirname "$0")/out"; o=$1; c=$2; r=$3; shift 3; i=0; rm -rf sh_$o; mkdir sh_$o
for t in "$@"; do i=$((i+1)); ffmpeg -y -v error -ss $t -i revhs-teaser2-master.mkv -frames:v 1 -vf scale=640:480 sh_$o/$(printf %02d $i).png & [ $((i%8)) = 0 ] && wait; done; wait
ffmpeg -y -v error -i sh_$o/%02d.png -vf tile=${c}x${r} -frames:v 1 $o.jpg; rm -rf sh_$o
