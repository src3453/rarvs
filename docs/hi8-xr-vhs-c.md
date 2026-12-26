# Hi8 XR / VHS-C / S-VHS-C

どれも低域変換方式なので、専用のモデルは持たず `rarvs-ntsc` の `tape` を使う。値は `src/lib/params.ts` の `formatSpecs` と
`crates/rarvs-ffi/src/knobs.rs`。

## Hi8 XR

ソニーが 1998 年に出した Hi8 の拡張 [1]。水平解像度は 400 本から 440 本になる [2]。

普通の Hi8 は、FM 音声 (1.5 / 1.7 MHz) との干渉を避けるため、記録する輝度の FM からその帯域をフィルタで常に削る。
XR はその帯域の輝度の成分を調べ、十分小さいときはフィルタを外す [2]。

| 項目 | Hi8 | Hi8 XR | 根拠 |
| --- | --- | --- | --- |
| 輝度の帯域 (`luma_bw_mhz`) | 4.8 MHz | 5.3 MHz | 400 → 440 本の比 |
| 記録前の帯域 (`encoder.luma_bw_mhz`) | 4.2 / 5.0 MHz | 6.0 MHz | 仮定。カメラの信号を直接記録するので放送の帯域で切らない |
| 搬送波・低域変換・雑音・磁性体 | — | Hi8 と同じ | 搬送波を変えるという資料は見つからなかった |

## VHS-C / S-VHS-C

テープに残るトラックは VHS / S-VHS と同じなので、搬送波・帯域・雑音は同じ値を使う。違うのはカメラのヘッドドラム。

| 項目 | VHS | VHS-C のカメラ | 出典 |
| --- | --- | --- | --- |
| ドラムの直径 | 62 mm | 41.3 mm | [3] |
| 巻き付け角 | 180° | 270° | [3] |
| ヘッド | 2 本 | 4 本を順に切り替える | [4] |

モデル (`rarvs-ntsc` の `tape::Drum`) では次のところに効く。

- 片方のヘッドだけに出る走査の始まりのずれ (`head_entry_samples`) が、2 フィールドではなく 4 フィールドに 1 回になる
- ヘッドの取付誤差 (`head_switch_alternate`) が 4 フィールドで一巡する。4 本の誤差の並びは仮定
- 巻き付け角が大きいぶん、摩擦の差による時間軸の弓なり (`friction_diff`) が約 1.6 倍になる

## 省いたもの

- XR のフィルタの動的な切り替え。判定のしきい値と周期の資料がなく、常に外した状態で計算する。実機では、FM 音声の帯域に強い成分が出る画では普通の Hi8 の帯域に戻る
- Video8 XR (240 → 280 本 [2])。輝度の帯域を 3.5 MHz にすれば近くなる
- VHS-C をアダプタに入れて据え置きデッキで再生したときの違い。記録・再生とも同じ小径ドラムとして計算する

## 出典

1. Wikipedia, Hi8 <https://en.wikipedia.org/wiki/Hi8> (検索結果の抜粋で確認)
2. Sony training manual D8MM-01 <https://www.manualslib.com/manual/2599016/Sony-D8mm-01.html?page=5>
3. Wikipedia, VHS-C <https://en.wikipedia.org/wiki/VHS-C> (検索結果の抜粋で確認)
4. Video on magnetic tape: small head drums <https://television-and-video-engineering.blogspot.com/2015/08/video-on-magnetic-tapesmall-head-drums.html> (検索結果の抜粋で確認)
