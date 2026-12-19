// SPDX-License-Identifier: MPL-2.0
//! Runtime CPU capability check for Apple Silicon M2+ (`ARMv8.6-A` `i8mm`).
//!
//! This module is compiled by `rustc` targeting baseline `aarch64-apple-darwin`
//! (ARMv8.0-A) so it executes safely on Apple M1 Macs before any M2+ C++ kernel
//! is ever entered, returning a clear error instead of `SIGILL`.

use crate::EngineError;

/// Returns `Ok(())` when the host CPU supports NeonGammon v6.0.0's Stage 13
/// kernels, or `Err(EngineError::UnsupportedCpu)` on Apple M1 (`ARMv8.5-A`).
pub fn check_cpu_support() -> Result<(), EngineError> {
    if supports_stage13_simd() {
        Ok(())
    } else {
        Err(EngineError::UnsupportedCpu(
            "NeonGammon 6.0.0 (Stage 13) requires an Apple Silicon M2 or later Mac \
             (ARMv8.6-A i8mm). Apple M1 is not supported; stay on NeonDojo 2.12.0."
                .into(),
        ))
    }
}

/// Whether the host CPU advertises the required Stage 13 SIMD instructions.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub fn supports_stage13_simd() -> bool {
    sysctl_flag(c"hw.optional.arm.FEAT_I8MM")
        && sysctl_flag(c"hw.optional.arm.FEAT_FP16")
        && sysctl_flag(c"hw.optional.arm.FEAT_DotProd")
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub fn supports_stage13_simd() -> bool {
    true
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn sysctl_flag(name: &std::ffi::CStr) -> bool {
    let mut val: i32 = 0;
    let mut size = std::mem::size_of::<i32>();
    // SAFETY: `name` is a valid NUL-terminated C string; `val` and `size` match
    // the expected 32-bit integer sysctl output.
    let rc = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            (&mut val as *mut i32).cast::<libc::c_void>(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    rc == 0 && val == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_support_check_runs_without_faulting() {
        let _ = supports_stage13_simd();
    }
}
