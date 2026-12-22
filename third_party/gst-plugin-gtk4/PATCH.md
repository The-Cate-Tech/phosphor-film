# Patched copy of gst-plugin-gtk4 0.15.2

Source: https://crates.io/crates/gst-plugin-gtk4/0.15.2 (part of
gst-plugins-rs, MPL-2.0, see LICENSE-MPL-2.0). Examples removed.

One change, in `src/sink/imp.rs` (`change_state`, NullToReady): the check for a
GDK display runs on the main thread only until it has succeeded once. Without
this, an edit made while the preview was still starting could freeze the whole
window: the main thread waited for the pipeline to stop, and the pipeline
waited for the main thread to answer this question.

Drop this folder (and `[patch.crates-io]` in Cargo.toml) once upstream no
longer blocks there.
