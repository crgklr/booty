# booty-outfit

Puts games and their art on a Booty SD card. No screens, and no opinion about them.

```rust
let card: Box<dyn Outfit> = Box::new(Card::open(folder, &Setup { catalog, cache })?);   // folder: the BOOTY GAMES drive
card.scan(&cancel, &mut |step| ...)?;                       // what is on it, and what art it lacks
card.add(&dropped, &cancel, &mut |step| ...);               // files, folders and zip files
card.fetch_art(Some(&login), &cancel, &mut |step| ...);     // for those games only
```

`Card::open`, `Setup` and `ScreenScraper` are being built. Until then use `pretend::Card`, `pretend::Site` and
`pretend::NoSite`, which are behind the same two traits, `Outfit` and `Site`. The table in `pretend.rs` lists the names that
bring about each result and each problem.

- Call it from a thread of its own. `step` runs on that thread. `shelf()` answers at once from memory.
- One bad file never stops the others. `AddReport::refused` and `ArtReport::without` say what did not work;
  `stopped` says why the rest was not tried. What was finished is on the SD card, and calling again carries on.
- Each problem's text is a plain sentence, ready to show. `size()` writes sizes the way those sentences do.
- `known: false` is a real game file that the catalog does not have. It was added and plays, under its filename, with no art.
- Ask `Site::can_download()` before offering to sign in.
