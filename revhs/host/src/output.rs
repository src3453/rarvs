//! 配信モードの映像を、NDI と Spout2 でほかのアプリへ送る。
//!
//! 絵は、画面 (`revhs/web/src/output.ts`) が部屋を描いたものをそのまま受け取る。設定画面や知らせは描画面に重ねてあるだけなので、入らない。
//! 音は本体が作ったものを使う。送り先ごとにスレッドを分け、デッキとテレビを待たせない。

use rarvs_livein::{Sink, VideoInfo};
use rayon::prelude::*;
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;

const NAME: &str = "reVHS";
/// 送り待ちにしてよい絵の枚数。送り先が遅ければ、新しい絵を捨てる
const PICTURES: usize = 2;
/// 音を遅らせる長さ [サンプル]。絵は画面が描いてから戻ってくるぶん、音より遅れる。NDI の受け手で測って決めた
const LAG: usize = 48_000 * 90 / 1000;
/// 絵の前に付く、幅、高さ (u16) とフィールド番号 (u32)
const HEAD: usize = 8;

/// 届いた絵 (RGBA)
struct Picture {
    width: u32,
    height: u32,
    data: Vec<u8>,
}

/// 届いたものを確かめて、RGBA に戻す。詰め方は `revhs/web/src/output.ts` の `PACK` にある
fn picture(data: &[u8]) -> Option<Picture> {
    let size = |i: usize| Some(u16::from_le_bytes([*data.get(i)?, *data.get(i + 1)?]) as usize);
    let (w, h) = (size(0)?, size(2)?);
    if w == 0 || h == 0 || w % 8 != 0 || h % 2 != 0 || data.len() != HEAD + w * h * 3 / 2 {
        return None;
    }
    let (luma, chroma) = data[HEAD..].split_at(w * h);
    let mut rgba = vec![255; w * h * 4];
    rgba.par_chunks_exact_mut(w * 4).enumerate().for_each(|(y, out)| {
        let (us, vs) = chroma[y / 2 * w..][..w].split_at(w / 2);
        let pairs = out.chunks_exact_mut(8).zip(luma[y * w..][..w].chunks_exact(2));
        for ((out, l), (&u, &v)) in pairs.zip(us.iter().zip(vs)) {
            let (u, v) = (u as i32 - 128, v as i32 - 128);
            // BT.709 の係数の 65536 倍と、四捨五入の半分
            let add = [103_206 * v + 32_768, -12_276 * u - 30_679 * v + 32_768, 121_609 * u + 32_768];
            for (out, &l) in out.chunks_exact_mut(4).zip(l) {
                for (o, a) in out.iter_mut().zip(add) {
                    *o = (((l as i32) << 16) + a >> 16).clamp(0, 255) as u8;
                }
            }
        }
    });
    Some(Picture { width: w as u32, height: h as u32, data: rgba })
}

enum Job {
    Picture(Arc<Picture>),
    Sound(Vec<f32>),
}

/// 送り先の様子
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum State {
    Off,
    Starting,
    /// 受け手に見える名前。同じ名前があれば、番号が付く
    On { name: String },
    Failed,
}

#[derive(Clone, Copy, Debug)]
enum Way {
    Ndi,
    Spout,
}

fn open(way: Way) -> Result<(Box<dyn Sink>, String), String> {
    match way {
        Way::Ndi => Ok((Box::new(rarvs_livein::ndi::Sender::create(NAME)?), NAME.into())),
        #[cfg(windows)]
        Way::Spout => {
            let s = rarvs_livein::spout::Sender::create(NAME)?;
            let name = s.name();
            Ok((Box::new(s), name))
        }
        #[cfg(not(windows))]
        Way::Spout => Err("Spout2: Windows only".into()),
    }
}

struct Line {
    jobs: mpsc::Sender<Job>,
    waiting: Arc<AtomicUsize>,
    state: Arc<Mutex<State>>,
    thread: JoinHandle<()>,
}

