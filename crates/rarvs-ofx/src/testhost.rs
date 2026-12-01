//! A tiny in-process OpenFX host used to drive the plugin from `cargo test`.
//!
//! It implements just enough of the property, parameter, and image-effect
//! suites for this plugin. OFX getters are C variadics; Rust cannot define
//! variadic functions on stable, so the fixed-argument implementations are
//! transmuted to the variadic field types. The Windows x64 calling convention
//! passes the typed arguments in the same registers, which is what makes this
//! work (the test is Windows-only).

#![cfg(all(test, windows, target_arch = "x86_64"))]

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::mem::transmute;
use std::ptr;
use std::sync::{Mutex, OnceLock};

use openfx::sys::generic::core::{
    OfxHost, OfxPropertySetHandle, OfxRectD, OfxStatus, OfxTime, kOfxActionCreateInstance,
    kOfxActionDescribe, kOfxActionDestroyInstance, kOfxBitDepthFloat, kOfxPropLabel, kOfxPropTime,
    kOfxStatErrBadHandle, kOfxStatOK,
};
use openfx::sys::generic::property::{OfxPropertySuiteV1, kOfxPropertySuite};
use openfx::sys::image_effect_v1::image_effect::{
    OfxImageClipHandle, OfxImageEffectHandle, OfxImageEffectSuiteV1, kOfxImageComponentRGBA,
    kOfxImageEffectActionDescribeInContext, kOfxImageEffectActionGetClipPreferences,
    kOfxImageEffectActionRender, kOfxImageEffectFrameVarying, kOfxImageEffectPropComponents,
    kOfxImageEffectPropPixelDepth, kOfxImageEffectPropPreMultiplication,
    kOfxImageEffectPropSupportedContexts, kOfxImageEffectPropSupportsMultiResolution,
    kOfxImageEffectSuite, kOfxImagePreMultiplied, kOfxImagePropBounds, kOfxImagePropData,
    kOfxImagePropRowBytes,
};
use openfx::sys::image_effect_v1::param::{
    OfxParamHandle, OfxParamSetHandle, OfxParameterSuiteV1, kOfxParamPropDefault,
    kOfxParameterSuite,
};

use rarvs_ffi::Processor;

use crate::params::Values;

static SERIAL: Mutex<()> = Mutex::new(());

thread_local! {
    static HOST: RefCell<HostState> = RefCell::new(HostState::default());
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClipKind {
    Source,
    Output,
}

struct Clip {
    kind: ClipKind,
}

struct Param {
    props: OfxPropertySetHandle,
}

struct ParamSet {
    params: HashMap<String, usize>,
}

struct Effect {
    props: OfxPropertySetHandle,
    params: Option<OfxParamSetHandle>,
    clips: HashMap<String, OfxImageClipHandle>,
}

enum Value {
    Pointer(*mut c_void),
    String(CString),
    Double(f64),
    Int(c_int),
}

struct PropertySet {
    values: HashMap<String, Vec<Value>>,
}

impl PropertySet {
    fn new() -> Self {
        Self {
            values: HashMap::new(),
        }
    }

    fn put(&mut self, key: &str, value: Value) {
        self.values.insert(key.to_string(), vec![value]);
    }

    fn first(&self, key: &str) -> Option<&Value> {
        self.values.get(key).and_then(|values| values.first())
    }
}

#[derive(Default)]
struct HostState {
    props: Vec<Box<PropertySet>>,
    params: Vec<Box<Param>>,
    param_sets: Vec<Box<ParamSet>>,
    effects: Vec<Box<Effect>>,
    clips: Vec<Box<Clip>>,
    effect: Option<OfxImageEffectHandle>,
    source_image: Option<OfxPropertySetHandle>,
    output_image: Option<OfxPropertySetHandle>,
}

impl HostState {
    fn push_props(&mut self, props: PropertySet) -> OfxPropertySetHandle {
        let boxed = Box::new(props);
        let ptr = (&*boxed) as *const PropertySet as *mut PropertySet;
        self.props.push(boxed);
        ptr.cast()
    }

    fn push_param(&mut self, param: Param) -> usize {
        self.params.push(Box::new(param));
        self.params.len() - 1
    }

    fn push_param_set(&mut self, set: ParamSet) -> OfxParamSetHandle {
        self.param_sets.push(Box::new(set));
        let ptr =
            (&*self.param_sets[self.param_sets.len() - 1]) as *const ParamSet as *mut ParamSet;
        ptr.cast()
    }

    fn new_effect(&mut self) -> OfxImageEffectHandle {
        let props = self.push_props(PropertySet::new());
        self.effects.push(Box::new(Effect {
            props,
            params: None,
            clips: HashMap::new(),
        }));
        let effect = (&*self.effects[self.effects.len() - 1]) as *const Effect as *mut Effect;
        let handle: OfxImageEffectHandle = effect.cast();
        self.effect = Some(handle);
        handle
    }

    fn effect_mut(&mut self, handle: OfxImageEffectHandle) -> &mut Effect {
        unsafe { &mut *handle.cast::<Effect>() }
    }
}

fn state<R>(f: impl FnOnce(&mut HostState) -> R) -> R {
    HOST.with(|cell| f(&mut cell.borrow_mut()))
}

fn props(handle: OfxPropertySetHandle) -> &'static mut PropertySet {
    unsafe { &mut *handle.cast::<PropertySet>() }
}

