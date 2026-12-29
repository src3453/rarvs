//! 付加音 (告示 別表第十七号・第二十二号) の解釈と演奏手順。
//!
//! ```text
//! 付加音データユニット = ([音番号 MNB n TEP] 付加音) …
//! 付加音               = SMC 0; Tu; パート … EMC
//! パート               = (SMP 音色; | SRP 音色; | SCP 10;) 音符・制御符号 … EPT
//! 音符                 = [音強修飾] [TIE n TEP] [LRT m;] 音高 音長
//! ```
//!
//! (`;` は 3/11。) [`parse`] がデータユニットのデータを [`Sound`] にし、[`Part::play`] がパートの音を先頭から
//! 1 つずつ、時刻 [ms] を付けて出す。1 パートは単音で、パートは優先順位の高い順に並ぶ。発音はしない。
//!
//! 告示は誤った符号列の扱いを決めていない。ここでは、読めない符号は飛ばし、残りを演奏する。音色の読めない
//! パートと、Tu の読めない付加音は捨てる。

/// 付加音制御符号 (別記第5)
const SMC: u8 = 0x80;
const SMP: u8 = 0x81;
const SRP: u8 = 0x82;
const SCP: u8 = 0x83;
const EMC: u8 = 0x84;
const EPT: u8 = 0x85;
const LBL: u8 = 0x88;
const JMP: u8 = 0x89;
const RPT: u8 = 0x8A;
const BRA: u8 = 0x8B;
const CTM: u8 = 0x8C;
const SLV: u8 = 0x90;
const LRT: u8 = 0x98;
const TIE: u8 = 0x9A;
const MNB: u8 = 0x9C;
const TEP: u8 = 0x9F;
/// パラメタの区切り・終端 3/11 (3(3)ア)
const SEP: u8 = 0x3B;

/// 音高符号 (別記第2)
const RST: u8 = 0x20;
const A0: u8 = 0x21;
const C8: u8 = 0x78;
const IP: u8 = 0x7F;

/// パートの初めの音の強さ: 第4レベル (別表第三十号 備考「付加音の符号化」、別表第二十二号 別記第8)
const DEFAULT_LEVEL_DB: i8 = -12;

/// 時間を進めずに実行する制御符号の上限。音符を含まない繰返しで止まらないためのもの (告示にはない)
const MAX_IDLE_STEPS: u32 = 1 << 16;

/// 追加機能 (告示で ＊ の付くもの) のうち、受信機によって効かないもの
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Features {
    /// タイ (TIE)。false なら読み飛ばし、つなぐはずの音を 1 つずつ鳴らす
    pub tie: bool,
    /// リズム部パートの音色の再指定 (CTM)。false ならそれを含むパートを鳴らさない
    pub rhythm_retimbre: bool,
}

impl Features {
    pub const FULL: Features = Features { tie: true, rhythm_retimbre: true };
    /// TU-TX100 の実機で観察した動き (docs/tu-tx100-jtes-test.md)。音番号と TIME による開始は追加機能だが、効く
    pub const TU_TX100: Features = Features { tie: false, rhythm_retimbre: false };
}

/// 音高 (別記第2)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pitch {
    /// 音休止 (RST)
    Rest,
    /// A0 (0x21) 〜 C8 (0x78)。A4 = 0x51 (81)
    Key(u8),
    /// 音の高さを特定しない音の発生 (IP)。リズム部の打音。制御部では音ステータス番号を 1 増やす
    Hit,
}

impl Pitch {
    fn from_code(b: u8) -> Option<Pitch> {
        match b {
            RST => Some(Pitch::Rest),
            A0..=C8 => Some(Pitch::Key(b)),
            IP => Some(Pitch::Hit),
            _ => None,
        }
    }

    /// 周波数 [Hz]。f = 440 × 2^((I − 81) / 12) (別記第2 注2)
    pub fn frequency(self) -> Option<f64> {
        match self {
            Pitch::Key(i) => Some(440.0 * ((i as f64 - 81.0) / 12.0).exp2()),
            _ => None,
        }
    }
}

/// パートの種類と音色。音色は選択パラメタ P1〜P4 の数字 (メロディ部は別記第6、リズム部は別記第7)。
/// 省略した P3・P4 は 0
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Voice {
    Melody([u8; 4]),
    Rhythm([u8; 4]),
    /// 制御部 (ステータス制御)。音は出さない
    Control,
}

