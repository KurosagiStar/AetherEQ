//! Native Windows Audio Processing Object (APO) DLL in 100% pure Rust
//! with full COM Aggregation support (`punkOuter` delegation) for `audiodg.exe`.

use dsp::{IemProcessor, MicProcessor};
use shared::AppConfig;
use std::ffi::c_void;
use std::mem::offset_of;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::{Instant, SystemTime};
use windows::core::{implement, IUnknown, IUnknown_Vtbl, Interface, Result, GUID, HRESULT};
use windows::Win32::Foundation::{
    BOOL, CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_INVALIDARG, E_NOINTERFACE, E_POINTER,
    HINSTANCE, S_FALSE, S_OK,
};
use windows::Win32::Media::Audio::Apo::{
    APOInitSystemEffects, IAudioMediaType, IAudioProcessingObject,
    IAudioProcessingObjectConfiguration, IAudioProcessingObjectConfiguration_Vtbl,
    IAudioProcessingObjectRT, IAudioProcessingObjectRT_Vtbl, IAudioProcessingObject_Vtbl,
    IAudioSystemEffects, IAudioSystemEffects_Vtbl, APO_CONNECTION_DESCRIPTOR,
    APO_CONNECTION_PROPERTY, APO_FLAG, APO_REG_PROPERTIES, BUFFER_VALID,
};
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl};
use windows::Win32::System::SystemServices::DLL_PROCESS_ATTACH;

/// Render (Output): {7E4B2A91-3C8F-4D5A-9B12-6F0E8A4C1D23}
pub const CLSID_NEW_APO: GUID = GUID::from_u128(0x7e4b2a91_3c8f_4d5a_9b12_6f0e8a4c1d23);
/// Capture (Mic):   {7E4B2A91-3C8F-4D5A-9B12-6F0E8A4C1D24}
pub const CLSID_NEW_APO_MIC: GUID = GUID::from_u128(0x7e4b2a91_3c8f_4d5a_9b12_6f0e8a4c1d24);

const APOERR_FORMAT_NOT_SUPPORTED: HRESULT = HRESULT(0x887D_0003_u32 as i32);
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;

static DLL_REF_COUNT: AtomicU32 = AtomicU32::new(0);
static LOGGED_PROCESS: AtomicBool = AtomicBool::new(false);

/// Process-wide cached config so opening short streams (e.g. Discord SFX) does 0 disk I/O.
fn shared_cached_config() -> (Option<SystemTime>, AppConfig) {
    static CACHE: std::sync::OnceLock<Mutex<(Instant, Option<SystemTime>, AppConfig)>> =
        std::sync::OnceLock::new();
    let mtx = CACHE.get_or_init(|| {
        let mtime = std::fs::metadata(AppConfig::config_path())
            .ok()
            .and_then(|m| m.modified().ok());
        Mutex::new((Instant::now(), mtime, AppConfig::load()))
    });
    if let Ok(mut guard) = mtx.lock() {
        if guard.0.elapsed().as_millis() >= 50 {
            guard.0 = Instant::now();
            let mtime = std::fs::metadata(AppConfig::config_path())
                .ok()
                .and_then(|m| m.modified().ok());
            if mtime != guard.1 {
                guard.1 = mtime;
                guard.2 = AppConfig::load();
            }
        }
        (guard.1, guard.2.clone())
    } else {
        (None, AppConfig::default())
    }
}

fn apo_log(_msg: &str) {}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EndpointRole {
    IemRender,
    MicCapture,
}

struct ApoState {
    locked: bool,
    channels: usize,
    sample_rate: f64,
    role: EndpointRole,
    role_known: bool,
    iem: Option<IemProcessor>,
    mic: Option<MicProcessor>,
    last_check: Instant,
    last_mtime: Option<SystemTime>,
}

impl ApoState {
    fn new(role: EndpointRole) -> Self {
        let (mtime, cfg) = shared_cached_config();
        let (iem, mic) = match role {
            EndpointRole::IemRender => {
                let mut p = IemProcessor::new(48000.0);
                p.update_config(&cfg.iem);
                (Some(p), None)
            }
            EndpointRole::MicCapture => {
                let mut p = MicProcessor::new(48000.0);
                p.update_config(&cfg.mic);
                (None, Some(p))
            }
        };
        Self {
            locked: false,
            channels: 2,
            sample_rate: 48000.0,
            role,
            role_known: true,
            iem,
            mic,
            last_check: Instant::now(),
            last_mtime: mtime,
        }
    }