fn key(name: *const c_char) -> String {
    unsafe { CStr::from_ptr(name) }
        .to_string_lossy()
        .into_owned()
}

fn ensure_param_set(effect: OfxImageEffectHandle) -> OfxParamSetHandle {
    state(|host| {
        if let Some(set) = host.effect_mut(effect).params {
            return set;
        }
        let set = host.push_param_set(ParamSet {
            params: HashMap::new(),
        });
        host.effect_mut(effect).params = Some(set);
        set
    })
}

// ---- property suite ----

unsafe extern "C" fn prop_set_pointer(
    handle: OfxPropertySetHandle,
    name: *const c_char,
    _index: c_int,
    value: *mut c_void,
) -> OfxStatus {
    props(handle).put(&key(name), Value::Pointer(value));
    kOfxStatOK
}

unsafe extern "C" fn prop_set_string(
    handle: OfxPropertySetHandle,
    name: *const c_char,
    _index: c_int,
    value: *const c_char,
) -> OfxStatus {
    let value = unsafe { CStr::from_ptr(value) }.to_owned();
    props(handle).put(&key(name), Value::String(value));
    kOfxStatOK
}

unsafe extern "C" fn prop_set_double(
    handle: OfxPropertySetHandle,
    name: *const c_char,
    _index: c_int,
    value: f64,
) -> OfxStatus {
    props(handle).put(&key(name), Value::Double(value));
    kOfxStatOK
}

unsafe extern "C" fn prop_set_int(
    handle: OfxPropertySetHandle,
    name: *const c_char,
    _index: c_int,
    value: c_int,
) -> OfxStatus {
    props(handle).put(&key(name), Value::Int(value));
    kOfxStatOK
}

unsafe extern "C" fn prop_set_pointer_n(
    handle: OfxPropertySetHandle,
    name: *const c_char,
    count: c_int,
    value: *const *mut c_void,
) -> OfxStatus {
    let values = (0..count)
        .map(|i| Value::Pointer(unsafe { *value.add(i as usize) }))
        .collect();
    props(handle).values.insert(key(name), values);
    kOfxStatOK
}

unsafe extern "C" fn prop_set_string_n(
    handle: OfxPropertySetHandle,
    name: *const c_char,
    count: c_int,
    value: *const *const c_char,
) -> OfxStatus {
    let values = (0..count)
        .map(|i| Value::String(unsafe { CStr::from_ptr(*value.add(i as usize)) }.to_owned()))
        .collect();
    props(handle).values.insert(key(name), values);
    kOfxStatOK
}

unsafe extern "C" fn prop_set_double_n(
    handle: OfxPropertySetHandle,
    name: *const c_char,
    count: c_int,
    value: *const f64,
) -> OfxStatus {
    let values = (0..count)
        .map(|i| Value::Double(unsafe { *value.add(i as usize) }))
        .collect();
    props(handle).values.insert(key(name), values);
    kOfxStatOK
}

unsafe extern "C" fn prop_set_int_n(
    handle: OfxPropertySetHandle,
    name: *const c_char,
    count: c_int,
    value: *const c_int,
) -> OfxStatus {
    let values = (0..count)
        .map(|i| Value::Int(unsafe { *value.add(i as usize) }))
        .collect();
    props(handle).values.insert(key(name), values);
    kOfxStatOK
}

unsafe extern "C" fn prop_get_pointer(
    handle: OfxPropertySetHandle,
    name: *const c_char,
    _index: c_int,
    out: *mut *mut c_void,
) -> OfxStatus {
    match props(handle).first(&key(name)) {
        Some(Value::Pointer(value)) => {
            unsafe { *out = *value };
            kOfxStatOK
        }
        _ => kOfxStatErrBadHandle,
    }
}