/// 演奏する 1 音
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Note {
    /// 付加音の始まりからの時刻 [ms]
    pub start_ms: u64,
    /// 長さ [ms]
    pub duration_ms: u64,
    pub pitch: Pitch,
    pub voice: Voice,
    /// 相対レベル [dB]。強弱指定 (0〜−45、別記第8) と音強修飾 (−16〜+15、別記第4) の和なので 0 を超えうる
    pub level_db: i8,
}

/// 1 つの付加音
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sound {
    /// 音番号 (1〜63)。ある付加音は 8 単位符号の TIME 02/2 で始め、ない付加音は指示を待たずに始める
    /// (別表第二十号 別記第11 TIME (3))
    pub number: Option<u8>,
    /// 単位時間 Tu [ms] (1〜255。基本機能は 20〜255、別表第十七号 4)
    pub tu_ms: u8,
    /// 優先順位の高い順
    pub parts: Vec<Part>,
}

/// パート
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// 初めの音色
    pub voice: Voice,
    tu_ms: u8,
    ops: Vec<Op>,
}

/// パートの中身。音強修飾・音長拡大・タイは音符にまとめ、飛び先は `ops` の添字に直してある
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    /// `units` は Tu の数
    Note { pitch: Pitch, units: u64, accent_db: i8 },
    Level(i8),
    Voice([u8; 4]),
    Jump(usize),
    /// `count` − 1 回飛び、`count` 回目に通過する
    Repeat { count: u32, target: usize },
    /// `count` − 1 回通過し、`count` 回目に飛ぶ
    Branch { count: u32, target: usize },
}

impl Sound {
    /// `until_ms` より前に始まる音 (音休止を除く) を、[`Sound::parts`] と同じ順のパートごとに並べる。
    /// 終わらない繰返しがあっても、ここで区切れる
    pub fn notes_until(&self, until_ms: u64) -> Vec<Vec<Note>> {
        let notes = |p: &Part| {
            p.play().take_while(|n| n.start_ms < until_ms).filter(|n| n.pitch != Pitch::Rest).collect()
        };
        self.parts.iter().map(notes).collect()
    }
}

impl Part {
    /// 先頭から演奏する。ジャンプで無限に続くことがあるので、呼び出し側が時刻を見て止める
    pub fn play(&self) -> Player<'_> {
        Player {
            part: self,
            pc: 0,
            passes: vec![0; self.ops.len()],
            time_ms: 0,
            voice: self.voice,
            level_db: DEFAULT_LEVEL_DB,
        }
    }
}

/// パートの演奏。音休止も 1 音として出すので、`next` は必ず有限の手間で返る
#[derive(Clone, Debug)]
pub struct Player<'a> {
    part: &'a Part,
    pc: usize,
    /// リピート・ブランチごとの、これまでに実行した回数
    passes: Vec<u32>,
    time_ms: u64,
    voice: Voice,
    level_db: i8,
}

impl Iterator for Player<'_> {
    type Item = Note;

    fn next(&mut self) -> Option<Note> {
        for _ in 0..MAX_IDLE_STEPS {
            let at = self.pc;
            let op = *self.part.ops.get(at)?;
            self.pc += 1;
            match op {
                Op::Note { pitch, units, accent_db } => {
                    let duration_ms = units.saturating_mul(self.part.tu_ms as u64);
                    let start_ms = self.time_ms;
                    self.time_ms = start_ms.saturating_add(duration_ms);
                    let level_db = self.level_db + accent_db;
                    return Some(Note { start_ms, duration_ms, pitch, voice: self.voice, level_db });
                }
                Op::Level(db) => self.level_db = db,
                Op::Voice(p) => match &mut self.voice {
                    Voice::Melody(v) | Voice::Rhythm(v) => *v = p,
                    Voice::Control => {}
                },
                Op::Jump(target) => self.pc = target,
                // 通過・分岐の後は初期状態に戻る (3(3)エ(ウ)(エ))
                Op::Repeat { count, target } => {
                    if !self.last_pass(at, count) {
                        self.pc = target;
                    }
                }
                Op::Branch { count, target } => {
                    if self.last_pass(at, count) {
                        self.pc = target;
                    }
                }
            }
        }
        // 音符のない繰返しから抜けられない。以後も終わったままにする
        self.pc = self.part.ops.len();
        None
    }
}