impl Line {
    /// `before` は、前に同じ送り先を受け持っていたスレッド。同じ名前がぶつからないように、終わるのを待ってから始める
    fn start(way: Way, before: Option<JoinHandle<()>>) -> Self {
        let (jobs, rx) = mpsc::channel();
        let (waiting, state) = (Arc::new(AtomicUsize::new(0)), Arc::new(Mutex::new(State::Starting)));
        let (left, now) = (waiting.clone(), state.clone());
        let thread = std::thread::spawn(move || {
            if let Some(t) = before {
                let _ = t.join();
            }
            let run = || -> Result<(), String> {
                let (mut sink, name) = open(way)?;
                *now.lock().unwrap() = State::On { name };
                while let Ok(job) = rx.recv() {
                    match job {
                        Job::Picture(p) => {
                            left.fetch_sub(1, Ordering::AcqRel);
                            let info = VideoInfo { width: p.width, height: p.height, aspect: (p.width, p.height), rate: (60_000, 1001) };
                            sink.video(&info, &p.data)?;
                        }
                        Job::Sound(s) => sink.audio(&s),
                    }
                }
                Ok(())
            };
            if let Err(e) = run() {
                eprintln!("{way:?}: {e}");
                *now.lock().unwrap() = State::Failed;
            }
        });
        Self { jobs, waiting, state, thread }
    }

    fn picture(&self, p: &Arc<Picture>) {
        if self.waiting.load(Ordering::Acquire) < PICTURES {
            self.waiting.fetch_add(1, Ordering::AcqRel);
            let _ = self.jobs.send(Job::Picture(p.clone()));
        }
    }
}

#[derive(Default)]
struct Slot {
    line: Option<Line>,
    /// 止めたあとの、片付けているスレッド
    ending: Option<JoinHandle<()>>,
}

impl Slot {
    fn set(&mut self, way: Way, on: bool) {
        if on && self.line.is_none() {
            self.line = Some(Line::start(way, self.ending.take()));
        } else if !on && let Some(l) = self.line.take() {
            // 送る側がいなくなると、スレッドは送り終えて終わる
            self.ending = Some(l.thread);
        }
    }

