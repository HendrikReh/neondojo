// SPDX-License-Identifier: MPL-2.0
// Rust port of NeonGammon 4.1.0 `cpp/src/neural_net_kernels.cpp` and
// `cpp/src/neural_net_io.cpp` (inference only; training stays in NeonGammon).
// Original work Copyright (C) 2026 Mark Higgins.

//! One-hidden-layer sigmoid networks with five outputs.
//!
//! Every path reproduces the arm64 C++ arithmetic: hidden sums accumulate the
//! non-zero inputs in input order with fused multiply-adds, the hidden sigmoid
//! uses the Cephes `exp` polynomial lane by lane, the output layer sums four
//! FMA lanes pairwise, and output sigmoids use the platform `expf`. Groups of
//! four or more boards go through Accelerate's `cblas_sgemm`, like the wheel.

use std::path::Path;

use crate::EngineError;

pub const NUM_OUTPUTS: usize = 5;
/// Five probabilities: win, gammon win, backgammon win, gammon loss, backgammon loss.
pub type Probs = [f32; NUM_OUTPUTS];

const INPUT_DELTA_LIMIT: usize = 64;
const WEIGHT_MAGIC: &[u8; 4] = b"NGWT";

pub struct NeuralNetwork {
    n_hidden: usize,
    n_inputs: usize,
    /// `[n_inputs][n_hidden]`: column `i` of the stored hidden matrix.
    hidden_t: Vec<f32>,
    hidden_bias: Vec<f32>,
    /// `[5][n_hidden + 1]`, bias last, as stored.
    output: Vec<f32>,
}

fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    bytes
        .get(at..at + 4)
        .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
}

