//! 番組データ (告示 別表第五〜十一号) の送出と受信。
//!
//! 送出 ([`cycle`]): 非一括形・反復形の番組を、ページ番号の順に繰り返し送る。
//!
//! ```text
//! 送出単位 1: [番組管理データ (番組データヘッダ)] [ページ 1 (ページデータヘッダ + ヘッダ文 + 本文)]
//! 送出単位 2: [ページ 2] …
//! ```
//!
//! 各送出単位の最初のパケットで伝送制御フラグを立てる。ページの送出間隔は別表第六号どおり
//! 「直前のページの送出時間 × 3 + 1 秒」以上空け、その間は全 NUL のパケットを送る。
//!
//! 受信 ([`Receiver`]): 選んだ番組のページデータヘッダと本文・ヘッダ文を蓄え、選んだページの画面を組み立てる。

use std::collections::BTreeMap;

use crate::code::{self, Area, Context, Screen};
use crate::drcs;
use crate::group::{self, Assembler, DataGroup, Event};
use crate::packet::{Packet, Service};
use crate::sound::{self, Sound};

/// データヘッダパラメタ
pub const HEADER_PROGRAM: u8 = 0x20;
pub const HEADER_PAGE: u8 = 0x21;
/// データユニットパラメタ
pub const UNIT_BODY: u8 = 0x20;
pub const UNIT_HEADER_TEXT: u8 = 0x24;
pub const UNIT_SOUND: u8 = 0x2C;
pub const UNIT_CONTINUATION: u8 = 0x3B;

/// 送るページ
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageSpec {
    /// ページ番号 (1〜99)
    pub number: u8,
    /// ヘッダ文 (簡易マークアップ、[`code::encode`])
    pub header: String,
    /// 本文
    pub body: String,
}

/// 送る番組
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgramSpec {
    /// マガジン番号 (0〜9)
    pub magazine: u8,
    /// 番組番号 (0〜999。000 は総目次、999 は字幕)
    pub number: u16,
    /// スーパー (ラスタを透明にしてテレビ映像に重ねる)
    pub superimpose: bool,
    pub pages: Vec<PageSpec>,
}

fn bcd3(n: u16) -> [u8; 3] {
    let n = n.min(999);
    [(n / 100) as u8, (n / 10 % 10) as u8, (n % 10) as u8]
}

fn header(param: u8, data: [u8; 9]) -> Vec<u8> {
    let mut h = vec![group::RS, param, 9];
    h.extend_from_slice(&data);
    h
}

/// 番組データヘッダ (別表第七号)。番組形態は反復形・非一括形・独立形、提示デバイスはディスプレー、手動進行
fn program_header(p: &ProgramSpec, total_blocks: usize) -> Vec<u8> {
    let [a, b, c] = bcd3(p.number);
    header(
        HEADER_PROGRAM,
        [
            (p.magazine % 10) << 4 | a,
            b << 4 | c,
            p.pages.len().min(100) as u8,
            0,
            1,
            0,
            0,
            (total_blocks >> 8) as u8,
            total_blocks as u8,
        ],
    )
}

/// ページデータヘッダ (別表第八号)
fn page_header(p: &ProgramSpec, page: u8) -> Vec<u8> {
    let [a, b, c] = bcd3(p.number);
    let page = page.clamp(1, 99);
    header(
        HEADER_PAGE,
        [
            (p.magazine % 10) << 4 | a,
            b << 4 | c,
            ((page / 10) << 4) | (page % 10),
            0,
            1,
            // 表示モード制御: b5 スーパー
            (p.superimpose as u8) << 4,
            // 提示更新制御: b1 表示書換
            1,
            // 初期提示制御: 標準密度の横書
            0,
            // ヘッダラスタ色・ラスタ色: 変更しない (8)
            0x88,
        ],
    )
}

