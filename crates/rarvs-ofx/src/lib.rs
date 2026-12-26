//! OpenFX image-effect plugin for the RARVS VHS simulator.
//!
//! The plugin is a filter: it consumes the `Source` clip and writes the
//! degraded result to `Output`. One instance keeps the tape/decoder state
//! between frames; a backwards jump or a skipped range restarts the
//! simulation, and a repeated request for the same frame is answered from a
//! cache so repeated interactive renders do not advance the tape twice.
//!
//! See `integrations/openfx/README.md` for packaging and installation.

mod host;
pub mod params;

#[cfg(test)]
mod testhost;

use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::ptr;
use std::sync::Mutex;

use openfx::sys::generic::core::{
    OfxHost, OfxPlugin, OfxPropertySetHandle, OfxStatus, kOfxActionCreateInstance,
    kOfxActionDescribe, kOfxActionDestroyInstance, kOfxBitDepthFloat, kOfxPropInstanceData,
    kOfxPropLabel, kOfxPropShortLabel, kOfxPropTime, kOfxStatErrBadHandle,
    kOfxStatErrMissingHostFeature, kOfxStatFailed, kOfxStatOK, kOfxStatReplyDefault,
};
use openfx::sys::image_effect_v1::image_effect::{
    OfxImageClipHandle, OfxImageEffectHandle, kOfxImageComponentRGBA,
    kOfxImageEffectActionBeginSequenceRender, kOfxImageEffectActionDescribeInContext,
    kOfxImageEffectActionEndSequenceRender, kOfxImageEffectActionGetClipPreferences,
    kOfxImageEffectActionGetFramesNeeded, kOfxImageEffectActionGetRegionOfDefinition,
    kOfxImageEffectActionGetRegionsOfInterest, kOfxImageEffectActionGetTimeDomain,
    kOfxImageEffectActionIsIdentity, kOfxImageEffectActionRender, kOfxImageEffectFrameVarying,
    kOfxImageEffectInstancePropSequentialRender, kOfxImageEffectOutputClipName,
    kOfxImageEffectPluginApi, kOfxImageEffectPluginApiVersion, kOfxImageEffectPluginPropGrouping,
    kOfxImageEffectPluginPropHostFrameThreading, kOfxImageEffectPluginPropSingleInstance,
    kOfxImageEffectPluginRenderThreadSafety, kOfxImageEffectPropComponents,
    kOfxImageEffectPropFrameRate, kOfxImageEffectPropPixelDepth,
    kOfxImageEffectPropPreMultiplication, kOfxImageEffectPropSetableFielding,
    kOfxImageEffectPropSupportedComponents, kOfxImageEffectPropSupportedContexts,
    kOfxImageEffectPropSupportedPixelDepths, kOfxImageEffectPropSupportsMultiResolution,
    kOfxImageEffectPropSupportsMultipleClipDepths, kOfxImageEffectPropSupportsMultipleClipPARs,
    kOfxImageEffectPropSupportsTiles, kOfxImageEffectPropTemporalClipAccess,
    kOfxImageEffectRenderInstanceSafe, kOfxImageEffectSimpleSourceClipName, kOfxImagePreMultiplied,
    kOfxImagePropBounds, kOfxImagePropData, kOfxImagePropRowBytes,
};
use openfx::sys::image_effect_v1::param::{
    OfxParamHandle, OfxParamSetHandle, OfxParameterSuiteV1, kOfxParamPropAnimates,
    kOfxParamPropChoiceOption, kOfxParamPropDefault, kOfxParamPropDigits, kOfxParamPropDisplayMax,
    kOfxParamPropDisplayMin, kOfxParamPropGroupOpen, kOfxParamPropIncrement, kOfxParamPropMax,
    kOfxParamPropMin, kOfxParamPropParent, kOfxParamTypeChoice, kOfxParamTypeDouble,
    kOfxParamTypeGroup, kOfxParamTypeInteger, kOfxParamTypeString,
};

use openfx::sys_plugin_helpers::{Plugin, Plugins};
use openfx::{export_plugins, plugin_struct};

use rarvs_ffi::{Processor, display};
use rarvs_ntsc::params::Params;

use params::{Transfer, Values};

const PLUGIN_IDENTIFIER: &CStr = c"com.rarvs.VHS";
const PLUGIN_LABEL: &CStr = c"RARVS VHS";
const PLUGIN_SHORT_LABEL: &CStr = c"RARVS";
const PLUGIN_GROUP: &CStr = c"RARVS";

// Parameter names. Keep them stable: saved projects identify params by name.
const P_STANDARD: &str = "standard";
const P_FORMAT: &str = "format";
const P_WEAR: &str = "wear";
const P_NOISE: &str = "noise";
const P_SHAKE: &str = "shake";
const P_FADE: &str = "fade";
const P_SEED: &str = "seed";
const P_TRANSFER: &str = "transfer";
const P_OVERRIDES: &str = "params_json";

