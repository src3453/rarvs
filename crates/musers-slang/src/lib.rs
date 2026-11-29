//! musers-slang: MUSE ([`musers`]) のエンコーダ・伝送路・デコーダを Slang で書いた GPU 版と、wgpu のホスト。
//!
//! シェーダーの本体は `shaders/*.slang`。`generated/` は `scripts/build-shaders.ps1` で slangc から生成した
//! WGSL (このクレート) と HLSL (エンジンへの組み込み用) で、slangc なしでもビルドできるようにリポジトリに入れている。
//!
//! - [`GpuMuseDecoder`] — 伝送信号 → 処理格子 1122 × 1032 の R'G'B' (rgba8 テクスチャ)
//! - [`GpuMuseEncoder`] — 画像 → 伝送信号 (1 フレーム先読み)。伝送路の利得の誤差と雑音もここで掛ける
//! - [`GpuMuseChain`] — 上の 2 つを 1 回の submit でつないだもの
//!
//! CPU 版 (`musers`) が基準で、`tests/compare.rs` で結果を比べている。`vhs-core` には依存しない。

use std::sync::mpsc::channel;

pub mod decoder;
pub mod encoder;

pub use decoder::{GpuFrameInfo, GpuMuseDecoder};
pub use encoder::{GpuMuseChain, GpuMuseEncoder, MuseInput, Transmission};

/// wgpu のデバイスとキュー
pub struct GpuContext {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub adapter_name: String,
    /// カーネルごとの時間を測れる (TIMESTAMP_QUERY が使える)
    pub timestamps: bool,
}

impl GpuContext {
    /// 高性能側のアダプタでデバイスを作る (既定の上限で足りる)
    pub fn new() -> Result<Self, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .map_err(|e| format!("no GPU adapter: {e}"))?;
        let info = adapter.get_info();
        let features = adapter.features() & wgpu::Features::TIMESTAMP_QUERY;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("musers-slang"),
            required_features: features,
            required_limits: wgpu::Limits::default(),
            ..Default::default()
        }))
        .map_err(|e| format!("device request failed: {e}"))?;
        Ok(Self { device, queue, adapter_name: format!("{} ({:?})", info.name, info.backend), timestamps: !features.is_empty() })
    }

    /// 既にあるデバイスを使う (ほかの GPU 処理とテクスチャをやり取りするとき)。
    /// 既定の上限 (ストレージバッファ 8 個、128 MiB) を満たしていること
    pub fn from_device(device: wgpu::Device, queue: wgpu::Queue, adapter_name: String) -> Self {
        let timestamps = device.features().contains(wgpu::Features::TIMESTAMP_QUERY);
        Self { device, queue, adapter_name, timestamps }
    }
}

/// バッファの一部を読み戻す
pub(crate) fn read_buffer(gpu: &GpuContext, src: &wgpu::Buffer, offset: u64, size: u64) -> Vec<u8> {
    let read = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("musers-slang-read"),
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut cmd = gpu.device.create_command_encoder(&Default::default());
    cmd.copy_buffer_to_buffer(src, offset, &read, 0, size);
    gpu.queue.submit([cmd.finish()]);
    map_read(gpu, &read)
}

/// MAP_READ のバッファを待って読む
pub(crate) fn map_read(gpu: &GpuContext, buffer: &wgpu::Buffer) -> Vec<u8> {
    let slice = buffer.slice(..);
    let (tx, rx) = channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("GPU wait failed");
    rx.recv().expect("map callback dropped").expect("readback map failed");
    let out = slice.get_mapped_range().expect("mapped range").to_vec();
    buffer.unmap();
    out
}

/// タイムスタンプのクエリを読み戻す
pub(crate) fn read_timestamps(gpu: &GpuContext, query_set: &wgpu::QuerySet, count: u32) -> Option<Vec<u64>> {
    let size = count as u64 * 8;
    let resolve = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("musers-slang-timestamps"),
        size,
        usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let mut cmd = gpu.device.create_command_encoder(&Default::default());
    cmd.resolve_query_set(query_set, 0..count, &resolve, 0);
    gpu.queue.submit([cmd.finish()]);
    let data = read_buffer(gpu, &resolve, 0, size);
    Some(bytemuck::cast_slice::<u8, u64>(&data).to_vec())
}
