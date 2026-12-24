#!/bin/sh
# 全部の撮影を、3 つずつ並べて書き出す
cd "$(dirname "$0")"
one() { for t in "$@"; do node studio.mjs video $t > out/v-$t.log 2>&1; done; }
one main & one cable damage end & one wallbox youtube channels & wait
