#!/bin/sh
# montage.sh <撮影> <列>: 構図の確認用の静止画を 1 枚に並べる
cd "$(dirname "$0")/out"; ls $1/still-*.jpg | sort -t- -k2 -n | sed "s/.*/file '&'/" > $1.txt
ffmpeg -y -v error -f concat -safe 0 -i $1.txt -vf "scale=640:480,tile=$2x$(( ($(wc -l < $1.txt) + $2 - 1) / $2 ))" -frames:v 1 still-$1.jpg; rm $1.txt
