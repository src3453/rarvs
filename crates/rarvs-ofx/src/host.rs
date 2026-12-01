//! Safe access to the host suites and small property helpers.
//!
//! OpenFX hands the plugin a `fetchSuite` callback in `OfxSetHost`; every suite
//! pointer stays valid for the lifetime of the loaded binary. We keep them in
//! atomics rather than a `OnceLock` so a host that reloads the bundle into the
//! same process still gets the newest pointers.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr;
use std::sync::atomic::{AtomicPtr, Ordering};

use openfx::sys::generic::core::{OfxHost, OfxPropertySetHandle, kOfxPropInstanceData, kOfxStatOK};
use openfx::sys::generic::property::{OfxPropertySuiteV1, kOfxPropertySuite};
use openfx::sys::image_effect_v1::image_effect::{OfxImageEffectSuiteV1, kOfxImageEffectSuite};
use openfx::sys::image_effect_v1::message::{
    OfxMessageSuiteV1, kOfxMessageError, kOfxMessageSuite,
};
use openfx::sys::image_effect_v1::param::{OfxParameterSuiteV1, kOfxParameterSuite};

static PROPERTY: AtomicPtr<OfxPropertySuiteV1> = AtomicPtr::new(ptr::null_mut());

static IMAGE_EFFECT: AtomicPtr<OfxImageEffectSuiteV1> = AtomicPtr::new(ptr::null_mut());
static PARAMETER: AtomicPtr<OfxParameterSuiteV1> = AtomicPtr::new(ptr::null_mut());
static MESSAGE: AtomicPtr<OfxMessageSuiteV1> = AtomicPtr::new(ptr::null_mut());

/// Fetch the host suites. Called from the plugin entry point's `set_host`.
///
/// # Safety
/// `host` must be the pointer passed by the host to `OfxSetHost` during the
/// current call.
pub unsafe fn install(host: *mut OfxHost) {
    let Some(host) = (unsafe { host.as_ref() }) else {
        return;
    };
    let Some(fetch) = host.fetchSuite else {
        return;
    };
    unsafe {
        PROPERTY.store(
            fetch(host.host, kOfxPropertySuite.as_ptr(), 1)
                .cast::<OfxPropertySuiteV1>()
                .cast_mut(),
            Ordering::Release,
        );
        IMAGE_EFFECT.store(
            fetch(host.host, kOfxImageEffectSuite.as_ptr(), 1)
                .cast::<OfxImageEffectSuiteV1>()
                .cast_mut(),
            Ordering::Release,
        );
        PARAMETER.store(
            fetch(host.host, kOfxParameterSuite.as_ptr(), 1)
                .cast::<OfxParameterSuiteV1>()
                .cast_mut(),
            Ordering::Release,
        );
        MESSAGE.store(
            fetch(host.host, kOfxMessageSuite.as_ptr(), 1)
                .cast::<OfxMessageSuiteV1>()
                .cast_mut(),
            Ordering::Release,
        );
    }
}

fn suite<T>(slot: &AtomicPtr<T>) -> Option<&'static T> {
    let ptr = slot.load(Ordering::Acquire);
    // SAFETY: the host guarantees suite pointers live as long as the binary.
    (!ptr.is_null()).then(|| unsafe { &*ptr })
}

pub fn property() -> Option<&'static OfxPropertySuiteV1> {
    suite(&PROPERTY)
}

pub fn image_effect() -> Option<&'static OfxImageEffectSuiteV1> {
    suite(&IMAGE_EFFECT)
}

pub fn parameter() -> Option<&'static OfxParameterSuiteV1> {
    suite(&PARAMETER)
}

pub fn message() -> Option<&'static OfxMessageSuiteV1> {
    suite(&MESSAGE)
}

fn double_quote(message: &str) -> CString {
    let escaped = message.replace('%', "%%");
    CString::new(escaped).unwrap_or_else(|_| CString::new("RARVS error").unwrap())
}

/// Report a one-off error through the optional message suite. Errors during
/// render must not spam the host once per frame, so callers compare against
/// their previous message first.
pub fn report_error(handle: *mut c_void, text: &str) {
    let Some(suite) = message().and_then(|s| s.message) else {
        return;
    };
    let text = double_quote(text);
    unsafe {
        (suite)(
            handle,
            kOfxMessageError.as_ptr(),
            c"rarvs".as_ptr(),
            text.as_ptr(),
        );
    }
}