const G_TAPE: &str = "rarvs_tape";
const G_ADVANCED: &str = "rarvs_advanced";

const STANDARD_LABELS: &[&str] = &["NTSC", "PAL"];
const FORMAT_LABELS: &[&str] = &[
    "VHS",
    "S-VHS",
    "Beta",
    "Super Beta",
    "Video8",
    "Hi8",
    "DV",
    "Digital8",
    "Betacam",
    "Betacam SP",
    "U-matic",
    "U-matic SP",
    "1-inch Type C",
    "Hi8 XR",
    "VHS-C",
    "S-VHS-C",
];
const TRANSFER_LABELS: &[&str] = &["Video (sRGB)", "Linear"];

struct ParamHandles {
    standard: Option<OfxParamHandle>,
    format: Option<OfxParamHandle>,
    wear: Option<OfxParamHandle>,
    noise: Option<OfxParamHandle>,
    shake: Option<OfxParamHandle>,
    fade: Option<OfxParamHandle>,
    seed: Option<OfxParamHandle>,
    transfer: Option<OfxParamHandle>,
    overrides: Option<OfxParamHandle>,
}

impl ParamHandles {
    unsafe fn fetch(set: OfxParamSetHandle) -> Option<Self> {
        let suite = host::parameter()?;
        let get = suite.paramGetHandle?;
        let mut handles = Self {
            standard: None,
            format: None,
            wear: None,
            noise: None,
            shake: None,
            fade: None,
            seed: None,
            transfer: None,
            overrides: None,
        };
        let fetch = |name: &str| -> Option<OfxParamHandle> {
            let name = CString::new(name).ok()?;
            let mut handle: OfxParamHandle = ptr::null_mut();
            let status = unsafe { (get)(set, name.as_ptr(), &mut handle, ptr::null_mut()) };
            (status == kOfxStatOK).then_some(handle)
        };
        handles.standard = fetch(P_STANDARD);
        handles.format = fetch(P_FORMAT);
        handles.wear = fetch(P_WEAR);
        handles.noise = fetch(P_NOISE);
        handles.shake = fetch(P_SHAKE);
        handles.fade = fetch(P_FADE);
        handles.seed = fetch(P_SEED);
        handles.transfer = fetch(P_TRANSFER);
        handles.overrides = fetch(P_OVERRIDES);
        Some(handles)
    }

    unsafe fn read(&self, time: f64) -> Values {
        let mut values = Values::default();
        if let Some(handle) = self.standard {
            values.standard_index = unsafe { int_value(handle, time) };
        }
        if let Some(handle) = self.format {
            values.format_index = unsafe { int_value(handle, time) };
        }
        if let Some(handle) = self.wear {
            values.wear = unsafe { double_value(handle, time) };
        }
        if let Some(handle) = self.noise {
            values.noise = unsafe { double_value(handle, time) };
        }
        if let Some(handle) = self.shake {
            values.shake = unsafe { double_value(handle, time) };
        }
        if let Some(handle) = self.fade {
            values.fade = unsafe { double_value(handle, time) };
        }
        if let Some(handle) = self.seed {
            values.seed = unsafe { int_value(handle, time) };
        }
        if let Some(handle) = self.transfer {
            values.transfer_index = unsafe { int_value(handle, time) };
        }
        if let Some(handle) = self.overrides {
            values.overrides = unsafe { string_value(handle, time) };
        }
        values
    }
}

unsafe fn int_value(handle: OfxParamHandle, time: f64) -> c_int {
    let Some(get) = host::parameter().and_then(|suite| suite.paramGetValueAtTime) else {
        return 0;
    };
    let mut value: c_int = 0;
    unsafe { (get)(handle, time, &mut value) };
    value
}

unsafe fn double_value(handle: OfxParamHandle, time: f64) -> f64 {
    let Some(get) = host::parameter().and_then(|suite| suite.paramGetValueAtTime) else {
        return 0.0;
    };
    let mut value = 0.0;
    unsafe { (get)(handle, time, &mut value) };
    value
}

unsafe fn string_value(handle: OfxParamHandle, time: f64) -> String {
    let Some(get) = host::parameter().and_then(|suite| suite.paramGetValueAtTime) else {
        return String::new();
    };
    let mut value: *mut c_char = ptr::null_mut();
    unsafe { (get)(handle, time, &mut value) };
    if value.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(value) }
        .to_string_lossy()
        .into_owned()
}

