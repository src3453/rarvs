//! Stands in for the game's sound: like the Source engine it keeps a looping
//! DirectSound buffer filled 0.1 s ahead, next to BASS playing a music file.
//! The hook goes in while the sound is playing. Saves what the microphone
//! heard and made of it.
//!
//!   cargo run -p recam-gmod --example mock_audio --features tap --profile gmod -- <output folder> [<bass.dll> <music file>]

#[cfg(windows)]
fn main() {
    use recam_gmod::audio;
    use recam_core::mic::MicInput;
    use std::f32::consts::TAU;
    use std::sync::atomic::Ordering::Relaxed;
    use std::time::{Duration, Instant};
    use windows::Win32::Media::Audio::DirectSound::*;
    use windows::Win32::Media::Audio::WAVEFORMATEX;
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};
    use windows::Win32::UI::WindowsAndMessaging::GetDesktopWindow;
    use windows::core::{PCSTR, s};

    const FRAMES: usize = 32768;
    const VOLUME: f32 = 0.1;
    let folder = std::path::PathBuf::from(std::env::args().nth(1).expect("output folder"));
    unsafe {
        let mut sound = None;
        DirectSoundCreate(None, &mut sound, None).unwrap();
        let sound = sound.unwrap();
        sound.SetCooperativeLevel(GetDesktopWindow(), DSSCL_PRIORITY).unwrap();
        let format =
            WAVEFORMATEX { wFormatTag: 1, nChannels: 2, nSamplesPerSec: 44100, nAvgBytesPerSec: 176400, nBlockAlign: 4, wBitsPerSample: 16, cbSize: 0 };
        let desc = DSBUFFERDESC {
            dwSize: std::mem::size_of::<DSBUFFERDESC>() as u32,
            dwFlags: DSBCAPS_GLOBALFOCUS | DSBCAPS_GETCURRENTPOSITION2,
            dwBufferBytes: FRAMES as u32 * 4,
            lpwfxFormat: &format as *const _ as *mut _,
            ..Default::default()
        };
        let mut buffer = None;
        sound.CreateSoundBuffer(&desc, &mut buffer, None).unwrap();
        let buffer = buffer.unwrap();
        // Runs `f` on the locked ring, as the engine does.
        let ring = |f: &mut dyn FnMut(&mut [i16])| {
            let (mut p, mut n, mut p2, mut n2) = (std::ptr::null_mut(), 0, std::ptr::null_mut(), 0);
            buffer.Lock(0, FRAMES as u32 * 4, &mut p, &mut n, Some(&mut p2), Some(&mut n2), 0).unwrap();
            f(std::slice::from_raw_parts_mut(p.cast::<i16>(), n as usize / 2));
            buffer.Unlock(p, n, Some(p2), n2).unwrap();
        };
        ring(&mut |r| r.fill(0));
        buffer.Play(0, 0, DSBPLAY_LOOPING).unwrap();

        // The game's own BASS, as used by sound.PlayFile.
        let args: Vec<String> = std::env::args().skip(2).collect();
        if let [dll, music] = &args[..] {
            let module = LoadLibraryA(PCSTR(format!("{dll}\0").as_ptr())).unwrap();
            type Init = unsafe extern "system" fn(i32, u32, u32, usize, usize) -> i32;
            type Create = unsafe extern "system" fn(i32, *const u8, u64, u64, u32) -> u32;
            type Play = unsafe extern "system" fn(u32, i32) -> i32;
            let init: Init = std::mem::transmute(GetProcAddress(module, s!("BASS_Init")).unwrap());
            let create: Create = std::mem::transmute(GetProcAddress(module, s!("BASS_StreamCreateFile")).unwrap());
            let play: Play = std::mem::transmute(GetProcAddress(module, s!("BASS_ChannelPlay")).unwrap());
            let started = init(-1, 44100, 0, 0, 0);
            let stream = create(0, format!("{music}\0").as_ptr(), 0, 0, 0);
            println!("BASS: init {started}, stream {stream:x}, play {}", play(stream, 0));
        }

        let started = Instant::now();
        let (mut painted, mut wraps, mut last) = (0usize, 0usize, 0u32);
        let (mut installed, mut late, mut knocked, mut reported) = (false, 0, false, false);
        while started.elapsed() < Duration::from_millis(4800) {
            let t = started.elapsed().as_secs_f32();
            if t > 0.5 && !installed {
                audio::install().unwrap();
                audio::install().unwrap();
                audio::set_tape(Some(Default::default()));
                installed = true;
            }
            // On from 1.0 s, wind from 2.5 to 3.5 s, silent (paused) after 4 s.
            if (1.0..4.0).contains(&t) {
                let windy = (2.5..3.5).contains(&t);
                let bump = if windy && !knocked { 0.5 } else { 0.0 };
                knocked |= windy;
                audio::set_input(Some((VOLUME, MicInput { wind_mps: if windy { 6.0 } else { 0.0 }, motor: 0.0, bump })));
            }
            if t > 3.0 && !reported {
                println!("streams (processed, left alone): {:?}", audio::streams());
                reported = true;
            }
            let mut position = 0;
            buffer.GetCurrentPosition(Some(&mut position), None).unwrap();
            wraps += (position < last) as usize;
            last = position;
            let now = wraps * FRAMES + position as usize / 4;
            late += (painted < now) as u32;
            painted = painted.max(now);
            let end = now + 4410;
            ring(&mut |r| {
                for i in painted..end {
                    let v = 0.2 * VOLUME * (TAU * 440.0 * i as f32 / 44100.0).sin();
                    r[i % FRAMES * 2..][..2].fill((v * 32767.0) as i16);
                }
            });
            painted = end;
            std::thread::sleep(Duration::from_millis(7));
        }
        buffer.Stop().unwrap();
        println!("late writes: {late}");
        println!("time per block: {} us, blocks processed: {}", audio::BLOCK_US.load(Relaxed), audio::BLOCKS.load(Relaxed));
        let tap = audio::TAP.lock().unwrap();
        println!("captured {:.2} s", tap.0.len() as f32 / 48000.0);
        let others = audio::TAP_OTHERS.lock().unwrap();
        println!("other streams: {} samples", others.0.len());
        for (name, data) in [
            ("dry.f32", &tap.0),
            ("tape.f32", &tap.1),
            ("others_dry.f32", &others.0),
            ("others_tape.f32", &others.1),
        ] {
            std::fs::write(folder.join(name), data.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>()).unwrap();
        }
    }
}

#[cfg(not(windows))]
fn main() {}