pub fn set_string(props: OfxPropertySetHandle, name: &CStr, value: &CStr) -> bool {
    let Some(suite) = property().and_then(|s| s.propSetString) else {
        return false;
    };
    unsafe { (suite)(props, name.as_ptr(), 0, value.as_ptr()) == kOfxStatOK }
}

pub fn set_strings(props: OfxPropertySetHandle, name: &CStr, values: &[&CStr]) -> bool {
    let Some(suite) = property().and_then(|s| s.propSetStringN) else {
        return false;
    };
    let pointers: Vec<*const c_char> = values.iter().map(|v| v.as_ptr()).collect();
    unsafe {
        (suite)(
            props,
            name.as_ptr(),
            pointers.len() as c_int,
            pointers.as_ptr(),
        ) == kOfxStatOK
    }
}

pub fn set_int(props: OfxPropertySetHandle, name: &CStr, value: c_int) -> bool {
    let Some(suite) = property().and_then(|s| s.propSetInt) else {
        return false;
    };
    unsafe { (suite)(props, name.as_ptr(), 0, value) == kOfxStatOK }
}

pub fn set_double(props: OfxPropertySetHandle, name: &CStr, value: f64) -> bool {
    let Some(suite) = property().and_then(|s| s.propSetDouble) else {
        return false;
    };
    unsafe { (suite)(props, name.as_ptr(), 0, value) == kOfxStatOK }
}

pub fn set_pointer(props: OfxPropertySetHandle, name: &CStr, value: *mut c_void) -> bool {
    let Some(suite) = property().and_then(|s| s.propSetPointer) else {
        return false;
    };
    unsafe { (suite)(props, name.as_ptr(), 0, value) == kOfxStatOK }
}

pub fn get_int(props: OfxPropertySetHandle, name: &CStr) -> Option<c_int> {
    let suite = property()?.propGetInt?;
    let mut value = 0;
    (unsafe { (suite)(props, name.as_ptr(), 0, &mut value) } == kOfxStatOK).then_some(value)
}

pub fn get_double(props: OfxPropertySetHandle, name: &CStr) -> Option<f64> {
    let suite = property()?.propGetDouble?;
    let mut value = 0.0;
    (unsafe { (suite)(props, name.as_ptr(), 0, &mut value) } == kOfxStatOK).then_some(value)
}

pub fn get_int4(props: OfxPropertySetHandle, name: &CStr) -> Option<[c_int; 4]> {
    let suite = property()?.propGetIntN?;
    let mut value = [0; 4];
    (unsafe { (suite)(props, name.as_ptr(), 4, value.as_mut_ptr()) } == kOfxStatOK).then_some(value)
}

pub fn get_pointer(props: OfxPropertySetHandle, name: &CStr) -> Option<*mut c_void> {
    let suite = property()?.propGetPointer?;
    let mut value: *mut c_void = ptr::null_mut();
    (unsafe { (suite)(props, name.as_ptr(), 0, &mut value) } == kOfxStatOK).then_some(value)
}

/// Copy a string property into an owned `String`. Empty or missing values
/// return `None`.
pub fn get_string(props: OfxPropertySetHandle, name: &CStr) -> Option<String> {
    let suite = property()?.propGetString?;
    let mut value: *mut c_char = ptr::null_mut();
    if unsafe { (suite)(props, name.as_ptr(), 0, &mut value) } != kOfxStatOK || value.is_null() {
        return None;
    }
    Some(
        unsafe { CStr::from_ptr(value) }
            .to_string_lossy()
            .into_owned(),
    )
}

/// Read the instance pointer stored in the effect's property set.
pub fn get_instance_data(props: OfxPropertySetHandle) -> Option<*mut c_void> {
    get_pointer(props, kOfxPropInstanceData)
}

pub fn set_instance_data(props: OfxPropertySetHandle, data: *mut c_void) -> bool {
    set_pointer(props, kOfxPropInstanceData, data)
}

/// Convenience for the clip name property used by clip preference keys.
pub fn clip_property(clip: &str, property: &str) -> CString {
    CString::new(format!("OfxImageClipProp{property}_{clip}")).unwrap()
}
