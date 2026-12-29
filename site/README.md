# GatePatch catalog

From this directory, with rustup, a native linker, curl and FFmpeg (including ffprobe) on PATH, run

~~~text
cargo run --locked
~~~

Rustup reads [the toolchain file](rust-toolchain.toml). The [standalone workspace](Cargo.toml) builds the generator and the browser client without the mod SDK. Cargo uses the lockfile. The generator downloads the browser packages needed for galleries, math and diagrams from the npm registry and verifies each archive against its pinned SHA-512 before use. The client uses wasm-bindgen's self-starting ES module output. No npm or Deno installation is required.

For a public build, keep local paths out of the Wasm client. Before running Cargo, set `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS` to the following value, replacing the three uppercase paths with the absolute paths of the rustup home, Cargo home and repository root. Check `public/client_bg.wasm` for local paths before uploading.

~~~text
--remap-path-prefix=RUSTUP_HOME=rustup --remap-path-prefix=CARGO_HOME=cargo --remap-path-prefix=PROJECT_ROOT=gatepatch
~~~

Serve the contents of `public/` at the project root of a static HTTP server with `application/wasm` for .wasm. A successful build replaces that entire directory. Keep your own files elsewhere. Set `SITE_URL` to an absolute URL ending in a slash to override `https://bg3gk.github.io/gatepatch/` for canonical links, Open Graph and the sitemap. Navigation and assets use a relative base so the same files work under a different mount. Run `cargo test --locked` with FFmpeg built with libaom-av1, libvpx-vp9 and libopus. CI uses Ubuntu 24.04 with FFmpeg 6.1.1.

Open `public/index.html` directly to browse the static catalog. Search, tag filters, UID copying and the interactive gallery require the Wasm client. Use HTTP to test them.

## Dependency notices

From this directory, after a locked build with the pinned toolchain, run
`cargo run --locked --bin notices -- client` to check [the client list](THIRD_PARTY.md).
The site build adds the browser packages it uses and appends license texts to the same file in `public/`.
Mission links the result. On Windows with the
[development SDK](../README.md#build-from-source) and mod dependencies
installed, use `mod` instead of `client` to check [the GKM file](../THIRD_PARTY.md).
The client check works independently of the SDK.

Append `--write` to regenerate the selected file. Review the diff when
changing dependencies or Rust. The generator checks crates.io archives
against Cargo.lock, includes build dependencies and renders the full
standard library inventory with repeated texts stored once. Check new
embedded attributions and generated JavaScript separately.

## Add a patch

1. Add a file module such as `pub(crate) mod example;` to [patches/mod.rs](../src/patches/mod.rs). Put the implementation and tests under `src/patches/example/` with a `mod.rs`. Wire it into the [shared entry point](../src/lib.rs). All fixes ship in the same GatePatch DLL and GKM. Each catalog UID identifies a module within that release.
2. Add `README.md` beside the module. The folder, Rust identifier and stable UID must match. Use lowercase ASCII letters, digits and underscores. Tags are optional and may also contain hyphens. State compatibility limits in the text. Start with this complete text-only example.

~~~markdown
---
uid: example
title: Example
description: A short description for the catalog and search engines.
tags: [ui]
---

# Example

Describe what players can observe, what changes and how to verify it.

[Installation](../../../README.md#install)
~~~

3. Put finished exports directly under that patch's `media/`. Use simple ASCII filenames with letters, numbers, dots, underscores or hyphens. Use relative paths with exact case, e.g. `media/view.avif`, `../other/README.md#details` or `../../../README.md#compatibility`. The root guide from Install up to Build supplies Installation. [Mission](mission.md) is separate from the search index. For GitHub readers add a standalone link to the public article immediately below the title as in [HDR Support](../src/patches/hdr_support/README.md). The site omits this first self-link.
4. Rebuild and inspect the catalog, article, mobile layout and zoom. Check that the issue is clear and that the source link reaches the patch folder. Removing a patch means deleting its folder and module registration and updating callers and incoming links.

The renderer supports tables, footnotes, alerts, task lists, syntax highlighting, Mermaid fences and KaTeX math. HTML is sanitized. A comparison is a two-column Markdown table with exactly one data row. Each cell must contain only a linked AVIF image with identical image and link paths. Supply meaningful labels and alt text. Other tables remain tables.

~~~markdown
| Original | Corrected |
| --- | --- |
| [![Faded shadows](media/before.avif)](media/before.avif) | [![Dark shadows](media/after.avif)](media/after.avif) |
~~~

## Media limits

Export once before committing. Keep full-resolution originals, quality variants and editing projects outside the repository. Preserve aspect ratio and fit inside 1920 × 1080 or 1080 × 1920 without upscaling. For fine UI details include an overview and matching 1:1 crops. Use identical colour and resizing settings for both sides. Check decoded results at actual size, including shadows and small text.

| Media | Target (warning above) | Maximum |
| --- | --- | --- |
| Still AVIF, sRGB with BT.709 primaries | 500 KiB | 1 MiB |
| AVIF poster | 100 KiB | 200 KiB |
| WebM with VP9 or AV1 and optional Opus | 15 seconds and 3 MiB | 5 MiB |
| Unique files per article | 2 MiB | 8 MiB |

Use optimized static SVG for diagrams and icons with an SVG namespace, presentation attributes and local fragment references only. Omit scripts, embedded bitmaps, stylesheets and external requests. Standalone audio uses Ogg Opus (.opus). Omit incidental sound and game music. Give players controls, an accessible description and a poster for video. Use `preload="none"` or `preload="metadata"`.

~~~html
<video controls preload="none" aria-label="The selected row stays highlighted" poster="media/row.avif" src="media/row.webm"></video>
~~~

Unused exports and hard limit violations stop the build. If a larger file is essential, discuss measurements and alternatives before changing limits. The build reports the entire publication size and enforces a 1 GB ceiling. Monitor [Pages limits](https://docs.github.com/en/pages/getting-started-with-github-pages/github-pages-limits) as the catalog grows.