impl NeuralNetwork {
    /// Parse a legacy or versioned (`NGWT`) weight file of the expected shape.
    pub fn from_bytes(bytes: &[u8], n_hidden: usize, n_inputs: usize) -> Result<Self, EngineError> {
        let bad = |why: &str| EngineError::InvalidWeights(why.to_string());
        let mut at = 0;
        let versioned = bytes.starts_with(WEIGHT_MAGIC);
        if versioned {
            let schema = read_u32(bytes, 4).ok_or_else(|| bad("truncated header"))?;
            let encoder = read_u32(bytes, 8).ok_or_else(|| bad("truncated header"))?;
            let expected = match n_inputs {
                196 => 1,
                244 => 2,
                214 => 3,
                _ => 0,
            };
            if schema != 1 || encoder == 0 || encoder != expected {
                return Err(bad("unsupported weight schema or encoder"));
            }
            at = 12;
        }
        let dims = [
            read_u32(bytes, at),
            read_u32(bytes, at + 4),
            read_u32(bytes, at + 8),
        ];
        if dims
            != [
                Some(n_hidden as u32),
                Some(n_inputs as u32),
                Some(NUM_OUTPUTS as u32),
            ]
        {
            return Err(bad("network dimensions do not match"));
        }
        at += 12;
        let hidden_len = n_hidden * (n_inputs + 1);
        let output_len = NUM_OUTPUTS * (n_hidden + 1);
        let end = at + 4 * (hidden_len + output_len);
        if bytes.len() < end || (versioned && bytes.len() != end) {
            return Err(bad("weight file has the wrong length"));
        }
        let floats: Vec<f32> = bytes[at..end]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| f32::from_le_bytes(*c))
            .collect();
        let (hidden, output) = floats.split_at(hidden_len);
        let stride = n_inputs + 1;
        let mut hidden_t = vec![0.0; n_inputs * n_hidden];
        for i in 0..n_inputs {
            for h in 0..n_hidden {
                hidden_t[i * n_hidden + h] = hidden[h * stride + i];
            }
        }
        let hidden_bias = (0..n_hidden)
            .map(|h| hidden[h * stride + n_inputs])
            .collect();
        Ok(Self {
            n_hidden,
            n_inputs,
            hidden_t,
            hidden_bias,
            output: output.to_vec(),
        })
    }

    pub fn load(path: &Path, n_hidden: usize, n_inputs: usize) -> Result<Self, EngineError> {
        let bytes =
            std::fs::read(path).map_err(|e| EngineError::Io(path.display().to_string(), e))?;
        Self::from_bytes(&bytes, n_hidden, n_inputs)
    }

    pub fn n_inputs(&self) -> usize {
        self.n_inputs
    }

    pub fn n_hidden(&self) -> usize {
        self.n_hidden
    }

    fn column(&self, input: usize) -> &[f32] {
        &self.hidden_t[input * self.n_hidden..(input + 1) * self.n_hidden]
    }

    /// Pre-sigmoid hidden sums for one input vector.
    fn hidden_sums(&self, inputs: &[f32], sums: &mut [f32]) {
        sums.copy_from_slice(&self.hidden_bias);
        for (i, &v) in inputs.iter().enumerate().take(self.n_inputs) {
            if v != 0.0 {
                fma_column(sums, v, self.column(i));
            }
        }
    }

    fn finish(&self, sums: &mut [f32]) -> Probs {
        sigmoid_inplace(sums);
        output_layer(sums, &self.output, self.n_hidden)
    }

    /// Single-board forward pass.
    pub fn forward(&self, inputs: &[f32]) -> Probs {
        let mut sums = vec![0.0; self.n_hidden];
        self.hidden_sums(inputs, &mut sums);
        self.finish(&mut sums)
    }

    /// Evaluate `count` contiguous input rows with the C++ `forward_group`
    /// dispatch: one row directly, two or three by delta evaluation against the
    /// first row, four or more as one dense matrix product.
    pub fn forward_group(&self, inputs: &[f32], count: usize, outputs: &mut [Probs]) {
        let ni = self.n_inputs;
        match count {
            0 => {}
            1 => outputs[0] = self.forward(&inputs[..ni]),
            2 | 3 => {
                let base_inputs = &inputs[..ni];
                let mut base = vec![0.0; self.n_hidden];
                self.hidden_sums(base_inputs, &mut base);
                outputs[0] = self.finish(&mut base.clone());
                for (b, out) in outputs.iter_mut().enumerate().take(count).skip(1) {
                    *out =
                        self.forward_from_base(&inputs[b * ni..(b + 1) * ni], &base, base_inputs);
                }
            }
            _ => self.forward_dense(inputs, count, outputs),
        }
    }

    fn forward_from_base(&self, inputs: &[f32], base: &[f32], base_inputs: &[f32]) -> Probs {
        let mut deltas = [(0usize, 0.0f32); INPUT_DELTA_LIMIT];
        let mut n = 0;
        for i in 0..self.n_inputs {
            if n == INPUT_DELTA_LIMIT {
                break;
            }
            let d = inputs[i] - base_inputs[i];
            if d != 0.0 {
                deltas[n] = (i, d);
                n += 1;
            }
        }
        if n == INPUT_DELTA_LIMIT {
            return self.forward(inputs);
        }
        let mut sums = base.to_vec();
        for &(i, d) in &deltas[..n] {
            fma_column(&mut sums, d, self.column(i));
        }
        self.finish(&mut sums)
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    fn forward_dense(&self, inputs: &[f32], count: usize, outputs: &mut [Probs]) {
        let nh = self.n_hidden;
        let mut hidden = Vec::with_capacity(count * nh);
        for _ in 0..count {
            hidden.extend_from_slice(&self.hidden_bias);
        }
        accelerate::sgemm_accumulate(
            count,
            nh,
            self.n_inputs,
            inputs,
            &self.hidden_t,
            &mut hidden,
        );
        sigmoid_inplace(&mut hidden);
        for (row, out) in hidden.chunks_exact(nh).zip(outputs.iter_mut()) {
            *out = output_layer(row, &self.output, nh);
        }
    }

    #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
    fn forward_dense(&self, inputs: &[f32], count: usize, outputs: &mut [Probs]) {
        let ni = self.n_inputs;
        for (b, out) in outputs.iter_mut().enumerate().take(count) {
            *out = self.forward(&inputs[b * ni..(b + 1) * ni]);
        }
    }
}

#[inline]
fn fma_column(sums: &mut [f32], v: f32, column: &[f32]) {
    for (s, &w) in sums.iter_mut().zip(column) {
        *s = v.mul_add(w, *s);
    }
}

/// The NEON Cephes `exp` used for hidden units, one lane at a time. The
/// constants are the C++ literals verbatim so they round to the same `f32`.
#[inline]
#[allow(clippy::excessive_precision, clippy::approx_constant)]
fn cephes_exp(x: f32) -> f32 {
    let x = x.clamp(-88.3762626647949, 88.3762626647949);
    let fx = x.mul_add(1.44269504088896341, 0.5).floor();
    let x = (-fx).mul_add(0.693359375, x);
    let x = (-fx).mul_add(-2.12194440e-4, x);
    let z = x * x;
    let mut y = 1.9875691500E-4f32;
    y = y.mul_add(x, 1.3981999507E-3);
    y = y.mul_add(x, 8.3334519073E-3);
    y = y.mul_add(x, 4.1665795894E-2);
    y = y.mul_add(x, 1.6666665459E-1);
    y = y.mul_add(x, 5.0000001201E-1);
    y = y.mul_add(z, x) + 1.0;
    let n = ((fx as i32) + 0x7f) << 23;
    y * f32::from_bits(n as u32)
}

