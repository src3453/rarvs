//! Spout2 の送受信 (同じ PC のアプリとの映像の受け渡し)。
//!
//! 送信側は D3D11 の共有テクスチャを作り、名前付き共有メモリにハンドルと大きさを書く。
//! 共有メモリ・ミューテックス・セマフォの名前と形は Spout2 SDK (SpoutSenderNames / SpoutSharedMemory /
//! SpoutFrameCount、BSD 2-Clause) に合わせている:
//!
//! - `SpoutSenderNames`: 送信元の名前の一覧 (256 バイトずつ、空文字で終わり)
//! - `ActiveSenderName`: 受け手が最初に選ぶ送信元
//! - `<名前>`: [`TextureInfo`]
//! - `<共有メモリ名>_mutex`: 共有メモリの排他、`<名前>_SpoutAccessMutex`: テクスチャの排他
//! - `<名前>_Count_Semaphore`: フレーム番号 (値を増やして数える)

use crate::livein::{LiveSource, RawFrame};
use crate::outputs::{Sink, VideoInfo};
use std::collections::BTreeSet;
use std::sync::Arc;
use windows::Win32::Foundation::{
    CloseHandle, HANDLE, HMODULE, INVALID_HANDLE_VALUE, WAIT_ABANDONED, WAIT_OBJECT_0,
};
use windows::Win32::Globalization::{CP_ACP, MultiByteToWideChar, WideCharToMultiByte};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_RESOURCE_MISC_SHARED, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_TYPELESS, DXGI_FORMAT_B8G8R8A8_UNORM,
    DXGI_FORMAT_B8G8R8A8_UNORM_SRGB, DXGI_FORMAT_B8G8R8X8_UNORM, DXGI_FORMAT_R8G8B8A8_TYPELESS,
    DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_FORMAT_R10G10B10A2_UNORM,
    DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16G16B16A16_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{IDXGIKeyedMutex, IDXGIResource};
use windows::Win32::System::Memory::{
    CreateFileMappingA, FILE_MAP_ALL_ACCESS, MEMORY_BASIC_INFORMATION,
    MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, OpenFileMappingA, PAGE_READWRITE,
    UnmapViewOfFile, VirtualQuery,
};
use windows::Win32::System::Threading::{
    CreateMutexA, CreateSemaphoreA, ReleaseMutex, ReleaseSemaphore, WaitForSingleObject,
};
use windows::core::{Interface, PCSTR};

const NAME_LEN: usize = 256;
/// 一覧を新しく作るときの大きさ (SDK の既定と同じ)
const MAX_SENDERS: usize = 64;
/// ロックを待つ時間 [ms] (SDK と同じ、60 fps で 4 フレーム)
const LOCK_MS: u32 = 67;

/// 送信元の情報 (SDK の `SharedTextureInfo`、280 バイト)
#[repr(C)]
#[derive(Clone, Copy)]
struct TextureInfo {
    /// 共有ハンドルの下位 32 ビット
    handle: u32,
    width: u32,
    height: u32,
    format: u32,
    usage: u32,
    description: [u8; 256],
    partner: u32,
}
const INFO_LEN: usize = std::mem::size_of::<TextureInfo>();

fn cstr(parts: &[&[u8]]) -> Vec<u8> {
    let mut v = parts.concat();
    v.push(0);
    v
}

/// 名前は SDK と同じく ANSI (日本語 Windows なら CP932) のバイト列で扱う
fn to_ansi(s: &str) -> Vec<u8> {
    let w: Vec<u16> = s.encode_utf16().collect();
    if w.is_empty() {
        return Vec::new();
    }
    unsafe {
        let n = WideCharToMultiByte(CP_ACP, 0, &w, None, PCSTR::null(), None);
        let mut out = vec![0u8; n.max(0) as usize];
        WideCharToMultiByte(CP_ACP, 0, &w, Some(&mut out), PCSTR::null(), None);
        out
    }
}

fn from_ansi(b: &[u8]) -> String {
    if b.is_empty() {
        return String::new();
    }
    unsafe {
        let n = MultiByteToWideChar(CP_ACP, Default::default(), b, None);
        let mut out = vec![0u16; n.max(0) as usize];
        MultiByteToWideChar(CP_ACP, Default::default(), b, Some(&mut out));
        String::from_utf16_lossy(&out)
    }
}

struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// 名前付きミューテックス
struct Mutex(Owned);