fn page_group(p: &ProgramSpec, page: &PageSpec, last: bool) -> DataGroup {
    DataGroup {
        id: group::GROUP_PROGRAM,
        header: page_header(p, page.number),
        units: vec![
            group::data_unit(UNIT_HEADER_TEXT, &code::encode(&page.header)),
            group::data_unit(UNIT_BODY, &code::encode(&page.body)),
        ],
        end: if last { group::EOT } else { group::ETX },
    }
}

/// 送出 1 周ぶんのパケット (送出第1モード)。連続性指標は呼び出し側が送出順に振る。
/// `packets_per_second` は 1 秒あたりに送れるパケット数 (1 ライン対なら毎秒のフィールド数)
pub fn cycle(p: &ProgramSpec, packets_per_second: usize) -> Vec<Packet> {
    let mut pages = p.pages.clone();
    pages.sort_by_key(|q| q.number);
    let groups: Vec<DataGroup> =
        pages.iter().enumerate().map(|(i, q)| page_group(p, q, i + 1 == pages.len())).collect();
    let page_blocks: Vec<_> = groups.iter().map(DataGroup::blocks).collect();
    let total = 1 + page_blocks.iter().map(Vec::len).sum::<usize>();
    let program = DataGroup { id: group::GROUP_PROGRAM, header: program_header(p, total), units: vec![], end: group::ETX };

    let mut out = Vec::new();
    let empty = Packet::empty(Service::Mode1, 0);
    for (i, blocks) in page_blocks.iter().enumerate() {
        let mut unit = if i == 0 { program.blocks() } else { Vec::new() };
        unit.extend_from_slice(blocks);
        let n = unit.len();
        for (k, (data, start)) in unit.into_iter().enumerate() {
            out.push(Packet { transmission_start: k == 0, crc_section_start: start, data, ..empty.clone() });
        }
        // 次のページまでの間隔 (送出時間 × 3 + 1 秒) は空のパケット
        out.extend(std::iter::repeat_n(empty.clone(), 3 * n + packets_per_second));
    }
    if out.is_empty() {
        out.push(empty);
    }
    out
}

// ---------------------------------------------------------------- 受信

/// 受信したページ
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Page {
    superimpose: bool,
    header_raster: u8,
    raster: u8,
    /// 画面を作るデータユニット (ヘッダ文・本文・外字) のパラメタとデータ。送出順
    units: Vec<(u8, Vec<u8>)>,
    /// 付加音データユニットのデータ。1 ページに複数あってよい (別表第二十二号 3(3)ケ)
    sounds: Vec<Vec<u8>>,
}

/// 受信の統計
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// 受け取ったパケット (選んだ送出モード)
    pub packets: u64,
    /// 誤り訂正したビット数の合計
    pub corrected_bits: u64,
    /// 正しく受けたデータグループ
    pub groups: u64,
    pub crc_errors: u64,
    pub lost: u64,
}

/// 文字放送受信機 (番組選択とページの蓄積)
pub struct Receiver {
    service: Service,
    magazine: u8,
    program: u16,
    page: u8,
    asm: Assembler,
    pages: BTreeMap<u8, Page>,
    /// 表示しているページの内容。書換えなし (提示更新制御 b1 = 0) のページを受けると、`pages` より古いことがある
    shown: Option<Page>,
    /// 番組管理データで送られた外字のデータユニット。すべてのページで使う
    common: Vec<(u8, Vec<u8>)>,
    /// 番組データヘッダから読んだページ総数
    total_pages: Option<u8>,
    /// コンシールの解除の段 ([`Context::reveal`])
    reveal: u8,
    /// 画面の内容が変わるたびに増える
    version: u64,
    /// 選んだページの受信した内容か、選んだページが変わるたびに増える
    epoch: u64,
    pub stats: Stats,
}