struct Instance {
    source: OfxImageClipHandle,
    output: OfxImageClipHandle,
    params: ParamHandles,
    processor: Processor,
    last_params: Params,
    last_transfer: Transfer,
    last_time: Option<f64>,
    cached: Option<(f64, Vec<f32>)>,
    reported: Option<String>,
    /// Reused host-size, core-size and scratch buffers. A render allocates
    /// only when the host frame size or the TV standard changes.
    host_pixels: Vec<f32>,
    core_input: Vec<f32>,
    core_output: Vec<f32>,
}

impl Instance {
    unsafe fn new(
        effect: OfxImageEffectHandle,
        effect_props: OfxPropertySetHandle,
    ) -> Result<Self, String> {
        let suite = host::image_effect().ok_or("image effect suite is unavailable")?;
        let get_param_set = suite.getParamSet.ok_or("host has no getParamSet")?;
        let mut param_set: OfxParamSetHandle = ptr::null_mut();
        if unsafe { (get_param_set)(effect, &mut param_set) } != kOfxStatOK {
            return Err("could not fetch the parameter set".to_string());
        }
        let param_handles = unsafe { ParamHandles::fetch(param_set) }
            .ok_or("could not fetch the OFX parameters")?;

        let mut source: OfxImageClipHandle = ptr::null_mut();
        let mut output: OfxImageClipHandle = ptr::null_mut();
        let clip_get = suite.clipGetHandle.ok_or("host has no clipGetHandle")?;
        unsafe {
            (clip_get)(
                effect,
                kOfxImageEffectSimpleSourceClipName.as_ptr(),
                &mut source,
                ptr::null_mut(),
            );
            (clip_get)(
                effect,
                kOfxImageEffectOutputClipName.as_ptr(),
                &mut output,
                ptr::null_mut(),
            );
        }

        let frame_rate = host::get_double(effect_props, kOfxImageEffectPropFrameRate)
            .unwrap_or(24.0)
            .max(1.0);
        let (fps_num, fps_den) = frame_rate_rational(frame_rate);
        let values = unsafe { param_handles.read(0.0) };
        let last_transfer = values.transfer();
        let initial = params::build(&values).unwrap_or_default();
        let processor = Processor::new(initial.clone(), fps_num, fps_den)?;
        Ok(Self {
            source,
            output,
            params: param_handles,
            processor,
            last_params: initial,
            last_transfer,
            last_time: None,
            cached: None,
            reported: None,
            host_pixels: Vec::new(),
            core_input: Vec::new(),
            core_output: Vec::new(),
        })
    }

    fn report(&mut self, effect: OfxImageEffectHandle, message: String) {
        if self.reported.as_deref() != Some(message.as_str()) {
            host::report_error(effect.cast(), &message);
            self.reported = Some(message);
        }
    }
}

unsafe fn effect_properties(effect: OfxImageEffectHandle) -> Option<OfxPropertySetHandle> {
    let get = host::image_effect()?.getPropertySet?;
    let mut props: OfxPropertySetHandle = ptr::null_mut();
    (unsafe { (get)(effect, &mut props) } == kOfxStatOK).then_some(props)
}

unsafe fn instance(effect: OfxImageEffectHandle) -> Option<&'static Mutex<Instance>> {
    let props = unsafe { effect_properties(effect) }?;
    let data = host::get_instance_data(props)?;
    if data.is_null() {
        return None;
    }
    Some(unsafe { &*data.cast::<Mutex<Instance>>() })
}

fn frame_rate_rational(fps: f64) -> (u32, u32) {
    if !(fps.is_finite() && fps > 0.0) {
        return (24, 1);
    }
    for denominator in [1u32, 1001, 1000, 100, 10] {
        let numerator = (fps * denominator as f64).round();
        if numerator >= 1.0 && (numerator / denominator as f64 - fps).abs() < 0.01 {
            return (numerator as u32, denominator);
        }
    }
    (fps.round().max(1.0) as u32, 1)
}

