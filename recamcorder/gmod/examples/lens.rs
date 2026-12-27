//! Draws a picture through shaders/recam_lens.hlsl on Direct3D 9, as the game does.
//! With noise (by day, or of night vision) the filmed part is then shrunk in the
//! steps of recam.lua and goes through recam_noise.hlsl, which gives the 754x480
//! picture for the tape. Night vision expects a picture that already looks like it.
//!
//!   cargo run -p recam-gmod --example lens -- <in.png> <out.png> [distortion vignette gain noise smear digital filmed night glare blur corner threshold length blades room flare dirt axis_x axis_y zoom sun_x sun_y sun iris knee]
//!
//! `blur` is the radius of recam_focus.hlsl, the same everywhere, in screen widths,
//! `corner` where the lens cuts the corners of the iris, and `blades` their number.
//! `room` is for a picture drawn darker by that factor, with the light above white;
//! `gain` is part of it then, and says what the white of the game became.
//! `knee` is that of recam_glow.hlsl and recam_flare.hlsl.
//! `flare` to `sun` are for recam_flare.hlsl and recam_dirt.hlsl; `iris` is how far it is open for them.

#[cfg(windows)]
fn main() {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
    use windows::Win32::Graphics::Direct3D9::*;
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExA, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW};
    use windows::core::s;

    const LENS: &str = include_str!("../shaders/recam_lens.hlsl");
    const FOCUS: &str = include_str!("../shaders/recam_focus.hlsl");
    const GLOW: &str = include_str!("../shaders/recam_glow.hlsl");
    const FLARE: &str = include_str!("../shaders/recam_flare.hlsl");
    const DIRT: &str = include_str!("../shaders/recam_dirt.hlsl");
    const DIRT_VTF: &[u8] = include_bytes!("../addon/materials/recamcorder/dirt.vtf");
    const NOISE: &str = include_str!("../shaders/recam_noise.hlsl");
    const COPY: &str = "sampler P : register(s0); float4 C : register(c0);
        float4 main(float2 uv : TEXCOORD0) : COLOR { return tex2Dlod(P, float4(lerp(C.x, C.y, uv.x), uv.y, 0, 0)); }";
    const TAPE: (u32, u32) = (754, 480);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let picture = image::open(&args[0]).unwrap().to_rgb8();
    let (w, h) = picture.dimensions();
    let mut v = [0.07f32, 0.3, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0, 0.0, 1.16, 0.9, 0.2, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.7];
    for (value, text) in v.iter_mut().zip(&args[2..]) {
        *value = text.parse().unwrap();
    }
    let room = v[14] > 0.0;
    // As White and WhiteScale in recam_focus.lua.
    let (gain, white) = if room { (1.0, v[2].clamp(0.6, 1.0)) } else { (v[2], 1.0) };
    let scale = v[14] / white;
    let lens = [v[0], v[1], gain, white, v[8], v[12], v[4], v[5], v[6], v[6] * w as f32 / h as f32, v[11], v[14]];

    unsafe {
        let window =
            CreateWindowExA(WINDOW_EX_STYLE(0), s!("STATIC"), s!("lens"), WS_OVERLAPPEDWINDOW, 0, 0, 64, 64, None, None, None, None).unwrap();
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
        let surface = |pool_texture: bool, (w, h): (u32, u32)| {
            let (usage, pool) = if pool_texture { (0, D3DPOOL_MANAGED) } else { (D3DUSAGE_RENDERTARGET as u32, D3DPOOL_DEFAULT) };
            let mut texture = None;
            device.CreateTexture(w, h, 1, usage, D3DFMT_A8R8G8B8, pool, &mut texture, std::ptr::null_mut()).unwrap();
            texture.unwrap()
        };
        let input = surface(true, (w, h));
        let mut rect = D3DLOCKED_RECT::default();
        input.LockRect(0, &mut rect, std::ptr::null(), 0).unwrap();
        for (x, y, p) in picture.enumerate_pixels() {
            let at = rect.pBits.cast::<u8>().offset(y as isize * rect.Pitch as isize + x as isize * 4);
            at.cast::<[u8; 4]>().write([p[2], p[1], p[0], 255]);
        }
        input.UnlockRect(0).unwrap();

        for (state, value) in [
            // The engine reads and writes linear light.
            (D3DSAMP_SRGBTEXTURE, 1),
            (D3DSAMP_MINFILTER, D3DTEXF_LINEAR.0 as u32),
            (D3DSAMP_MAGFILTER, D3DTEXF_LINEAR.0 as u32),
            (D3DSAMP_ADDRESSU, D3DTADDRESS_CLAMP.0 as u32),
            (D3DSAMP_ADDRESSV, D3DTADDRESS_CLAMP.0 as u32),
        ] {
            device.SetSamplerState(0, state, value).unwrap();
            device.SetSamplerState(1, state, value).unwrap();
        }
        device.SetRenderState(D3DRS_SRGBWRITEENABLE, 1).unwrap();
        device.SetRenderState(D3DRS_ZENABLE, 0).unwrap();
        device.SetRenderState(D3DRS_CULLMODE, D3DCULL_NONE.0 as u32).unwrap();
        device.SetFVF(D3DFVF_XYZRHW | D3DFVF_TEX1).unwrap();
        let draw = |source: &str, input: &IDirect3DTexture9, second: &IDirect3DTexture9, (w, h): (u32, u32), constants: &[f32]| {
            let mut code = None;
            D3DCompile(source.as_ptr().cast(), source.len(), None, None, None, s!("main"), s!("ps_3_0"), 0, 0, &mut code, None).unwrap();
            let shader = device.CreatePixelShader(code.unwrap().GetBufferPointer().cast()).unwrap();
            let output = surface(false, (w, h));
            device.SetRenderTarget(0, &output.GetSurfaceLevel(0).unwrap()).unwrap();
            device.SetPixelShader(&shader).unwrap();
            device.SetPixelShaderConstantF(0, constants.as_ptr(), constants.len() as u32 / 4).unwrap();
            device.SetTexture(0, input).unwrap();
            device.SetTexture(1, second).unwrap();
            let (r, b) = (w as f32 - 0.5, h as f32 - 0.5);
            let quad: [[f32; 6]; 4] =
                [[-0.5, -0.5, 0.0, 1.0, 0.0, 0.0], [r, -0.5, 0.0, 1.0, 1.0, 0.0], [-0.5, b, 0.0, 1.0, 0.0, 1.0], [r, b, 0.0, 1.0, 1.0, 1.0]];
            device.BeginScene().unwrap();
            device.DrawPrimitiveUP(D3DPT_TRIANGLESTRIP, 2, quad.as_ptr().cast(), 24).unwrap();
            device.EndScene().unwrap();
            output
        };
        let mut input = input;
        let half = std::f32::consts::PI / v[13];
        if v[9] > 0.0 {
            // As Blades in recam_focus.lua.
            let area: f32 = (0..64)
                .map(|i| {
                    let (y, x) = (std::f32::consts::TAU * i as f32 / 64.0).sin_cos();
                    let edge = if v[13] > 2.0 {
                        1.0 / ((i as f32 + 0.5) / 64.0 * half).cos()
                    } else {
                        (1.0 / (x.abs() + y.abs() / 1.27)).min(0.8 / (-x).max(0.001))
                    };
                    edge.min(v[10]).powi(2) / 64.0
                })
                .sum();
            let size = 1.0 / area.sqrt();
            let focus = [1000.0, 1e6, v[9], 1.0, w as f32 / h as f32, 1.0 / w as f32, 0.0, v[10], size, v[13], scale, 0.0];
            input = draw(FOCUS, &input, &input, (w, h), &focus);
        }
        let mut small = [0.0; 12];
        small[8] = v[24];
        (small[0], small[1], small[3]) = (160.0, 120.0, w as f32 / h as f32);
        small[7] = scale;
        if v[13] > 2.0 {
            // As GlareShape in recam_focus.lua.
            let soft = 0.56 * ((v[10] - 1.0) / (1.0 / half.cos() - 1.0)).clamp(0.0, 1.0);
            let side = |i: i32| 1.0 + (((i as f32 + 0.5) / 64.0 * half).cos() / half.cos() - 1.0) * soft;
            let area: f32 = (0..64).map(|i| side(i).powi(-2) / 64.0).sum();
            (small[4], small[5], small[6]) = (v[13], soft, 8.6 / area.sqrt());
        }
        let glow = draw(GLOW, &input, &input, (160, 120), &small);
        small[2] = 1.0;
        let glow = draw(GLOW, &glow, &glow, (160, 120), &small);

        // As DrawFlare in recam_focus.lua.
        let (aspect, white) = (w as f32 / h as f32, if room { scale } else { 1.0 });
        let mut texture = None;
        device.CreateTexture(512, 512, 10, 0, D3DFMT_A8R8G8B8, D3DPOOL_MANAGED, &mut texture, std::ptr::null_mut()).unwrap();
        let pattern: IDirect3DTexture9 = texture.unwrap();
        let mut end = DIRT_VTF.len();
        for level in 0..10u32 {
            let side = 512usize >> level;
            let bytes = &DIRT_VTF[end - side * side * 4..end];
            end -= bytes.len();
            pattern.LockRect(level, &mut rect, std::ptr::null(), 0).unwrap();
            for (y, row) in bytes.chunks_exact(side * 4).enumerate() {
                std::ptr::copy_nonoverlapping(row.as_ptr(), rect.pBits.cast::<u8>().offset(y as isize * rect.Pitch as isize), row.len());
            }
            pattern.UnlockRect(level).unwrap();
        }
        assert_eq!(end, 80);
        let linear = |on: bool| {
            device.SetSamplerState(0, D3DSAMP_SRGBTEXTURE, !on as u32).unwrap();
            device.SetSamplerState(0, D3DSAMP_MIPFILTER, if on { D3DTEXF_LINEAR.0 } else { D3DTEXF_NONE.0 } as u32).unwrap();
            for state in [D3DSAMP_ADDRESSU, D3DSAMP_ADDRESSV] {
                device.SetSamplerState(0, state, if on { D3DTADDRESS_WRAP.0 } else { D3DTADDRESS_CLAMP.0 } as u32).unwrap();
            }
            device.SetRenderState(D3DRS_SRGBWRITEENABLE, !on as u32).unwrap();
        };
        linear(true);
        let dirt = draw(DIRT, &pattern, &pattern, (320, 240), &[v[16], aspect, 1.0 / v[19], 0.1 * v[23] * v[19], v[17], v[18], 0.0, 0.0]);
        linear(false);
        let mut flare = input.clone();
        for (pass, size) in [(0.0, (160, 120)), (1.0, (160, 120)), (2.0, (320, 240))] {
            device.SetSamplerState(1, D3DSAMP_SRGBTEXTURE, 0).unwrap();
            let constants = [
                [size.0 as f32, size.1 as f32, pass, aspect],
                [v[13], v[10], 8.5 * (0.4 + 0.6 * v[23]), white],
                [v[17], v[18], v[15], (v[16] > 0.0) as u8 as f32],
                [v[20], v[21], v[22], v[24]],
            ];
            flare = draw(FLARE, &flare, &dirt, size, constants.as_flattened());
        }
        device.SetSamplerState(1, D3DSAMP_SRGBTEXTURE, 1).unwrap();
        for (stage, texture, srgb) in [(2, &flare, 1), (3, &dirt, 0)] {
            device.SetTexture(stage, texture).unwrap();
            for (state, value) in [
                (D3DSAMP_SRGBTEXTURE, srgb),
                (D3DSAMP_MINFILTER, D3DTEXF_LINEAR.0 as u32),
                (D3DSAMP_MAGFILTER, D3DTEXF_LINEAR.0 as u32),
                (D3DSAMP_ADDRESSU, D3DTADDRESS_CLAMP.0 as u32),
                (D3DSAMP_ADDRESSV, D3DTADDRESS_CLAMP.0 as u32),
            ] {
                device.SetSamplerState(stage, state, value).unwrap();
            }
        }
        let lens = [&lens[..], &[1.0, 1.0, 0.0, 0.0]].concat();
        let (mut output, mut w, mut h) = (draw(LENS, &input, &glow, (w, h), &lens), w, h);
        if v[3] > 0.0 || v[7] > 0.0 {
            let (mut left, mut right) = ((1.0 - v[6]) / 2.0, (1.0 + v[6]) / 2.0);
            if w as f32 * v[6] > TAPE.0 as f32 * 1.5 {
                output = draw(COPY, &output, &output, (TAPE.0 * 2, TAPE.1 * 2), &[left, right, 0.0, 0.0]);
                (left, right) = (0.0, 1.0);
            }
            (w, h) = TAPE;
            output = draw(NOISE, &output, &output, TAPE, &[0.37, 0.71, v[3], v[7], w as f32, h as f32, left, right, 2.4, 60.0, 0.17, 0.0]);
        }
        let output = output.GetSurfaceLevel(0).unwrap();

        let mut copy = None;
        device.CreateOffscreenPlainSurface(w, h, D3DFMT_A8R8G8B8, D3DPOOL_SYSTEMMEM, &mut copy, std::ptr::null_mut()).unwrap();
        let copy = copy.unwrap();
        device.GetRenderTargetData(&output, &copy).unwrap();
        copy.LockRect(&mut rect, std::ptr::null(), D3DLOCK_READONLY as u32).unwrap();
        image::RgbImage::from_fn(w, h, |x, y| {
            let p = rect.pBits.cast::<u8>().offset(y as isize * rect.Pitch as isize + x as isize * 4);
            image::Rgb([*p.add(2), *p.add(1), *p])
        })
        .save(&args[1])
        .unwrap();
        copy.UnlockRect().unwrap();
    }
}

#[cfg(not(windows))]
fn main() {}
