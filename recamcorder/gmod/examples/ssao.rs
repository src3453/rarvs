//! Draws a picture through shaders/recam_ssao*.hlsl on Direct3D 9, in the passes of
//! recam_ssao.lua, and prints how long the graphics card takes.
//!
//!   cargo run -p recam-gmod --example ssao -- <in.png> <depth> <out.png> <fov> [ao light radius light_radius full show]
//!
//! `depth` has one f32 for each pixel (view depth / 4000 units), `fov` is horizontal.
//! `ao` and `light` are strengths, 1 = as it is; `full` 0 searches at half size.
//! `show` 1 gives only the shade, 2 only the light.

#[cfg(windows)]
fn main() {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
    use windows::Win32::Graphics::Direct3D9::*;
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExA, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW};
    use windows::core::s;

    const NORMAL: &str = include_str!("../shaders/recam_ssao_normal.hlsl");
    const SEARCH: &str = include_str!("../shaders/recam_ssao.hlsl");
    const BLUR: &str = include_str!("../shaders/recam_ssao_blur.hlsl");
    const MIX: &str = include_str!("../shaders/recam_ssao_mix.hlsl");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let picture = image::open(&args[0]).unwrap().to_rgb8();
    let (w, h) = picture.dimensions();
    let depths = std::fs::read(&args[1]).unwrap();
    // Strength of both, how far they look, full size, what to show.
    let mut v = [1.0f32, 1.0, 48.0, 160.0, 1.0, 0.0];
    for (value, text) in v.iter_mut().zip(&args[4..]) {
        *value = text.parse().unwrap();
    }

    unsafe {
        let window =
            CreateWindowExA(WINDOW_EX_STYLE(0), s!("STATIC"), s!("ssao"), WS_OVERLAPPEDWINDOW, 0, 0, 64, 64, None, None, None, None).unwrap();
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

        for index in 0..4 {
            // The engine mixes neighbours everywhere, also in the depth.
            let filter = D3DTEXF_LINEAR;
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
        let compile = |source: &str, light: bool| {
            let (entry, mut code) = (if light { s!("light") } else { s!("main") }, None);
            D3DCompile(source.as_ptr().cast(), source.len(), None, None, None, entry, s!("ps_3_0"), 1 << 15, 0, &mut code, None).unwrap();
            device.CreatePixelShader(code.unwrap().GetBufferPointer().cast()).unwrap()
        };
        let (normal, seen, light, blur, mix) =
            (compile(NORMAL, false), compile(SEARCH, false), compile(SEARCH, true), compile(BLUR, false), compile(MIX, false));
        // `linear` marks the input that is a picture; the engine reads and writes linear light.
        let draw = |shader: &IDirect3DPixelShader9,
                    inputs: &[&IDirect3DTexture9],
                    target: &IDirect3DTexture9,
                    (w, h): (u32, u32),
                    constants: &[[f32; 4]],
                    picture: bool,
                    write: bool| {
            device.SetRenderTarget(0, &target.GetSurfaceLevel(0).unwrap()).unwrap();
            device.SetPixelShader(shader).unwrap();
            device.SetPixelShaderConstantF(0, constants.as_flattened().as_ptr(), constants.len() as u32).unwrap();
            for index in 0..4 {
                match inputs.get(index as usize) {
                    Some(&input) => device.SetTexture(index, input).unwrap(),
                    None => device.SetTexture(index, None).unwrap(),
                }
            }
            device.SetSamplerState(0, D3DSAMP_SRGBTEXTURE, picture as u32).unwrap();
            device.SetRenderState(D3DRS_SRGBWRITEENABLE, write as u32).unwrap();
            let (r, b) = (w as f32 - 0.5, h as f32 - 0.5);
            let quad: [[f32; 6]; 4] =
                [[-0.5, -0.5, 0.0, 1.0, 0.0, 0.0], [r, -0.5, 0.0, 1.0, 1.0, 0.0], [-0.5, b, 0.0, 1.0, 0.0, 1.0], [r, b, 0.0, 1.0, 1.0, 1.0]];
            device.BeginScene().unwrap();
            device.DrawPrimitiveUP(D3DPT_TRIANGLESTRIP, 2, quad.as_ptr().cast(), 24).unwrap();
            device.EndScene().unwrap();
        };
        let float = |size| texture(true, D3DFMT_A16B16G16R16F, size);
        let part = if v[4] > 0.0 { 1 } else { 2 };
        let (all, small, half) = ((w, h), (w / part, h / part), (w / 2, h / 2));
        let (normals, found, shade) = (float(all), float(small), float(all));
        let (shining, once, twice) = (float(half), float(all), float(all));
        let output = texture(true, D3DFMT_A8R8G8B8, all);
        let right = (args[3].parse::<f32>().unwrap().to_radians() / 2.0).tan();
        let view = [1.0 / w as f32, 1.0 / h as f32, right, right * h as f32 / w as f32];
        let grid = |(w, h): (u32, u32), step: f32| [1.0 / w as f32, 1.0 / h as f32, step, 0.0];
        let frame = || {
            draw(&normal, &[&depth], &normals, all, &[view], false, false);
            draw(&seen, &[&input, &depth, &normals], &found, small, &[view, [v[2], 0.25, 0.0, 0.0]], true, false);
            draw(&blur, &[&found, &depth, &normals], &shade, all, &[view, grid(small, 1.0)], false, false);
            if v[1] > 0.0 {
                draw(&light, &[&input, &depth, &normals], &shining, half, &[view, [v[3], 0.5, 0.0, 0.0]], true, false);
                draw(&blur, &[&shining, &depth, &normals], &once, all, &[view, grid(half, 1.0)], false, false);
                draw(&blur, &[&once, &depth, &normals], &twice, all, &[view, grid(all, 4.0)], false, false);
            }
            draw(&mix, &[&input, &shade, &twice, &depth], &output, all, &[[v[0], v[1], v[5], 0.0], [0.0; 4]], true, true);
        };
        // Waits until the card is done.
        let finish = || {
            let query = device.CreateQuery(D3DQUERYTYPE_EVENT).unwrap();
            query.Issue(D3DISSUE_END).unwrap();
            let mut done = 0u32;
            while done == 0 {
                query.GetData((&raw mut done).cast(), 4, D3DGETDATA_FLUSH as u32).unwrap();
            }
        };
        frame();
        finish();
        let start = std::time::Instant::now();
        for _ in 0..100 {
            frame();
        }
        finish();
        println!("{w}x{h}: {:.2} ms", start.elapsed().as_secs_f64() * 10.0);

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
        .save(&args[2])
        .unwrap();
        copy.UnlockRect().unwrap();
    }
}

#[cfg(not(windows))]
fn main() {}