impl Mutex {
    fn open(name: &[u8]) -> windows::core::Result<Self> {
        unsafe { CreateMutexA(None, false, PCSTR(name.as_ptr())) }.map(|h| Self(Owned(h)))
    }

    fn with<R>(&self, f: impl FnOnce() -> R) -> Option<R> {
        let r = unsafe { WaitForSingleObject(self.0.0, LOCK_MS) };
        // 持ち主が落ちたとき (ABANDONED) も、所有権は取れている
        if r != WAIT_OBJECT_0 && r != WAIT_ABANDONED {
            return None;
        }
        let out = f();
        unsafe {
            let _ = ReleaseMutex(self.0.0);
        }
        Some(out)
    }
}

/// ミューテックス付きの名前付き共有メモリ
struct SharedMemory {
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    len: usize,
    mutex: Mutex,
    _map: Owned,
}

impl SharedMemory {
    fn create(name: &[u8], size: usize) -> windows::core::Result<Self> {
        let n = cstr(&[name]);
        let map = unsafe {
            CreateFileMappingA(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                0,
                size as u32,
                PCSTR(n.as_ptr()),
            )?
        };
        Self::view(name, Owned(map))
    }

    fn open(name: &[u8]) -> windows::core::Result<Self> {
        let n = cstr(&[name]);
        let map = unsafe { OpenFileMappingA(FILE_MAP_ALL_ACCESS.0, false, PCSTR(n.as_ptr()))? };
        Self::view(name, Owned(map))
    }

    fn view(name: &[u8], map: Owned) -> windows::core::Result<Self> {
        let mutex = Mutex::open(&cstr(&[name, b"_mutex"]))?;
        unsafe {
            let view = MapViewOfFile(map.0, FILE_MAP_ALL_ACCESS, 0, 0, 0);
            if view.Value.is_null() {
                return Err(windows::core::Error::from_thread());
            }
            // 既にあるものは作った側の大きさなので、実際の大きさを調べる
            let mut info = MEMORY_BASIC_INFORMATION::default();
            VirtualQuery(
                Some(view.Value),
                &mut info,
                std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
            );
            Ok(Self {
                view,
                len: info.RegionSize,
                mutex,
                _map: map,
            })
        }
    }

    fn with<R>(&self, f: impl FnOnce(&mut [u8]) -> R) -> Option<R> {
        self.mutex.with(|| {
            f(unsafe { std::slice::from_raw_parts_mut(self.view.Value as *mut u8, self.len) })
        })
    }
}

impl Drop for SharedMemory {
    fn drop(&mut self) {
        unsafe {
            let _ = UnmapViewOfFile(self.view);
        }
    }
}

fn read_names(buf: &[u8]) -> BTreeSet<Vec<u8>> {
    buf.chunks_exact(NAME_LEN)
        .map(|c| c.split(|&b| b == 0).next().unwrap_or_default().to_vec())
        .take_while(|n| !n.is_empty())
        .collect()
}

fn write_names(buf: &mut [u8], names: &BTreeSet<Vec<u8>>) {
    let mut names = names.iter();
    for slot in buf.chunks_exact_mut(NAME_LEN) {
        slot.fill(0);
        match names.next() {
            Some(n) => slot[..n.len()].copy_from_slice(n),
            None => break,
        }
    }
}

fn read_info(name: &[u8]) -> Option<TextureInfo> {
    let m = SharedMemory::open(name).ok()?;
    if m.len < INFO_LEN {
        return None;
    }
    m.with(|b| unsafe { std::ptr::read_unaligned(b.as_ptr() as *const TextureInfo) })
}

/// 生きている送信元の名前 (ANSI)
fn sender_names() -> Vec<Vec<u8>> {
    // 送信元が 1 つもなければ共有メモリ自体がない
    let Ok(list) = SharedMemory::open(b"SpoutSenderNames") else {
        return Vec::new();
    };
    let names = list.with(|b| read_names(b)).unwrap_or_default();
    names.into_iter().filter(|n| read_info(n).is_some()).collect()
}

#[derive(serde::Serialize)]
pub struct SenderInfo {
    pub name: String,
    pub width: u32,
    pub height: u32,
}

pub fn list_senders() -> Vec<SenderInfo> {
    sender_names()
        .iter()
        .filter_map(|n| {
            let i = read_info(n)?;
            Some(SenderInfo {
                name: from_ansi(n),
                width: i.width,
                height: i.height,
            })
        })
        .collect()
}

