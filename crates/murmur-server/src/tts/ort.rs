//! The few ONNX Runtime C API calls Read aloud needs (D137), against the
//! `libonnxruntime` the server already ships for sherpa-onnx (`parakeet`
//! feature): no second runtime and no new crate. Indices are the
//! function's position in `struct OrtApi` (`onnxruntime_c_api.h`), which
//! only ever grows, so they hold for every runtime at or above
//! [`API_VERSION`].

use std::ffi::{c_char, c_void, CStr, CString};
use std::ptr::{null, null_mut};

/// Asked of `OrtGetApiBase()->GetApi` (ONNX Runtime 1.16+).
const API_VERSION: u32 = 16;

#[repr(C)]
struct ApiBase {
    get_api: unsafe extern "C" fn(u32) -> *const *const c_void,
    _get_version_string: unsafe extern "C" fn() -> *const c_char,
}

#[link(name = "onnxruntime")]
extern "C" {
    fn OrtGetApiBase() -> *const ApiBase;
}

type Status = *mut c_void;

// `struct OrtApi` slots.
const GET_ERROR_MESSAGE: usize = 2;
const CREATE_ENV: usize = 3;
const CREATE_SESSION_FROM_ARRAY: usize = 8;
const RUN: usize = 9;
const CREATE_SESSION_OPTIONS: usize = 10;
const SET_INTRA_OP_NUM_THREADS: usize = 24;
const SESSION_GET_INPUT_COUNT: usize = 30;
const SESSION_GET_OUTPUT_COUNT: usize = 31;
const SESSION_GET_INPUT_NAME: usize = 36;
const SESSION_GET_OUTPUT_NAME: usize = 37;
const CREATE_TENSOR_WITH_DATA: usize = 49;
const GET_TENSOR_MUTABLE_DATA: usize = 51;
const GET_TENSOR_ELEMENT_TYPE: usize = 60;
const GET_DIMENSIONS_COUNT: usize = 61;
const GET_DIMENSIONS: usize = 62;
const GET_TENSOR_TYPE_AND_SHAPE: usize = 65;
const CREATE_CPU_MEMORY_INFO: usize = 69;
const ALLOCATOR_FREE: usize = 76;
const GET_ALLOCATOR_WITH_DEFAULT_OPTIONS: usize = 78;
const RELEASE_ENV: usize = 92;
const RELEASE_STATUS: usize = 93;
const RELEASE_MEMORY_INFO: usize = 94;
const RELEASE_SESSION: usize = 95;
const RELEASE_VALUE: usize = 96;
const RELEASE_TENSOR_TYPE_AND_SHAPE_INFO: usize = 99;
const RELEASE_SESSION_OPTIONS: usize = 100;

const TENSOR_FLOAT: i32 = 1;
const TENSOR_INT64: i32 = 7;
const LOGGING_WARNING: i32 = 2;
const ARENA_ALLOCATOR: i32 = 1;
const MEM_TYPE_DEFAULT: i32 = 0;

/// The runtime's function table.
#[derive(Clone, Copy)]
struct Api(*const *const c_void);

// SAFETY: the table is static, read-only data inside the loaded runtime.
unsafe impl Send for Api {}
unsafe impl Sync for Api {}

macro_rules! call {
    ($api:expr, $slot:expr, fn($($t:ty),* $(,)?) -> $r:ty, $($a:expr),* $(,)?) => {{
        let f: unsafe extern "C" fn($($t),*) -> $r = std::mem::transmute(*$api.0.add($slot));
        f($($a),*)
    }};
}

fn api() -> Result<Api, String> {
    // SAFETY: OrtGetApiBase is the runtime's documented entry point.
    let t = unsafe { ((*OrtGetApiBase()).get_api)(API_VERSION) };
    if t.is_null() {
        return Err(format!("ONNX Runtime older than API {API_VERSION}"));
    }
    Ok(Api(t))
}

impl Api {
    /// `Ok` for a null status, else its message (the status is released).
    fn check(self, s: Status) -> Result<(), String> {
        if s.is_null() {
            return Ok(());
        }
        // SAFETY: a non-null status from this runtime, released once.
        unsafe {
            let m = call!(self, GET_ERROR_MESSAGE, fn(Status) -> *const c_char, s);
            let msg = CStr::from_ptr(m).to_string_lossy().into_owned();
            call!(self, RELEASE_STATUS, fn(Status) -> (), s);
            Err(msg)
        }
    }

    fn release(self, slot: usize, p: *mut c_void) {
        if !p.is_null() {
            // SAFETY: `p` came from the matching Create call.
            unsafe { call!(self, slot, fn(*mut c_void) -> (), p) }
        }
    }
}