impl Default for Receiver {
    fn default() -> Self {
        Receiver {
            service: Service::Mode1,
            magazine: 1,
            program: 100,
            page: 1,
            asm: Assembler::default(),
            pages: BTreeMap::new(),
            shown: None,
            common: Vec::new(),
            total_pages: None,
            reveal: 0,
            version: 0,
            epoch: 0,
            stats: Stats::default(),
        }
    }
}

/// 画面を作るデータユニットか
fn is_display(param: u8) -> bool {
    matches!(param, UNIT_BODY | UNIT_HEADER_TEXT) || is_gaiji(param)
}

fn is_gaiji(param: u8) -> bool {
    matches!(param, drcs::UNIT_DRCS1 | drcs::UNIT_DRCS2 | drcs::UNIT_DJCS)
}

fn from_bcd(b: u8) -> u16 {
    (b >> 4).min(9) as u16 * 10 + (b & 15).min(9) as u16
}

impl Receiver {
    /// 受信状態を捨てる (チャンネル切り替え・信号の途切れ)
    pub fn reset(&mut self) {
        self.asm.reset();
        self.pages.clear();
        self.shown = None;
        self.common.clear();
        self.total_pages = None;
        self.stats = Stats::default();
        self.changed();
    }

    /// 表示するページが変わった
    fn changed(&mut self) {
        self.version += 1;
        self.epoch += 1;
    }

    /// 番組とページを選ぶ。番組が変わればページの蓄積を捨てる
    pub fn select(&mut self, magazine: u8, program: u16, page: u8) {
        if (magazine, program) != (self.magazine, self.program) {
            self.magazine = magazine;
            self.program = program;
            self.pages.clear();
            self.shown = None;
            self.common.clear();
            self.total_pages = None;
            self.changed();
        }
        if page != self.page {
            self.page = page;
            self.shown = self.pages.get(&page).cloned();
            self.changed();
        }
    }

    /// コンシールを解除する段を選ぶ。0 = 隠す (初期状態)、1 = 単純コンシール・単純差替コンシール・差替コンシール第 1 段、
    /// 2〜10 = 差替コンシールのその段までも表示する。
    /// 選んだ段はページが変わっても保つ。別表第三十号の (1) ではページデータヘッダでコンシール状態に戻るので、
    /// ページを選び直すときは呼び出し側が 0 に戻す
    pub fn set_reveal(&mut self, stage: u8) {
        if stage != self.reveal {
            self.reveal = stage;
            self.version += 1;
        }
    }

    pub fn reveal(&self) -> u8 {
        self.reveal
    }

    /// 表示するページの内容が変わった回数。処理待ち ([`Receiver::screen_at`]) の時刻はここから数える
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn selected(&self) -> (u8, u16, u8) {
        (self.magazine, self.program, self.page)
    }

    /// 蓄えているページ番号
    pub fn page_numbers(&self) -> Vec<u8> {
        self.pages.keys().copied().collect()
    }

    pub fn total_pages(&self) -> Option<u8> {
        self.total_pages
    }

    /// 誤り訂正済みのパケットを入れる。(パケット, 訂正したビット数)
    pub fn feed(&mut self, packet: &Packet, corrected: usize) {
        if packet.service != self.service {
            return;
        }
        self.stats.packets += 1;
        self.stats.corrected_bits += corrected as u64;
        match self.asm.feed(packet) {
            Some(Ok(g)) => {
                self.stats.groups += 1;
                self.on_group(g);
            }
            Some(Err(Event::CrcError)) => self.stats.crc_errors += 1,
            Some(Err(Event::Lost)) => self.stats.lost += 1,
            Some(Err(Event::Group)) | None => {}
        }
    }

    fn matches(&self, h: &[u8]) -> bool {
        h.len() >= 2 && h[0] >> 4 == self.magazine && from_bcd(h[0] & 15) * 100 + from_bcd(h[1]) == self.program
    }

