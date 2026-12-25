use recam_core::engine::{OUTPUT_MARGIN, shared};
use recam_gmod::hook;
use std::sync::atomic::{AtomicPtr, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D9::*;
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExA, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW};
use windows::core::{Interface, PCSTR, s};

/// The hook looks for the device among the globals, as in the game.
static DEVICE: AtomicPtr<std::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());

unsafe fn target(device: &IDirect3DDevice9, w: u32, h: u32) -> IDirect3DSurface9 {
    let mut texture = None;
    unsafe {
        device
            .CreateTexture(w, h, 1, D3DUSAGE_RENDERTARGET as u32, D3DFMT_A8R8G8B8, D3DPOOL_DEFAULT, &mut texture, std::ptr::null_mut())
            .unwrap();
        texture.unwrap().GetSurfaceLevel(0).unwrap()
    }
}

pub fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    unsafe {
        let window =
            CreateWindowExA(WINDOW_EX_STYLE(0), s!("STATIC"), s!("recamcorder mock"), WS_OVERLAPPEDWINDOW, 0, 0, 640, 480, None, None, None, None)
                .unwrap();
        let mut present = D3DPRESENT_PARAMETERS {
            Windowed: true.into(),
            SwapEffect: D3DSWAPEFFECT_DISCARD,
            BackBufferWidth: 1920,
            BackBufferHeight: 1080,
            BackBufferFormat: D3DFMT_X8R8G8B8,
            hDeviceWindow: window,
            PresentationInterval: D3DPRESENT_INTERVAL_IMMEDIATE as u32,
            ..Default::default()
        };
        let flags = D3DCREATE_HARDWARE_VERTEXPROCESSING as u32;
        let device: IDirect3DDevice9 = if args.iter().any(|a| a == "ex") {
            let d3d = Direct3DCreate9Ex(D3D_SDK_VERSION).unwrap();
            let mut device = None;
            d3d.CreateDeviceEx(0, D3DDEVTYPE_HAL, HWND::default(), flags, &mut present, std::ptr::null_mut(), &mut device).unwrap();
            device.unwrap().cast().unwrap()
        } else {
            let d3d = Direct3DCreate9(D3D_SDK_VERSION).unwrap();
            let mut device = None;
            d3d.CreateDevice(0, D3DDEVTYPE_HAL, HWND::default(), flags, &mut present, &mut device).unwrap();
            device.unwrap()
        };
        DEVICE.store(device.as_raw(), Relaxed);
        std::hint::black_box(&DEVICE);
        let vtable: *const usize = *device.as_raw().cast();
        let owner = |address: usize| {
            use windows::Win32::System::LibraryLoader::*;
            let mut module = Default::default();
            let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
            let mut name = [0u8; 260];
            if GetModuleHandleExA(flags, PCSTR(address as *const u8), &mut module).is_err() {
                return "no module".to_string();
            }
            let n = GetModuleFileNameA(Some(module), &mut name) as usize;
            String::from_utf8_lossy(&name[..n]).into_owned()
        };
        println!("vtable in {}, QueryInterface in {}, SetRenderTarget in {}", owner(vtable as usize), owner(*vtable), owner(*vtable.add(37)));

        let found = Instant::now();
        hook::install(PCSTR::null()).unwrap();
        hook::install(PCSTR::null()).unwrap();
        println!("device found in {:.1} ms", found.elapsed().as_secs_f64() * 1e3);
        let shared = shared();
        shared.start();
        let (w, h) = shared.size();

        let run = |seconds: f32| {
            let screen = device.GetRenderTarget(0).unwrap();
            let input = target(&device, w, h);
            let output = target(&device, w + OUTPUT_MARGIN, h + OUTPUT_MARGIN);
            let started = Instant::now();
            let (mut frames, mut worst) = (0, Duration::ZERO);
            while started.elapsed().as_secs_f32() < seconds {
                let t = Instant::now();
                device.SetRenderTarget(0, &input).unwrap();
                // Colour bars, bright to dark.
                let bars = [0xffffffu32, 0xffff00, 0x00ffff, 0x00ff00, 0xff00ff, 0xff0000, 0x0000ff, 0x000000];
                for (i, &rgb) in bars.iter().enumerate() {
                    let (x0, x1) = (w as i32 * i as i32 / 8, w as i32 * (i as i32 + 1) / 8);
                    let rect = D3DRECT { x1: x0, y1: 0, x2: x1, y2: h as i32 };
                    device.Clear(1, &rect, D3DCLEAR_TARGET as u32, 0xff000000 | (rgb & 0xc0c0c0), 1.0, 0).unwrap();
                }
                device.SetRenderTarget(0, &output).unwrap();
                device.SetRenderTarget(0, &screen).unwrap();
                device.Present(std::ptr::null(), std::ptr::null(), HWND::default(), std::ptr::null()).unwrap();
                worst = worst.max(t.elapsed());
                frames += 1;
                // About 180 frames per second, like the game's fps_max.
                std::thread::sleep(Duration::from_micros(5500).saturating_sub(t.elapsed()));
            }
            println!("{frames} frames, slowest {:.2} ms", worst.as_secs_f64() * 1e3);
            output
        };
        let output = run(3.0);
        drop(output);

        // A resolution change must still be possible while the effect runs.
        present.BackBufferWidth = 1280;
        present.BackBufferHeight = 720;
        device.Reset(&mut present).expect("Reset");
        let output = run(3.0);

        let s = &shared.stats;
        println!(
            "captures {} uploads {} fields {} dropped {}",
            s.captures.load(Relaxed), s.uploads.load(Relaxed), s.fields.load(Relaxed), s.dropped_fields.load(Relaxed)
        );
        println!(
            "field {:.2} ms, capture {:.3} ms, upload {:.3} ms, error {:?}",
            s.field_us.load(Relaxed) as f64 / 1e3, s.capture_us.load(Relaxed) as f64 / 1e3, s.upload_us.load(Relaxed) as f64 / 1e3, shared.error()
        );

        let mut copy = None;
        device
            .CreateOffscreenPlainSurface(w + OUTPUT_MARGIN, h + OUTPUT_MARGIN, D3DFMT_A8R8G8B8, D3DPOOL_SYSTEMMEM, &mut copy, std::ptr::null_mut())
            .unwrap();
        let copy = copy.unwrap();
        device.GetRenderTargetData(&output, &copy).unwrap();
        let mut rect = D3DLOCKED_RECT::default();
        copy.LockRect(&mut rect, std::ptr::null(), D3DLOCK_READONLY as u32).unwrap();
        let picture = image::RgbImage::from_fn(w, h, |x, y| {
            let p = rect.pBits.cast::<u8>().offset(y as isize * rect.Pitch as isize + x as isize * 4);
            image::Rgb([*p.add(2), *p.add(1), *p])
        });
        copy.UnlockRect().unwrap();
        let mean = |bar: u32| -> [u32; 3] {
            let (x0, n) = (w * bar / 8 + w / 32, w / 16);
            let mut sum = [0u32; 3];
            for (x, y) in (x0..x0 + n).flat_map(|x| (100..300).map(move |y| (x, y))) {
                for c in 0..3 {
                    sum[c] += picture.get_pixel(x, y)[c] as u32;
                }
            }
            sum.map(|v| v / (n * 200))
        };
        println!("white {:?} green {:?} red {:?} blue {:?} black {:?}", mean(0), mean(3), mean(5), mean(6), mean(7));
        if let Some(path) = args.iter().find(|a| *a != "ex") {
            picture.save(path).unwrap();
        }
        let (green, red, blue) = (mean(3), mean(5), mean(6));
        assert!(green[1] > green[0] + 40 && red[0] > red[2] + 40 && blue[2] > blue[0] + 40, "colours are wrong");
        shared.stop();
        device.SetRenderTarget(0, &device.GetRenderTarget(0).unwrap()).unwrap();
    }
}