unsafe extern "C" fn prop_get_string(
    handle: OfxPropertySetHandle,
    name: *const c_char,
    _index: c_int,
    out: *mut *mut c_char,
) -> OfxStatus {
    match props(handle).first(&key(name)) {
        Some(Value::String(value)) => {
            unsafe { *out = value.as_ptr() as *mut c_char };
            kOfxStatOK
        }
        _ => kOfxStatErrBadHandle,
    }
}

unsafe extern "C" fn prop_get_double(
    handle: OfxPropertySetHandle,
    name: *const c_char,
    _index: c_int,
    out: *mut f64,
) -> OfxStatus {
    match props(handle).first(&key(name)) {
        Some(Value::Double(value)) => {
            unsafe { *out = *value };
            kOfxStatOK
        }
        _ => kOfxStatErrBadHandle,
    }
}

unsafe extern "C" fn prop_get_int(
    handle: OfxPropertySetHandle,
    name: *const c_char,
    _index: c_int,
    out: *mut c_int,
) -> OfxStatus {
    match props(handle).first(&key(name)) {
        Some(Value::Int(value)) => {
            unsafe { *out = *value };
            kOfxStatOK
        }
        _ => kOfxStatErrBadHandle,
    }
}

unsafe extern "C" fn prop_get_pointer_n(
    handle: OfxPropertySetHandle,
    name: *const c_char,
    count: c_int,
    out: *mut *mut c_void,
) -> OfxStatus {
    let Some(values) = props(handle).values.get(&key(name)) else {
        return kOfxStatErrBadHandle;
    };
    for (i, value) in values.iter().take(count as usize).enumerate() {
        let Value::Pointer(value) = value else {
            return kOfxStatErrBadHandle;
        };
        unsafe { *out.add(i) = *value };
    }
    kOfxStatOK
}

unsafe extern "C" fn prop_get_string_n(
    handle: OfxPropertySetHandle,
    name: *const c_char,
    count: c_int,
    out: *mut *mut c_char,
) -> OfxStatus {
    let Some(values) = props(handle).values.get(&key(name)) else {
        return kOfxStatErrBadHandle;
    };
    for (i, value) in values.iter().take(count as usize).enumerate() {
        let Value::String(value) = value else {
            return kOfxStatErrBadHandle;
        };
        unsafe { *out.add(i) = value.as_ptr() as *mut c_char };
    }
    kOfxStatOK
}

unsafe extern "C" fn prop_get_double_n(
    handle: OfxPropertySetHandle,
    name: *const c_char,
    count: c_int,
    out: *mut f64,
) -> OfxStatus {
    let Some(values) = props(handle).values.get(&key(name)) else {
        return kOfxStatErrBadHandle;
    };
    for (i, value) in values.iter().take(count as usize).enumerate() {
        let Value::Double(value) = value else {
            return kOfxStatErrBadHandle;
        };
        unsafe { *out.add(i) = *value };
    }
    kOfxStatOK
}

unsafe extern "C" fn prop_get_int_n(
    handle: OfxPropertySetHandle,
    name: *const c_char,
    count: c_int,
    out: *mut c_int,
) -> OfxStatus {
    let Some(values) = props(handle).values.get(&key(name)) else {
        return kOfxStatErrBadHandle;
    };
    for (i, value) in values.iter().take(count as usize).enumerate() {
        let Value::Int(value) = value else {
            return kOfxStatErrBadHandle;
        };
        unsafe { *out.add(i) = *value };
    }
    kOfxStatOK
}

unsafe extern "C" fn prop_reset(handle: OfxPropertySetHandle, name: *const c_char) -> OfxStatus {
    props(handle).values.remove(&key(name));
    kOfxStatOK
}

unsafe extern "C" fn prop_get_dimension(
    handle: OfxPropertySetHandle,
    name: *const c_char,
    out: *mut c_int,
) -> OfxStatus {
    let Some(values) = props(handle).values.get(&key(name)) else {
        return kOfxStatErrBadHandle;
    };
    unsafe { *out = values.len() as c_int };
    kOfxStatOK
}

// ---- parameter suite ----

unsafe extern "C" fn param_define(
    set: OfxParamSetHandle,
    ty: *const c_char,
    name: *const c_char,
    out_props: *mut OfxPropertySetHandle,
) -> OfxStatus {
    let name = key(name);
    let _ = ty;
    state(|host| {
        let props = host.push_props(PropertySet::new());
        let index = host.push_param(Param { props });
        let set = unsafe { &mut *set.cast::<ParamSet>() };
        set.params.insert(name, index);
        if !out_props.is_null() {
            unsafe { *out_props = props };
        }
    });
    kOfxStatOK
}

