# NeonDojo macOS pacing patch

The upstream source is the Apache-2.0 `gpui-pre-macos` 0.3.14 crate, SHA-256 `23eeb64494000782e17b0ae0ec2c402ba7d76e5918a6af4759e60094fc8d6dcf`. Cargo uses this copy for both GPUI and NeonDojo Desktop so they share one platform implementation.

NeonDojo modifies `src/window.rs` and `src/gpui_macos.rs` to expose `AnimationPacing`. Playing borrows the window's Core Video pacing during a checker batch and restores its Metal display link when the batch settles. On the M4 Pro at 60 Hz, checker starts with a presentation interval over 25 ms fell from 57 of 84 on main to 1 of 105 with this patch. The Core Video subscription ends between turns.

When updating GPUI, compare these two files with the new crate. Once upstream offers equivalent window-scoped pacing, remove the workspace patch and this directory.