/// An owned runtime handle, released with its `Release*` slot on drop.
struct Owned {
    api: Api,
    slot: usize,
    p: *mut c_void,
}

impl Drop for Owned {
    fn drop(&mut self) {
        self.api.release(self.slot, self.p);
    }
}

// SAFETY: ONNX Runtime's env, session and memory info may be used from any
// thread; `Session::run` is documented as thread-safe.
unsafe impl Send for Owned {}
unsafe impl Sync for Owned {}

/// A tensor handed to [`Session::run`]: its shape and data.
pub enum Input<'a> {
    F32(&'a [i64], &'a [f32]),
    I64(&'a [i64], &'a [i64]),
}

/// A float tensor read back from [`Session::run`].
#[derive(Debug, Clone, PartialEq)]
pub struct Tensor {
    pub shape: Vec<i64>,
    pub data: Vec<f32>,
}

/// One loaded model with its input and output names.
pub struct Session {
    api: Api,
    _env: Owned,
    session: Owned,
    mem: Owned,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
}

impl Session {
    /// Load the model in `bytes` (copied by the runtime) on `threads`
    /// CPU threads.
    pub fn new(bytes: &[u8], threads: usize) -> Result<Self, String> {
        let api = api()?;
        // SAFETY: every out-pointer is checked through the returned status
        // and wrapped in an `Owned` that releases it.
        unsafe {
            let mut env = null_mut();
            let id = CString::new("murmur-tts").unwrap();
            api.check(call!(
                api,
                CREATE_ENV,
                fn(i32, *const c_char, *mut *mut c_void) -> Status,
                LOGGING_WARNING,
                id.as_ptr(),
                &mut env
            ))?;
            let env = Owned {
                api,
                slot: RELEASE_ENV,
                p: env,
            };
            let mut opts = null_mut();
            api.check(call!(
                api,
                CREATE_SESSION_OPTIONS,
                fn(*mut *mut c_void) -> Status,
                &mut opts
            ))?;
            let opts = Owned {
                api,
                slot: RELEASE_SESSION_OPTIONS,
                p: opts,
            };
            api.check(call!(
                api,
                SET_INTRA_OP_NUM_THREADS,
                fn(*mut c_void, i32) -> Status,
                opts.p,
                threads.clamp(1, 64) as i32
            ))?;
            let mut session = null_mut();
            api.check(call!(
                api,
                CREATE_SESSION_FROM_ARRAY,
                fn(*mut c_void, *const c_void, usize, *mut c_void, *mut *mut c_void) -> Status,
                env.p,
                bytes.as_ptr().cast(),
                bytes.len(),
                opts.p,
                &mut session
            ))?;
            let session = Owned {
                api,
                slot: RELEASE_SESSION,
                p: session,
            };
            let mut mem = null_mut();
            api.check(call!(
                api,
                CREATE_CPU_MEMORY_INFO,
                fn(i32, i32, *mut *mut c_void) -> Status,
                ARENA_ALLOCATOR,
                MEM_TYPE_DEFAULT,
                &mut mem
            ))?;
            let mem = Owned {
                api,
                slot: RELEASE_MEMORY_INFO,
                p: mem,
            };
            let inputs = names(
                api,
                session.p,
                SESSION_GET_INPUT_COUNT,
                SESSION_GET_INPUT_NAME,
            )?;
            let outputs = names(
                api,
                session.p,
                SESSION_GET_OUTPUT_COUNT,
                SESSION_GET_OUTPUT_NAME,
            )?;
            Ok(Self {
                api,
                _env: env,
                session,
                mem,
                inputs,
                outputs,
            })
        }
    }

