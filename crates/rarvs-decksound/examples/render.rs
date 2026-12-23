//! ひととおりの操作の動作音を WAV に書き出す。
//!
//! `cargo run --release -p rarvs-decksound --example render -- <出力.wav>`

use rarvs_decksound::assets::Assets;
use rarvs_decksound::deck::{DeckSound, DeckState, Mechanism, seconds_to_settle};
use rarvs_decksound::layers::Motion;
use rarvs_decksound::{SAMPLE_RATE, wav};

fn main() -> Result<(), String> {
    use Mechanism::*;
    let path = std::env::args().nth(1).ok_or("引数: <出力.wav>")?;
    // (動作, カセット, 秒)。装填待ちは単発が終わるまで
    let plan = [
        (Empty, 0, 0.5), (Loading, 1, 0.0), (Play, 1, 6.0), (Cue, 1, 5.0), (Play, 1, 4.0), (Review, 1, 5.0), (Still, 1, 4.0),
        (Play, 1, 3.0), (Stop, 1, 3.0), (Loading, 1, 0.0), (Play, 1, 4.0), (Loading, 2, 0.0), (Play, 2, 4.0), (Empty, 0, 4.0),
    ];
    let mut sound = DeckSound::new(Assets::get(), 1);
    let (mut out, mut velocity, mut last) = (Vec::new(), 0.0f32, DeckState::EMPTY);
    for (mechanism, tape, seconds) in plan {
        let target = match mechanism {
            Play => 1.0,
            Cue => 9.0,
            Review => -9.0,
            _ => 0.0,
        };
        let mut state = DeckState { mechanism, tape, gain: 1.0, ..DeckState::EMPTY };
        let seconds = if mechanism == Loading { seconds_to_settle(&last, &state) } else { seconds };
        println!("{:5.1} 秒: {mechanism:?}", out.len() as f32 / SAMPLE_RATE as f32);
        for _ in 0..(seconds * SAMPLE_RATE as f32 / 64.0) as usize {
            velocity += (target - velocity) * 0.007;
            state.motion = Motion { drum: mechanism.threaded(), velocity, ..Motion::STOPPED };
            sound.set_state(state);
            let mut block = [0.0; 64];
            sound.render(&mut block);
            out.extend(block);
        }
        last = state;
    }
    std::fs::write(path, wav::encode(&out)).map_err(|e| e.to_string())
}
