//! Access to the game's Direct3D 9 device.
//!
//! With multicore rendering on, the engine records its Direct3D calls and a
//! render thread replays them later, so nothing here may touch the device from
//! a Lua call. All work happens inside a `SetRenderTarget` hook, which runs on
//! whichever thread owns the device, in the order the add-on drew:
//!
//! - the input target is unbound → its picture is complete → read it back
//! - the output target is unbound → copy the newest simulated field into it
//!
//! Only system-memory surfaces are kept, so `Reset` (a resolution change) is
//! never blocked by this module.

use recam_core::engine::{OUTPUT_MARGIN, Shared, lock, shared, smooth};
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;
use std::sync::atomic::{AtomicPtr, Ordering::Relaxed, Ordering::SeqCst};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D9::{
    D3DFMT_A8R8G8B8, D3DFMT_X8R8G8B8, D3DFORMAT, D3DLOCK_DONOTWAIT, D3DLOCK_READONLY, D3DLOCKED_RECT,
    D3DPOOL_SYSTEMMEM, D3DSURFACE_DESC, IDirect3DDevice9, IDirect3DSurface9,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleA;
use windows::Win32::System::Memory::{
    MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, PAGE_PROTECTION_FLAGS, PAGE_READWRITE,
    VirtualProtect, VirtualQuery,
};
use windows::core::{HRESULT, IUnknown, Interface, PCSTR};

/// Index of `SetRenderTarget` in the `IDirect3DDevice9` vtable.
const SET_RENDER_TARGET: usize = 37;
/// A picture every field is enough, whatever the frame rate of the game.
const CAPTURE_INTERVAL: Duration = Duration::from_millis(15);
const RING: usize = 3;

type SetRenderTargetFn = unsafe extern "system" fn(*mut c_void, u32, *mut c_void) -> HRESULT;

static ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static SLOT: AtomicPtr<*mut c_void> = AtomicPtr::new(std::ptr::null_mut());

#[derive(Clone, Copy, PartialEq)]
enum Role {
    Input,
    Output,
}

struct Render {
    /// The target bound last, if it is one of ours. Held only while bound.
    bound: Option<(Role, IDirect3DSurface9)>,
    down: Vec<(IDirect3DSurface9, Option<u64>)>,
    down_key: (u32, u32, D3DFORMAT),
    captured: u64,
    last_capture: Option<Instant>,
    up: Vec<IDirect3DSurface9>,
    up_key: (u32, u32, D3DFORMAT),
    next_up: usize,
    uploaded: u64,
}

// The surfaces are used only by the thread that owns the device.
unsafe impl Send for Render {}

impl Render {
    const NEW: Self = Self {
        bound: None,
        down: Vec::new(),
        down_key: (0, 0, D3DFORMAT(0)),
        captured: 0,
        last_capture: None,
        up: Vec::new(),
        up_key: (0, 0, D3DFORMAT(0)),
        next_up: 0,
        uploaded: 0,
    };
}

static RENDER: Mutex<Render> = Mutex::new(Render::NEW);

unsafe extern "system" fn set_render_target(device: *mut c_void, index: u32, surface: *mut c_void) -> HRESULT {
    let original: SetRenderTargetFn = unsafe { std::mem::transmute(ORIGINAL.load(Relaxed)) };
    let result = unsafe { original(device, index, surface) };
    if index == 0 {
        let work = catch_unwind(AssertUnwindSafe(|| unsafe {
            if let (Some(device), Ok(mut render)) =
                (IDirect3DDevice9::from_raw_borrowed(&device), RENDER.try_lock())
            {
                render.changed(shared(), device, IDirect3DSurface9::from_raw_borrowed(&surface));
            }
        }));
        if work.is_err() {
            shared().fail("the Direct3D hook panicked".into());
        }
    }
    result
}

fn describe(surface: &IDirect3DSurface9) -> Option<D3DSURFACE_DESC> {
    let mut desc = D3DSURFACE_DESC::default();
    unsafe { surface.GetDesc(&mut desc) }.ok()?;
    Some(desc)
}

fn create_ring(device: &IDirect3DDevice9, (w, h, format): (u32, u32, D3DFORMAT)) -> windows::core::Result<Vec<IDirect3DSurface9>> {
    (0..RING)
        .map(|_| {
            let mut surface = None;
            unsafe {
                device.CreateOffscreenPlainSurface(w, h, format, D3DPOOL_SYSTEMMEM, &mut surface, std::ptr::null_mut())?;
            }
            Ok(surface.unwrap())
        })
        .collect()
}

impl Render {
    /// The device has just switched to `target`.
    fn changed(&mut self, shared: &Shared, device: &IDirect3DDevice9, target: Option<&IDirect3DSurface9>) {
        if !shared.enabled.load(Relaxed) {
            // Dropped here because this thread owns the device.
            if self.bound.is_some() || !self.down.is_empty() || !self.up.is_empty() {
                *self = Self::NEW;
            }
            return;
        }
        if let Some((role, surface)) = self.bound.take() {
            let done = match role {
                Role::Input => self.capture(shared, device, &surface),
                Role::Output => self.upload(shared, device, &surface),
            };
            if let Err(e) = done {
                shared.fail(format!("Direct3D: {e}"));
            }
        }
        let Some(target) = target else { return };
        let Some(desc) = describe(target) else { return };
        let (w, h) = shared.size();
        let role = if (desc.Width, desc.Height) == (w, h) {
            Role::Input
        } else if (desc.Width, desc.Height) == (w + OUTPUT_MARGIN, h + OUTPUT_MARGIN) {
            Role::Output
        } else {
            return;
        };
        if desc.Format == D3DFMT_A8R8G8B8 || desc.Format == D3DFMT_X8R8G8B8 {
            self.bound = Some((role, target.clone()));
        }
    }

    fn capture(&mut self, shared: &Shared, device: &IDirect3DDevice9, surface: &IDirect3DSurface9) -> windows::core::Result<()> {
        let started = Instant::now();
        self.collect(shared)?;
        if self.last_capture.is_some_and(|t| t.elapsed() < CAPTURE_INTERVAL) {
            return Ok(());
        }
        let Some(desc) = describe(surface) else { return Ok(()) };
        let key = (desc.Width, desc.Height, desc.Format);
        if self.down.is_empty() || self.down_key != key {
            self.down = create_ring(device, key)?.into_iter().map(|s| (s, None)).collect();
            self.down_key = key;
        }
        // Every buffer still in flight: skip this picture rather than wait.
        if let Some((buffer, pending)) = self.down.iter_mut().find(|(_, pending)| pending.is_none()) {
            unsafe { device.GetRenderTargetData(surface, &*buffer)? };
            self.captured += 1;
            *pending = Some(self.captured);
            self.last_capture = Some(started);
        }
        smooth(&shared.stats.capture_us, started.elapsed());
        Ok(())
    }

    /// Hand over the finished readbacks, oldest first, without waiting.
    fn collect(&mut self, shared: &Shared) -> windows::core::Result<()> {
        let (w, h, _) = self.down_key;
        while let Some((buffer, pending)) = self.down.iter_mut().filter(|(_, p)| p.is_some()).min_by_key(|(_, p)| *p) {
            let mut rect = D3DLOCKED_RECT::default();
            let flags = (D3DLOCK_READONLY | D3DLOCK_DONOTWAIT) as u32;
            if unsafe { buffer.LockRect(&mut rect, std::ptr::null(), flags) }.is_err() {
                break; // D3DERR_WASSTILLDRAWING
            }
            let row = w as usize * 4;
            shared.push_input(w, h, |bgra| {
                for (y, line) in bgra.chunks_exact_mut(row).enumerate() {
                    unsafe {
                        let from = rect.pBits.cast::<u8>().offset(y as isize * rect.Pitch as isize);
                        std::ptr::copy_nonoverlapping(from, line.as_mut_ptr(), row);
                    }
                }
            });
            *pending = None;
            unsafe { buffer.UnlockRect()? };
        }
        Ok(())
    }

    fn upload(&mut self, shared: &Shared, device: &IDirect3DDevice9, surface: &IDirect3DSurface9) -> windows::core::Result<()> {
        let Some(desc) = describe(surface) else { return Ok(()) };
        let output = lock(&shared.output);
        let fits = output.width + OUTPUT_MARGIN == desc.Width && output.height + OUTPUT_MARGIN == desc.Height;
        if output.seq == 0 || output.seq == self.uploaded || !fits {
            return Ok(());
        }
        let started = Instant::now();
        let key = (desc.Width, desc.Height, desc.Format);
        if self.up.is_empty() || self.up_key != key {
            self.up = create_ring(device, key)?;
            self.up_key = key;
        }
        let buffer = &self.up[self.next_up];
        self.next_up = (self.next_up + 1) % RING;
        let mut rect = D3DLOCKED_RECT::default();
        unsafe {
            buffer.LockRect(&mut rect, std::ptr::null(), 0)?;
            // The margin repeats the edge, so filtering does not darken it.
            let (w, h) = (output.width as usize, output.height as usize);
            for y in 0..desc.Height as usize {
                let line = &output.bgra[y.min(h - 1) * w * 4..][..w * 4];
                let to = rect.pBits.cast::<u8>().offset(y as isize * rect.Pitch as isize);
                std::ptr::copy_nonoverlapping(line.as_ptr(), to, w * 4);
                for x in w..desc.Width as usize {
                    std::ptr::copy_nonoverlapping(line[w * 4 - 4..].as_ptr(), to.add(x * 4), 4);
                }
            }
            buffer.UnlockRect()?;
            device.UpdateSurface(buffer, std::ptr::null(), surface, std::ptr::null())?;
        }
        self.uploaded = output.seq;
        shared.stats.uploads.fetch_add(1, Relaxed);
        smooth(&shared.stats.upload_us, started.elapsed());
        Ok(())
    }
}

/// Bytes readable from `address` to the end of its memory region.
fn readable(address: usize) -> usize {
    let mut info = MEMORY_BASIC_INFORMATION::default();
    let size = std::mem::size_of_val(&info);
    if unsafe { VirtualQuery(Some(address as *const c_void), &mut info, size) } == 0
        || info.State != MEM_COMMIT
        || (info.Protect & (PAGE_NOACCESS | PAGE_GUARD)).0 != 0
    {
        return 0;
    }
    info.BaseAddress as usize + info.RegionSize - address
}

unsafe fn read<T: Copy>(address: usize) -> T {
    unsafe { std::ptr::read_unaligned(address as *const T) }
}

/// (address, size, writable) of the sections of a loaded 64-bit module.
unsafe fn sections(module: HMODULE) -> Vec<(usize, usize, bool)> {
    let base = module.0 as usize;
    unsafe {
        let pe = base + read::<u32>(base + 0x3c) as usize;
        let count = read::<u16>(pe + 6) as usize;
        let table = pe + 24 + read::<u16>(pe + 20) as usize;
        (0..count)
            .map(|i| table + i * 40)
            .map(|s| {
                let writable = read::<u32>(s + 36) & 0x8000_0000 != 0;
                (base + read::<u32>(s + 12) as usize, read::<u32>(s + 8) as usize, writable)
            })
            .collect()
    }
}

/// Find the Direct3D device among the global variables of `module` (null for
/// the program itself). The engine keeps the pointer in shaderapidx9.dll.
fn find_device(module: PCSTR) -> Result<IDirect3DDevice9, String> {
    unsafe {
        let host = GetModuleHandleA(module).map_err(|_| "the game's renderer (shaderapidx9.dll) is not loaded")?;
        let d3d9 = GetModuleHandleA(windows::core::s!("d3d9.dll")).map_err(|_| "d3d9.dll is not loaded")?;
        let code = sections(d3d9);
        let in_d3d9 = |p: usize| code.iter().any(|&(start, size, _)| (start..start + size).contains(&p));
        for (start, size, _) in sections(host).into_iter().filter(|s| s.2) {
            for at in (start..(start + size).saturating_sub(7)).step_by(8) {
                let object: usize = read(at);
                if object < 0x10000 || !object.is_multiple_of(8) || readable(object) < 8 {
                    continue;
                }
                let vtable: usize = read(object);
                if vtable < 0x10000 || !vtable.is_multiple_of(8) || readable(vtable) < (SET_RENDER_TARGET + 1) * 8 {
                    continue;
                }
                // QueryInterface, AddRef and Release in d3d9.dll: a live COM object.
                if !(0..3).all(|i| in_d3d9(read(vtable + i * 8))) {
                    continue;
                }
                let raw = object as *mut c_void;
                if let Some(Ok(device)) = IUnknown::from_raw_borrowed(&raw).map(|u| u.cast::<IDirect3DDevice9>()) {
                    return Ok(device);
                }
            }
        }
    }
    Err("the Direct3D 9 device was not found".into())
}

/// Replace one entry of a vtable.
pub(crate) unsafe fn patch(slot: *mut *mut c_void, function: *mut c_void) -> Result<(), String> {
    let mut old = PAGE_PROTECTION_FLAGS::default();
    unsafe {
        VirtualProtect(slot.cast(), 8, PAGE_READWRITE, &mut old).map_err(|e| format!("cannot install a hook: {e}"))?;
        AtomicPtr::from_ptr(slot).store(function, SeqCst);
        let _ = VirtualProtect(slot.cast(), 8, old, &mut old);
    }
    Ok(())
}

/// Find the device and watch its render targets. Safe to call again.
///
/// The hook is never removed: another thread may be inside it at any time.
/// While the effect is off it only forwards the call.
pub fn install(module: PCSTR) -> Result<(), String> {
    let device = find_device(module)?;
    unsafe {
        let vtable: *mut *mut c_void = *device.as_raw().cast();
        let slot = vtable.add(SET_RENDER_TARGET);
        let ours = set_render_target as *const () as *mut c_void;
        let current = *slot;
        if current == ours {
            return Ok(());
        }
        // Someone else hooked the same slot after us and calls us in turn;
        // hooking again would make an endless loop.
        if SLOT.load(SeqCst) == slot && current != ORIGINAL.load(SeqCst) {
            return Ok(());
        }
        ORIGINAL.store(current, SeqCst);
        SLOT.store(slot, SeqCst);
        patch(slot, ours)?;
    }
    Ok(())
}