unsafe fn describe(handle: OfxImageEffectHandle, _out: OfxPropertySetHandle) -> OfxStatus {
    // kOfxActionDescribe passes NULL in/out args; the descriptor property set
    // comes from getPropertySet(handle). Resolve does exactly this.
    let Some(suite) = host::image_effect() else {
        return kOfxStatErrMissingHostFeature;
    };
    let Some(get_property_set) = suite.getPropertySet else {
        return kOfxStatErrMissingHostFeature;
    };
    let mut out: OfxPropertySetHandle = ptr::null_mut();
    if unsafe { (get_property_set)(handle, &mut out) } != kOfxStatOK || out.is_null() {
        return kOfxStatFailed;
    }
    host::set_string(out, kOfxPropLabel, PLUGIN_LABEL);
    host::set_string(out, kOfxPropShortLabel, PLUGIN_SHORT_LABEL);
    host::set_string(out, kOfxImageEffectPluginPropGrouping, PLUGIN_GROUP);
    host::set_strings(
        out,
        kOfxImageEffectPropSupportedContexts,
        &[c"OfxImageEffectContextFilter"],
    );
    host::set_strings(
        out,
        kOfxImageEffectPropSupportedPixelDepths,
        &[kOfxBitDepthFloat],
    );
    // Proxy / reduced-resolution renders are safe: the processor resizes any
    // host frame to the fixed NTSC/PAL simulation grid.
    host::set_int(out, kOfxImageEffectPropSupportsMultiResolution, 1);
    host::set_int(out, kOfxImageEffectPropSupportsTiles, 0);
    host::set_int(out, kOfxImageEffectPropTemporalClipAccess, 0);
    host::set_int(out, kOfxImageEffectPluginPropHostFrameThreading, 0);
    host::set_int(out, kOfxImageEffectPluginPropSingleInstance, 0);
    host::set_int(out, kOfxImageEffectPropSupportsMultipleClipDepths, 0);
    host::set_int(out, kOfxImageEffectPropSupportsMultipleClipPARs, 0);
    host::set_int(out, kOfxImageEffectPropSetableFielding, 0);
    host::set_string(
        out,
        kOfxImageEffectPluginRenderThreadSafety,
        kOfxImageEffectRenderInstanceSafe,
    );
    kOfxStatOK
}

struct ParamBuilder {
    set: OfxParamSetHandle,
    define: unsafe extern "C" fn(
        OfxParamSetHandle,
        *const c_char,
        *const c_char,
        *mut OfxPropertySetHandle,
    ) -> OfxStatus,
}

impl ParamBuilder {
    unsafe fn new(set: OfxParamSetHandle, suite: &OfxParameterSuiteV1) -> Option<Self> {
        Some(Self {
            set,
            define: suite.paramDefine?,
        })
    }

    unsafe fn declare(&self, ty: &CStr, name: &str) -> Option<OfxPropertySetHandle> {
        let name = CString::new(name).ok()?;
        let mut props: OfxPropertySetHandle = ptr::null_mut();
        let status = unsafe { (self.define)(self.set, ty.as_ptr(), name.as_ptr(), &mut props) };
        (status == kOfxStatOK).then_some(props)
    }

    unsafe fn group(&self, name: &str, label: &str, open: bool) {
        let Some(props) = (unsafe { self.declare(kOfxParamTypeGroup, name) }) else {
            return;
        };
        let label = CString::new(label).unwrap();
        host::set_string(props, kOfxPropLabel, &label);
        host::set_int(props, kOfxParamPropGroupOpen, i32::from(open));
    }

    unsafe fn parent(props: OfxPropertySetHandle, parent: &str) {
        let parent = CString::new(parent).unwrap();
        host::set_string(props, kOfxParamPropParent, &parent);
    }

    unsafe fn choice(&self, name: &str, label: &str, default: i32, options: &[&str], parent: &str) {
        let Some(props) = (unsafe { self.declare(kOfxParamTypeChoice, name) }) else {
            return;
        };
        let label = CString::new(label).unwrap();
        let values: Vec<CString> = options
            .iter()
            .map(|value| CString::new(*value).unwrap())
            .collect();
        let refs: Vec<&CStr> = values.iter().map(CString::as_c_str).collect();
        unsafe {
            host::set_string(props, kOfxPropLabel, &label);
            Self::parent(props, parent);
            host::set_int(props, kOfxParamPropDefault, default);
            host::set_int(props, kOfxParamPropAnimates, 0);
            host::set_strings(props, kOfxParamPropChoiceOption, &refs);
        }
    }

    unsafe fn double(&self, name: &str, label: &str, min: f64, max: f64, parent: &str) {
        let Some(props) = (unsafe { self.declare(kOfxParamTypeDouble, name) }) else {
            return;
        };
        let label = CString::new(label).unwrap();
        unsafe {
            host::set_string(props, kOfxPropLabel, &label);
            Self::parent(props, parent);
            host::set_double(props, kOfxParamPropDefault, min);
            host::set_double(props, kOfxParamPropMin, min);
            host::set_double(props, kOfxParamPropMax, max);
            host::set_double(props, kOfxParamPropDisplayMin, min);
            host::set_double(props, kOfxParamPropDisplayMax, max);
            host::set_double(props, kOfxParamPropIncrement, 1.0);
            host::set_int(props, kOfxParamPropDigits, 0);
            host::set_int(props, kOfxParamPropAnimates, 0);
        }
    }