    fn on_group(&mut self, g: group::Received) {
        if g.id != group::GROUP_PROGRAM || !self.matches(&g.header) {
            return;
        }
        match g.header_param {
            HEADER_PROGRAM if g.header.len() >= 3 => {
                self.total_pages = Some(g.header[2]);
                let mut common = Vec::new();
                collect(g.units, &mut common, &mut Vec::new());
                common.retain(|u| is_gaiji(u.0));
                if common != self.common {
                    self.common = common;
                    self.changed();
                }
            }
            HEADER_PAGE if g.header.len() >= 9 => {
                let h = &g.header;
                let number = from_bcd(h[2]) as u8;
                let mut page = Page {
                    superimpose: h[5] >> 4 & 1 == 1,
                    header_raster: h[8] >> 4,
                    raster: h[8] & 15,
                    ..Page::default()
                };
                collect(g.units, &mut page.units, &mut page.sounds);
                // 表示中のページは、書換えの指定があるときだけ入れ替える (別表第八号 注6 b1)。
                // 蓄えるほうは常に新しくし、ページを選び直したときに使う
                let rewrite = h[6] & 1 == 1;
                if number == self.page && (rewrite || self.shown.is_none()) && self.shown.as_ref() != Some(&page) {
                    self.shown = Some(page.clone());
                    self.changed();
                }
                self.pages.insert(number, page);
            }
            _ => {}
        }
    }

    /// 選んだページの、処理待ちがすべて終わった後の画面。まだ受けていなければ None
    pub fn screen(&self) -> Option<Screen> {
        self.screen_at(u32::MAX).map(|(s, _)| s)
    }

    /// 選んだページの処理を始めてから `elapsed` [0.1 秒] 後の画面と、処理待ち (TIME 02/0) の途中なら次に画面が変わる時刻
    pub fn screen_at(&self, elapsed: u32) -> Option<(Screen, Option<u32>)> {
        self.decode(elapsed).map(|(s, ctx)| (s, ctx.resumes_at()))
    }

    /// 選んだページの画面から出る、付加音の開始・停止の指示。時刻は処理を始めてから [0.1 秒]
    pub fn cues(&self) -> Vec<(u32, code::Cue)> {
        self.decode(u32::MAX).map_or(Vec::new(), |(_, ctx)| ctx.cues().to_vec())
    }

    fn decode(&self, elapsed: u32) -> Option<(Screen, Context)> {
        let page = self.shown.as_ref()?;
        let mut s = Screen::new(page.superimpose);
        let raster = |c: u8| if c == code::TRANSPARENT { code::DEFAULT_RASTER } else { c };
        s.header_raster = raster(page.header_raster);
        s.raster = raster(page.raster);
        // 外字は前のページの定義を引き継がない。非一括形の番組では、ページの最初の外字のデータユニットがすべてを消す
        // (別表第二十五号 2(2)) ので、ほかのページの定義に頼る番組は途中のページから受けられない
        let mut ctx = Context::at(elapsed);
        ctx.reveal = self.reveal;
        for (param, data) in self.common.iter().chain(&page.units) {
            if ctx.resumes_at().is_some() {
                break;
            }
            match *param {
                UNIT_HEADER_TEXT => code::Decoder::new(&mut s, Area::Header).run_in(data, &mut ctx),
                UNIT_BODY => code::Decoder::new(&mut s, Area::Body).run_in(data, &mut ctx),
                _ => ctx.gaiji.load(*param, data),
            }
        }
        Some((s, ctx))
    }

    /// 選んだページの付加音。内容が変われば [`Receiver::version`] も増える
    pub fn sounds(&self) -> Vec<Sound> {
        self.sounds_with(sound::Features::FULL)
    }

    /// 選んだページの付加音を、受信機の機能に合わせて読む
    pub fn sounds_with(&self, f: sound::Features) -> Vec<Sound> {
        let read = |p: &Page| p.sounds.iter().flat_map(|d| sound::parse_with(d, f)).collect();
        self.shown.as_ref().map_or(Vec::new(), read)
    }