unsafe extern "C" fn param_get_handle(
    set: OfxParamSetHandle,
    name: *const c_char,
    out_param: *mut OfxParamHandle,
    out_props: *mut OfxPropertySetHandle,
) -> OfxStatus {
    let name = key(name);
    state(|host| {
        let set = unsafe { &*set.cast::<ParamSet>() };
        let Some(index) = set.params.get(&name).copied() else {
            return kOfxStatErrBadHandle;
        };
        let param = &mut host.params[index];
        if !out_param.is_null() {
            unsafe { *out_param = (&mut **param as *mut Param).cast() };
        }
        if !out_props.is_null() {
            unsafe { *out_props = param.props };
        }
        kOfxStatOK
    })
}

unsafe extern "C" fn param_set_get_property_set(
    set: OfxParamSetHandle,
    out: *mut OfxPropertySetHandle,
) -> OfxStatus {
    let props = state(|host| host.push_props(PropertySet::new()));
    unsafe { *out = props };
    let _ = set;
    kOfxStatOK
}

unsafe extern "C" fn param_get_property_set(
    param: OfxParamHandle,
    out: *mut OfxPropertySetHandle,
) -> OfxStatus {
    let param = unsafe { &*param.cast::<Param>() };
    unsafe { *out = param.props };
    kOfxStatOK
}

unsafe fn write_param_value(param: OfxParamHandle, out: *mut c_void) -> OfxStatus {
    let param = unsafe { &*param.cast::<Param>() };
    let Some(value) = props(param.props).first(&key(kOfxParamPropDefault.as_ptr())) else {
        return kOfxStatErrBadHandle;
    };
    match value {
        Value::Int(value) => unsafe { *(out as *mut c_int) = *value },
        Value::Double(value) => unsafe { *(out as *mut f64) = *value },
        Value::String(value) => unsafe {
            *(out as *mut *mut c_char) = value.as_ptr() as *mut c_char
        },
        Value::Pointer(value) => unsafe { *(out as *mut *mut c_void) = *value },
    }
    kOfxStatOK
}

unsafe extern "C" fn param_get_value(param: OfxParamHandle, out: *mut c_void) -> OfxStatus {
    unsafe { write_param_value(param, out) }
}

unsafe extern "C" fn param_get_value_at_time(
    param: OfxParamHandle,
    _time: OfxTime,
    out: *mut c_void,
) -> OfxStatus {
    unsafe { write_param_value(param, out) }
}

// ---- image effect suite ----

unsafe extern "C" fn effect_get_property_set(
    effect: OfxImageEffectHandle,
    out: *mut OfxPropertySetHandle,
) -> OfxStatus {
    let effect = unsafe { &*effect.cast::<Effect>() };
    unsafe { *out = effect.props };
    kOfxStatOK
}

unsafe extern "C" fn effect_get_param_set(
    effect: OfxImageEffectHandle,
    out: *mut OfxParamSetHandle,
) -> OfxStatus {
    let set = ensure_param_set(effect);
    unsafe { *out = set };
    kOfxStatOK
}

unsafe extern "C" fn clip_define(
    effect: OfxImageEffectHandle,
    name: *const c_char,
    out_props: *mut OfxPropertySetHandle,
) -> OfxStatus {
    let name = key(name);
    let kind = if name == "Source" {
        ClipKind::Source
    } else {
        ClipKind::Output
    };
    state(|host| {
        host.clips.push(Box::new(Clip { kind }));
        let clip: OfxImageClipHandle =
            (&*host.clips[host.clips.len() - 1] as *const Clip as *mut Clip).cast();
        host.effect_mut(effect).clips.insert(name, clip);
        let props = host.push_props(PropertySet::new());
        if !out_props.is_null() {
            unsafe { *out_props = props };
        }
    });
    kOfxStatOK
}

unsafe extern "C" fn clip_get_handle(
    effect: OfxImageEffectHandle,
    name: *const c_char,
    out_clip: *mut OfxImageClipHandle,
    out_props: *mut OfxPropertySetHandle,
) -> OfxStatus {
    let name = key(name);
    let clip = state(|host| host.effect_mut(effect).clips.get(&name).copied());
    let Some(clip) = clip else {
        return kOfxStatErrBadHandle;
    };
    unsafe { *out_clip = clip };
    if !out_props.is_null() {
        let props = state(|host| host.push_props(PropertySet::new()));
        unsafe { *out_props = props };
    }
    kOfxStatOK
}

