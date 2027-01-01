//! コンポジットの経路 ([`rarvs_ntsc::Pipeline`]) を通らない映像方式 (LaserDisc・CED・DVD-Video・Video CD・MUSE・W-VHS) の OSD。
//!
//! 「テープ」の段は媒体に入っている文字なので、符号化する前の絵に焼き込む。ほかの段はプレイヤーと受像機が出す文字なので、
//! 復号した後の絵に重ねる。

use crate::muse::MuseOwnedIn;
use rarvs_core::aspect::{FOUR_THREE, SIXTEEN_NINE};
use rarvs_core::timecode::Timecode;
use rarvs_ntsc::params::{OsdMode, OsdParams, TvStandard};
use rarvs_ntsc::{Params, Standard, VideoFrame};
use rarvs_osd::overlay::Overlay;
use rarvs_osd::{Osd, OsdScene, Playout, SceneInput, Screen, SharedDirector};
use std::sync::Mutex;

/// `(w, h)` 画素のハイビジョンの絵。経路の外から来る絵は、大きさが処理格子と違うことがある
pub fn hd_screen((w, h): (usize, usize)) -> Screen {
    let f = crate::muse::FORMAT;
    Screen::progressive(w, h, f.aspect, f.rate.0 as f32 / f.rate.1 as f32)
}

/// テレビ方式 `std` の絵を `aspect` で表示する画面
pub fn sd_screen(std: &Standard, aspect: (u32, u32)) -> Screen {
    let s = Screen::from(std);
    if aspect == FOUR_THREE { s } else { s.with_aspect(aspect) }
}

/// OSD の要素が画面のどこに出るか (エディタの枠)
#[derive(serde::Serialize)]
pub struct OsdLayout {
    width: usize,
    height: usize,
    /// マークアップの `<pos=X,Y>` の座標の範囲
    markup: (usize, usize),
    /// 要素と同じ順の (左, 上, 右, 下) [画素]。描くものがなければ null
    rects: Vec<Option<[i32; 4]>>,
}

pub fn layout(params: &OsdParams, playout: &Playout, standard: TvStandard, hd: bool, wide: bool) -> OsdLayout {
    // 書体を読み直さないよう使い回す
    static SCENE: Mutex<Option<(Screen, OsdScene)>> = Mutex::new(None);
    let screen = if hd {
        hd_screen(crate::muse::FORMAT.size)
    } else {
        sd_screen(standard.spec(), if wide { SIXTEEN_NINE } else { FOUR_THREE })
    };
    let mut slot = SCENE.lock().unwrap();
    if slot.as_ref().is_none_or(|s| s.0 != screen) {
        *slot = Some((screen, OsdScene::new(screen)));
    }
    let scene = &mut slot.as_mut().unwrap().1;
    let input = SceneInput { field_index: 0, timecode: Timecode::from_frame(screen.timecode, 0), audio: None };
    let rects = scene.rects(params, &input, playout);
    OsdLayout { width: screen.width, height: screen.height, markup: screen.markup_size, rects }
}

/// 同じ大きさの絵に重ねるもの
struct Layers {
    screen: Screen,
    osd: Osd,
    scene: OsdScene,
    /// マークアップの段 (描くものがなければ None)
    markup: Option<OsdMode>,
}

impl Layers {
    fn new(screen: Screen) -> Self {
        Self { screen, osd: Osd::new(screen), scene: OsdScene::new(screen), markup: None }
    }

    fn update(&mut self, p: &OsdParams, input: &SceneInput, playout: &Playout) {
        self.markup = (p.enabled && self.osd.update(p, input.field_index)).then_some(p.mode);
        if p.enabled {
            self.scene.update(p, input, playout);
        } else {
            self.scene.clear();
        }
    }

    fn at<'a>(&'a self, stages: &'a [OsdMode]) -> impl Iterator<Item = &'a Overlay> {
        stages.iter().flat_map(|&s| [(self.markup == Some(s)).then_some(&*self.osd), self.scene.layer(s)].into_iter().flatten())
    }
}

#[derive(Default)]
pub struct RouteOsd {
    /// 出力の絵のもの。入力の大きさが出力と違うときだけ、2 つ目に入力のものを持つ
    layers: Vec<Layers>,
    /// ページの進行役
    director: SharedDirector,
    menu: Option<OsdParams>,
    menu_osd: Option<(Screen, Osd)>,
    menu_shown: bool,
    opacity: f32,
    index: u64,
}

impl RouteOsd {
    /// 進行役を、コンポジットの経路の OSD と共有する
    pub fn with_director(director: SharedDirector) -> Self {
        Self { director, ..Self::default() }
    }

    /// デッキのメニュー表示 (設定の OSD とは別に、いちばん手前に出す)
    pub fn set_menu(&mut self, markup: Option<String>) {
        self.menu = markup.map(|markup| OsdParams { enabled: true, markup, scale: 2, ..OsdParams::default() });
    }