    /// ページを待っている間の表示 (ヘッダ文表示領域に番組・ページ番号を出す。ラスタは透明)
    pub fn waiting_screen(&self) -> Screen {
        let mut s = Screen::new(true);
        let text = format!("{{yellow}}{:03}-{:02} {{white}}さがしています", self.program, self.page);
        code::Decoder::new(&mut s, Area::Header).run(&code::encode(&text));
        s
    }
}

/// データユニットを、画面を作るものと付加音に分ける。継続のデータユニットは直前のものにつなぐ
/// (4,095 バイトを超えるデータ、別表第十一号 別記第1「継続」)
fn collect(from: Vec<(u8, Vec<u8>)>, display: &mut Vec<(u8, Vec<u8>)>, sounds: &mut Vec<Vec<u8>>) {
    let mut previous = 0;
    for (param, data) in from {
        match param {
            UNIT_SOUND => sounds.push(data),
            UNIT_CONTINUATION if previous == UNIT_SOUND => sounds.last_mut().unwrap().extend(data),
            UNIT_CONTINUATION if is_display(previous) => display.last_mut().unwrap().1.extend(data),
            _ if is_display(param) => display.push((param, data)),
            _ => {}
        }
        if param != UNIT_CONTINUATION {
            previous = param;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fec;

    fn spec() -> ProgramSpec {
        ProgramSpec {
            magazine: 1,
            number: 123,
            superimpose: false,
            pages: vec![
                PageSpec { number: 2, header: "ヘッダ".into(), body: "二ページ目".into() },
                PageSpec { number: 1, header: "ヘッダ".into(), body: "{red}一ページ目\nABC".into() },
            ],
        }
    }

    /// 送出 1 周ぶんを、連続性指標を振ってデータラインの符号化・復号を通して受信する
    fn receive(rx: &mut Receiver, cyc: &[Packet]) {
        for (k, p) in cyc.iter().enumerate() {
            let p = Packet { continuity: (k % 16) as u8, ..p.clone() };
            let bits: [bool; fec::N] = p.encode();
            let (q, n) = Packet::decode(&bits).unwrap();
            rx.feed(&q, n);
        }
    }

    #[test]
    fn transmit_and_receive_pages() {
        let cyc = cycle(&spec(), 60);
        assert!(cyc[0].transmission_start && cyc[0].crc_section_start);
        let mut rx = Receiver::default();
        rx.select(1, 123, 1);
        assert!(rx.screen().is_none());
        receive(&mut rx, &cyc);
        assert_eq!(rx.stats.crc_errors, 0);
        assert_eq!(rx.total_pages(), Some(2));
        assert_eq!(rx.page_numbers(), vec![1, 2]);
        let s = rx.screen().unwrap();
        assert_eq!(s.text(), "ヘッダ\n一ページ目\nＡＢＣ");
        assert_eq!(s.raster, code::DEFAULT_RASTER);
        rx.select(1, 123, 2);
        assert!(rx.screen().unwrap().text().ends_with("二ページ目"));
        // 別の番組は受けない
        let mut other = Receiver::default();
        other.select(1, 124, 1);
        receive(&mut other, &cyc);
        assert!(other.page_numbers().is_empty());
    }

    #[test]
    fn sound_units_are_kept_with_the_page() {
        // 音番号 1 (A4 を 8 Tu) を 2 つのデータユニットに分け、音番号 2 を別のデータユニットで送る
        let one = |n: u8| [&[0x9C, 0x30 + n, 0x9F, 0x80], &b"0;100;\x81100"[..], b"0;\x51\x48\x85\x84"].concat();
        let (a, b) = (one(1), one(2));
        let units = |second: &[u8]| {
            vec![
                group::data_unit(UNIT_SOUND, &a[..9]),
                group::data_unit(UNIT_CONTINUATION, &a[9..]),
                group::data_unit(UNIT_BODY, &code::encode("本文")),
                // 本文の続きは付加音に混ぜない
                group::data_unit(UNIT_CONTINUATION, &code::encode("続き")),
                group::data_unit(UNIT_SOUND, second),
            ]
        };
        let group = |units| DataGroup { id: group::GROUP_PROGRAM, header: page_header(&spec(), 1), units, end: group::EOT };
        let mut rx = Receiver::default();
        rx.select(1, 123, 1);
        assert!(rx.sounds().is_empty());
        let mut ci = 0;
        let mut send = |rx: &mut Receiver, g: DataGroup| {
            for (data, start) in g.blocks() {
                rx.feed(&Packet { data, crc_section_start: start, ..Packet::empty(Service::Mode1, ci % 16) }, 0);
                ci += 1;
            }
        };
        send(&mut rx, group(units(&b)));
        let s = rx.sounds();
        assert_eq!(s.iter().map(|s| s.number).collect::<Vec<_>>(), [Some(1), Some(2)]);
        assert_eq!(s[0].notes_until(1000)[0][0].duration_ms, 800);
        // 同じ内容の再送では変わらず、付加音が変われば変わる
        let v = rx.version();
        send(&mut rx, group(units(&b)));
        assert_eq!(rx.version(), v);
        send(&mut rx, group(units(&one(3))));
        assert!(rx.version() > v);
        rx.select(1, 123, 2);
        assert!(rx.sounds().is_empty());
    }

    #[test]
    fn page_without_rewrite_waits_for_selection() {
        // 別表第八号 注6 b1: 0 なら、新たに番組を選んだときを除いて表示中のページを書き換えない
        let mut rx = Receiver::default();
        rx.select(1, 123, 1);
        let mut ci = 0;
        let mut send = |rx: &mut Receiver, number: u8, rewrite: bool, text: &str| {
            let mut header = page_header(&spec(), number);
            header[3 + 6] = rewrite as u8;
            let units = vec![group::data_unit(UNIT_BODY, &code::encode(text))];
            for (data, start) in (DataGroup { id: group::GROUP_PROGRAM, header, units, end: group::EOT }).blocks() {
                rx.feed(&Packet { data, crc_section_start: start, ..Packet::empty(Service::Mode1, ci % 16) }, 0);
                ci += 1;
            }
        };
        let text = |rx: &Receiver| rx.screen().unwrap().text();
        // まだ何も表示していなければ、書換えなしでも出す
        send(&mut rx, 1, false, "一");
        assert_eq!(text(&rx), "一");
        let version = rx.version();
        send(&mut rx, 1, false, "二");
        assert_eq!((text(&rx).as_str(), rx.version()), ("一", version));
        // 蓄えた内容と同じでも、書換えありで来れば表示を替える
        send(&mut rx, 1, true, "二");
        assert_eq!((text(&rx).as_str(), rx.version()), ("二", version + 1));
        // 選び直すと、最後に受けた内容が出る
        send(&mut rx, 1, false, "三");
        rx.select(1, 123, 2);
        assert!(rx.screen().is_none());
        rx.select(1, 123, 1);
        assert_eq!(text(&rx), "三");
    }

    #[test]
    fn page_interval() {
        // 1 ページ目の送出単位 (番組管理データ + ページ) の後に 3 倍 + 1 秒の空き
        let cyc = cycle(&spec(), 60);
        let second = cyc.iter().enumerate().skip(1).find(|(_, p)| p.transmission_start).unwrap().0;
        let first_len = cyc.iter().skip(1).position(|p| p.data == [0; 22]).unwrap() + 1;
        assert_eq!(second, first_len + 3 * first_len + 60);
    }

    #[test]
    fn gaiji_units_are_applied_in_order() {
        // S9。別表第十一号 別記第2: 1 バイト DRCS は 03/0。同じ符号を定義し直しても、その前に表示した字は変わらない
        let drcs = |mode: u8, k: u8, n: usize| [&[mode, 0x73, 0x41, 0x21][..], &vec![k; 48 * n]].concat();
        let text = [code::ESC, 0x29, 0x20, 0x41, code::LS1, 0x21];
        let long = drcs(1, 0xFF, 90);
        let units = vec![
            // 4,095 バイトを超えるデータは継続のデータユニットに分ける (別表第十一号 別記第1)
            group::data_unit(drcs::UNIT_DRCS1, &long[..4095]),
            group::data_unit(UNIT_CONTINUATION, &long[4095..]),
            group::data_unit(UNIT_HEADER_TEXT, &text),
            group::data_unit(drcs::UNIT_DRCS1, &drcs(1, 0x0F, 1)),
            group::data_unit(UNIT_BODY, &[&text[..], &[0x7A]].concat()),
        ];
        let mut rx = Receiver::default();
        rx.select(1, 123, 1);
        let mut ci = 0;
        let mut send = |rx: &mut Receiver, header: Vec<u8>, units: Vec<Vec<u8>>| {
            for (data, start) in (DataGroup { id: group::GROUP_PROGRAM, header, units, end: group::ETX }).blocks() {
                rx.feed(&Packet { data, crc_section_start: start, ..Packet::empty(Service::Mode1, ci % 16) }, 0);
                ci += 1;
            }
        };
        send(&mut rx, page_header(&spec(), 1), units);
        assert_eq!(rx.stats.crc_errors, 0);
        let glyphs = |rx: &Receiver| rx.screen().unwrap().cells.iter().map(|c| c.glyph).collect::<Vec<_>>();
        // 本文の 7/10 (90 字目) は、送出モードの b1 で消えた後なので空白
        assert_eq!(glyphs(&rx), [code::Glyph::Gaiji(0), code::Glyph::Gaiji(1), code::Glyph::Space]);
        // 番組管理データの外字 (別表第十一号 別記第1) は、どのページからも使える
        let version = rx.version();
        send(&mut rx, page_header(&spec(), 2), vec![group::data_unit(UNIT_BODY, &text)]);
        assert_eq!(rx.version(), version);
        rx.select(1, 123, 2);
        assert_eq!(glyphs(&rx), [code::Glyph::Space]);
        send(&mut rx, program_header(&spec(), 1), vec![group::data_unit(drcs::UNIT_DRCS1, &drcs(1, 1, 1))]);
        assert_eq!(glyphs(&rx), [code::Glyph::Gaiji(0)]);
    }

    #[test]
    fn reveal_and_wait() {
        // S8。別記第11 CDC・TIME 02/0
        let mut rx = Receiver::default();
        rx.select(1, 123, 1);
        let body = [&[code::CDC, 0x40][..], &code::encode("答"), &[code::CDC, 0x4F, code::TIME, 0x20, 0x4A], &code::encode("後")].concat();
        rx.shown = Some(Page { units: vec![(UNIT_BODY, body)], ..Page::default() });
        let text = |rx: &Receiver, t: u32| rx.screen_at(t).map(|(s, next)| (s.text(), next)).unwrap();
        assert_eq!(text(&rx, 9), (String::new(), Some(10)));
        assert_eq!(text(&rx, 10), ("後".into(), None));
        // 解除しても処理待ちの時刻は数え直さない (epoch は変わらない)
        let (version, epoch) = (rx.version(), rx.epoch());
        rx.set_reveal(1);
        assert_eq!((rx.version(), rx.epoch()), (version + 1, epoch));
        assert_eq!(text(&rx, 10).0, "答後");
        // 段は呼び出し側が決めるので、ページを選び直しても変えない
        rx.select(1, 123, 2);
        assert_eq!(rx.reveal(), 1);
        assert!(rx.epoch() > epoch);
    }
}
