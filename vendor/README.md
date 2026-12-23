# Vendored code

`winit` is winit 0.30.13 from crates.io (Apache-2.0, see `winit/LICENSE`), without its examples, tests and pictures.
Only `dnd.rs`, `event_processor.rs` and `window.rs` in `src/platform_impl/linux/x11` differ; every change there is marked `Booty:`.

What was wrong, on X11 and so on every Linux desktop:

- A drop that came before the names of the files was answered with "accepted" and then lost.
- The names that came after it were kept, and handed over at the next drop in place of the right ones.
- Files were announced once for every move of the mouse until the names came.
- On GNOME a drop was called off if the file manager was behind and the mouse no longer moved: it says late that its own
  window takes nothing, and GNOME applies that to the drag. So the window asks for the names a second time, and says again
  that it takes the files when that is answered.
- One thing in a drag that is not a file on this computer, say on a network place, made the whole drag come to nothing.
  Now it is handed over by its address (`smb://...`), and the app says what is wrong with it.
- The window blinked out while it was resized. X11 starts every new size with an empty picture, and Slint's window can be
  seen through, so it was gone until the next picture was drawn. Now the old picture stays until then (`bit_gravity`).

`crates/companion/tests/drop.rs` checks all of this. winit's development version waits for the names too: when Slint moves
to a winit release that does, and that keeps the picture and hands over addresses as well, this folder can go.
