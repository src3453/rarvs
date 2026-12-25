//! 磁気テープの GPU 版 (tape/gpu.rs) と CPU 版 (TapeSim) を比べる。
//!
//! GPU のエンコーダが書いたコンポジット信号をフィールドごとに読み戻し、同じ信号を CPU の TapeSim に通して、
//! GPU のテープが書き換えた信号と比べる。乱数は同じ並びになるが、GPU の exp/sin・FMA の差で値がわずかにずれ、
//! ベアディング (しきい値と乱数で始まる) の始まりがまれに入れ替わるので、誤差の平均と大きくずれたサンプルの割合で判定する。
//! GPU が無い環境ではスキップする。

use rarvs_composite::gpu::reference::test_pattern;
use rarvs_composite::{CompositeParams, GpuComposite, GpuContext, wgpu};
use rarvs_ntsc::Field;
use rarvs_ntsc::TvStandard;
use rarvs_ntsc::params::{DecoderParams, EncoderParams, EqBand, EqKind, TapeParams, TransportParams};
use rarvs_ntsc::tape::TapeSim;
use rarvs_ntsc::tape::gpu::GpuTape;

fn read_buffer(gpu: &GpuContext, buffer: &wgpu::Buffer) -> Vec<f32> {
    let size = buffer.size();
    let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut cmd = gpu.device.create_command_encoder(&Default::default());
    cmd.copy_buffer_to_buffer(buffer, 0, &staging, 0, size);
    gpu.queue.submit([cmd.finish()]);
    let slice = staging.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let data = bytemuck::cast_slice(&slice.get_mapped_range().unwrap()).to_vec();
    staging.unmap();
    data
}

fn compare(standard: TvStandard, tp: &TapeParams, tr: &TransportParams, fields: u64) -> Option<(f32, f32)> {
    let gpu = match GpuContext::new() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("skipping GPU tape comparison: {e}");
            return None;
        }
    };
    let s = standard.spec();
    let (w, h) = s.image_size();
    let params = CompositeParams::new(standard, &EncoderParams::default(), &DecoderParams::default());
    let mut composite = GpuComposite::new(&gpu, standard, params);
    let rgba: Vec<f32> = test_pattern(w, h).iter().flat_map(|c| [c[0], c[1], c[2], 1.0]).collect();
    composite.upload_input(&gpu, &rgba, w as u32, h as u32);
    let mut tape = GpuTape::new(&gpu, &composite, s);
    let mut sim = TapeSim::new(s);
    let seed = 7;
    let n = s.raster_lines * s.line_samples;
    let size = (n * 4) as u64;
    let copy = |label| {
        gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        })
    };
    let (before, after) = (copy("before"), copy("after"));

    let (mut sum, mut count, mut outliers) = (0f64, 0usize, 0usize);
    for index in 0..fields {
        let signal = composite.signal_buffer().clone();
        let mut hook = |gpu: &GpuContext, cmd: &mut wgpu::CommandEncoder, index: u64| {
            cmd.copy_buffer_to_buffer(&signal, 0, &before, 0, size);
            tape.encode(gpu, cmd, index, tp, tr, seed);
            cmd.copy_buffer_to_buffer(&signal, 0, &after, 0, size);
        };
        composite.run_fields(&gpu, 1, None, Some(&mut hook));
        let input = read_buffer(&gpu, &before);
        let want_gpu = read_buffer(&gpu, &after);

        let mut field = Field::new(s);
        field.set_index(index);
        field.data.copy_from_slice(&input);
        sim.process(&mut field, tp, tr, seed);
        for (a, b) in field.data.iter().zip(&want_gpu) {
            let d = (a - b).abs();
            sum += d as f64;
            count += 1;
            if d > 1.0 {
                outliers += 1;
            }
        }
    }
    let mean = (sum / count as f64) as f32;
    let frac = outliers as f32 / count as f32;
    eprintln!("{standard:?} on {}: mean {mean:.5} IRE, |d| > 1 IRE in {:.4}% of samples", gpu.adapter_name, frac * 100.0);
    Some((mean, frac))
}

fn check(standard: TvStandard, tp: &TapeParams, tr: &TransportParams) {
    if let Some((mean, frac)) = compare(standard, tp, tr, 6) {
        assert!(mean < 0.05, "mean {mean}");
        assert!(frac < 0.002, "outliers {frac}");
    }
}

#[test]
fn tape_default_ntsc() {
    check(TvStandard::Ntsc, &TapeParams::default(), &TransportParams::default());
}

#[test]
fn tape_default_pal() {
    check(TvStandard::Pal, &TapeParams::default(), &TransportParams::default());
}

/// 再生輝度の EQ を全バンド使う
#[test]
fn tape_luma_eq() {
    let mut tp = TapeParams::default();
    tp.luma_eq.enabled = true;
    tp.luma_eq.bands = [
        EqBand { kind: EqKind::LowShelf, freq_mhz: 0.3, gain_db: -2.0, q: 0.7 },
        EqBand { kind: EqKind::Peaking, freq_mhz: 1.3, gain_db: 5.0, q: 1.0 },
        EqBand { kind: EqKind::Peaking, freq_mhz: 2.0, gain_db: 3.0, q: 2.0 },
        EqBand { kind: EqKind::HighShelf, freq_mhz: 3.0, gain_db: -6.0, q: 0.7 },
    ];
    check(TvStandard::Ntsc, &tp, &TransportParams::default());
    check(TvStandard::Pal, &tp, &TransportParams::default());
}

/// ドロップアウト・しわ・目詰まり・トラッキングずれ・垂直揺れ・ヘッド切替ノイズを強めにかける
#[test]
fn tape_defects() {
    let mut tp = TapeParams::default();
    tp.dropout_rate = 0.01;
    tp.crease_rate = 600.0;
    tp.head_clog_rate = 300.0;
    let mut tr = TransportParams::default();
    tr.tracking_error = 0.5;
    tr.vertical_jitter = 3.0;
    tr.head_switch_noise = 1.0;
    check(TvStandard::Ntsc, &tp, &tr);
    tp.dropout_compensation = !tp.dropout_compensation;
    check(TvStandard::Ntsc, &tp, &tr);
}
