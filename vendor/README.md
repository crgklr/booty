# Vendored code

`winit` is winit 0.30.13 from crates.io (Apache-2.0, see `winit/LICENSE`), without its examples, tests and pictures.
Only `src/platform_impl/linux/x11/dnd.rs` and `event_processor.rs` differ; every change there is marked `Booty:`.

What was wrong, on X11 and so on every Linux desktop:

- A drop that came before the names of the files was answered with "accepted" and then lost.
- The names that came after it were kept, and handed over at the next drop in place of the right ones.
- Files were announced once for every move of the mouse until the names came.
- On GNOME a drop was called off if the file manager was behind and the mouse no longer moved: it says late that its own
  window takes nothing, and GNOME applies that to the drag. So the window asks for the names a second time, and says again
  that it takes the files when that is answered.

`crates/companion/tests/drop.rs` checks all four. winit's development version waits for the names too: when Slint moves
to a winit release that does, this folder can go.