fn create_device() -> windows::core::Result<(ID3D11Device, ID3D11DeviceContext)> {
    let (mut device, mut context) = (None, None);
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
    }
    Ok((device.unwrap(), context.unwrap()))
}

/// テクスチャの排他とフレーム番号
struct Sync {
    access: Mutex,
    count: Owned,
}

impl Sync {
    fn open(name: &[u8]) -> windows::core::Result<Self> {
        let count = cstr(&[name, b"_Count_Semaphore"]);
        Ok(Self {
            access: Mutex::open(&cstr(&[name, b"_SpoutAccessMutex"]))?,
            count: Owned(unsafe { CreateSemaphoreA(None, 1, i32::MAX, PCSTR(count.as_ptr()))? }),
        })
    }

    /// 送信: フレーム番号を 1 つ進める (待つと 1 減るので 2 足す)
    fn advance(&self) {
        unsafe {
            if WaitForSingleObject(self.count.0, 0) == WAIT_OBJECT_0 {
                let _ = ReleaseSemaphore(self.count.0, 2, None);
            }
        }
    }

    /// 受信: 今のフレーム番号。番号を付けない送信元なら 0
    fn frame(&self) -> i32 {
        let mut n = 0;
        unsafe {
            if WaitForSingleObject(self.count.0, 0) == WAIT_OBJECT_0 {
                let _ = ReleaseSemaphore(self.count.0, 1, Some(&mut n));
            }
        }
        n
    }
}

// ---- 受信 ----

/// 開いている共有テクスチャ
struct Opened {
    key: (u32, u32, u32),
    texture: ID3D11Texture2D,
    keyed: Option<IDXGIKeyedMutex>,
    staging: ID3D11Texture2D,
    desc: D3D11_TEXTURE2D_DESC,
}

/// Spout の受信。送信元が消えているあいだは最後のフレームを出し続け、戻れば自動でつながる
pub struct Receiver {
    name: Vec<u8>,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    sync: Sync,
    opened: Option<Opened>,
    /// 最後に読んだフレーム番号
    seen: i32,
    last: Option<Arc<RawFrame>>,
    logged: bool,
}

// 作ったあとは取り込みのスレッドだけが触る
unsafe impl Send for Receiver {}

impl Receiver {
    pub fn open(name: &str) -> Result<Self, String> {
        let raw = sender_names()
            .into_iter()
            .find(|n| from_ansi(n) == name)
            .ok_or_else(|| format!("Spout の送信元「{name}」が見つかりません"))?;
        let e = |e: windows::core::Error| format!("Spout を受信できません: {e}");
        let (device, context) = create_device().map_err(e)?;
        let mut r = Self {
            sync: Sync::open(&raw).map_err(e)?,
            name: raw,
            device,
            context,
            opened: None,
            seen: 0,
            last: None,
            logged: false,
        };
        // 別の GPU で作られた・扱えない形式のテクスチャなら、ここで理由を返す
        let info = read_info(&r.name).ok_or("Spout の送信元が終了しました")?;
        r.opened = Some(r.open_texture(&info)?);
        Ok(r)
    }