    /// Run with `inputs` in [`Self::inputs`] order; the first output.
    pub fn run(&self, inputs: &[Input]) -> Result<Tensor, String> {
        if inputs.len() != self.inputs.len() {
            return Err(format!("{} inputs for {}", inputs.len(), self.inputs.len()));
        }
        let api = self.api;
        // SAFETY: the tensors borrow `inputs`, which outlive the run; every
        // value is released by its `Owned`.
        unsafe {
            let mut values = Vec::with_capacity(inputs.len());
            for i in inputs {
                let (shape, data, bytes, ty) = match i {
                    Input::F32(s, d) => (
                        *s,
                        d.as_ptr() as *mut c_void,
                        std::mem::size_of_val(*d),
                        TENSOR_FLOAT,
                    ),
                    Input::I64(s, d) => (
                        *s,
                        d.as_ptr() as *mut c_void,
                        std::mem::size_of_val(*d),
                        TENSOR_INT64,
                    ),
                };
                let mut v = null_mut();
                api.check(call!(
                    api,
                    CREATE_TENSOR_WITH_DATA,
                    fn(
                        *mut c_void,
                        *mut c_void,
                        usize,
                        *const i64,
                        usize,
                        i32,
                        *mut *mut c_void,
                    ) -> Status,
                    self.mem.p,
                    data,
                    bytes,
                    shape.as_ptr(),
                    shape.len(),
                    ty,
                    &mut v
                ))?;
                values.push(Owned {
                    api,
                    slot: RELEASE_VALUE,
                    p: v,
                });
            }
            let in_names: Vec<CString> = self
                .inputs
                .iter()
                .map(|n| CString::new(n.as_str()).unwrap())
                .collect();
            let in_ptrs: Vec<*const c_char> = in_names.iter().map(|n| n.as_ptr()).collect();
            let out_name = CString::new(self.outputs[0].as_str()).unwrap();
            let out_ptrs = [out_name.as_ptr()];
            let in_vals: Vec<*const c_void> = values.iter().map(|v| v.p as *const c_void).collect();
            let mut out = null_mut();
            api.check(call!(
                api,
                RUN,
                fn(
                    *mut c_void,
                    *const c_void,
                    *const *const c_char,
                    *const *const c_void,
                    usize,
                    *const *const c_char,
                    usize,
                    *mut *mut c_void,
                ) -> Status,
                self.session.p,
                null(),
                in_ptrs.as_ptr(),
                in_vals.as_ptr(),
                in_vals.len(),
                out_ptrs.as_ptr(),
                1,
                &mut out
            ))?;
            let out = Owned {
                api,
                slot: RELEASE_VALUE,
                p: out,
            };
            let mut info = null_mut();
            api.check(call!(
                api,
                GET_TENSOR_TYPE_AND_SHAPE,
                fn(*mut c_void, *mut *mut c_void) -> Status,
                out.p,
                &mut info
            ))?;
            let info = Owned {
                api,
                slot: RELEASE_TENSOR_TYPE_AND_SHAPE_INFO,
                p: info,
            };
            let mut ty = 0i32;
            api.check(call!(
                api,
                GET_TENSOR_ELEMENT_TYPE,
                fn(*mut c_void, *mut i32) -> Status,
                info.p,
                &mut ty
            ))?;
            if ty != TENSOR_FLOAT {
                return Err(format!("the model's output is element type {ty}, not f32"));
            }
            let mut n = 0usize;
            api.check(call!(
                api,
                GET_DIMENSIONS_COUNT,
                fn(*mut c_void, *mut usize) -> Status,
                info.p,
                &mut n
            ))?;
            let mut shape = vec![0i64; n];
            api.check(call!(
                api,
                GET_DIMENSIONS,
                fn(*mut c_void, *mut i64, usize) -> Status,
                info.p,
                shape.as_mut_ptr(),
                n
            ))?;
            let len: usize = shape.iter().map(|d| (*d).max(0) as usize).product();
            let mut p = null_mut();
            api.check(call!(
                api,
                GET_TENSOR_MUTABLE_DATA,
                fn(*mut c_void, *mut *mut c_void) -> Status,
                out.p,
                &mut p
            ))?;
            if len == 0 {
                return Ok(Tensor {
                    shape,
                    data: Vec::new(),
                });
            }
            if p.is_null() {
                return Err("the model's output has no data".into());
            }
            let data = std::slice::from_raw_parts(p as *const f32, len).to_vec();
            Ok(Tensor { shape, data })
        }
    }
}

/// The session's input or output names, in order.
unsafe fn names(
    api: Api,
    session: *mut c_void,
    count: usize,
    name: usize,
) -> Result<Vec<String>, String> {
    let mut alloc = null_mut();
    api.check(call!(
        api,
        GET_ALLOCATOR_WITH_DEFAULT_OPTIONS,
        fn(*mut *mut c_void) -> Status,
        &mut alloc
    ))?;
    let mut n = 0usize;
    api.check(call!(
        api,
        count,
        fn(*mut c_void, *mut usize) -> Status,
        session,
        &mut n
    ))?;
    (0..n)
        .map(|i| {
            let mut p: *mut c_char = null_mut();
            api.check(call!(
                api,
                name,
                fn(*mut c_void, usize, *mut c_void, *mut *mut c_char) -> Status,
                session,
                i,
                alloc,
                &mut p
            ))?;
            let s = CStr::from_ptr(p).to_string_lossy().into_owned();
            api.check(call!(
                api,
                ALLOCATOR_FREE,
                fn(*mut c_void, *mut c_void) -> Status,
                alloc,
                p.cast()
            ))?;
            Ok(s)
        })
        .collect()
}