impl Player<'_> {
    /// リピート・ブランチを 1 回数え、`count` 回目なら数え直しにして true
    fn last_pass(&mut self, at: usize, count: u32) -> bool {
        self.passes[at] += 1;
        let last = self.passes[at] >= count;
        if last {
            self.passes[at] = 0;
        }
        last
    }
}

// ---------------------------------------------------------------- 解釈

/// 付加音データユニット 1 個のデータを読む
pub fn parse(data: &[u8]) -> Vec<Sound> {
    parse_with(data, Features::FULL)
}

/// 受信機の機能に合わせて読む
pub fn parse_with(data: &[u8], features: Features) -> Vec<Sound> {
    // C0 制御符号は NUL だけで (1)、何もしない
    let code: Vec<u8> = data.iter().copied().filter(|&b| b != 0).collect();
    let mut r = Reader { code: &code, pos: 0, features };
    let mut sounds = Vec::new();
    let mut number = None;
    while let Some(b) = r.next() {
        match b {
            // 音番号は付加音開始の直前に置く (3(3)ケ)
            MNB => number = r.number_tep().flatten().filter(|n| (1..=63).contains(n)).map(|n| n as u8),
            SMC => {
                let number = number.take();
                if let Some(tu_ms) = r.start_params() {
                    sounds.push(Sound { number, tu_ms, parts: r.parts(tu_ms) });
                }
            }
            _ => {}
        }
    }
    sounds
}

/// 飛び先を解決する前の制御
enum Raw {
    Op(Op),
    Label(u32),
    Jump(u32),
    Repeat(u32, u32),
    Branch(u32, u32),
}

struct Reader<'a> {
    code: &'a [u8],
    pos: usize,
    features: Features,
}

