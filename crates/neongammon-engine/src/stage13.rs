// SPDX-License-Identifier: MPL-2.0
//! Safe Rust FFI wrapper over NeonGammon 6.0.0's Stage 13 (`DCFN v6.3`)
//! `DirectCubefulEngine`.

use std::ffi::{CStr, CString, c_char, c_void};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::EngineError;
use crate::board::{Board, flip, validate_board};
use crate::cpu::check_cpu_support;
use crate::cube::{CubeContext, CubeDecision};

/// Filename of the Stage 13 packed model inside `<assets>/models/`.
pub const STAGE13_MODEL_FILENAME: &str = "sl_s13_cubeful.dcfn";

/// SHA-256 digest NeonGammon 6.0.0 pins for `models/sl_s13_cubeful.dcfn`.
pub const STAGE13_MODEL_SHA256: &str =
    "37fe7c598f82e99f035afa568db827cbb234ed0fe96e78c15d7cc2db16b42c87";

/// Five cumulative cubeless probabilities: `[W, GW, BW, GL, BL]`.
pub type Probs = [f32; 5];

/// Clamp and nest five cumulative probabilities so `BW <= GW <= W` and
/// `BL <= GL <= 1 - W`.
pub fn nested_probs(p: [f64; 5]) -> [f64; 5] {
    let w = p[0];
    let gw = p[1].min(w);
    let bw = p[2].min(gw);
    let gl = p[3].min(1.0 - w);
    let bl = p[4].min(gl);
    [w, gw, bw, gl, bl]
}

/// Invert five cumulative probabilities to the opponent's perspective.
pub fn flip_probs(p: Probs) -> Probs {
    [1.0 - p[0], p[3], p[4], p[1], p[2]]
}

