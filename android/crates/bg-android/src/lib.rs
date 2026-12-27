//! BandwidthGoblin for Android. `Main` (a NativeActivity, in classes.dex from bg-dex) loads this library and calls
//! `android_main`; eframe (winit + wgpu) draws the shared `bg-ui` screens.
//! On other systems this crate is empty, so `cargo check --workspace` works anywhere.

#[cfg(target_os = "android")]
mod android;