unsafe extern "C" fn clip_get_property_set(
    clip: OfxImageClipHandle,
    out: *mut OfxPropertySetHandle,
) -> OfxStatus {
    let props = state(|host| host.push_props(PropertySet::new()));
    unsafe { *out = props };
    let _ = clip;
    kOfxStatOK
}

unsafe extern "C" fn clip_get_image(
    clip: OfxImageClipHandle,
    _time: OfxTime,
    _region: *const OfxRectD,
    out: *mut OfxPropertySetHandle,
) -> OfxStatus {
    let clip = unsafe { &*clip.cast::<Clip>() };
    let image = state(|host| match clip.kind {
        ClipKind::Source => host.source_image,
        ClipKind::Output => host.output_image,
    });
    let Some(image) = image else {
        return kOfxStatErrBadHandle;
    };
    unsafe { *out = image };
    kOfxStatOK
}

unsafe extern "C" fn clip_release_image(_image: OfxPropertySetHandle) -> OfxStatus {
    kOfxStatOK
}

unsafe extern "C" fn clip_get_region_of_definition(
    _clip: OfxImageClipHandle,
    _time: OfxTime,
    bounds: *mut OfxRectD,
) -> OfxStatus {
    unsafe {
        (*bounds).x1 = 0.0;
        (*bounds).y1 = 0.0;
        (*bounds).x2 = 64.0;
        (*bounds).y2 = 48.0;
    }
    kOfxStatOK
}

unsafe extern "C" fn abort(_effect: OfxImageEffectHandle) -> c_int {
    0
}

// ---- suite tables ----

fn property_suite() -> OfxPropertySuiteV1 {
    OfxPropertySuiteV1 {
        propSetPointer: Some(prop_set_pointer),
        propSetString: Some(prop_set_string),
        propSetDouble: Some(prop_set_double),
        propSetInt: Some(prop_set_int),
        propSetPointerN: Some(prop_set_pointer_n),
        propSetStringN: Some(prop_set_string_n),
        propSetDoubleN: Some(prop_set_double_n),
        propSetIntN: Some(prop_set_int_n),
        propGetPointer: Some(prop_get_pointer),
        propGetString: Some(prop_get_string),
        propGetDouble: Some(prop_get_double),
        propGetInt: Some(prop_get_int),
        propGetPointerN: Some(prop_get_pointer_n),
        propGetStringN: Some(prop_get_string_n),
        propGetDoubleN: Some(prop_get_double_n),
        propGetIntN: Some(prop_get_int_n),
        propReset: Some(prop_reset),
        propGetDimension: Some(prop_get_dimension),
    }
}

fn parameter_suite() -> OfxParameterSuiteV1 {
    OfxParameterSuiteV1 {
        paramDefine: Some(param_define),
        paramGetHandle: Some(param_get_handle),
        paramSetGetPropertySet: Some(param_set_get_property_set),
        paramGetPropertySet: Some(param_get_property_set),
        paramGetValue: Some(unsafe {
            transmute::<
                unsafe extern "C" fn(OfxParamHandle, *mut c_void) -> OfxStatus,
                unsafe extern "C" fn(OfxParamHandle, ...) -> OfxStatus,
            >(param_get_value)
        }),
        paramGetValueAtTime: Some(unsafe {
            transmute::<
                unsafe extern "C" fn(OfxParamHandle, OfxTime, *mut c_void) -> OfxStatus,
                unsafe extern "C" fn(OfxParamHandle, OfxTime, ...) -> OfxStatus,
            >(param_get_value_at_time)
        }),
        paramGetDerivative: None,
        paramGetIntegral: None,
        paramSetValue: None,
        paramSetValueAtTime: None,
        paramGetNumKeys: None,
        paramGetKeyTime: None,
        paramGetKeyIndex: None,
        paramDeleteKey: None,
        paramDeleteAllKeys: None,
        paramCopy: None,
        paramEditBegin: None,
        paramEditEnd: None,
    }
}

fn image_effect_suite() -> OfxImageEffectSuiteV1 {
    OfxImageEffectSuiteV1 {
        getPropertySet: Some(effect_get_property_set),
        getParamSet: Some(effect_get_param_set),
        clipDefine: Some(clip_define),
        clipGetHandle: Some(clip_get_handle),
        clipGetPropertySet: Some(clip_get_property_set),
        clipGetImage: Some(clip_get_image),
        clipReleaseImage: Some(clip_release_image),
        clipGetRegionOfDefinition: Some(clip_get_region_of_definition),
        abort: Some(abort),
        imageMemoryAlloc: None,
        imageMemoryFree: None,
        imageMemoryLock: None,
        imageMemoryUnlock: None,
    }
}