    fn open_texture(&self, info: &TextureInfo) -> Result<Opened, String> {
        // 32 ビットの共有ハンドルは符号拡張して戻す
        let handle = HANDLE(info.handle as i32 as isize as *mut _);
        let mut texture: Option<ID3D11Texture2D> = None;
        unsafe { self.device.OpenSharedResource(handle, &mut texture) }.map_err(|e| {
            format!("Spout のテクスチャを開けません (送信側と同じ GPU で動いている必要があります): {e}")
        })?;
        let texture = texture.ok_or("Spout のテクスチャを開けません")?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut desc) };
        if !supported(desc.Format) {
            return Err(format!("対応していない Spout の画素形式です (DXGI {})", desc.Format.0));
        }
        let sd = D3D11_TEXTURE2D_DESC {
            MipLevels: 1,
            ArraySize: 1,
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
            ..desc
        };
        let mut staging = None;
        unsafe { self.device.CreateTexture2D(&sd, None, Some(&mut staging)) }
            .map_err(|e| format!("Spout を受信できません: {e}"))?;
        Ok(Opened {
            key: (info.handle, info.width, info.height),
            keyed: texture.cast().ok(),
            texture,
            staging: staging.unwrap(),
            desc,
        })
    }

    /// 新しいフレームがあれば写す
    fn poll(&mut self) -> Result<Option<RawFrame>, String> {
        let Some(info) = read_info(&self.name) else {
            // 送信元が終了した。戻ってきたら開き直す
            self.opened = None;
            return Ok(None);
        };
        let key = (info.handle, info.width, info.height);
        if self.opened.as_ref().is_none_or(|o| o.key != key) {
            self.opened = None;
            self.opened = Some(self.open_texture(&info)?);
            self.seen = 0;
        }
        let o = self.opened.as_ref().unwrap();
        let (sync, context, seen) = (&self.sync, &self.context, self.seen);
        let copied = sync.access.with(|| {
            let n = sync.frame();
            if n != 0 && n == seen {
                return None;
            }
            if let Some(k) = &o.keyed {
                // 時間切れは成功扱いの HRESULT (WAIT_TIMEOUT) で返るので、S_OK だけを通す
                let hr = unsafe { (Interface::vtable(k).AcquireSync)(k.as_raw(), 0, LOCK_MS) };
                if hr.0 != 0 {
                    return None;
                }
            }
            unsafe {
                context.CopySubresourceRegion(&o.staging, 0, 0, 0, 0, &o.texture, 0, None);
                if let Some(k) = &o.keyed {
                    let _ = k.ReleaseSync(0);
                }
                // 送信側が書き換える前に写し終える
                context.Flush();
            }
            Some(n)
        });
        let Some(Some(n)) = copied else {
            return Ok(None);
        };
        self.seen = n;
        let (w, h) = (o.desc.Width as usize, o.desc.Height as usize);
        let mut data = Vec::with_capacity(w * h * 4);
        unsafe {
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            context
                .Map(&o.staging, 0, D3D11_MAP_READ, 0, Some(&mut map))
                .map_err(|e| format!("Spout を受信できません: {e}"))?;
            let row = w * pixel_bytes(o.desc.Format);
            for y in 0..h {
                let p = (map.pData as *const u8).add(y * map.RowPitch as usize);
                push_row(o.desc.Format, std::slice::from_raw_parts(p, row), &mut data);
            }
            context.Unmap(&o.staging, 0);
        }
        Ok(Some(RawFrame {
            width: w as u32,
            height: h as u32,
            pix_fmt: if is_bgra(o.desc.Format) { "bgra" } else { "rgba" },
            dar: None,
            data,
        }))
    }
}

impl LiveSource for Receiver {
    fn latest(&mut self) -> Option<Arc<RawFrame>> {
        match self.poll() {
            Ok(Some(f)) => {
                self.last = Some(Arc::new(f));
                self.logged = false;
            }
            Ok(None) => {}
            Err(e) => {
                // 毎フィールド試すので、同じ失敗は 1 回だけ残す
                if !self.logged {
                    crate::debuglog::push("spout", &e);
                }
                self.logged = true;
            }
        }
        self.last.clone()
    }
}

fn is_bgra(f: DXGI_FORMAT) -> bool {
    matches!(
        f,
        DXGI_FORMAT_B8G8R8A8_UNORM
            | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB
            | DXGI_FORMAT_B8G8R8A8_TYPELESS
            | DXGI_FORMAT_B8G8R8X8_UNORM
    )
}

fn supported(f: DXGI_FORMAT) -> bool {
    is_bgra(f)
        || matches!(
            f,
            DXGI_FORMAT_R8G8B8A8_UNORM
                | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB
                | DXGI_FORMAT_R8G8B8A8_TYPELESS
                | DXGI_FORMAT_R10G10B10A2_UNORM
                | DXGI_FORMAT_R16G16B16A16_UNORM
                | DXGI_FORMAT_R16G16B16A16_FLOAT
        )
}

fn pixel_bytes(f: DXGI_FORMAT) -> usize {
    match f {
        DXGI_FORMAT_R16G16B16A16_UNORM | DXGI_FORMAT_R16G16B16A16_FLOAT => 8,
        _ => 4,
    }
}