/// Hidden-layer sigmoid: full groups of four use the Cephes polynomial, a
/// remainder uses `expf`, exactly as `sigmoid_inplace_neon`.
fn sigmoid_inplace(v: &mut [f32]) {
    let full = v.len() / 4 * 4;
    for x in &mut v[..full] {
        *x = 1.0 / (1.0 + cephes_exp(-*x));
    }
    for x in &mut v[full..] {
        *x = 1.0 / (1.0 + (-*x).exp());
    }
}

/// Output sigmoid with the C++ guards for NaN and overflow.
fn exact_sigmoid(x: f32) -> f32 {
    if x.is_nan() {
        0.0
    } else if x >= 88.0 {
        1.0
    } else if x <= -88.0 {
        0.0
    } else {
        1.0 / (1.0 + (-x).exp())
    }
}

/// Five dot products as four FMA lanes, reduced pairwise like `vaddvq_f32`.
fn output_layer(hidden: &[f32], weights: &[f32], nh: usize) -> Probs {
    let stride = nh + 1;
    let full = nh / 4 * 4;
    assert!(hidden.len() >= nh && weights.len() >= 5 * stride);
    let lanes = output_lanes(hidden, weights, stride, full);
    std::array::from_fn(|o| {
        let w = &weights[o * stride..(o + 1) * stride];
        let l = lanes[o];
        let mut sum = w[nh] + ((l[0] + l[1]) + (l[2] + l[3]));
        for h in full..nh {
            sum = w[h].mul_add(hidden[h], sum);
        }
        exact_sigmoid(sum)
    })
}

/// The four FMA lanes of each output over the first `full` hidden units.
/// The five outputs advance together, so their independent FMA chains
/// overlap; each lane still accumulates in hidden-unit order.
#[cfg(target_arch = "aarch64")]
fn output_lanes(hidden: &[f32], weights: &[f32], stride: usize, full: usize) -> [[f32; 4]; 5] {
    use std::arch::aarch64::{float32x4_t, vdupq_n_f32, vfmaq_f32, vld1q_f32, vst1q_f32};
    let mut out = [[0.0f32; 4]; 5];
    // SAFETY: output_layer asserted that `hidden` holds `full` units and
    // `weights` five rows of `stride > full` values, so every load lies
    // inside its slice; the stores write the 4-lane arrays of `out`.
    unsafe {
        let mut acc: [float32x4_t; 5] = [vdupq_n_f32(0.0); 5];
        let x = hidden.as_ptr();
        let w = weights.as_ptr();
        for h in (0..full).step_by(4) {
            let xv = vld1q_f32(x.add(h));
            for (o, a) in acc.iter_mut().enumerate() {
                *a = vfmaq_f32(*a, vld1q_f32(w.add(o * stride + h)), xv);
            }
        }
        for (o, a) in acc.iter().enumerate() {
            vst1q_f32(out[o].as_mut_ptr(), *a);
        }
    }
    out
}