impl Reader<'_> {
    fn peek(&self) -> Option<u8> {
        self.code.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        Some(b)
    }

    /// 次が `b` なら読む
    fn eat(&mut self, b: u8) -> bool {
        let hit = self.peek() == Some(b);
        self.pos += hit as usize;
        hit
    }

    /// 3/0〜3/9 の並び
    fn digits(&mut self) -> Vec<u8> {
        let rest = &self.code[self.pos..];
        let n = rest.iter().take_while(|b| (0x30..=0x39).contains(*b)).count();
        self.pos += n;
        rest[..n].iter().map(|b| b - 0x30).collect()
    }

    /// 選択パラメタ (3(3)ア(イ))
    fn select(&mut self) -> Option<Vec<u8>> {
        let d = self.digits();
        (self.eat(SEP) && !d.is_empty()).then_some(d)
    }

    /// 数値パラメタ (3(3)ア(ア))
    fn number(&mut self) -> Option<u32> {
        self.select().map(|d| value(&d))
    }

    /// パラメタ終端 (TEP) で終わる数値パラメタ (3(3)コ)。数字がなければ `Some(None)`
    fn number_tep(&mut self) -> Option<Option<u32>> {
        let d = self.digits();
        // 告示では終端は TEP だけだが、その前に 3/11 があっても読む
        self.eat(SEP);
        self.eat(TEP).then(|| (!d.is_empty()).then(|| value(&d)))
    }

    /// 付加音開始の 2 組のパラメタ (3(3)イ(ア))。Tu [ms] を返す
    fn start_params(&mut self) -> Option<u8> {
        (self.select()? == [0]).then_some(())?;
        self.number().and_then(|tu| u8::try_from(tu).ok()).filter(|&tu| tu > 0)
    }

    /// 音色の選択パラメタ。第3・第4けたは省略できる (3(3)ウ(ア)(イ)、カ)
    fn timbre(&mut self) -> Option<[u8; 4]> {
        let d = self.select().filter(|d| (2..=4).contains(&d.len()))?;
        let mut p = [0; 4];
        p[..d.len()].copy_from_slice(&d);
        Some(p)
    }

    /// 付加音終了までのパート。EMC がなければ次の付加音の手前まで
    fn parts(&mut self, tu_ms: u8) -> Vec<Part> {
        let mut parts: Vec<Part> = Vec::new();
        while let Some(b) = self.peek() {
            if matches!(b, SMC | MNB) {
                break;
            }
            self.pos += 1;
            let voice = match b {
                EMC => break,
                SMP => self.timbre().map(Voice::Melody),
                SRP => self.timbre().map(Voice::Rhythm),
                // ステータス制御は 3/1 3/0。ほかは未定義 (3(3)ウ(ウ))
                SCP => self.select().filter(|d| d == &[1, 0]).map(|_| Voice::Control),
                // 制御部パートの後のパラメタ終端 (3(3)ウ(エ)) など
                _ => continue,
            };
            let ops = self.ops();
            // 制御部パートは 0 又は 1 個 (2)
            let second = voice == Some(Voice::Control) && parts.iter().any(|p| p.voice == Voice::Control);
            let silent = matches!(voice, Some(Voice::Rhythm(_)))
                && !self.features.rhythm_retimbre
                && ops.iter().any(|o| matches!(o, Op::Voice(_)));
            if let (Some(voice), false) = (voice, second || silent) {
                parts.push(Part { voice, tu_ms, ops });
            }
        }
        parts
    }

    /// パート終了までの中身。EPT がなければ次のパート・付加音の手前まで
    fn ops(&mut self) -> Vec<Op> {
        let mut raw = Vec::new();
        while let Some(b) = self.peek() {
            if matches!(b, SMC | SMP | SRP | SCP | EMC | MNB) {
                break;
            }
            if let Some(note) = self.note() {
                raw.push(Raw::Op(note));
                continue;
            }
            self.pos += 1;
            let op = match b {
                EPT => break,
                LBL => self.number().filter(|n| *n <= 255).map(Raw::Label),
                JMP => self.number().map(Raw::Jump),
                RPT => self.count_and_label().map(|(m, l)| Raw::Repeat(m, l)),
                BRA => self.count_and_label().map(|(m, l)| Raw::Branch(m, l)),
                CTM => self.timbre().map(|p| Raw::Op(Op::Voice(p))),
                SLV => self.select().and_then(|d| level_db(&d)).map(|db| Raw::Op(Op::Level(db))),
                // 直続する音のない修飾は、パラメタごと飛ばす
                LRT => self.number().and(None),
                TIE => self.number_tep().and(None),
                // 音高音長符号は 2 バイトで 1 組 (3(1))。読めないものも組で捨て、次の音とずれないようにする
                0x20..=0x7F => {
                    self.pos += matches!(self.peek(), Some(0x20..=0x7F)) as usize;
                    None
                }
                _ => None,
            };
            raw.extend(op);
        }
        resolve(&raw)
    }

    /// リピート・ブランチの (M, ラベル番号)。M は最大 256 (3(3)エ(ウ)(エ))
    fn count_and_label(&mut self) -> Option<(u32, u32)> {
        let m = self.number()?;
        let label = self.number()?;
        (1..=256).contains(&m).then_some((m, label))
    }

    /// 1 音: [音強修飾] [タイ] [音長拡大] 音高 音長。修飾は直続する音だけに効く (3(2)、3(3)キ・ク) ので、
    /// ここでまとめて読む。1 音として読めなければ何も読まずに None
    fn note(&mut self) -> Option<Op> {
        let start = self.pos;
        let accent_db = match self.peek() {
            // 別記第4: 13/0 = −16 dB … 14/0 = 0 dB … 14/15 = 15 dB
            Some(b @ 0xD0..=0xEF) => {
                self.pos += 1;
                (b as i16 - 0xE0) as i8
            }
            _ => 0,
        };
        let note = match self.eat(TIE) {
            true if self.features.tie => self.tied(),
            true => self.number_tep().and_then(|_| self.extended()),
            false => self.extended(),
        };
        if note.is_none() {
            self.pos = start;
        }
        note.map(|(pitch, units)| Op::Note { pitch, units, accent_db })
    }

    /// タイの後: 音高は最初の音、音長は和。組の数を省略すると 2 (3(3)ク)
    fn tied(&mut self) -> Option<(Pitch, u64)> {
        let n = self.number_tep()?.unwrap_or(2);
        if n < 2 {
            return None;
        }
        let (pitch, mut units) = self.extended()?;
        for _ in 1..n {
            let Some((_, u)) = self.extended() else { break };
            units = units.saturating_add(u);
        }
        Some((pitch, units))
    }

    /// 音高音長符号。前に音長拡大 (倍率) が付くことがある (3(3)キ)
    fn extended(&mut self) -> Option<(Pitch, u64)> {
        let start = self.pos;
        let note = self.scale().and_then(|m| {
            let pitch = Pitch::from_code(self.next()?)?;
            Some((pitch, m * units(self.next()?)?))
        });
        if note.is_none() {
            self.pos = start;
        }
        note
    }

    /// 音長拡大の倍率。なければ 1
    fn scale(&mut self) -> Option<u64> {
        if self.eat(LRT) {
            self.number().filter(|m| *m > 0).map(u64::from)
        } else {
            Some(1)
        }
    }
}