/// 1 行を 8 bit の 4 チャンネルにして足す
fn push_row(f: DXGI_FORMAT, row: &[u8], out: &mut Vec<u8>) {
    let half = |b: &[u8], i: usize| u16::from_le_bytes([b[i * 2], b[i * 2 + 1]]);
    match f {
        DXGI_FORMAT_R10G10B10A2_UNORM => {
            for p in row.chunks_exact(4) {
                let v = u32::from_le_bytes(p.try_into().unwrap());
                let c = |s: u32| (((v >> s) & 1023) * 255 / 1023) as u8;
                out.extend([c(0), c(10), c(20), 255]);
            }
        }
        DXGI_FORMAT_R16G16B16A16_UNORM => {
            for p in row.chunks_exact(8) {
                out.extend([p[1], p[3], p[5], 255]);
            }
        }
        DXGI_FORMAT_R16G16B16A16_FLOAT => {
            for p in row.chunks_exact(8) {
                let c = |i| (half_to_f32(half(p, i)).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                out.extend([c(0), c(1), c(2), 255]);
            }
        }
        _ => out.extend_from_slice(row),
    }
}

fn half_to_f32(h: u16) -> f32 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let (e, m) = ((h >> 10) & 31, (h & 1023) as f32);
    sign * match e {
        0 => m * 2f32.powi(-24),
        31 if m == 0.0 => f32::INFINITY,
        31 => 0.0, // NaN は黒にする
        _ => (1.0 + m / 1024.0) * 2f32.powi(e as i32 - 15),
    }
}

// ---- 送信 ----

pub struct Sender {
    name: Vec<u8>,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    sync: Sync,
    list: SharedMemory,
    active: SharedMemory,
    info: SharedMemory,
    texture: Option<(ID3D11Texture2D, u32, u32)>,
    bgra: Vec<u8>,
}

impl Sender {
    /// 送信元を登録する。同じ名前が使われていたら `_1`、`_2` … を付ける
    pub fn create(name: &str) -> Result<Self, String> {
        // `\` は Windows の名前付きオブジェクトの区切りなので使えない
        let base: String = name.chars().filter(|c| !c.is_control()).collect::<String>().replace('\\', "_");
        let mut base = base;
        // 末尾に付ける名前のぶん余裕を残す (2 バイト文字を途中で切らない)
        while to_ansi(&base).len() > 200 {
            base.pop();
        }
        let e = |e: windows::core::Error| format!("Spout の送信を始められません: {e}");
        let (device, context) = create_device().map_err(e)?;
        let list = SharedMemory::create(b"SpoutSenderNames", MAX_SENDERS * NAME_LEN).map_err(e)?;
        let active = SharedMemory::create(b"ActiveSenderName", NAME_LEN).map_err(e)?;
        let (name, info) = list
            .with(|b| -> Result<_, String> {
                // 終了処理をせずに消えた送信元を掃除する
                let mut names = read_names(b);
                names.retain(|n| SharedMemory::open(n).is_ok());
                if names.len() >= b.len() / NAME_LEN {
                    return Err("Spout の送信元が多すぎます".into());
                }
                let name = (0..)
                    .map(|i| to_ansi(&if i == 0 { base.clone() } else { format!("{base}_{i}") }))
                    .find(|n| !names.contains(n))
                    .unwrap();
                // 一覧に載せる前に情報を置く (先に見た受け手に掃除されないように)
                let info = SharedMemory::create(&name, INFO_LEN).map_err(e)?;
                names.insert(name.clone());
                write_names(b, &names);
                Ok((name, info))
            })
            .ok_or("Spout の送信元の一覧を使えません")??;
        let sender = Self {
            sync: Sync::open(&name).map_err(e)?,
            name,
            device,
            context,
            list,
            active,
            info,
            texture: None,
            bgra: Vec::new(),
        };
        sender.set_active(&sender.name);
        Ok(sender)
    }

    pub fn name(&self) -> String {
        from_ansi(&self.name)
    }

    fn set_active(&self, name: &[u8]) {
        self.active.with(|b| {
            b[..NAME_LEN].fill(0);
            b[..name.len()].copy_from_slice(name);
        });
    }

    /// 共有テクスチャを作り、受け手に知らせる
    fn resize(&mut self, width: u32, height: u32) -> windows::core::Result<()> {
        self.texture = None;
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            CPUAccessFlags: 0,
            MiscFlags: D3D11_RESOURCE_MISC_SHARED.0 as u32,
        };
        let mut t = None;
        unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut t))? };
        let texture: ID3D11Texture2D = t.unwrap();
        let handle = unsafe { texture.cast::<IDXGIResource>()?.GetSharedHandle()? };
        let mut description = [0u8; 256];
        if let Ok(exe) = std::env::current_exe() {
            let path = to_ansi(&exe.to_string_lossy());
            if path.len() < description.len() {
                description[..path.len()].copy_from_slice(&path);
            }
        }
        let info = TextureInfo {
            handle: handle.0 as usize as u32,
            width,
            height,
            format: desc.Format.0 as u32,
            usage: 0,
            description,
            partner: 0,
        };
        self.info
            .with(|b| unsafe { std::ptr::write_unaligned(b.as_mut_ptr() as *mut TextureInfo, info) });
        self.texture = Some((texture, width, height));
        Ok(())
    }
}

