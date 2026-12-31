# Gallery

The photos and videos app of Zarus OS, a from-scratch operating system in Rust for the
Microsoft Surface Go (1st generation).

![Gallery with photos by day](docs/gallery.png)

- **Photos by day**, with search and filters for videos, favourites, screenshots and more
- **Albums**, among them a private one, encrypted with a password (Argon2, ChaCha20-Poly1305)
- **Stories, slide shows and collages** made from your pictures
- **One-tap Enhance** for a photo, worked out on the device
- **Clean Up** finds copies, similar shots and large files

![Albums](docs/albums.png)

## What you can do with it

**Gallery runs only on Zarus OS.** It is a Windows program file without Windows: it gets its
window, touches and files from calls that only Zarus OS has (`LzGal...`, in
`shared/apps/lzapp/src/calls.rs`). On any PC you can build it:

    cargo build --release    # target/x86_64-pc-windows-msvc/release/gallery.exe

You need [rustup](https://rustup.rs), which fetches the right Rust by itself. No Visual Studio.
There are no tests in this repository; the system's own tests tap through Gallery and compare
pictures of it.

## Where things are

| | |
|---|---|
| `src/camgallery.rs` | the app; its pages and tools are in the `src/gallery*.rs` files |
| `src/main.rs`, `src/host.rs` | the start, and the calls to Zarus OS |
| `src/framebuffer.rs`, `src/fat.rs`, `src/desktop.rs`, `src/kernel.rs` | stand in for parts of the kernel, which Gallery once belonged to |
| `shared/apps/common/` | reading pictures and film, Enhance, the private album's lock |
| `shared/apps/lzapp/` | what Zarus OS and its apps agree on: calls, events, numbers and their version |
| `shared/` | files of other parts of the system that Gallery uses |

Paths in comments such as `src/galleryapp.rs` or `apps/bin` mean the system's own repository.

## Licence

Apache License 2.0, see [LICENSE](LICENSE). Libraries have licences of their own, see
[NOTICE](NOTICE).