    fn maybe_reload_config(&mut self) {
        if self.last_check.elapsed().as_millis() < 50 {
            return;
        }
        self.last_check = Instant::now();
        let (mtime, cfg) = shared_cached_config();
        if mtime != self.last_mtime {
            self.last_mtime = mtime;
            if let Some(ref mut iem) = self.iem {
                iem.update_config(&cfg.iem);
            }
            if let Some(ref mut mic) = self.mic {
                mic.update_config(&cfg.mic);
            }
        }
    }
}

/// Aggregatable COM object with explicit vtables for `audiodg.exe`.
#[repr(C)]
struct AggApo {
    nd_unk: *const IUnknown_Vtbl,
    apo: *const IAudioProcessingObject_Vtbl,
    rt: *const IAudioProcessingObjectRT_Vtbl,
    cfg: *const IAudioProcessingObjectConfiguration_Vtbl,
    sysfx: *const IAudioSystemEffects_Vtbl,

    ref_count: AtomicU32,
    /// Non-owning pointer to controlling IUnknown (punkOuter if aggregated, or &nd_unk).
    outer_unk: *mut c_void,
    state: Mutex<ApoState>,
}

impl AggApo {
    fn create(punk_outer: *mut c_void, role: EndpointRole) -> *mut Self {
        DLL_REF_COUNT.fetch_add(1, Ordering::SeqCst);
        let boxed = Box::new(Self {
            nd_unk: &ND_UNK_VTBL,
            apo: &APO_VTBL,
            rt: &RT_VTBL,
            cfg: &CFG_VTBL,
            sysfx: &SYSFX_VTBL,
            ref_count: AtomicU32::new(1),
            outer_unk: punk_outer,
            state: Mutex::new(ApoState::new(role)),
        });
        let raw = Box::into_raw(boxed);
        unsafe {
            if (*raw).outer_unk.is_null() {
                (*raw).outer_unk = raw as *mut c_void;
            }
        }
        raw
    }

    #[inline]
    unsafe fn from_apo(this: *mut c_void) -> *mut Self {
        (this as *mut u8).sub(offset_of!(Self, apo)) as *mut Self
    }
    #[inline]
    unsafe fn from_rt(this: *mut c_void) -> *mut Self {
        (this as *mut u8).sub(offset_of!(Self, rt)) as *mut Self
    }
    #[inline]
    unsafe fn from_cfg(this: *mut c_void) -> *mut Self {
        (this as *mut u8).sub(offset_of!(Self, cfg)) as *mut Self
    }
    #[inline]
    unsafe fn from_sysfx(this: *mut c_void) -> *mut Self {
        (this as *mut u8).sub(offset_of!(Self, sysfx)) as *mut Self
    }

    unsafe fn outer_qi(&self, riid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
        let vtbl = *(self.outer_unk as *const *const IUnknown_Vtbl);
        ((*vtbl).QueryInterface)(self.outer_unk, riid, ppv)
    }

    unsafe fn outer_addref(&self) -> u32 {
        let vtbl = *(self.outer_unk as *const *const IUnknown_Vtbl);
        ((*vtbl).AddRef)(self.outer_unk)
    }

    unsafe fn outer_release(&self) -> u32 {
        let vtbl = *(self.outer_unk as *const *const IUnknown_Vtbl);
        ((*vtbl).Release)(self.outer_unk)
    }
}

impl Drop for AggApo {
    fn drop(&mut self) {
        DLL_REF_COUNT.fetch_sub(1, Ordering::SeqCst);
    }
}

// --- Non-delegating IUnknown ---
unsafe extern "system" fn nd_qi(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    *ppv = std::ptr::null_mut();
    let me = this as *mut AggApo;
    let iid = *riid;

    if iid == IUnknown::IID {
        *ppv = &mut (*me).nd_unk as *mut _ as *mut c_void;
        nd_addref(this);
        return S_OK;
    } else if iid == IAudioProcessingObject::IID {
        *ppv = &mut (*me).apo as *mut _ as *mut c_void;
    } else if iid == IAudioProcessingObjectRT::IID {
        *ppv = &mut (*me).rt as *mut _ as *mut c_void;
    } else if iid == IAudioProcessingObjectConfiguration::IID {
        *ppv = &mut (*me).cfg as *mut _ as *mut c_void;
    } else if iid == IAudioSystemEffects::IID {
        *ppv = &mut (*me).sysfx as *mut _ as *mut c_void;
    } else {
        return E_NOINTERFACE;
    }
    // Secondary interfaces always AddRef the controlling outer IUnknown
    (*me).outer_addref();
    S_OK
}