    /// 次のフィールド (順次走査ならフレーム) の OSD を描く。
    /// `seconds`: 動画の中の位置 (タイムコードの元)。None なら処理の通し番号から数える
    pub fn begin(&mut self, p: &Params, input: Screen, output: Screen, seconds: Option<f64>, audio: Option<[f32; 2]>) {
        let screens = [output, input];
        let n = 1 + (input != output) as usize;
        self.layers.truncate(n);
        for (i, &s) in screens[..n].iter().enumerate() {
            match self.layers.get_mut(i) {
                Some(l) if l.screen == s => {}
                Some(l) => *l = Layers::new(s),
                None => self.layers.push(Layers::new(s)),
            }
        }
        let at = seconds.map_or(self.index, |t| (t * output.rate as f64).round() as u64);
        let timecode = p.timecode.clock().at(output.timecode, at / output.fields as u64);
        let scene = SceneInput { field_index: self.index, timecode, audio };
        let playout = if p.osd.enabled { self.director.lock().unwrap().follow(&p.osd, 1.0 / output.rate as f64) } else { Default::default() };
        self.layers.iter_mut().for_each(|l| l.update(&p.osd, &scene, &playout));
        self.opacity = p.osd.opacity.clamp(0.0, 1.0);
        self.menu_shown = false;
        if let Some(m) = &self.menu {
            let slot = self.menu_osd.take().filter(|o| o.0 == output).unwrap_or_else(|| (output, Osd::with_vcr_face(output)));
            self.menu_shown = self.menu_osd.insert(slot).1.update(m, self.index);
        }
        self.index += 1;
    }

    fn input(&self) -> impl Iterator<Item = &Overlay> {
        self.layers.last().into_iter().flat_map(|l| l.at(&[OsdMode::Tape]))
    }

    /// 符号化する前の絵に焼き込む
    pub fn burn_input(&self, frame: &mut VideoFrame) {
        self.input().for_each(|o| o.burn_into(frame, self.opacity));
    }

    /// ハイビジョンの入力に焼き込む
    pub fn burn_hd_input(&self, frame: &mut MuseOwnedIn) {
        for o in self.input() {
            match frame {
                MuseOwnedIn::Rgb(f) => o.burn_into_rgb(f, self.opacity),
                MuseOwnedIn::Linear(f) => o.burn_into_linear(f, self.opacity),
            }
        }
    }

    /// 復号した後の絵 (RGBA) に重ねる
    pub fn burn_output(&self, rgba: &mut [u8]) {
        const STAGES: [OsdMode; 3] = [OsdMode::Composite, OsdMode::Capture, OsdMode::Direct];
        for o in self.layers.first().into_iter().flat_map(|l| l.at(&STAGES)) {
            o.burn_into_bytes::<4>(rgba, self.opacity);
        }
        if let Some((_, o)) = self.menu_osd.as_ref().filter(|_| self.menu_shown) {
            o.burn_into_bytes::<4>(rgba, 1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rarvs_core::timing::{NTSC, PAL};
    use rarvs_ntsc::RgbFrame;

    fn params(mode: OsdMode) -> Params {
        let mut p = Params::default();
        p.osd = OsdParams { enabled: true, mode, markup: "<pos=60,60>PLAY".into(), ..Default::default() };
        p
    }

    /// 段によって、入力か出力の一方だけに出る。どの大きさの画面でも画面の左上の同じ所に出る
    #[test]
    fn stages_pick_the_side() {
        let hd = hd_screen(crate::muse::FORMAT.size);
        let wide = sd_screen(&NTSC, (16, 9));
        for screen in [hd, wide, sd_screen(&PAL, FOUR_THREE)] {
            for mode in [OsdMode::Tape, OsdMode::Composite, OsdMode::Capture, OsdMode::Direct] {
                let mut osd = RouteOsd::default();
                osd.begin(&params(mode), screen, screen, None, None);
                let mut input = MuseOwnedIn::Rgb(RgbFrame::new(screen.width, screen.height));
                osd.burn_hd_input(&mut input);
                let MuseOwnedIn::Rgb(input) = input else { unreachable!() };
                let mut output = vec![0u8; screen.width * screen.height * 4];
                osd.burn_output(&mut output);
                let lit = |d: &[u8], n: usize| d.chunks_exact(n).position(|p| p[..3] == [255; 3]);
                let (a, b) = (lit(&input.data, 3), lit(&output, 4));
                assert_eq!((a.is_some(), b.is_some()), (mode == OsdMode::Tape, mode != OsdMode::Tape));
                let at = a.or(b).unwrap();
                let (x, y) = ((at % screen.width) as f32 / screen.width as f32, (at / screen.width) as f32 / screen.height as f32);
                assert!((0.05..0.2).contains(&x) && (0.09..0.2).contains(&y), "{x} {y}");
            }
        }
    }

    /// 入力の絵の大きさが違うとき (内蔵のカラーバー) も焼き込める。メニューは設定の OSD を切っていても出る
    #[test]
    fn other_input_size_and_menu() {
        let (small, hd) = (hd_screen(NTSC.image_size()), hd_screen(crate::muse::FORMAT.size));
        let mut osd = RouteOsd::default();
        osd.begin(&params(OsdMode::Tape), small, hd, Some(1.0), None);
        let mut input = MuseOwnedIn::Rgb(RgbFrame::new(small.width, small.height));
        osd.burn_hd_input(&mut input);
        assert!(matches!(input, MuseOwnedIn::Rgb(f) if f.data.contains(&255)));

        osd.set_menu(Some("STOP".into()));
        let shown = |osd: &mut RouteOsd| {
            osd.begin(&Params::default(), hd, hd, None, None);
            let mut out = vec![0u8; hd.width * hd.height * 4];
            osd.burn_output(&mut out);
            out.contains(&255)
        };
        assert!(shown(&mut osd));
        osd.set_menu(None);
        assert!(!shown(&mut osd));
    }
}
