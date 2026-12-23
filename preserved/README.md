# Preserved
DragonMinded's public domain NAOMI tools. Their GitHub pages are gone, so complete copies travel with Booty. Thank you.

- `libnaomi/`: the C library for programs that run on the NAOMI board itself. The author's newest main, `c840eb8`, October 1, 2026, 786 commits. **It stays in C, unmodified.** (Craig, December 22, 2026)
- `netboot/`: the Python tools that Booty's `rom` and `netdimm` crates are ported from, `7283a49`, 734 commits, and `arcadeutils`, which they need.

Open one: `git clone libnaomi/libnaomi-c840eb8.bundle libnaomi`. Check the files: `sha256sum -c SHA256SUMS`.

`libnaomi/build-recipe/` compiles the original, its examples and its tests, in containers. Run from that folder:

    git clone ../libnaomi-c840eb8.bundle src && git -C src archive -o ../upstream.tar HEAD
    podman build -t libnaomi-ref -f Containerfile.ref . && podman build -t libnaomi-libs -f Containerfile.libs .

It downloads GCC, binutils and newlib from their official sites.

The author accepts no AI-made contributions to libnaomi. Never send any upstream, and nothing here speaks for the author.