    unsafe fn integer(
        &self,
        name: &str,
        label: &str,
        min: i32,
        max: i32,
        display_max: i32,
        parent: &str,
    ) {
        let Some(props) = (unsafe { self.declare(kOfxParamTypeInteger, name) }) else {
            return;
        };
        let label = CString::new(label).unwrap();
        unsafe {
            host::set_string(props, kOfxPropLabel, &label);
            Self::parent(props, parent);
            host::set_int(props, kOfxParamPropDefault, min);
            host::set_int(props, kOfxParamPropMin, min);
            host::set_int(props, kOfxParamPropMax, max);
            host::set_int(props, kOfxParamPropDisplayMin, min);
            host::set_int(props, kOfxParamPropDisplayMax, display_max);
            host::set_int(props, kOfxParamPropIncrement, 1);
            host::set_int(props, kOfxParamPropAnimates, 0);
        }
    }

    unsafe fn string(&self, name: &str, label: &str, parent: &str) {
        let Some(props) = (unsafe { self.declare(kOfxParamTypeString, name) }) else {
            return;
        };
        let label = CString::new(label).unwrap();
        unsafe {
            host::set_string(props, kOfxPropLabel, &label);
            Self::parent(props, parent);
            host::set_string(props, kOfxParamPropDefault, c"");
        }
    }
}

unsafe fn describe_in_context(
    handle: OfxImageEffectHandle,
    out: OfxPropertySetHandle,
) -> OfxStatus {
    let Some(suite) = host::image_effect() else {
        return kOfxStatErrMissingHostFeature;
    };
    let Some(param_suite) = host::parameter() else {
        return kOfxStatErrMissingHostFeature;
    };
    let Some(get_param_set) = suite.getParamSet else {
        return kOfxStatErrMissingHostFeature;
    };
    let mut param_set: OfxParamSetHandle = ptr::null_mut();
    if unsafe { (get_param_set)(handle, &mut param_set) } != kOfxStatOK {
        return kOfxStatFailed;
    }
    let _ = out;

    let Some(builder) = (unsafe { ParamBuilder::new(param_set, param_suite) }) else {
        return kOfxStatErrMissingHostFeature;
    };
    unsafe {
        builder.group(G_TAPE, "Tape", true);
        builder.group(G_ADVANCED, "Advanced", false);
        builder.choice(P_STANDARD, "TV standard", 0, STANDARD_LABELS, G_TAPE);
        builder.choice(P_FORMAT, "Tape format", 0, FORMAT_LABELS, G_TAPE);
        builder.double(P_WEAR, "Wear", 0.0, 100.0, G_TAPE);
        builder.double(P_NOISE, "Noise", 0.0, 100.0, G_TAPE);
        builder.double(P_SHAKE, "Shake / tracking", 0.0, 100.0, G_TAPE);
        builder.double(P_FADE, "Colour fade", 0.0, 100.0, G_TAPE);
        builder.integer(P_SEED, "Seed", 0, i32::MAX, 1_000_000, G_ADVANCED);
        builder.choice(P_TRANSFER, "Input transfer", 0, TRANSFER_LABELS, G_ADVANCED);
        builder.string(P_OVERRIDES, "Params JSON overrides", G_ADVANCED);
    }

    // Source and Output clips, RGBA float only.
    let Some(clip_define) = suite.clipDefine else {
        return kOfxStatErrMissingHostFeature;
    };
    for (name, _role) in [
        (kOfxImageEffectSimpleSourceClipName, "source"),
        (kOfxImageEffectOutputClipName, "output"),
    ] {
        let mut props: OfxPropertySetHandle = ptr::null_mut();
        if unsafe { (clip_define)(handle, name.as_ptr(), &mut props) } != kOfxStatOK {
            return kOfxStatFailed;
        }
        host::set_strings(
            props,
            kOfxImageEffectPropSupportedComponents,
            &[kOfxImageComponentRGBA],
        );
        host::set_strings(
            props,
            kOfxImageEffectPropSupportedPixelDepths,
            &[kOfxBitDepthFloat],
        );
    }
    kOfxStatOK
}

unsafe fn create_instance(handle: OfxImageEffectHandle, out: OfxPropertySetHandle) -> OfxStatus {
    let Some(props) = (unsafe { effect_properties(handle) }) else {
        return kOfxStatErrBadHandle;
    };
    let instance = match unsafe { Instance::new(handle, props) } {
        Ok(instance) => instance,
        Err(_) => return kOfxStatFailed,
    };
    let boxed = Box::into_raw(Box::new(Mutex::new(instance)));
    if !host::set_instance_data(props, boxed.cast()) {
        unsafe { drop(Box::from_raw(boxed)) };
        return kOfxStatFailed;
    }
    host::set_int(props, kOfxImageEffectInstancePropSequentialRender, 1);
    let _ = out;
    kOfxStatOK
}