/// 10 進数の値 (大きすぎれば u32 の最大)
fn value(digits: &[u8]) -> u32 {
    digits.iter().fold(0u32, |v, &d| v.saturating_mul(10).saturating_add(d as u32))
}

/// 音長符号 (別記第3): 4/1〜7/15 = 1〜63 Tu、4/0 = 64 Tu
fn units(b: u8) -> Option<u64> {
    match b {
        0x40 => Some(64),
        0x41..=0x7F => Some(b as u64 - 0x40),
        _ => None,
    }
}

/// 強弱指定 (別記第8): 8〜1 = 0〜−21 dB、0 8〜0 1 (R8〜R1) = −24〜−45 dB
fn level_db(digits: &[u8]) -> Option<i8> {
    match *digits {
        [n @ 1..=8] => Some(-3 * (8 - n as i8)),
        [0, n @ 1..=8] => Some(-24 - 3 * (8 - n as i8)),
        _ => None,
    }
}

/// ラベル番号を添字に直す。ラベルはパート内だけで有効 (3(3)エ(ア))。ラベルのない飛び先は無視し、
/// 同じ番号が 2 度あれば先のものを使う
fn resolve(raw: &[Raw]) -> Vec<Op> {
    let label = |l: u32| raw.iter().any(|r| matches!(r, Raw::Label(k) if *k == l));
    let kept: Vec<&Raw> = raw
        .iter()
        .filter(|r| match r {
            Raw::Jump(l) | Raw::Repeat(_, l) | Raw::Branch(_, l) => label(*l),
            _ => true,
        })
        .collect();
    let mut targets = [0usize; 256];
    let mut seen = [false; 256];
    let mut n = 0;
    for r in &kept {
        match r {
            Raw::Label(l) => {
                let l = *l as usize;
                if !seen[l] {
                    (seen[l], targets[l]) = (true, n);
                }
            }
            _ => n += 1,
        }
    }
    let target = |l: &u32| targets[*l as usize];
    kept.iter()
        .filter_map(|r| match r {
            Raw::Op(op) => Some(*op),
            Raw::Label(_) => None,
            Raw::Jump(l) => Some(Op::Jump(target(l))),
            Raw::Repeat(count, l) => Some(Op::Repeat { count: *count, target: target(l) }),
            Raw::Branch(count, l) => Some(Op::Branch { count: *count, target: target(l) }),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 符号列を並べる
    fn cat(parts: &[&[u8]]) -> Vec<u8> {
        parts.concat()
    }

    /// Tu [ms] と中身から、バイオリンのメロディ部 1 つの付加音を作る
    fn melody(tu: &str, body: &[u8]) -> Vec<u8> {
        cat(&[&[SMC], b"0;", tu.as_bytes(), b";", &[SMP], b"1000;", body, &[EPT, EMC]])
    }

    fn one(data: &[u8]) -> Sound {
        let mut s = parse(data);
        assert_eq!(s.len(), 1);
        s.remove(0)
    }

    /// 最初のパートの (音高符号, 開始, 長さ)。音休止は 0
    fn played(data: &[u8], until_ms: u64) -> Vec<(u8, u64, u64)> {
        let key = |p| match p {
            Pitch::Rest => 0,
            Pitch::Key(k) => k,
            Pitch::Hit => IP,
        };
        let s = one(data);
        let p = s.parts[0].play().take_while(|n| n.start_ms < until_ms);
        p.map(|n| (key(n.pitch), n.start_ms, n.duration_ms)).collect()
    }

    /// 演奏した音高符号だけ
    fn keys(body: &[u8], until_ms: u64) -> Vec<u8> {
        played(&melody("100", body), until_ms).iter().map(|n| n.0).collect()
    }

    /// 1 Tu の音
    const A: [u8; 2] = [0x51, 0x41];
    const B: [u8; 2] = [0x53, 0x41];
    const C: [u8; 2] = [0x54, 0x41];

    /// 別記第2: 音高符号と周波数
    #[test]
    fn pitch_codes() {
        let f = |b| Pitch::from_code(b).unwrap().frequency().unwrap();
        assert_eq!(f(0x51), 440.0);
        assert!((f(0x21) - 27.5).abs() < 1e-9); // A0
        assert!((f(0x48) - 261.6256).abs() < 1e-3); // C4
        assert!((f(0x78) - 4186.009).abs() < 1e-3); // C8
        assert_eq!(Pitch::from_code(0x20), Some(Pitch::Rest));
        assert_eq!(Pitch::from_code(0x7F), Some(Pitch::Hit));
        // 7/9〜7/14 は空欄
        assert!((0x79..=0x7E).all(|b| Pitch::from_code(b).is_none()));
    }

    /// 別記第3: 音長符号
    #[test]
    fn length_codes() {
        assert_eq!([0x40, 0x41, 0x50, 0x60, 0x7F].map(units), [64, 1, 16, 32, 63].map(Some));
        assert_eq!([0x20, 0x3F, 0x80].map(units), [None; 3]);
    }

    /// 3(1)・3(3)イ(ア): 音長は Tu [ms] の整数倍。Tu が小さいほど短い
    #[test]
    fn scale_c4_to_c5() {
        let scale = [0x48, 0x4A, 0x4C, 0x4D, 0x4F, 0x51, 0x53, 0x54];
        let body: Vec<u8> = scale.iter().flat_map(|&p| [p, 0x48]).collect();
        for (tu, each, total) in [("100", 800, 6400), ("30", 240, 1920), ("030", 240, 1920)] {
            let n = played(&melody(tu, &body), u64::MAX);
            let want: Vec<_> = scale.iter().enumerate().map(|(i, &p)| (p, i as u64 * each, each)).collect();
            assert_eq!(n, want);
            assert_eq!(n[7].1 + n[7].2, total);
        }
    }

    /// 3(3)イ(ア): 第 1 組は 0、第 2 組は Tu。別表第十七号 4: 1〜255 ms
    #[test]
    fn start_parameters() {
        assert_eq!(one(&melody("255", &A)).tu_ms, 255);
        assert_eq!(one(&melody("1", &A)).tu_ms, 1);
        for bad in ["0", "256", "99999999999999999999", ""] {
            assert!(parse(&melody(bad, &A)).is_empty(), "{bad}");
        }
        assert!(parse(&cat(&[&[SMC], b"1;100;", &[SMP], b"10;", &A, &[EPT, EMC]])).is_empty());
    }

    /// 2・3(3)ウ・カ: 複数のパートと音色。第3・第4けたは省略できる
    #[test]
    fn parts_and_timbres() {
        let data = cat(&[
            &[SMC],
            b"0;50;",
            &[SMP],
            b"12;",
            &A,
            &[CTM],
            b"2002;",
            &B,
            &[EPT, SRP],
            b"3100;",
            &[RST, 0x42, IP, 0x41, EPT, SCP],
            b"10;",
            &[IP, 0x44, RST, 0x41, IP, 0x41, EPT, TEP, EMC],
        ]);
        let s = one(&data);
        let voices: Vec<_> = s.parts.iter().map(|p| p.voice).collect();
        assert_eq!(voices, [Voice::Melody([1, 2, 0, 0]), Voice::Rhythm([3, 1, 0, 0]), Voice::Control]);
        let n = s.notes_until(10_000);
        assert_eq!([n[0][0].voice, n[0][1].voice], [[1, 2, 0, 0], [2, 0, 0, 2]].map(Voice::Melody));
        // 音休止は出さず、時間だけ進む
        assert_eq!(n[1].len(), 1);
        assert_eq!((n[1][0].start_ms, n[1][0].pitch), (100, Pitch::Hit));
        // 3(4): 音ステータス番号は IP ごとに 1 増える (0 ms に 1、4 + 1 Tu 後に 2)
        assert_eq!(n[2].iter().map(|n| n.start_ms).collect::<Vec<_>>(), [0, 250]);
    }

    /// 別記第8: 強弱指定。別表第三十号: 初めは第4レベル。別記第4・3(2): 音強修飾は次の 1 音だけ
    #[test]
    fn levels() {
        let body = cat(&[
            &A,
            &[SLV],
            b"8;",
            &A,
            &[SLV],
            b"1;",
            &A,
            &[SLV],
            b"08;",
            &A,
            &[SLV],
            b"01;",
            &A,
            &[SLV],
            b"9;", // 未定義
            &[0xD0],
            &A,
            &A,
            &[0xEF],
            &A,
            // 強弱指定が間に入ると直続しないので効かない
            &[0xE5, SLV],
            b"8;",
            &A,
        ]);
        let s = one(&melody("20", &body));
        let db: Vec<_> = s.parts[0].play().map(|n| n.level_db).collect();
        assert_eq!(db, [-12, 0, -21, -24, -45, -61, -45, -30, 0]);
        // パートごとに初めに戻る (3(3)オ: 強弱指定はパート内で有効)
        let two = cat(&[&[SMC], b"0;20;", &[SMP], b"10;", &[SLV], b"8;", &A, &[EPT, SMP], b"10;", &A, &[EPT, EMC]]);
        assert_eq!(one(&two).notes_until(99)[1][0].level_db, -12);
    }

    /// 3(3)キ: 音長拡大は次の 1 組だけ
    #[test]
    fn length_extension() {
        let body = cat(&[&[LRT], b"3;", &[0x51, 0x42], &[0x53, 0x42], &[LRT], b"100;", &[0x54, 0x40]]);
        let n = played(&melody("100", &body), u64::MAX);
        assert_eq!(n, [(0x51, 0, 600), (0x53, 600, 200), (0x54, 800, 640_000)]);
    }

    /// 3(3)ク・コ: タイ。音高は最初の音、音長は和。組の数は 2 なら省略できる。拡大した音もつなげる
    #[test]
    fn tie() {
        let body = cat(&[
            &[TIE, TEP],
            &A,
            &B,
            &C,
            &[0xE3, TIE],
            b"3",
            &[TEP],
            &B,
            &[LRT],
            b"4;",
            &A,
            &C,
            &C,
        ]);
        let n = played(&melody("100", &body), u64::MAX);
        assert_eq!(n, [(0x51, 0, 200), (0x54, 200, 100), (0x53, 300, 600), (0x54, 900, 100)]);
        // 音強修飾はタイでつないだ 1 音に効く
        let db: Vec<_> = one(&melody("100", &body)).parts[0].play().map(|n| n.level_db).collect();
        assert_eq!(db, [-12, -12, -9, -12]);
    }

    /// 3(3)エ(ウ): リピートは M−1 回飛び、M 回目に通過して初期状態に戻る
    #[test]
    fn repeat() {
        let body = cat(&[&[LBL], b"7;", &A, &[RPT], b"3;7;", &B]);
        assert_eq!(keys(&body, u64::MAX), [0x51, 0x51, 0x51, 0x53]);
        // 入れ子: 内側は外側の回ごとに数え直す
        let body = cat(&[&[LBL], b"0;", &A, &[LBL], b"1;", &B, &[RPT], b"2;1;", &[RPT], b"2;0;", &C]);
        assert_eq!(keys(&body, u64::MAX), [0x51, 0x53, 0x53, 0x51, 0x53, 0x53, 0x54]);
        // M = 1 は飛ばない
        assert_eq!(keys(&cat(&[&[LBL], b"0;", &A, &[RPT], b"1;0;"]), u64::MAX), [0x51]);
    }

    /// 3(3)エ(エ): ブランチは M−1 回通過し、M 回目に分岐する。ジャンプと合わせて終わりを分ける
    #[test]
    fn branch() {
        let body = cat(&[&[LBL], b"1;", &A, &[BRA], b"3;2;", &B, &[JMP], b"1;", &[LBL], b"2;", &C]);
        assert_eq!(keys(&body, u64::MAX), [0x51, 0x53, 0x51, 0x53, 0x51, 0x54]);
    }

    /// 3(3)エ(イ): ジャンプで終わらない曲は、呼び出し側が時間で区切る
    #[test]
    fn endless_jump_is_cut_by_time() {
        let body = cat(&[&[LBL], b"255;", &A, &[RST, 0x41], &[JMP], b"255;"]);
        let s = one(&melody("100", &body));
        let n = &s.notes_until(1000)[0];
        assert_eq!(n.iter().map(|n| n.start_ms).collect::<Vec<_>>(), [0, 200, 400, 600, 800]);
        // 音休止だけの繰返しも区切れる
        let rest = cat(&[&[LBL], b"0;", &[RST, 0x41], &[JMP], b"0;"]);
        assert!(one(&melody("1", &rest)).notes_until(5000)[0].is_empty());
        // 音符のない繰返しは終わる
        let mut p = one(&melody("100", &cat(&[&A, &[LBL], b"0;", &[JMP], b"0;", &B]))).parts[0].clone();
        assert_eq!(p.play().count(), 1);
        p.tu_ms = 255;
        // 時刻があふれても区切れる
        let long = cat(&[&[LBL], b"0;", &[LRT], b"4294967295;", &[0x51, 0x40], &[JMP], b"0;"]);
        assert!(one(&melody("255", &long)).notes_until(u64::MAX).len() == 1);
    }

    /// 2・3(3)ケ: 音番号ごとに付加音を連ねる。音番号は 1〜63
    #[test]
    fn numbered_sounds() {
        let s = |n: &[u8], tu| cat(&[&[MNB], n, &[TEP], &melody(tu, &A)]);
        let data = cat(&[&s(b"1", "20"), &s(b"63", "30"), &s(b"64", "40"), &melody("50", &A)]);
        let got: Vec<_> = parse(&data).iter().map(|s| (s.number, s.tu_ms)).collect();
        assert_eq!(got, [(Some(1), 20), (Some(63), 30), (None, 40), (None, 50)]);
    }

    /// 読めない符号は飛ばして残りを演奏する (告示にない扱い)
    #[test]
    fn broken_codes_are_skipped() {
        // NUL、未定義の C1、空欄の音高、音長のない音高、ラベルのない飛び先、M = 0、倍率 0、組の数 1
        let junk: [&[u8]; 12] = [
            &[0],
            &[0x86, 0x9E],
            &[0x79, 0x41],
            &[0x51, 0x9F],
            &[JMP, 0x39, SEP],
            &[LBL, 0x30, SEP, RPT, 0x30, SEP, 0x30, SEP],
            &[LRT, 0x30, SEP],
            &[LRT, 0x30, 0x30, SEP],
            &[LRT, 0x32, SEP, 0x79, 0x41],
            &[0x51, 0x30],
            &[TIE, 0x31, TEP],
            &[0xF5, 0xC0],
        ];
        for j in junk {
            assert_eq!(keys(&cat(&[&A, j, &B]), u64::MAX), [0x51, 0x53], "{j:02x?}");
        }
        // 終了符号の抜け
        let open = cat(&[&[SMC], b"0;20;", &[SMP], b"10;", &A, &[SRP], b"20;", &[IP, 0x41], &melody("30", &B)]);
        let s = parse(&open);
        assert_eq!(s.iter().map(|s| s.parts.len()).collect::<Vec<_>>(), [2, 1]);
        // 音色の読めないパートだけ捨てる
        let bad = cat(&[&[SMC], b"0;20;", &[SMP], b"1;", &A, &[EPT, SMP], b"10;", &B, &[EPT, EMC]]);
        assert_eq!(one(&bad).parts.len(), 1);
    }

    /// でたらめな符号列と、途中で切れた符号列で異常終了しない
    #[test]
    fn garbage_does_not_panic() {
        // 制御符号と数字が多めに出るようにした擬似乱数
        const POOL: [u8; 32] = [
            SMC, SMP, SRP, SCP, EMC, EPT, LBL, JMP, RPT, BRA, CTM, SLV, LRT, TIE, MNB, TEP, SEP, SEP, SEP, SEP, 0x30,
            0x31, 0x32, 0x39, RST, 0x51, IP, 0x41, 0x40, 0xD0, 0xEF, 0xFF,
        ];
        let mut x = 1u32;
        let mut rnd = || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x
        };
        let mut sounds = 0;
        for k in 0..3000 {
            let mut d = if k % 2 == 0 { cat(&[&[SMC], b"0;1;", &[SMP], b"10;"]) } else { Vec::new() };
            d.extend((0..200).map(|_| if k % 3 == 0 { rnd() as u8 } else { POOL[rnd() as usize % 32] }));
            for s in parse(&d) {
                sounds += 1;
                s.notes_until(500);
            }
        }
        assert!(sounds >= 1500);
        let full = melody("100", &cat(&[&[LBL], b"1;", &[0xE1, TIE], b"2", &[TEP], &A, &B, &[RPT], b"2;1;"]));
        for n in 0..=full.len() {
            parse(&full[..n]).iter().for_each(|s| drop(s.notes_until(1000)));
        }
    }
}