unsafe extern "system" fn nd_addref(this: *mut c_void) -> u32 {
    let me = &*(this as *const AggApo);
    me.ref_count.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn nd_release(this: *mut c_void) -> u32 {
    let me = this as *mut AggApo;
    let prev = (*me).ref_count.fetch_sub(1, Ordering::Release);
    if prev == 1 {
        std::sync::atomic::fence(Ordering::Acquire);
        drop(Box::from_raw(me));
        0
    } else {
        prev - 1
    }
}

static ND_UNK_VTBL: IUnknown_Vtbl = IUnknown_Vtbl {
    QueryInterface: nd_qi,
    AddRef: nd_addref,
    Release: nd_release,
};

// --- Delegating IUnknown helpers per sub-interface ---
macro_rules! delegating_unk {
    ($qi:ident, $ar:ident, $rel:ident, $from:ident) => {
        unsafe extern "system" fn $qi(
            this: *mut c_void,
            riid: *const GUID,
            ppv: *mut *mut c_void,
        ) -> HRESULT {
            let me = AggApo::$from(this);
            (*me).outer_qi(riid, ppv)
        }
        unsafe extern "system" fn $ar(this: *mut c_void) -> u32 {
            let me = AggApo::$from(this);
            (*me).outer_addref()
        }
        unsafe extern "system" fn $rel(this: *mut c_void) -> u32 {
            let me = AggApo::$from(this);
            (*me).outer_release()
        }
    };
}

delegating_unk!(apo_qi, apo_addref, apo_release, from_apo);
delegating_unk!(rt_qi, rt_addref, rt_release, from_rt);
delegating_unk!(cfg_qi, cfg_addref, cfg_release, from_cfg);
delegating_unk!(sysfx_qi, sysfx_addref, sysfx_release, from_sysfx);

// --- Format helpers ---
unsafe fn is_float32_format(fmt: &IAudioMediaType) -> bool {
    let wf = fmt.GetAudioFormat();
    if wf.is_null() {
        return false;
    }
    let tag = (*wf).wFormatTag;
    let bits = (*wf).wBitsPerSample;
    bits == 32 && (tag == WAVE_FORMAT_IEEE_FLOAT || tag == WAVE_FORMAT_EXTENSIBLE)
}

unsafe fn formats_match_rate_and_ch(a: &IAudioMediaType, b: &IAudioMediaType) -> bool {
    let wa = a.GetAudioFormat();
    let wb = b.GetAudioFormat();
    if wa.is_null() || wb.is_null() {
        return false;
    }
    (*wa).nSamplesPerSec == (*wb).nSamplesPerSec && (*wa).nChannels == (*wb).nChannels
}

// --- IAudioProcessingObject methods ---
unsafe extern "system" fn apo_reset(_this: *mut c_void) -> HRESULT {
    S_OK
}

unsafe extern "system" fn apo_get_latency(this: *mut c_void, ptime: *mut i64) -> HRESULT {
    if ptime.is_null() {
        return E_POINTER;
    }
    let me = &*AggApo::from_apo(this);
    let latency = me
        .state
        .lock()
        .map(|st| match st.role {
            EndpointRole::IemRender => 0,
            EndpointRole::MicCapture => 100_000, // 10 ms for RNNoise
        })
        .unwrap_or(0);
    *ptime = latency;
    S_OK
}

unsafe extern "system" fn apo_get_reg_props(
    _this: *mut c_void,
    ppregprops: *mut *mut APO_REG_PROPERTIES,
) -> HRESULT {
    if ppregprops.is_null() {
        return E_POINTER;
    }
    let size = std::mem::size_of::<APO_REG_PROPERTIES>();
    let ptr = windows::Win32::System::Com::CoTaskMemAlloc(size) as *mut APO_REG_PROPERTIES;
    if ptr.is_null() {
        return E_POINTER;
    }
    ptr.write(std::mem::zeroed());
    let props = &mut *ptr;
    props.clsid = CLSID_NEW_APO;
    props.Flags = APO_FLAG(13);
    props.u32MajorVersion = 1;
    props.u32MinorVersion = 0;
    props.u32MinInputConnections = 1;
    props.u32MaxInputConnections = 1;
    props.u32MinOutputConnections = 1;
    props.u32MaxOutputConnections = 1;
    props.u32MaxInstances = u32::MAX;
    props.u32NumAPOInterfaces = 1;
    props.iidAPOInterfaceList[0] = IAudioProcessingObject::IID;
    *ppregprops = ptr;
    S_OK
}

unsafe extern "system" fn apo_initialize(
    this: *mut c_void,
    cbdatasize: u32,
    pbydata: *const u8,
) -> HRESULT {
    if !pbydata.is_null() && (cbdatasize as usize) >= std::mem::size_of::<APOInitSystemEffects>() {
        let init = &*(pbydata as *const APOInitSystemEffects);
        if let Some(ref coll) = *init.pDeviceCollection {
            if let Ok(dev) = coll.Item(0) {
                if let Ok(id_pwstr) = dev.GetId() {
                    if let Ok(id) = id_pwstr.to_string() {
                        let me = &*AggApo::from_apo(this);
                        if let Ok(mut st) = me.state.lock() {
                            if id.starts_with("{0.0.1.") {
                                st.role = EndpointRole::MicCapture;
                                st.role_known = true;
                            } else if id.starts_with("{0.0.0.") {
                                st.role = EndpointRole::IemRender;
                                st.role_known = true;
                            }
                        }
                    }
                }
            }
        }
    }
    S_OK
}

unsafe extern "system" fn apo_is_input_supported(
    _this: *mut c_void,
    poppositeformat: *mut c_void,
    prequestedinputformat: *mut c_void,
    ppsupportedinputformat: *mut *mut c_void,
) -> HRESULT {
    if prequestedinputformat.is_null() || ppsupportedinputformat.is_null() {
        return E_INVALIDARG;
    }
    *ppsupportedinputformat = std::ptr::null_mut();
    let req = IAudioMediaType::from_raw_borrowed(&prequestedinputformat).unwrap();
    if !is_float32_format(req) {
        return APOERR_FORMAT_NOT_SUPPORTED;
    }
    if !poppositeformat.is_null() {
        let opp = IAudioMediaType::from_raw_borrowed(&poppositeformat).unwrap();
        if !formats_match_rate_and_ch(opp, req) {
            return APOERR_FORMAT_NOT_SUPPORTED;
        }
    }
    let cloned = req.clone();
    *ppsupportedinputformat = cloned.into_raw();
    S_OK
}

unsafe extern "system" fn apo_is_output_supported(
    _this: *mut c_void,
    poppositeformat: *mut c_void,
    prequestedoutputformat: *mut c_void,
    ppsupportedoutputformat: *mut *mut c_void,
) -> HRESULT {
    if prequestedoutputformat.is_null() || ppsupportedoutputformat.is_null() {
        return E_INVALIDARG;
    }
    *ppsupportedoutputformat = std::ptr::null_mut();
    let req = IAudioMediaType::from_raw_borrowed(&prequestedoutputformat).unwrap();
    if !is_float32_format(req) {
        return APOERR_FORMAT_NOT_SUPPORTED;
    }
    if !poppositeformat.is_null() {
        let opp = IAudioMediaType::from_raw_borrowed(&poppositeformat).unwrap();
        if !formats_match_rate_and_ch(opp, req) {
            return APOERR_FORMAT_NOT_SUPPORTED;
        }
    }
    let cloned = req.clone();
    *ppsupportedoutputformat = cloned.into_raw();
    S_OK
}

unsafe extern "system" fn apo_get_input_ch(this: *mut c_void, pch: *mut u32) -> HRESULT {
    if pch.is_null() {
        return E_POINTER;
    }
    let me = &*AggApo::from_apo(this);
    *pch = me.state.lock().map(|s| s.channels as u32).unwrap_or(2);
    S_OK
}

static APO_VTBL: IAudioProcessingObject_Vtbl = IAudioProcessingObject_Vtbl {
    base__: IUnknown_Vtbl {
        QueryInterface: apo_qi,
        AddRef: apo_addref,
        Release: apo_release,
    },
    Reset: apo_reset,
    GetLatency: apo_get_latency,
    GetRegistrationProperties: apo_get_reg_props,
    Initialize: apo_initialize,
    IsInputFormatSupported: apo_is_input_supported,
    IsOutputFormatSupported: apo_is_output_supported,
    GetInputChannelCount: apo_get_input_ch,
};

// --- IAudioProcessingObjectConfiguration methods ---
unsafe extern "system" fn cfg_lock(
    this: *mut c_void,
    u32numinputconnections: u32,
    ppinputconnections: *const *const APO_CONNECTION_DESCRIPTOR,
    _u32numoutputconnections: u32,
    _ppoutputconnections: *const *const APO_CONNECTION_DESCRIPTOR,
) -> HRESULT {
    let me = &*AggApo::from_cfg(this);
    let Ok(mut st) = me.state.lock() else {
        return S_OK;
    };
    if u32numinputconnections > 0 && !ppinputconnections.is_null() {
        let desc_ptr = *ppinputconnections;
        if !desc_ptr.is_null() {
            if let Some(ref fmt) = *(*desc_ptr).pFormat {
                let wf = fmt.GetAudioFormat();
                if !wf.is_null() {
                    let ch = (*wf).nChannels as usize;
                    let sr = (*wf).nSamplesPerSec as f64;
                    st.channels = ch.max(1);
                    st.sample_rate = sr.max(8000.0);
                    if !st.role_known {
                        st.role = if st.channels == 1 {
                            EndpointRole::MicCapture
                        } else {
                            EndpointRole::IemRender
                        };
                    }
                    let (mtime, cfg) = shared_cached_config();
                    st.last_mtime = mtime;
                    match st.role {
                        EndpointRole::IemRender => {
                            let mut p = IemProcessor::new(st.sample_rate);
                            p.update_config(&cfg.iem);
                            st.iem = Some(p);
                            st.mic = None;
                        }
                        EndpointRole::MicCapture => {
                            let mut p = MicProcessor::new(st.sample_rate);
                            p.update_config(&cfg.mic);
                            st.mic = Some(p);
                            st.iem = None;
                        }
                    }
                }
            }
        }
    }
    st.locked = true;
    apo_log(&format!(
        "LockForProcess OK: ch={} sr={} role={}",
        st.channels,
        st.sample_rate,
        if st.role == EndpointRole::IemRender { "IEM" } else { "MIC" }
    ));
    S_OK
}

unsafe extern "system" fn cfg_unlock(this: *mut c_void) -> HRESULT {
    let me = &*AggApo::from_cfg(this);
    if let Ok(mut st) = me.state.lock() {
        st.locked = false;
    }
    S_OK
}

static CFG_VTBL: IAudioProcessingObjectConfiguration_Vtbl = IAudioProcessingObjectConfiguration_Vtbl {
    base__: IUnknown_Vtbl {
        QueryInterface: cfg_qi,
        AddRef: cfg_addref,
        Release: cfg_release,
    },
    LockForProcess: cfg_lock,
    UnlockForProcess: cfg_unlock,
};

// --- IAudioProcessingObjectRT methods ---
unsafe extern "system" fn rt_process(
    this: *mut c_void,
    u32numinputconnections: u32,
    ppinputconnections: *const *const APO_CONNECTION_PROPERTY,
    u32numoutputconnections: u32,
    ppoutputconnections: *mut *mut APO_CONNECTION_PROPERTY,
) {
    if u32numinputconnections == 0
        || u32numoutputconnections == 0
        || ppinputconnections.is_null()
        || ppoutputconnections.is_null()
    {
        return;
    }
    let me = &*AggApo::from_rt(this);
    let Ok(mut st) = me.state.try_lock() else {
        return;
    };
    st.maybe_reload_config();

    let in_prop = *ppinputconnections;
    let out_prop = *ppoutputconnections;
    if in_prop.is_null() || out_prop.is_null() {
        return;
    }

    let frames = (*in_prop).u32ValidFrameCount as usize;
    (*out_prop).u32ValidFrameCount = (*in_prop).u32ValidFrameCount;
    (*out_prop).u32BufferFlags = (*in_prop).u32BufferFlags;

    if (*in_prop).u32BufferFlags != BUFFER_VALID || frames == 0 {
        return;
    }
    if !LOGGED_PROCESS.swap(true, Ordering::Relaxed) {
        apo_log(&format!("First APOProcess OK: frames={frames} ch={}", st.channels));
    }

    let total_samples = frames * st.channels;
    let in_buf = (*in_prop).pBuffer as *const f32;
    let out_buf = (*out_prop).pBuffer as *mut f32;
    if in_buf.is_null() || out_buf.is_null() {
        return;
    }
    if in_buf != out_buf as *const f32 {
        std::ptr::copy_nonoverlapping(in_buf, out_buf, total_samples);
    }

    let slice = std::slice::from_raw_parts_mut(out_buf, total_samples);
    let ch = st.channels;
    match st.role {
        EndpointRole::IemRender => {
            if let Some(ref mut iem) = st.iem {
                iem.process_interleaved(slice, ch);
            }
        }
        EndpointRole::MicCapture => {
            if let Some(ref mut mic) = st.mic {
                mic.process_interleaved(slice, ch);
            }
        }
    }
}

unsafe extern "system" fn rt_calc_in(_this: *mut c_void, out_frames: u32) -> u32 {
    out_frames
}

unsafe extern "system" fn rt_calc_out(_this: *mut c_void, in_frames: u32) -> u32 {
    in_frames
}

static RT_VTBL: IAudioProcessingObjectRT_Vtbl = IAudioProcessingObjectRT_Vtbl {
    base__: IUnknown_Vtbl {
        QueryInterface: rt_qi,
        AddRef: rt_addref,
        Release: rt_release,
    },
    APOProcess: rt_process,
    CalcInputFrames: rt_calc_in,
    CalcOutputFrames: rt_calc_out,
};

// --- IAudioSystemEffects ---
static SYSFX_VTBL: IAudioSystemEffects_Vtbl = IAudioSystemEffects_Vtbl {
    base__: IUnknown_Vtbl {
        QueryInterface: sysfx_qi,
        AddRef: sysfx_addref,
        Release: sysfx_release,
    },
};

// --- IClassFactory ---
#[implement(IClassFactory)]
struct NewApoFactory {
    role: EndpointRole,
}

impl IClassFactory_Impl for NewApoFactory_Impl {
    fn CreateInstance(
        &self,
        punkouter: Option<&IUnknown>,
        riid: *const GUID,
        ppvobject: *mut *mut c_void,
    ) -> Result<()> {
        if riid.is_null() || ppvobject.is_null() {
            return Err(windows::core::Error::from(E_POINTER));
        }
        let outer_ptr = match punkouter {
            Some(u) => {
                if unsafe { *riid } != IUnknown::IID {
                    return Err(windows::core::Error::from(CLASS_E_NOAGGREGATION));
                }
                u.as_raw()
            }
            None => std::ptr::null_mut(),
        };

        let raw = AggApo::create(outer_ptr, self.role);
        let hr = unsafe { nd_qi(raw as *mut c_void, riid, ppvobject) };
        // Release the initial refcount=1 from AggApo::create (nd_qi added its own ref on success)
        unsafe { nd_release(raw as *mut c_void) };
        hr.ok()
    }

    fn LockServer(&self, flock: BOOL) -> Result<()> {
        if flock.as_bool() {
            DLL_REF_COUNT.fetch_add(1, Ordering::SeqCst);
        } else {
            DLL_REF_COUNT.fetch_sub(1, Ordering::SeqCst);
        }
        Ok(())
    }
}

#[no_mangle]
pub extern "system" fn DllMain(_hinst: HINSTANCE, reason: u32, _reserved: *mut c_void) -> BOOL {
    if reason == DLL_PROCESS_ATTACH {}
    BOOL(1)
}

#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if rclsid.is_null() || riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    let role = if *rclsid == CLSID_NEW_APO {
        EndpointRole::IemRender
    } else if *rclsid == CLSID_NEW_APO_MIC {
        EndpointRole::MicCapture
    } else {
        return CLASS_E_CLASSNOTAVAILABLE;
    };
    let factory: IUnknown = NewApoFactory { role }.into();
    factory.query(&*riid, ppv)
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    // Keep APO DLL resident inside audiodg.exe so short notification/SFX streams open in 0 ms
    let _ = DLL_REF_COUNT.load(Ordering::Relaxed);
    S_FALSE
}