unsafe fn destroy_instance(handle: OfxImageEffectHandle) -> OfxStatus {
    let Some(props) = (unsafe { effect_properties(handle) }) else {
        return kOfxStatErrBadHandle;
    };
    let Some(data) = host::get_instance_data(props) else {
        return kOfxStatOK;
    };
    if !data.is_null() {
        unsafe { drop(Box::from_raw(data.cast::<Mutex<Instance>>())) };
        host::set_pointer(props, kOfxPropInstanceData, ptr::null_mut());
    }
    kOfxStatOK
}

unsafe fn get_clip_preferences(out: OfxPropertySetHandle) -> OfxStatus {
    if out.is_null() {
        return kOfxStatErrBadHandle;
    }
    for clip in ["Source", "Output"] {
        let components = host::clip_property(clip, "Components");
        let depth = host::clip_property(clip, "Depth");
        host::set_string(out, &components, kOfxImageComponentRGBA);
        host::set_string(out, &depth, kOfxBitDepthFloat);
    }
    host::set_int(out, kOfxImageEffectFrameVarying, 1);
    kOfxStatOK
}

struct ImageView {
    handle: OfxPropertySetHandle,
    row_bytes: usize,
    data: *mut c_void,
    width: usize,
    height: usize,
    premultiplied: Option<bool>,
}

impl ImageView {
    unsafe fn fetch(clip: OfxImageClipHandle, time: f64) -> Result<Self, String> {
        let suite = host::image_effect().ok_or("image effect suite is unavailable")?;
        let get_image = suite.clipGetImage.ok_or("host has no clipGetImage")?;
        let mut handle: OfxPropertySetHandle = ptr::null_mut();
        let status = unsafe { (get_image)(clip, time, ptr::null(), &mut handle) };
        if status != kOfxStatOK || handle.is_null() {
            return Err("the host did not provide an image for the clip".to_string());
        }
        let bounds = host::get_int4(handle, kOfxImagePropBounds)
            .ok_or_else(|| "image has no bounds".to_string())?;
        let row_bytes = host::get_int(handle, kOfxImagePropRowBytes)
            .filter(|value| *value > 0)
            .map(|value| value as usize)
            .ok_or_else(|| {
                "image has no positive row stride; bottom-up images are not supported".to_string()
            })?;
        let data = host::get_pointer(handle, kOfxImagePropData)
            .filter(|value| !value.is_null())
            .ok_or_else(|| "image has no pixel data".to_string())?;
        let depth = host::get_string(handle, kOfxImageEffectPropPixelDepth).unwrap_or_default();
        if depth != kOfxBitDepthFloat.to_string_lossy() {
            unsafe { release(handle) };
            return Err(format!(
                "unsupported pixel depth '{depth}'; RARVS needs 32-bit float"
            ));
        }
        let components =
            host::get_string(handle, kOfxImageEffectPropComponents).unwrap_or_default();
        if !components.is_empty() && components != kOfxImageComponentRGBA.to_string_lossy() {
            unsafe { release(handle) };
            return Err(format!(
                "unsupported components '{components}'; RARVS needs RGBA"
            ));
        }
        let premultiplied =
            match host::get_string(handle, kOfxImageEffectPropPreMultiplication).as_deref() {
                Some(value) if value == kOfxImagePreMultiplied.to_string_lossy() => Some(true),
                Some(value) if value == c"OfxImageAlphaUnPremultiplied".to_string_lossy() => {
                    Some(false)
                }
                _ => None,
            };
        let width = (bounds[2] as i64 - bounds[0] as i64).max(0) as usize;
        let height = (bounds[3] as i64 - bounds[1] as i64).max(0) as usize;
        if width == 0 || height == 0 {
            unsafe { release(handle) };
            return Err("image has an empty region".to_string());
        }
        let Some(row_floats) = width.checked_mul(4) else {
            unsafe { release(handle) };
            return Err("image row is too large".to_string());
        };
        let Some(required_row_bytes) = row_floats.checked_mul(std::mem::size_of::<f32>()) else {
            unsafe { release(handle) };
            return Err("image row is too large".to_string());
        };
        if row_bytes < required_row_bytes {
            unsafe { release(handle) };
            return Err("image row stride is shorter than the row".to_string());
        }
        if width
            .checked_mul(height)
            .and_then(|pixels| pixels.checked_mul(4))
            .is_none()
        {
            unsafe { release(handle) };
            return Err("image dimensions overflow".to_string());
        }
        Ok(Self {
            handle,
            row_bytes,
            data,
            width,
            height,
            premultiplied,
        })
    }

