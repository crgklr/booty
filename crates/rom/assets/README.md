From DragonMinded's netboot tools, commit 7283a49, unchanged. Public domain (see `LICENSE`).

| File | From | What it is |
|---|---|---|
| `settingstrojan.bin` | `homebrew/settingstrojan/` | Runs before the game and writes its settings to the cabinet. The C source is there too |
| `definitions/*.settings` | `naomi/settings/definitions/` | What a game's settings are called, and where each is kept |
| `patches/*_noprotect.binpatch` | `patches/` | Stops two games from freezing when their header changes, which attaching settings does |
| the other `patches/*` | `patches/` | Unlocks, free play and quiet, for the files the catalog lists them for. `src/extras.rs` says which is for which game |
