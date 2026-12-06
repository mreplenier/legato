# Patched dependencies

`egui-wgpu/`: egui-wgpu 0.37.0 from crates.io (MIT OR Apache-2.0), plugged in
through `[patch.crates-io]` in `Cargo.toml`. A single change, in
`src/winit.rs` (search for `legato:`): the focused window no longer waits for
Wayland's frame callback before each frame, the swapchain's FIFO is enough to
pace it. Measure and reason in the comment and in `PLAN-MIGRATION.md`
(4.1bis, frame pacing). To carry over or drop at every egui upgrade:
`diff -r vendor/egui-wgpu ~/.cargo/registry/src/*/egui-wgpu-<version>`.