    fn state(&self) -> State {
        self.line.as_ref().map_or(State::Off, |l| l.state.lock().unwrap().clone())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Status {
    pub ndi: State,
    pub spout: State,
}

#[derive(Default)]
pub struct Outputs {
    ndi: Mutex<Slot>,
    spout: Mutex<Slot>,
    late: Mutex<VecDeque<f32>>,
    /// 絵を送ってくる画面がいる
    taken: AtomicBool,
}

impl Outputs {
    pub fn set(&self, ndi: bool, spout: bool) {
        self.ndi.lock().unwrap().set(Way::Ndi, ndi);
        self.spout.lock().unwrap().set(Way::Spout, spout);
    }

    /// 止めて、受け手から見えなくなるまで待つ
    pub fn close(&self) {
        self.set(false, false);
        for s in [&self.ndi, &self.spout] {
            if let Some(t) = s.lock().unwrap().ending.take() {
                let _ = t.join();
            }
        }
    }

    pub fn status(&self) -> Status {
        Status { ndi: self.ndi.lock().unwrap().state(), spout: self.spout.lock().unwrap().state() }
    }

    /// 絵を送る画面になる。先にほかの画面が送っていれば断る。違う大きさの絵が混ざらないように、1 つに絞る
    pub fn claim(&self) -> bool {
        !self.taken.swap(true, Ordering::AcqRel)
    }

    pub fn release(&self) {
        self.taken.store(false, Ordering::Release);
    }

    /// 画面から届いた 1 枚
    pub fn picture(&self, data: &[u8]) {
        let Some(p) = picture(data).map(Arc::new) else { return };
        for s in [&self.ndi, &self.spout] {
            if let Some(l) = &s.lock().unwrap().line {
                l.picture(&p);
            }
        }
    }

    /// 1 フィールドぶんの音。Spout2 は映像だけなので、NDI にだけ送る
    pub fn sound(&self, stereo: &[f32], gain: f32) {
        let ndi = self.ndi.lock().unwrap();
        let mut late = self.late.lock().unwrap();
        let Some(l) = &ndi.line else { return late.clear() };
        if late.is_empty() {
            late.resize(LAG * 2, 0.0);
        }
        late.extend(stereo.iter().map(|v| (v * gain).clamp(-1.0, 1.0)));
        let _ = l.jobs.send(Job::Sound(late.drain(..stereo.len()).collect()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 全部が同じ色の、詰めた絵
    fn packed(w: u16, h: u16, [y, u, v]: [u8; 3]) -> Vec<u8> {
        let (w8, h8) = (w as usize, h as usize);
        let mut b = [w.to_le_bytes(), h.to_le_bytes(), [0; 2], [0; 2]].concat();
        b.extend(vec![y; w8 * h8]);
        for _ in 0..h8 / 2 {
            b.extend([vec![u; w8 / 2], vec![v; w8 / 2]].concat());
        }
        b
    }

    #[test]
    fn only_whole_pictures_are_taken() {
        let mut b = packed(16, 6, [128, 128, 128]);
        let p = picture(&b).unwrap();
        assert_eq!((p.width, p.height, p.data.len()), (16, 6, 16 * 6 * 4));
        b.push(0);
        assert!(picture(&b).is_none() && picture(&[1]).is_none() && picture(&[0; 8]).is_none());
        assert!(picture(&packed(12, 6, [0; 3])).is_none());
    }

    #[test]
    fn colors_come_back() {
        // 白、黒、赤、緑、青を BT.709 の全域の YUV にした値
        for (yuv, rgb) in [([255, 128, 128], [255, 255, 255]), ([0, 128, 128], [0, 0, 0]), ([54, 99, 255], [255, 0, 0]), ([182, 30, 12], [0, 255, 0]), ([18, 255, 116], [0, 0, 255])] {
            let p = picture(&packed(8, 2, yuv)).unwrap();
            for px in p.data.chunks(4) {
                assert!(px[3] == 255 && px.iter().zip(rgb).all(|(a, b)| a.abs_diff(b) <= 2), "{px:?} {rgb:?}");
            }
        }
    }

    #[test]
    fn one_page_sends_at_a_time() {
        let o = Outputs::default();
        assert!(o.claim() && !o.claim());
        o.release();
        assert!(o.claim());
        assert_eq!(o.status(), Status { ndi: State::Off, spout: State::Off });
    }

    /// GPU が必要: Spout2 で送り、受け手に同じ絵が届く
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn spout_carries_the_picture() {
        use rarvs_livein::LiveSource;
        let o = Outputs::default();
        o.set(false, true);
        let t = std::time::Instant::now();
        let wait = || {
            assert!(t.elapsed().as_secs() < 10);
            std::thread::sleep(std::time::Duration::from_millis(16));
        };
        let name = loop {
            match o.status().spout {
                State::On { name } => break name,
                s => assert_ne!(s, State::Failed),
            }
            wait();
        };
        let data = packed(64, 32, [200, 128, 128]);
        // 最初の絵が届くまでは、開くテクスチャがない
        let mut rx = loop {
            o.picture(&data);
            if let Ok(rx) = rarvs_livein::spout::Receiver::open(&name) {
                break rx;
            }
            wait();
        };
        let f = loop {
            o.picture(&data);
            if let Some(f) = rx.latest().filter(|f| f.data.iter().any(|v| *v == 200)) {
                break f;
            }
            wait();
        };
        assert_eq!((f.width, f.height), (64, 32));
        o.close();
        assert!(!rarvs_livein::spout::list_senders().iter().any(|s| s.name == name));
    }
}