#[cfg(not(target_arch = "aarch64"))]
fn output_lanes(hidden: &[f32], weights: &[f32], stride: usize, full: usize) -> [[f32; 4]; 5] {
    std::array::from_fn(|o| {
        let w = &weights[o * stride..];
        let mut lanes = [0.0f32; 4];
        for h in (0..full).step_by(4) {
            for (j, lane) in lanes.iter_mut().enumerate() {
                *lane = w[h + j].mul_add(hidden[h + j], *lane);
            }
        }
        lanes
    })
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod accelerate {
    use std::cell::Cell;
    use std::ffi::{c_char, c_void};
    use std::sync::OnceLock;

    const ROW_MAJOR: i32 = 101;
    const NO_TRANS: i32 = 111;
    /// `BLAS_THREADING_SINGLE_THREADED` (`vecLib/thread_api.h`).
    const SINGLE_THREADED: u32 = 1;
    /// `RTLD_DEFAULT` on Darwin.
    const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;

    unsafe extern "C" {
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }

    type SetThreading = unsafe extern "C" fn(u32) -> i32;

    /// `BLASSetThreading`, which Accelerate offers from macOS 15; looked up
    /// at runtime because the app still starts on macOS 14.
    fn set_threading() -> Option<SetThreading> {
        static ADDRESS: OnceLock<usize> = OnceLock::new();
        // SAFETY: dlsym with a NUL-terminated name only reads it.
        let address = *ADDRESS
            .get_or_init(|| unsafe { dlsym(RTLD_DEFAULT, c"BLASSetThreading".as_ptr()) } as usize);
        // SAFETY: a non-null address of this symbol is the function declared
        // in thread_api.h, `int BLASSetThreading(enum BLAS_THREADING)`.
        (address != 0).then(|| unsafe { std::mem::transmute::<usize, SetThreading>(address) })
    }

    thread_local! {
        static SINGLE: Cell<bool> = const { Cell::new(false) };
    }

    /// Keep this thread's BLAS calls on the thread, as the wheel's sidecar
    /// does with `VECLIB_MAXIMUM_THREADS=1`. The groups are small, and the
    /// search threads its rolls itself: Accelerate's own threads would only
    /// compete with them. The setting is per thread.
    fn single_threaded() {
        SINGLE.with(|done| {
            if !done.get() {
                if let Some(set) = set_threading() {
                    // SAFETY: the documented call with a valid option.
                    unsafe { set(SINGLE_THREADED) };
                }
                done.set(true);
            }
        });
    }

    #[link(name = "Accelerate", kind = "framework")]
    unsafe extern "C" {
        fn cblas_sgemm(
            order: i32,
            trans_a: i32,
            trans_b: i32,
            m: i32,
            n: i32,
            k: i32,
            alpha: f32,
            a: *const f32,
            lda: i32,
            b: *const f32,
            ldb: i32,
            beta: f32,
            c: *mut f32,
            ldc: i32,
        );
    }

    /// `c[m×n] += a[m×k] · b[k×n]`, all row-major.
    pub fn sgemm_accumulate(m: usize, n: usize, k: usize, a: &[f32], b: &[f32], c: &mut [f32]) {
        assert!(a.len() >= m * k && b.len() >= k * n && c.len() >= m * n);
        let dims = [m, n, k].map(|d| i32::try_from(d).expect("matrix dimension fits in i32"));
        single_threaded();
        // SAFETY: the slices cover the m×k, k×n and m×n row-major matrices
        // the call reads and writes, as asserted above.
        unsafe {
            cblas_sgemm(
                ROW_MAJOR,
                NO_TRANS,
                NO_TRANS,
                dims[0],
                dims[1],
                dims[2],
                1.0,
                a.as_ptr(),
                dims[2],
                b.as_ptr(),
                dims[1],
                1.0,
                c.as_mut_ptr(),
                dims[1],
            );
        }
    }
}

/// The opponent's view of the same probabilities.
pub fn invert_probs(p: &Probs) -> Probs {
    [1.0 - p[0], p[3], p[4], p[1], p[2]]
}

/// Zero gammon and backgammon chances the board rules out, as
/// `clamp_probs_to_board` does (strategy.h).
pub fn clamp_probs_to_board(probs: &mut Probs, board: &crate::Board) {
    use crate::board::{is_race, opponent_borne_off, player_borne_off};
    if player_borne_off(board) > 0 {
        probs[3] = 0.0;
        probs[4] = 0.0;
    }
    if opponent_borne_off(board) > 0 {
        probs[1] = 0.0;
        probs[2] = 0.0;
    }
    if (probs[4] != 0.0 || probs[2] != 0.0) && is_race(board) {
        if probs[4] != 0.0 && board[25] + (19..=24).map(|i| board[i].max(0)).sum::<i32>() == 0 {
            probs[4] = 0.0;
        }
        if probs[2] != 0.0 && board[0] - (1..=6).map(|i| board[i].min(0)).sum::<i32>() == 0 {
            probs[2] = 0.0;
        }
    }
}

/// The nested-probability invariants the Python analyzer enforces on every
/// result it reports (`Probabilities.clamp_list`): gammons at most the
/// wins, backgammons at most the gammons, and the same for losses, in
/// double precision.
pub fn nested_probs(p: [f64; 5]) -> [f64; 5] {
    let [win, mut gw, mut bw, mut gl, mut bl] = p;
    if gw > win {
        gw = win;
    }
    if bw > gw {
        bw = gw;
    }
    let loss = 1.0 - win;
    if gl > loss {
        gl = loss;
    }
    if bl > gl {
        bl = gl;
    }
    [win, gw, bw, gl, bl]
}

/// Equity of five cubeless probabilities in points.
pub fn compute_equity(p: &Probs) -> f64 {
    2.0 * f64::from(p[0]) - 1.0 + f64::from(p[1]) - f64::from(p[3]) + f64::from(p[2])
        - f64::from(p[4])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cephes_exp_tracks_libm() {
        for x in [-20.0f32, -3.5, -0.25, 0.0, 0.7, 5.0, 30.0] {
            let rel = (cephes_exp(x) - x.exp()).abs() / x.exp();
            assert!(rel < 1e-6, "x={x} rel={rel}");
        }
    }

    #[test]
    fn rejects_wrong_dimensions() {
        let mut bytes = Vec::new();
        for v in [4u32, 196, 5] {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        assert!(NeuralNetwork::from_bytes(&bytes, 4, 244).is_err());
        assert!(
            NeuralNetwork::from_bytes(&bytes, 4, 196).is_err(),
            "truncated body"
        );
    }
}
