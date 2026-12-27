//! Draws a picture through shaders/recam_motion*.hlsl on Direct3D 9, in the passes of
//! recam_motion.lua.
//!
//!   cargo run -p recam-gmod --example motion -- <in.png> <depth> <numbers> <out.png> [white]
//!
//! `depth` has one f32 for each pixel (view depth / 4000 units). Each line of
//! `numbers` is a pass with its 16 constants: `data` for each row, then `motion`.
//! `white` is Screen.w of recam_motion_blur.hlsl, below 0 for the light of glare and flare.

#[cfg(windows)]
fn main() {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
    use windows::Win32::Graphics::Direct3D9::*;
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExA, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW};
    use windows::core::s;

    const DATA: &str = include_str!("../shaders/recam_motion_data.hlsl");
    const MOTION: &str = include_str!("../shaders/recam_motion.hlsl");
    const TILE: &str = include_str!("../shaders/recam_motion_tile.hlsl");
    const BLUR: &str = include_str!("../shaders/recam_motion_blur.hlsl");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let white = args.get(4).map_or(0.0, |v| v.parse::<f32>().unwrap());
    let picture = image::open(&args[0]).unwrap().to_rgb8();
    let (w, h) = picture.dimensions();
    let depths = std::fs::read(&args[1]).unwrap();
    let numbers = std::fs::read_to_string(&args[2]).unwrap();

    unsafe {
        let window =
            CreateWindowExA(WINDOW_EX_STYLE(0), s!("STATIC"), s!("motion"), WS_OVERLAPPEDWINDOW, 0, 0, 64, 64, None, None, None, None).unwrap();
        let mut present = D3DPRESENT_PARAMETERS {
            Windowed: true.into(),
            SwapEffect: D3DSWAPEFFECT_DISCARD,
            hDeviceWindow: window,
            ..Default::default()
        };
        let mut device = None;
        Direct3DCreate9(D3D_SDK_VERSION)
            .unwrap()
            .CreateDevice(0, D3DDEVTYPE_HAL, HWND::default(), D3DCREATE_HARDWARE_VERTEXPROCESSING as u32, &mut present, &mut device)
            .unwrap();
        let device = device.unwrap();
        let texture = |target: bool, format, (w, h): (u32, u32)| {
            let (usage, pool) = if target { (D3DUSAGE_RENDERTARGET as u32, D3DPOOL_DEFAULT) } else { (0, D3DPOOL_MANAGED) };
            let mut texture = None;
            device.CreateTexture(w, h, 1, usage, format, pool, &mut texture, std::ptr::null_mut()).unwrap();
            texture.unwrap()
        };
        let load = |format, pixel: &dyn Fn(u32, u32) -> [u8; 4]| {
            let texture = texture(false, format, (w, h));
            let mut rect = D3DLOCKED_RECT::default();
            texture.LockRect(0, &mut rect, std::ptr::null(), 0).unwrap();
            for (x, y) in (0..h).flat_map(|y| (0..w).map(move |x| (x, y))) {
                let at = rect.pBits.cast::<u8>().offset(y as isize * rect.Pitch as isize + x as isize * 4);
                at.cast::<[u8; 4]>().write(pixel(x, y));
            }
            texture.UnlockRect(0).unwrap();
            texture
        };
        let input = load(D3DFMT_A8R8G8B8, &|x, y| {
            let p = picture.get_pixel(x, y);
            [p[2], p[1], p[0], 255]
        });
        let depth = load(D3DFMT_R32F, &|x, y| {
            let at = (y * w + x) as usize * 4;
            depths[at..at + 4].try_into().unwrap()
        });

        for index in 0..3 {
            let filter = if index == 0 { D3DTEXF_LINEAR } else { D3DTEXF_POINT };
            for (state, value) in [
                (D3DSAMP_MINFILTER, filter.0 as u32),
                (D3DSAMP_MAGFILTER, filter.0 as u32),
                (D3DSAMP_ADDRESSU, D3DTADDRESS_CLAMP.0 as u32),
                (D3DSAMP_ADDRESSV, D3DTADDRESS_CLAMP.0 as u32),
            ] {
                device.SetSamplerState(index, state, value).unwrap();
            }
        }
        device.SetRenderState(D3DRS_ZENABLE, 0).unwrap();
        device.SetRenderState(D3DRS_CULLMODE, D3DCULL_NONE.0 as u32).unwrap();
        device.SetFVF(D3DFVF_XYZRHW | D3DFVF_TEX1).unwrap();
        let draw = |source: &str, inputs: &[&IDirect3DTexture9], target: &IDirect3DTexture9, (w, h): (u32, u32), constants: &[f32], linear: bool| {
            let mut code = None;
            D3DCompile(source.as_ptr().cast(), source.len(), None, None, None, s!("main"), s!("ps_3_0"), 0, 0, &mut code, None).unwrap();
            let shader = device.CreatePixelShader(code.unwrap().GetBufferPointer().cast()).unwrap();
            device.SetRenderTarget(0, &target.GetSurfaceLevel(0).unwrap()).unwrap();
            device.SetPixelShader(&shader).unwrap();
            device.SetPixelShaderConstantF(0, constants.as_ptr(), constants.len() as u32 / 4).unwrap();
            for index in 0..3 {
                match inputs.get(index as usize) {
                    Some(&input) => device.SetTexture(index, input).unwrap(),
                    None => device.SetTexture(index, None).unwrap(),
                }
            }
            // The engine reads and writes linear light.
            device.SetSamplerState(0, D3DSAMP_SRGBTEXTURE, linear as u32).unwrap();
            device.SetRenderState(D3DRS_SRGBWRITEENABLE, linear as u32).unwrap();
            let (r, b) = (w as f32 - 0.5, h as f32 - 0.5);
            let quad: [[f32; 6]; 4] =
                [[-0.5, -0.5, 0.0, 1.0, 0.0, 0.0], [r, -0.5, 0.0, 1.0, 1.0, 0.0], [-0.5, b, 0.0, 1.0, 0.0, 1.0], [r, b, 0.0, 1.0, 1.0, 1.0]];
            device.BeginScene().unwrap();
            device.DrawPrimitiveUP(D3DPT_TRIANGLESTRIP, 2, quad.as_ptr().cast(), 24).unwrap();
            device.EndScene().unwrap();
        };
        const OBJECTS: (u32, u32) = (4, 16);
        const TILES: (u32, u32) = (40, 24);
        let aspect = w as f32 / h as f32;
        let float = |size| texture(true, D3DFMT_A16B16G16R16F, size);
        let (objects, ways, tiles, longest) = (float(OBJECTS), float((w, h)), float(TILES), float(TILES));
        for line in numbers.lines() {
            let (name, values) = line.split_once(' ').unwrap();
            let values: Vec<f32> = values.split_whitespace().map(|v| v.parse().unwrap()).collect();
            match name {
                "data" => draw(DATA, &[], &objects, OBJECTS, &values, false),
                _ => draw(MOTION, &[&depth, &objects], &ways, (w, h), &values, false),
            }
        }
        draw(TILE, &[&ways], &tiles, TILES, &[0.0, aspect, 0.0, 0.0], false);
        draw(TILE, &[&tiles], &longest, TILES, &[1.0, aspect, 0.0, 0.0], false);
        let output = texture(true, D3DFMT_A8R8G8B8, (w, h));
        draw(BLUR, &[&input, &ways, &longest], &output, (w, h), &[1.0 / w as f32, 1.0 / h as f32, aspect, white], true);

        let mut copy = None;
        device.CreateOffscreenPlainSurface(w, h, D3DFMT_A8R8G8B8, D3DPOOL_SYSTEMMEM, &mut copy, std::ptr::null_mut()).unwrap();
        let copy = copy.unwrap();
        device.GetRenderTargetData(&output.GetSurfaceLevel(0).unwrap(), &copy).unwrap();
        let mut rect = D3DLOCKED_RECT::default();
        copy.LockRect(&mut rect, std::ptr::null(), D3DLOCK_READONLY as u32).unwrap();
        image::RgbImage::from_fn(w, h, |x, y| {
            let p = rect.pBits.cast::<u8>().offset(y as isize * rect.Pitch as isize + x as isize * 4);
            image::Rgb([*p.add(2), *p.add(1), *p])
        })
        .save(&args[3])
        .unwrap();
        copy.UnlockRect().unwrap();
    }
}

#[cfg(not(windows))]
fn main() {}