    fn read_rgba_into(&self, buffer: &mut Vec<f32>) {
        let len = self.width * self.height * 4;
        if buffer.len() != len {
            buffer.resize(len, 0.0);
        }
        for y in 0..self.height {
            // OFX image data points at the lower-left corner: memory row 0 is
            // the bottom row, while the processor wants row 0 at the top.
            let source_row = self.height - 1 - y;
            let src =
                unsafe { (self.data as *const u8).add(source_row * self.row_bytes) as *const f32 };
            let dst = &mut buffer[y * self.width * 4..(y + 1) * self.width * 4];
            unsafe { ptr::copy_nonoverlapping(src, dst.as_mut_ptr(), self.width * 4) };
        }
    }

    fn write_rgba(&self, pixels: &[f32]) {
        for y in 0..self.height {
            // The processor's row 0 is the top; OFX memory row 0 is the bottom.
            let destination_row = self.height - 1 - y;
            let dst =
                unsafe { (self.data as *mut u8).add(destination_row * self.row_bytes) as *mut f32 };
            let src = &pixels[y * self.width * 4..(y + 1) * self.width * 4];
            unsafe { ptr::copy_nonoverlapping(src.as_ptr(), dst, self.width * 4) };
        }
    }
}

unsafe fn release(handle: OfxPropertySetHandle) {
    if let Some(suite) = host::image_effect().and_then(|suite| suite.clipReleaseImage) {
        unsafe { (suite)(handle) };
    }
}

unsafe fn render(effect: OfxImageEffectHandle, in_args: OfxPropertySetHandle) -> OfxStatus {
    let Some(instance) = (unsafe { instance(effect) }) else {
        return kOfxStatErrBadHandle;
    };
    let mut guard = instance
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let instance = &mut *guard;
    let time = host::get_double(in_args, kOfxPropTime).unwrap_or(0.0);

    let values = unsafe { instance.params.read(time) };
    let transfer = values.transfer();
    if transfer != instance.last_transfer {
        instance.last_transfer = transfer;
        instance.cached = None;
    }
    let built = match params::build(&values) {
        Ok(params) => params,
        Err(error) => {
            // Keep the last good parameters so a typo in the advanced JSON
            // does not black out the timeline.
            instance.report(effect, error);
            instance.last_params.clone()
        }
    };
    if built != instance.last_params {
        instance.processor.set_params(built.clone());
        instance.last_params = built;
        instance.cached = None;
    }

    // OFX time is a frame number. The tape runs forward between frames; a seek,
    // a reversed request, or a skipped range starts a fresh tape at that frame.
    let restart = instance
        .last_time
        .is_some_and(|last| time < last - 1e-6 || time > last + 1.5);
    if restart {
        instance.processor.reset();
        instance.last_time = None;
        instance.cached = None;
    }

    let output_view = match unsafe { ImageView::fetch(instance.output, time) } {
        Ok(view) => view,
        Err(error) => {
            instance.report(effect, error);
            return kOfxStatFailed;
        }
    };

    if let Some((cached_time, cached)) = &instance.cached {
        if (*cached_time - time).abs() <= 1e-9
            && cached.len() == output_view.width * output_view.height * 4
        {
            output_view.write_rgba(cached);
            unsafe { release(output_view.handle) };
            return kOfxStatOK;
        }
    }

    let source_view = match unsafe { ImageView::fetch(instance.source, time) } {
        Ok(view) => view,
        Err(error) => {
            instance.report(effect, error);
            unsafe { release(output_view.handle) };
            return kOfxStatFailed;
        }
    };
    if source_view.width != output_view.width || source_view.height != output_view.height {
        instance.report(effect, "source and output sizes differ".to_string());
        unsafe {
            release(source_view.handle);
            release(output_view.handle);
        }
        return kOfxStatFailed;
    }

    let host_width = source_view.width;
    let host_height = source_view.height;
    let host_len = host_width * host_height * 4;
    if instance.host_pixels.len() != host_len {
        instance.host_pixels.resize(host_len, 0.0);
    }
    source_view.read_rgba_into(&mut instance.host_pixels);

    // Do the display/linear transfer on the simulation grid, not on the host
    // frame: a 1920x1080 frame carries 8.3M samples, the grid carries 1.1M.
    let (core_width, core_height) = instance.processor.core_size();
    let core_len = core_width * core_height * 4;
    if instance.core_input.len() != core_len {
        instance.core_input.resize(core_len, 0.0);
    }
    if host_width == core_width && host_height == core_height {
        instance.core_input.copy_from_slice(&instance.host_pixels);
    } else {
        display::resize_rgba_area(
            &instance.host_pixels,
            host_width,
            host_height,
            &mut instance.core_input,
            core_width,
            core_height,
        );
    }
    if transfer == Transfer::Display {
        display::display_to_linear(&mut instance.core_input);
    }

    let input_premultiplied = source_view.premultiplied.unwrap_or(false);
    let output_premultiplied = output_view.premultiplied.unwrap_or(input_premultiplied);
    let alpha_mode = u32::from(input_premultiplied);
    if instance.core_output.len() != core_len {
        instance.core_output.resize(core_len, 0.0);
    }
    if let Err(error) = instance.processor.process_rgba_f32(
        &instance.core_input,
        &mut instance.core_output,
        core_width,
        core_height,
        alpha_mode,
    ) {
        instance.report(effect, format!("RARVS processing failed: {error:?}"));
        unsafe {
            release(source_view.handle);
            release(output_view.handle);
        }
        return kOfxStatFailed;
    }
    display::transfer_premultiplication(
        &mut instance.core_output,
        input_premultiplied,
        output_premultiplied,
    );
    if transfer == Transfer::Display {
        display::linear_to_display(&mut instance.core_output);
    }

    // Reuse the previous frame's allocation; every path below overwrites the
    // whole buffer before it becomes the new cache.
    let mut host_output = match instance.cached.take() {
        Some((_, buffer)) if buffer.len() == host_len => buffer,
        _ => vec![0.0f32; host_len],
    };
    if host_width == core_width && host_height == core_height {
        host_output.copy_from_slice(&instance.core_output);
    } else {
        display::resize_rgba_area(
            &instance.core_output,
            core_width,
            core_height,
            &mut host_output,
            host_width,
            host_height,
        );
    }
    output_view.write_rgba(&host_output);

    instance.cached = Some((time, host_output));
    instance.last_time = Some(time);

    unsafe {
        release(source_view.handle);
        release(output_view.handle);
    }
    kOfxStatOK
}