impl Sink for Sender {
    fn video(&mut self, v: &VideoInfo, rgba: &[u8]) -> Result<(), String> {
        let e = |e: windows::core::Error| format!("Spout の送信が止まりました: {e}");
        if !matches!(self.texture, Some((_, w, h)) if (w, h) == (v.width, v.height)) {
            self.resize(v.width, v.height).map_err(e)?;
        }
        self.bgra.clear();
        self.bgra.extend(rgba.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], 255]));
        let (texture, ..) = self.texture.as_ref().unwrap();
        // ロックが取れなければ、このフレームは送らない
        self.sync.access.with(|| unsafe {
            self.context.UpdateSubresource(
                texture,
                0,
                None,
                self.bgra.as_ptr() as *const _,
                v.width * 4,
                0,
            );
            self.context.Flush();
            self.sync.advance();
        });
        unsafe { self.device.GetDeviceRemovedReason() }.map_err(e)
    }
}

impl Drop for Sender {
    fn drop(&mut self) {
        let rest = self.list.with(|b| {
            let mut names = read_names(b);
            names.remove(&self.name);
            write_names(b, &names);
            names
        });
        // 選ばれていたのが自分なら、残っている送信元に譲る
        let was_active = self
            .active
            .with(|b| b[..NAME_LEN].split(|&c| c == 0).next() == Some(&self.name[..]));
        if was_active == Some(true) {
            let next = rest.and_then(|n| n.into_iter().next()).unwrap_or_default();
            self.set_active(&next);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outputs::Sink;

    #[test]
    fn info_layout_matches_sdk() {
        assert_eq!(INFO_LEN, 280);
    }

    #[test]
    fn names_round_trip() {
        let mut buf = vec![0xffu8; NAME_LEN * 4];
        let names: BTreeSet<Vec<u8>> = [b"b".to_vec(), b"a".to_vec()].into();
        write_names(&mut buf, &names);
        assert_eq!(read_names(&buf), names);
        assert_eq!(&buf[..2], b"a\0");
        assert_eq!(from_ansi(&to_ansi("RARVS 1")), "RARVS 1");
    }

    #[test]
    fn half_floats() {
        for (h, f) in [(0x3c00, 1.0), (0x3800, 0.5), (0xc000, -2.0), (0, 0.0)] {
            assert_eq!(half_to_f32(h), f);
        }
    }

    /// GPU が必要: `cargo test -p rarvs-gui spout -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn sends_and_receives() {
        let mut tx = Sender::create("RARVS test").unwrap();
        // 同じ名前は番号が付く
        let second = Sender::create("RARVS test").unwrap();
        assert_ne!(tx.name(), second.name());
        drop(second);
        let send = |tx: &mut Sender, w: u32, h: u32, c: [u8; 4]| {
            let v = VideoInfo { width: w, height: h, aspect: (4, 3), rate: (60, 1) };
            tx.video(&v, &c.repeat((w * h) as usize)).unwrap();
        };
        send(&mut tx, 641, 480, [200, 100, 50, 255]);
        let mut rx = Receiver::open(&tx.name()).unwrap();
        let f = rx.latest().unwrap();
        assert_eq!((f.width, f.height, &f.data[..4]), (641, 480, &[50, 100, 200, 255][..]));
        assert!(Arc::ptr_eq(&f, &rx.latest().unwrap()), "新しいフレームがないのに写した");
        // 途中で大きさが変わっても追いかける
        send(&mut tx, 320, 200, [1, 2, 3, 255]);
        let f = rx.latest().unwrap();
        assert_eq!((f.width, f.height, &f.data[..4]), (320, 200, &[3, 2, 1, 255][..]));
        // 送信元が消えたら最後の絵のまま、戻ったらつながる
        let name = tx.name();
        drop(tx);
        assert_eq!(rx.latest().unwrap().width, 320);
        let mut tx = Sender::create("RARVS test").unwrap();
        assert_eq!(tx.name(), name);
        send(&mut tx, 100, 50, [9, 9, 9, 255]);
        assert_eq!(rx.latest().unwrap().width, 100);
        drop(tx);
        assert!(!list_senders().iter().any(|s| s.name == name));
    }
}