static PROPERTY: OnceLock<OfxPropertySuiteV1> = OnceLock::new();
static PARAMETER: OnceLock<OfxParameterSuiteV1> = OnceLock::new();
static EFFECT: OnceLock<OfxImageEffectSuiteV1> = OnceLock::new();

unsafe extern "C" fn fetch_suite(
    _host: OfxPropertySetHandle,
    name: *const c_char,
    _version: c_int,
) -> *const c_void {
    let name = unsafe { CStr::from_ptr(name) };
    if name == kOfxPropertySuite {
        PROPERTY.get_or_init(property_suite) as *const OfxPropertySuiteV1 as *const c_void
    } else if name == kOfxParameterSuite {
        PARAMETER.get_or_init(parameter_suite) as *const OfxParameterSuiteV1 as *const c_void
    } else if name == kOfxImageEffectSuite {
        EFFECT.get_or_init(image_effect_suite) as *const OfxImageEffectSuiteV1 as *const c_void
    } else {
        ptr::null()
    }
}

fn install() {
    let host = Box::leak(Box::new(OfxHost {
        host: ptr::null_mut(),
        fetchSuite: Some(fetch_suite),
    }));
    unsafe {
        crate::OfxSetHost(host);
        assert_eq!(crate::OfxGetNumberOfPlugins(), 1);
        let plugin = &*crate::OfxGetPlugin(0);
        assert!(!plugin.pluginIdentifier.is_null());
        (plugin.setHost.unwrap())(host);
    }
}

fn action(
    name: &CStr,
    effect: OfxImageEffectHandle,
    in_args: OfxPropertySetHandle,
    out_args: OfxPropertySetHandle,
) -> OfxStatus {
    let plugin = unsafe { &*crate::OfxGetPlugin(0) };
    unsafe { (plugin.mainEntry.unwrap())(name.as_ptr(), effect.cast(), in_args, out_args) }
}

fn new_props() -> OfxPropertySetHandle {
    state(|host| host.push_props(PropertySet::new()))
}

fn set_double(handle: OfxPropertySetHandle, name: &CStr, value: f64) {
    props(handle).put(&name.to_string_lossy(), Value::Double(value));
}

fn set_param_default(name: &str, value: Value) {
    state(|host| {
        let effect = host.effect.unwrap();
        if host.effect_mut(effect).params.is_none() {
            let set = host.push_param_set(ParamSet {
                params: HashMap::new(),
            });
            host.effect_mut(effect).params = Some(set);
        }
        let set = host.effect_mut(effect).params.unwrap();
        let set = unsafe { &*set.cast::<ParamSet>() };
        let index = set.params[name];
        let param = &mut host.params[index];
        props(param.props).put(kOfxParamPropDefault.to_string_lossy().as_ref(), value);
    });
}

fn image_props(width: usize, height: usize, data: *mut c_void) -> OfxPropertySetHandle {
    let handle = new_props();
    let set = props(handle);
    set.values.insert(
        kOfxImagePropBounds.to_string_lossy().into_owned(),
        vec![
            Value::Int(0),
            Value::Int(0),
            Value::Int(width as c_int),
            Value::Int(height as c_int),
        ],
    );
    set.put(
        &kOfxImagePropRowBytes.to_string_lossy(),
        Value::Int((width * 4 * 4) as c_int),
    );
    set.put(&kOfxImagePropData.to_string_lossy(), Value::Pointer(data));
    set.put(
        &kOfxImageEffectPropPixelDepth.to_string_lossy(),
        Value::String(kOfxBitDepthFloat.to_owned()),
    );
    set.put(
        &kOfxImageEffectPropComponents.to_string_lossy(),
        Value::String(kOfxImageComponentRGBA.to_owned()),
    );
    set.put(
        &kOfxImageEffectPropPreMultiplication.to_string_lossy(),
        Value::String(kOfxImagePreMultiplied.to_owned()),
    );
    handle
}

fn get_string(handle: OfxPropertySetHandle, name: &str) -> String {
    match props(handle).first(name) {
        Some(Value::String(value)) => value.to_string_lossy().into_owned(),
        _ => String::new(),
    }
}

fn get_int(handle: OfxPropertySetHandle, name: &str) -> c_int {
    match props(handle).first(name) {
        Some(Value::Int(value)) => *value,
        _ => -1,
    }
}

