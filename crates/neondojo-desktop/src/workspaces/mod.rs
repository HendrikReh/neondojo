//! Top-level NeonDojo GPUI workspaces.

pub mod analysis;
pub mod extras;
pub mod library;
pub mod play;
pub mod players;
mod position_editor;
pub mod positions;
mod scope_picker;
pub mod study;

#[cfg(test)]
fn measure_workspace<T>(name: &str, iterations: u32, mut operation: impl FnMut() -> T) {
    for batch in 0..8 {
        let start = std::time::Instant::now();
        for _ in 0..iterations {
            std::hint::black_box(operation());
        }
        if batch != 0 {
            eprintln!(
                "phase6 {name} {} ns",
                start.elapsed().as_nanos() / u128::from(iterations)
            );
        }
    }
}