fn action_is(action: *const c_char, expected: &CStr) -> bool {
    if action.is_null() {
        return false;
    }
    let actual = unsafe { CStr::from_ptr(action) };
    actual == expected
}

struct RarvsPlugin;

impl Plugin for RarvsPlugin {
    const PLUGIN_API: &'static CStr = kOfxImageEffectPluginApi;
    const API_VERSION: c_int = kOfxImageEffectPluginApiVersion as c_int;
    const PLUGIN_IDENTIFIER: &'static CStr = PLUGIN_IDENTIFIER;
    const PLUGIN_VERSION_MAJOR: c_uint = 0;
    const PLUGIN_VERSION_MINOR: c_uint = 1;

    extern "C" fn set_host(host: *mut OfxHost) {
        unsafe { host::install(host) };
    }

    extern "C" fn main_entry(
        action: *const c_char,
        handle: *const c_void,
        in_args: OfxPropertySetHandle,
        out_args: OfxPropertySetHandle,
    ) -> OfxStatus {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            dispatch(action, handle, in_args, out_args)
        }));
        result.unwrap_or(kOfxStatFailed)
    }
}

fn dispatch(
    action: *const c_char,
    handle: *const c_void,
    in_args: OfxPropertySetHandle,
    out_args: OfxPropertySetHandle,
) -> OfxStatus {
    let effect = handle as OfxImageEffectHandle;
    if action_is(action, kOfxActionDescribe) {
        return unsafe { describe(effect, out_args) };
    }
    if action_is(action, kOfxImageEffectActionDescribeInContext) {
        return unsafe { describe_in_context(effect, out_args) };
    }
    if action_is(action, kOfxActionCreateInstance) {
        return unsafe { create_instance(effect, out_args) };
    }
    if action_is(action, kOfxActionDestroyInstance) {
        return unsafe { destroy_instance(effect) };
    }
    if action_is(action, kOfxImageEffectActionRender) {
        return unsafe { render(effect, in_args) };
    }
    if action_is(action, kOfxImageEffectActionGetClipPreferences) {
        return unsafe { get_clip_preferences(out_args) };
    }
    if action_is(action, kOfxImageEffectActionIsIdentity)
        || action_is(action, kOfxImageEffectActionGetRegionOfDefinition)
        || action_is(action, kOfxImageEffectActionGetRegionsOfInterest)
        || action_is(action, kOfxImageEffectActionGetFramesNeeded)
        || action_is(action, kOfxImageEffectActionGetTimeDomain)
        || action_is(action, kOfxImageEffectActionBeginSequenceRender)
        || action_is(action, kOfxImageEffectActionEndSequenceRender)
        || action_is(action, c"OfxActionBeginInstanceChanged")
        || action_is(action, c"OfxActionEndInstanceChanged")
    {
        return kOfxStatReplyDefault;
    }
    kOfxStatReplyDefault
}

struct RarvsPlugins;
export_plugins!(RarvsPlugins);

impl Plugins for RarvsPlugins {
    fn plugins(_host: Option<*const OfxHost>) -> Vec<OfxPlugin> {
        vec![plugin_struct!(RarvsPlugin)]
    }
}