fn patterned_input(width: usize, height: usize) -> Vec<f32> {
    let mut pixels = vec![0.0f32; width * height * 4];
    for y in 0..height {
        for x in 0..width {
            let i = (y * width + x) * 4;
            let bars = (x * 8 / width) as u8;
            let level = [0.9, 0.1, 0.7, 0.3, 0.5, 0.2, 0.8, 0.4][bars.min(7) as usize];
            pixels[i] = level;
            pixels[i + 1] = level * 0.8;
            pixels[i + 2] = 1.0 - level;
            pixels[i + 3] = 1.0;
        }
    }
    pixels
}

fn flip_vertical(pixels: &[f32], width: usize, height: usize) -> Vec<f32> {
    let stride = width * 4;
    let mut flipped = vec![0.0; pixels.len()];
    for y in 0..height {
        flipped[y * stride..(y + 1) * stride]
            .copy_from_slice(&pixels[(height - 1 - y) * stride..(height - y) * stride]);
    }
    flipped
}

#[test]
fn plugin_round_trip_and_cache() {
    let _guard = SERIAL.lock();
    install();

    let effect = state(|host| host.new_effect());
    let effect_props = state(|host| host.effect_mut(effect).props);
    set_double(
        effect_props,
        crate::kOfxImageEffectPropFrameRate,
        30000.0 / 1001.0,
    );

    // describe: OFX passes NULL in/out args; the descriptor property set is
    // fetched from the handle.
    assert_eq!(
        action(kOfxActionDescribe, effect, ptr::null_mut(), ptr::null_mut()),
        kOfxStatOK
    );
    assert_eq!(
        get_string(effect_props, kOfxPropLabel.to_string_lossy().as_ref()),
        "RARVS VHS"
    );
    assert_eq!(
        get_string(
            effect_props,
            kOfxImageEffectPropSupportedContexts
                .to_string_lossy()
                .as_ref()
        ),
        "OfxImageEffectContextFilter"
    );
    assert_eq!(
        get_int(
            effect_props,
            kOfxImageEffectPropSupportsMultiResolution
                .to_string_lossy()
                .as_ref()
        ),
        1
    );

    // describeInContext defines the parameters and clips
    assert_eq!(
        action(
            kOfxImageEffectActionDescribeInContext,
            effect,
            ptr::null_mut(),
            ptr::null_mut()
        ),
        kOfxStatOK
    );
    let set = state(|host| host.effect_mut(effect).params.unwrap());
    let names = unsafe { &*set.cast::<ParamSet>() }.params.clone();
    for name in [
        crate::P_STANDARD,
        crate::P_FORMAT,
        crate::P_WEAR,
        crate::P_NOISE,
        crate::P_SHAKE,
        crate::P_FADE,
        crate::P_SEED,
        crate::P_TRANSFER,
        crate::P_OVERRIDES,
    ] {
        assert!(names.contains_key(name), "missing parameter {name}");
    }

    set_param_default(crate::P_WEAR, Value::Double(50.0));

    // createInstance
    assert_eq!(
        action(
            kOfxActionCreateInstance,
            effect,
            ptr::null_mut(),
            ptr::null_mut()
        ),
        kOfxStatOK
    );

    // clip preferences request float RGBA in and out
    let prefs = new_props();
    assert_eq!(
        action(
            kOfxImageEffectActionGetClipPreferences,
            effect,
            ptr::null_mut(),
            prefs
        ),
        kOfxStatOK
    );
    assert_eq!(
        get_string(prefs, "OfxImageClipPropComponents_Output"),
        "OfxImageComponentRGBA"
    );
    assert_eq!(
        get_string(prefs, "OfxImageClipPropDepth_Output"),
        "OfxBitDepthFloat"
    );
    assert_eq!(
        get_string(prefs, "OfxImageClipPropComponents_Source"),
        "OfxImageComponentRGBA"
    );
    assert_eq!(
        get_int(
            prefs,
            kOfxImageEffectFrameVarying.to_string_lossy().as_ref()
        ),
        1
    );

    // Use the simulation grid as the host frame: the render path then skips
    // both resizes and this test compares the processor/cache wiring directly.
    let values = Values {
        wear: 50.0,
        ..Values::default()
    };
    let params = crate::params::build(&values).unwrap();
    let (width, height) = Processor::new(params.clone(), 30000, 1001)
        .unwrap()
        .core_size();
    // OFX image data starts at the lower-left corner, so the mock host stores
    // the image bottom-up. The plug-in flips it into the processor's top-down
    // frame and flips the result back.
    let input_top_down = patterned_input(width, height);
    let input = flip_vertical(&input_top_down, width, height);
    let mut output = vec![0.0f32; width * height * 4];
    let input_image = image_props(width, height, input.as_ptr() as *mut c_void);
    let output_image = image_props(width, height, output.as_mut_ptr() as *mut c_void);
    state(|host| {
        host.source_image = Some(input_image);
        host.output_image = Some(output_image);
    });

    let in_args = new_props();
    set_double(in_args, kOfxPropTime, 0.0);
    assert_eq!(
        action(
            kOfxImageEffectActionRender,
            effect,
            in_args,
            ptr::null_mut()
        ),
        kOfxStatOK
    );

    // Same params, frame rate, and seed as the direct processor.
    let mut direct = Processor::new(params, 30000, 1001).unwrap();
    let mut linear = input_top_down.clone();
    rarvs_ffi::display::display_to_linear(&mut linear);
    let mut expected = vec![0.0f32; width * height * 4];
    direct
        .process_rgba_f32(&linear, &mut expected, width, height, 1)
        .unwrap();
    rarvs_ffi::display::linear_to_display(&mut expected);
    let output_top_down = flip_vertical(&output, width, height);
    for (index, (got, want)) in output_top_down.iter().zip(&expected).enumerate() {
        assert!((got - want).abs() < 1e-5, "pixel {index}: {got} != {want}");
    }
    assert!(
        output_top_down
            .iter()
            .zip(&input_top_down)
            .any(|(a, b)| (a - b).abs() > 1e-3),
        "effect did not change the image"
    );

    // A repeated render of the same frame must not advance the tape.
    let first = output.clone();
    assert_eq!(
        action(
            kOfxImageEffectActionRender,
            effect,
            in_args,
            ptr::null_mut()
        ),
        kOfxStatOK
    );
    assert_eq!(output, first);

    // The next frame continues the tape state and matches the direct processor.
    set_double(in_args, kOfxPropTime, 1.0);
    output.fill(0.0);
    assert_eq!(
        action(
            kOfxImageEffectActionRender,
            effect,
            in_args,
            ptr::null_mut()
        ),
        kOfxStatOK
    );
    let mut expected_next = vec![0.0f32; width * height * 4];
    direct
        .process_rgba_f32(&linear, &mut expected_next, width, height, 1)
        .unwrap();
    rarvs_ffi::display::linear_to_display(&mut expected_next);
    let output_next = flip_vertical(&output, width, height);
    for (index, (got, want)) in output_next.iter().zip(&expected_next).enumerate() {
        assert!(
            (got - want).abs() < 1e-5,
            "frame 1 pixel {index}: {got} != {want}"
        );
    }

    // Non-core host size: exercise the display resize and the cache-size
    // change. The plug-in should still change the image and cache the result.
    let (proxy_width, proxy_height) = (320, 240);
    let proxy_input_top_down = patterned_input(proxy_width, proxy_height);
    let proxy_input = flip_vertical(&proxy_input_top_down, proxy_width, proxy_height);
    let mut proxy_output = vec![0.0f32; proxy_width * proxy_height * 4];
    let proxy_input_image = image_props(
        proxy_width,
        proxy_height,
        proxy_input.as_ptr() as *mut c_void,
    );
    let proxy_output_image = image_props(
        proxy_width,
        proxy_height,
        proxy_output.as_mut_ptr() as *mut c_void,
    );
    state(|host| {
        host.source_image = Some(proxy_input_image);
        host.output_image = Some(proxy_output_image);
    });
    set_double(in_args, kOfxPropTime, 2.0);
    assert_eq!(
        action(
            kOfxImageEffectActionRender,
            effect,
            in_args,
            ptr::null_mut()
        ),
        kOfxStatOK
    );
    assert!(
        proxy_output
            .iter()
            .zip(&proxy_input)
            .any(|(a, b)| (a - b).abs() > 1e-3),
        "proxy-sized effect did not change the image"
    );
    let proxy_first = proxy_output.clone();
    assert_eq!(
        action(
            kOfxImageEffectActionRender,
            effect,
            in_args,
            ptr::null_mut()
        ),
        kOfxStatOK
    );
    assert_eq!(proxy_output, proxy_first);

    assert_eq!(
        action(
            kOfxActionDestroyInstance,
            effect,
            ptr::null_mut(),
            ptr::null_mut()
        ),
        kOfxStatOK
    );
}