#[repr(C)]
struct NgS13Engine {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NgCubeInfo {
    cube_value: i32,
    owner: i32,
    away1: i32,
    away2: i32,
    is_crawford: u8,
    jacoby: u8,
    beaver: u8,
    gammonless: u8,
    max_cube_value: i32,
}

impl From<&CubeContext> for NgCubeInfo {
    fn from(ctx: &CubeContext) -> Self {
        Self {
            cube_value: ctx.cube_value,
            owner: ctx.owner.to_c(),
            away1: ctx.match_info.away1,
            away2: ctx.match_info.away2,
            is_crawford: u8::from(ctx.match_info.is_crawford),
            jacoby: u8::from(ctx.jacoby),
            beaver: u8::from(ctx.beaver),
            gammonless: u8::from(ctx.gammonless),
            max_cube_value: ctx.max_cube_value,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct NgMoveEval {
    pub board: [i32; 26],
    pub equity: f32,
    pub equity_diff: f32,
    pub cubeless_equity: f32,
    pub probs: [f32; 5],
    pub eval_ply: i16,
    pub has_cubeless: u8,
    pub _pad: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct NgCubeDecision {
    pub equity_nd: f32,
    pub equity_dt: f32,
    pub equity_dp: f32,
    pub optimal_equity: f32,
    pub equity_nd_se: f32,
    pub equity_dt_se: f32,
    pub equity_dt_unbeavered: f32,
    pub equity_dt_unbeavered_se: f32,
    pub equity_double_gap_se: f32,
    pub probs: [f32; 5],
    pub cubeless_equity: f32,
    pub should_double: u8,
    pub should_take: u8,
    pub is_beaver: u8,
    pub has_cubeless: u8,
    pub cancelled: u8,
    pub _pad: [u8; 3],
}

impl NgCubeDecision {
    pub(crate) fn to_cube_decision(self) -> CubeDecision {
        CubeDecision {
            equity_nd: self.equity_nd,
            equity_dt: self.equity_dt,
            equity_dt_unbeavered: self.equity_dt_unbeavered,
            equity_dp: self.equity_dp,
            should_double: self.should_double != 0,
            should_take: self.should_take != 0,
            is_beaver: self.is_beaver != 0,
            optimal_equity: self.optimal_equity,
        }
    }
}

type NgProgressFn =
    Option<unsafe extern "C" fn(completed: i32, total: i32, user_data: *mut c_void)>;

unsafe extern "C" {
    fn ng_s13_simd_backend() -> *const c_char;
    fn ng_s13_load(
        dcfn_path: *const c_char,
        err_buf: *mut c_char,
        err_len: usize,
    ) -> *mut NgS13Engine;
    fn ng_s13_free(handle: *mut NgS13Engine);
    fn ng_s13_cancel(handle: *const NgS13Engine);
    fn ng_s13_reset_cancel(handle: *const NgS13Engine);

    fn ng_s13_checker_play(
        handle: *const NgS13Engine,
        board_raw: *const i32,
        die1: i32,
        die2: i32,
        ci_raw: *const NgCubeInfo,
        n_plies: i32,
        filter_max_moves: i32,
        filter_threshold: f32,
        force_boards_raw: *const i32,
        n_force: usize,
        n_threads: i32,
        out_buf: *mut NgMoveEval,
        out_cap: usize,
        out_count: *mut usize,
        err_buf: *mut c_char,
        err_len: usize,
    ) -> i32;

    fn ng_s13_score_endpoints(
        handle: *const NgS13Engine,
        endpoints_raw: *const i32,
        n_endpoints: usize,
        ci_raw: *const NgCubeInfo,
        n_plies: i32,
        n_threads: i32,
        out_buf: *mut NgMoveEval,
        err_buf: *mut c_char,
        err_len: usize,
    ) -> i32;

    fn ng_s13_cube_action(
        handle: *const NgS13Engine,
        board_raw: *const i32,
        ci_raw: *const NgCubeInfo,
        n_plies: i32,
        n_threads: i32,
        out_dec: *mut NgCubeDecision,
        err_buf: *mut c_char,
        err_len: usize,
    ) -> i32;

    fn ng_s13_rollout_cube(
        handle: *const NgS13Engine,
        board_raw: *const i32,
        ci_raw: *const NgCubeInfo,
        n_trials: i32,
        trunc_depth: i32,
        dec_ply: i32,
        late_ply: i32,
        late_thresh: i32,
        leaf_ply: i32,
        cube_ply: i32,
        cube_late_ply: i32,
        seed: u32,
        n_threads: i32,
        progress_cb: NgProgressFn,
        progress_ctx: *mut c_void,
        out_dec: *mut NgCubeDecision,
        err_buf: *mut c_char,
        err_len: usize,
    ) -> i32;
}

/// Active SIMD backend compiled into the Stage 13 C++ engine (e.g. `"neon_i8mm_fp16"`).
pub fn simd_backend() -> Result<&'static str, EngineError> {
    check_cpu_support()?;
    // SAFETY: the function takes no arguments and has no preconditions.
    let ptr = unsafe { ng_s13_simd_backend() };
    // SAFETY: it returns a NUL-terminated string literal.
    let cstr = unsafe { CStr::from_ptr(ptr) };
    Ok(cstr.to_str().unwrap_or("unknown"))
}

fn read_err(buf: &[c_char]) -> String {
    // SAFETY: every caller passes a zeroed buffer, and `write_error` NUL-terminates
    // what it writes, so there is a NUL within `buf`.
    unsafe { CStr::from_ptr(buf.as_ptr()) }
        .to_string_lossy()
        .into_owned()
}

fn sha256_file(path: &Path) -> Result<String, EngineError> {
    let bytes = std::fs::read(path).map_err(|e| EngineError::Io(path.display().to_string(), e))?;
    let digest = Sha256::digest(&bytes);
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

/// Thread-safe handle to the loaded Stage 13 (`DCFN v6.3`) neural engine.
pub struct Stage13Model {
    raw: *mut NgS13Engine,
    /// Serializes rollouts so `cancel_flag_` on the C++ engine is never shared
    /// across concurrent rollouts.
    rollout_lock: Mutex<()>,
    fingerprint: String,
}

// Checked against `cpp/include/bgbot/direct_cubeful.h` of NeonGammon 6.0.0. Check
// again when `tools/neongammon/revision` changes.
//
// SAFETY: the C++ engine belongs to no thread. `raw` owns it, and its search
// scratch is `thread_local`, so any thread may use it and any may free it.
unsafe impl Send for Stage13Model {}
// SAFETY: every shared call goes through a `const` method, so the weights and
// settings that `ng_s13_load` wrote stay unchanged. What those methods do change is
// synchronized:
// - `shared_tt_` and the static memo tables of the 2-ply search and the rollouts:
//   a thread claims a slot with a compare-exchange on its `seq` before it reads or
//   writes it, and skips the slot if another thread has it. `shared_tt_` is
//   allocated under a `once_flag`.
// - `cancel_flag_` and the generation counters are atomic. Only rollouts read the
//   flag, and `rollout_lock` runs those one at a time.
// - The worker pool's queue is guarded by a mutex.
unsafe impl Sync for Stage13Model {}

impl Drop for Stage13Model {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            // SAFETY: `self.raw` was allocated by `ng_s13_load` and is freed once.
            unsafe { ng_s13_free(self.raw) };
            self.raw = std::ptr::null_mut();
        }
    }
}

impl Stage13Model {
    /// Verify CPU support and the SHA-256 digest of `sl_s13_cubeful.dcfn`, then
    /// load it into the C++ `DirectCubefulEngine`.
    pub fn load(dcfn_path: &Path) -> Result<Self, EngineError> {
        check_cpu_support()?;
        let digest = sha256_file(dcfn_path)?;
        if digest != STAGE13_MODEL_SHA256 {
            return Err(EngineError::IntegrityMismatch(
                STAGE13_MODEL_FILENAME.into(),
            ));
        }
        let path_str = dcfn_path
            .to_str()
            .ok_or_else(|| EngineError::InvalidWeights("non-UTF-8 model path".into()))?;
        let c_path = CString::new(path_str)
            .map_err(|_| EngineError::InvalidWeights("interior NUL in model path".into()))?;
        let mut err = [0 as c_char; 512];
        // SAFETY: `c_path` and `err` are valid buffers.
        let raw = unsafe { ng_s13_load(c_path.as_ptr(), err.as_mut_ptr(), err.len()) };
        if raw.is_null() {
            return Err(EngineError::InvalidWeights(read_err(&err)));
        }
        Ok(Self {
            raw,
            rollout_lock: Mutex::new(()),
            fingerprint: digest,
        })
    }

    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    pub(crate) fn checker_play(
        &self,
        board: &Board,
        die1: i32,
        die2: i32,
        cube: &CubeContext,
        plies: u8,
        filter_max_moves: i32,
        filter_threshold: f32,
        force_boards: &[Board],
        threads: usize,
    ) -> Result<Vec<NgMoveEval>, EngineError> {
        validate_board(board)?;
        if !(1..=6).contains(&die1) {
            return Err(EngineError::InvalidDie(die1));
        }
        if !(1..=6).contains(&die2) {
            return Err(EngineError::InvalidDie(die2));
        }
        cube.validate()?;
        if !(1..=4).contains(&plies) {
            return Err(EngineError::InvalidDepth(plies));
        }
        let ci = NgCubeInfo::from(cube);
        let force_ptr = if force_boards.is_empty() {
            std::ptr::null()
        } else {
            force_boards.as_ptr().cast::<i32>()
        };
        let mut err = [0 as c_char; 512];
        let mut buf = vec![NgMoveEval::default(); 256];
        let mut count: usize = 0;
        let n_threads = i32::try_from(threads.max(1)).unwrap_or(1);
        loop {
            // SAFETY: Pointers and buffer capacities match the FFI contract.
            let rc = unsafe {
                ng_s13_checker_play(
                    self.raw,
                    board.as_ptr(),
                    die1,
                    die2,
                    &ci,
                    i32::from(plies),
                    filter_max_moves,
                    filter_threshold,
                    force_ptr,
                    force_boards.len(),
                    n_threads,
                    buf.as_mut_ptr(),
                    buf.len(),
                    &mut count,
                    err.as_mut_ptr(),
                    err.len(),
                )
            };
            if rc == 0 {
                buf.truncate(count);
                return Ok(buf);
            }
            if rc == 1 && count > buf.len() {
                buf.resize(count, NgMoveEval::default());
                continue;
            }
            return Err(EngineError::InvalidBoard(read_err(&err)));
        }
    }

    pub(crate) fn score_endpoints(
        &self,
        endpoints: &[Board],
        cube: &CubeContext,
        plies: u8,
        threads: usize,
    ) -> Result<Vec<NgMoveEval>, EngineError> {
        if endpoints.is_empty() {
            return Ok(Vec::new());
        }
        for b in endpoints {
            validate_board(b)?;
        }
        cube.validate()?;
        if !(1..=4).contains(&plies) {
            return Err(EngineError::InvalidDepth(plies));
        }
        let ci = NgCubeInfo::from(cube);
        let mut buf = vec![NgMoveEval::default(); endpoints.len()];
        let mut err = [0 as c_char; 512];
        let n_threads = i32::try_from(threads.max(1)).unwrap_or(1);
        // SAFETY: `endpoints` is contiguous `[i32; 26]` elements; `buf` has matching length.
        let rc = unsafe {
            ng_s13_score_endpoints(
                self.raw,
                endpoints.as_ptr().cast::<i32>(),
                endpoints.len(),
                &ci,
                i32::from(plies),
                n_threads,
                buf.as_mut_ptr(),
                err.as_mut_ptr(),
                err.len(),
            )
        };
        if rc != 0 {
            return Err(EngineError::InvalidBoard(read_err(&err)));
        }
        Ok(buf)
    }

    pub(crate) fn cube_action(
        &self,
        board: &Board,
        cube: &CubeContext,
        plies: u8,
        threads: usize,
    ) -> Result<NgCubeDecision, EngineError> {
        validate_board(board)?;
        cube.validate()?;
        if !(1..=4).contains(&plies) {
            return Err(EngineError::InvalidDepth(plies));
        }
        let ci = NgCubeInfo::from(cube);
        let mut out = NgCubeDecision::default();
        let mut err = [0 as c_char; 512];
        let n_threads = i32::try_from(threads.max(1)).unwrap_or(1);
        // SAFETY: All pointers reference valid stack structures.
        let rc = unsafe {
            ng_s13_cube_action(
                self.raw,
                board.as_ptr(),
                &ci,
                i32::from(plies),
                n_threads,
                &mut out,
                err.as_mut_ptr(),
                err.len(),
            )
        };
        if rc != 0 {
            return Err(EngineError::InvalidBoard(read_err(&err)));
        }
        Ok(out)
    }

    pub(crate) fn rollout_cube(
        &self,
        board: &Board,
        cube: &CubeContext,
        trials: usize,
        trunc_depth: usize,
        decision_ply: u8,
        late_ply: u8,
        late_thresh: i32,
        truncation_ply: u8,
        seed: u32,
        threads: usize,
        progress: Option<&(dyn Fn(usize, usize) + Sync)>,
        cancel: Option<&AtomicBool>,
    ) -> Result<NgCubeDecision, EngineError> {
        validate_board(board)?;
        cube.validate()?;
        if trials == 0 {
            return Err(EngineError::InvalidRollout("trials must be > 0".into()));
        }
        if !(1..=4).contains(&decision_ply) || !(1..=4).contains(&truncation_ply) {
            return Err(EngineError::InvalidRollout(
                "rollout ply must be between 1 and 4".into(),
            ));
        }

        let _guard = self.rollout_lock.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: Serialized by `rollout_lock`.
        unsafe { ng_s13_reset_cancel(self.raw) };

        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err(EngineError::Cancelled);
        }

        struct ProgressState<'a> {
            cb: &'a (dyn Fn(usize, usize) + Sync),
            requested_trials: usize,
            cancel: Option<&'a AtomicBool>,
            raw: *const NgS13Engine,
        }

        unsafe extern "C" fn progress_trampoline(
            completed: i32,
            total: i32,
            user_data: *mut c_void,
        ) {
            if user_data.is_null() {
                return;
            }
            // SAFETY: `user_data` points to the `ProgressState` that outlives the FFI
            // call. Worker threads share it, and its callback and flag are `Sync`.
            let state = unsafe { &*(user_data as *const ProgressState<'_>) };
            if state.cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                // SAFETY: the rollout that calls this keeps `raw` alive, and
                // cancelling only stores to an atomic.
                unsafe { ng_s13_cancel(state.raw) };
                return;
            }
            if total <= 0 {
                return;
            }
            let done = usize::try_from(completed.max(0)).unwrap_or(0);
            let reported_total = usize::try_from(total).unwrap_or(1);
            // Scale C++ trial units (which can be 2*N for capped-beaver rollouts)
            // back to the requested trial count expected by callers.
            let scaled = if done >= reported_total {
                state.requested_trials
            } else {
                (done * state.requested_trials) / reported_total
            };
            (state.cb)(scaled, state.requested_trials);
        }

        let mut progress_state = progress.map(|cb| ProgressState {
            cb,
            requested_trials: trials,
            cancel,
            raw: self.raw,
        });
        let (cb_fn, cb_ctx): (NgProgressFn, *mut c_void) = match progress_state.as_mut() {
            Some(state) => (
                Some(progress_trampoline),
                (state as *mut ProgressState<'_>).cast(),
            ),
            None => (None, std::ptr::null_mut()),
        };

        let ci = NgCubeInfo::from(cube);
        let mut out = NgCubeDecision::default();
        let mut err = [0 as c_char; 512];
        let n_trials = i32::try_from(trials)
            .map_err(|_| EngineError::InvalidRollout("trials out of range".into()))?;
        let n_trunc = i32::try_from(trunc_depth)
            .map_err(|_| EngineError::InvalidRollout("truncation depth out of range".into()))?;
        let n_threads = i32::try_from(threads.max(1)).unwrap_or(1);

        let finished = Arc::new(AtomicBool::new(false));
        let raw_addr = self.raw as usize;
        let rc = std::thread::scope(|scope| {
            let watcher = cancel.map(|flag| {
                let done_flag = finished.clone();
                scope.spawn(move || {
                    while !done_flag.load(Ordering::Acquire) {
                        if flag.load(Ordering::Relaxed) {
                            // SAFETY: `self.raw` remains valid for the entire scope.
                            unsafe { ng_s13_cancel(raw_addr as *const NgS13Engine) };
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(20));
                    }
                })
            });

            // SAFETY: All pointers and callbacks remain valid until after the call returns.
            let rc = unsafe {
                ng_s13_rollout_cube(
                    self.raw,
                    board.as_ptr(),
                    &ci,
                    n_trials,
                    n_trunc,
                    i32::from(decision_ply),
                    i32::from(late_ply),
                    late_thresh,
                    i32::from(truncation_ply),
                    i32::from(decision_ply),
                    i32::from(late_ply),
                    seed,
                    n_threads,
                    cb_fn,
                    cb_ctx,
                    &mut out,
                    err.as_mut_ptr(),
                    err.len(),
                )
            };
            finished.store(true, Ordering::Release);
            if let Some(handle) = watcher {
                let _ = handle.join();
            }
            rc
        });

        // SAFETY: Always clear the cancel flag before releasing `rollout_lock`.
        unsafe { ng_s13_reset_cancel(self.raw) };

        if rc != 0 {
            return Err(EngineError::InvalidRollout(read_err(&err)));
        }
        if out.cancelled != 0 || cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err(EngineError::Cancelled);
        }
        Ok(out)
    }

    pub(crate) fn post_move(
        &self,
        board: &Board,
        cube: &CubeContext,
        plies: u8,
        threads: usize,
    ) -> Result<(f64, Probs, f64), EngineError> {
        let opp_board = flip(board);
        let opp_cube = cube.flip();
        let cd = self.cube_action(&opp_board, &opp_cube, plies, threads)?;
        let probs = flip_probs(cd.probs);
        let cubeless = -f64::from(cd.cubeless_equity);
        Ok((-f64::from(cd.optimal_equity), probs, cubeless))
    }
}
