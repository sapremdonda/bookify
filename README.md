# Bookify

Bookify is a local-first desktop reader for Windows that opens PDFs, EPUB e-books and CBZ comics as a 3D book on a desk. The book starts shut; lift the cover and the pages bend and turn as you drag them, click them, scroll or press the arrow keys. Read in a study bedroom, a library, a café, a log cabin or a train carriage. Lean back to look around, watch the seasons and weather through the window (the real weather of your town, if you like), switch the lamps, stroke the cat and put the radio on. Search, highlight, take notes, review flashcards, time focus sessions and have pages read aloud.

It is written in Rust (wgpu, winit, egui, PDFium and SQLite). Everything stays on your machine in a SQLite file: progress, bookmarks, notes, highlights, reading statistics and settings. The only network use is the auto-updater and, if you turn it on, live weather.

![Reading view with the contents sidebar](docs/img/reader.jpg)

| The study | Looking up from the book on a rainy afternoon |
|---|---|
| ![room](docs/img/room.jpg) | ![look around](docs/img/look-around-rain.jpg) |

| Dragging a page corner | Sunset, snowy night, ceiling light on, morning |
|---|---|
| ![page turn](docs/img/page-turn.jpg) | ![room moods](docs/img/room-moods.jpg) |

Curl stages from the offscreen renderer (`cargo run -p render_3d --example snapshot`): corner lift, mid-drag, upright, landing.

![curl stages](docs/img/curl-stages.jpg)

> These screenshots come from real runs: PDFium rendering a generated 40-page PDF, drawn by wgpu on a software Vulkan driver.

---

## Quick start (Windows 10/11, x64)

```powershell
# 1. Rust toolchain (MSVC). Also install "Visual Studio 2022 Build Tools" with the
#    "Desktop development with C++" workload (MSVC linker + Windows SDK + C compiler,
#    which is needed to compile the bundled SQLite).
winget install Rustlang.Rustup
rustup default stable-x86_64-pc-windows-msvc

# 2. PDFium runtime (pdfium.dll → vendor\pdfium\bin)
powershell -ExecutionPolicy Bypass -File scripts\fetch-pdfium.ps1

# 3. Run
cargo run --release -- "C:\path\to\book.pdf"
cargo run --release -- --demo          # procedural book, no PDFium needed
```

`cargo run` finds `vendor\pdfium\bin\pdfium.dll` because `.cargo/config.toml` sets `BOOKIFY_PDFIUM_DIR`. To make a portable folder (`dist\Bookify\bookify.exe` + `pdfium.dll`), run:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\package-windows.ps1
```

### Downloads

Every push to `main` triggers `.github/workflows/release.yml`. It runs the tests and clippy on a Windows runner, builds the release, and publishes a GitHub release named `v<version>-build.<N>` with two downloads (Windows x64 only):

* **Bookify-Setup-x64.exe**: an installer wizard (Welcome, License, install location, Start-menu folder, options for a desktop shortcut and a PDF "Open with" entry, Finish with "Launch Bookify"). It installs per user into `%LOCALAPPDATA%\Programs\Bookify` without an admin prompt, so auto-updates can replace files. It shows up in *Settings → Apps* with an uninstaller. Uninstalling asks before deleting your library.
* **Bookify-windows-x64.zip**: the portable version (`bookify.exe` + `pdfium.dll`).

To build the installer locally, install [Inno Setup 6](https://jrsoftware.org/isdl.php) (`winget install JRSoftware.InnoSetup`) and run `scripts\package-windows.ps1`. The installer script is `installer/bookify.iss`. The icon and wizard images come from `assets/make_art.py`.

### If Windows warns about Bookify

Bookify isn't code-signed, so Windows has no publisher or download history to go on, and a new build can trip SmartScreen ("Windows protected your PC") or a machine-learning Defender detection (names ending in `!ml`, such as `Wacatac`). Every release is built from this repository's source by the GitHub Actions workflow, and its SHA-256 is checked by the updater.

* **SmartScreen:** click *More info* → *Run anyway*.
* **Defender quarantine:** in *Windows Security → Protection history*, choose the item and *Restore*. Then report it as a false positive at <https://www.microsoft.com/en-us/wdsi/filesubmission> (*Home customer*, *Incorrectly detected as malware*). Microsoft usually clears it within a day or two.

To help avoid false alarms, the app never starts helper processes: read-aloud talks to the Windows speech engine directly.

### Automatic updates

While Bookify is open it checks for a new release every 5 seconds. Each check is a single lightweight request to `github.com/<repo>/releases/latest`, which redirects to the newest tag; it does not use GitHub's REST API, so it doesn't run into the 60-requests-per-hour anonymous API limit. The API is called once per new release, to get the download details. If GitHub or the network has trouble, checks back off to at most every 5 minutes and recover automatically.

When a check finds a release newer than the running build, the update downloads in the background and is checked against GitHub's SHA-256 digest. The top bar then shows **⬆ Restart to update**. If you don't restart, the update installs on the next launch, before PDFium is loaded: `bookify.exe` and `pdfium.dll` are replaced next to the running exe and the app restarts itself.

No setup is needed while the repository is public: release checks and downloads are anonymous. If it is ever made private again, give each PC a fine-grained token limited to this repository with **Contents: Read-only**, entered under **❓ → Updates → GitHub token** (stored in Windows Credential Manager).

Details:

* Versions are the release tags `v<version>-build.<N>`. CI bakes `BOOKIFY_BUILD=<N>` into the exe.
* Local `cargo build`s have no build number and never update themselves.
* `--no-update` or `BOOKIFY_NO_UPDATE=1` turns updates off. `BOOKIFY_GITHUB_TOKEN` supplies a token without storing it.
* Updates are staged in `%APPDATA%\bookify\Bookify\data\updates`.
* The install folder must be writable, so use the portable zip somewhere like `%LOCALAPPDATA%\Programs\Bookify` rather than `Program Files`.

Release builds use the Windows GUI subsystem, so no console window opens. Debug builds keep the console, which shows log output (set `RUST_LOG=debug` for more).

### Windows build and dependency notes

| Item | Details |
|---|---|
| Toolchain | `stable-x86_64-pc-windows-msvc`. Tested with rustc 1.97; the workspace declares an MSRV of 1.85 (edition 2021) but has not been built with that version. `rust-toolchain.toml` pins `stable` and adds clippy and rustfmt. |
| C/C++ build tools | VS 2022 Build Tools, "Desktop development with C++" workload. `rusqlite` with the `bundled` feature compiles SQLite from C source through the `cc` crate, so no system SQLite is needed. |
| PDFium | Loaded dynamically at runtime through `pdfium-render`, so the build does not need the DLL. Get `pdfium-win-x64.tgz` from [bblanchon/pdfium-binaries](https://github.com/bblanchon/pdfium-binaries/releases); the fetch script does this. Tested against Chromium build **8206** (`pdfium_latest` in pdfium-render 0.9.7 targets the 8179 API, and newer DLLs stay ABI compatible). |
| Where `pdfium.dll` is found | In this order: `--pdfium-dir DIR`, then `%BOOKIFY_PDFIUM_DIR%`, then the folder containing `bookify.exe`, then the current directory, then `PATH`. Each directory is also searched in its `bin\` and `lib\` sub-folders. |
| Static linking (optional) | This is a TODO in `pdfium_backend.rs`. It means enabling pdfium-render's `static` feature and linking a PDFium you build yourself (pdfium-binaries ships only DLLs for Windows). |
| MuPDF instead of PDFium | Implement the `pdf_loader::Rasterizer` trait over the `mupdf` crate. That crate needs LLVM/clang for bindgen and is **AGPL**, which affects how you can distribute the app. PDFium is BSD/Apache. |
| GPU | wgpu chooses DX12 first, then Vulkan, then GL. It prefers the integrated GPU to save power; set `WGPU_POWER_PREF=high` to use the discrete one. If the window is blank, try `WGPU_BACKEND=vulkan` or `WGPU_BACKEND=dx12`. |
| Data location | `%APPDATA%\bookify\Bookify\data\library.sqlite3`. Set `BOOKIFY_DATA_DIR` to change it. |
| Drag and drop | Drop a `.pdf` onto the window to open it. |
| Logs and crash reports | `%APPDATA%\bookify\Bookify\data\bookify.log` (the previous run is kept as `bookify.old.log`). If Bookify misbehaves, send this file. |
| Safe mode | `bookify.exe --no-sound` (or `BOOKIFY_NO_SOUND=1`) never opens the audio device. |

---

## Cargo workspace

```
bookify/
├── Cargo.toml              workspace + pinned [workspace.dependencies]
├── .cargo/config.toml      BOOKIFY_PDFIUM_DIR=vendor/pdfium for cargo run/test
├── assets/                 sounds/ (CC0 recordings), fonts/ (Literata, OFL)
├── installer/              Inno Setup script for Bookify-Setup-x64.exe
├── scripts/                fetch-pdfium.ps1 / .sh, package-windows.ps1
└── crates/
    ├── pdf_loader/   books → RGBA bitmaps and page text
    │     formats.rs         picks the reader by file type (PDF, EPUB, CBZ)
    │     pdfium_backend.rs  PDFium via pdfium-render (dynamic DLL, outline/TOC, text)
    │     epub.rs, html.rs   EPUB package, chapters and table of contents
    │     typeset.rs         lays EPUB text and pictures out as pages, draws them
    │     cbz.rs             comic archives (pictures in natural order)
    │     text.rs            page text with character boxes: search, selection
    │     demo_backend.rs    procedural pages (--demo, tests)
    │     engine.rs          raster thread, priority queue that drops stale requests, events
    │     mips.rs            rayon-parallel, linear-light mip chain
    │     cache.rs           byte-budget LRU of rendered pages (RAM)
    ├── render_3d/    wgpu renderer
    │     geometry.rs        page stacks + gutter dip, desk, page-curl deformation
    │     props.rs           hinged front cover and cover art, ribbons, shelf spines
    │     life.rs            the cat, steam from the mug
    │     page_turn.rs       drag / flick / click / key turn state machine (+ flip queue)
    │     camera.rs          reading orbit (pan, cursor-anchored zoom) + seated look-around
    │     environment.rs     time of day, seasons, weather, lamp & ceiling light
    │     room.rs            the rooms (bedroom, library, café, cabin, train) and props
    │     quality.rs         Low/Medium/High quality and the Auto governor
    │     post.rs            off-screen scene, blur pyramid, liquid-glass panels
    │     texture_cache.rs   GPU page textures (with mipmaps), VRAM-budget LRU
    │     renderer.rs        pipelines, MSAA, per-frame buffers & draws
    │     shaders/           book.wgsl (materials, sky, window views), post, glass
    ├── book_state/   reading state
    │     spread.rs          page ↔ spread mapping (page 0 on the right, covers)
    │     library.rs         SQLite: books/shelf, progress, bookmarks, notes, highlights
    │     study.rs           reading time per day, spaced-repetition flashcards
    ├── ui_hud/       egui overlay (no app deps): bars, panels, layout, study and reading tools
    ├── audio/        sound on its own thread: recordings + synthesised weather, rooms, radio
    ├── updater/      self-update from GitHub releases: check, download, verify, stage, apply
    └── app/          binary `bookify`: winit loop, wgpu surface, egui glue, input, wiring
                      (reader, annotations/export, study, speech, live weather, book object)
```

### Data flow

```
 winit input ──▶ app ──▶ PageTurner / Camera ──▶ BookScene ──▶ BookRenderer (wgpu) ──▶ swap-chain
                  │                                                   ▲
                  │ request(page, tier, priority)                     │ upload (all mips)
                  ▼                                                   │
            PdfEngine ── raster thread (PDFium) ──▶ rayon: mips ──▶ PageCache (RAM LRU) ──▶ PdfEvent::PageReady
                  │
 HUD actions ──▶ app ──▶ book_state::Library (SQLite) ◀── progress on every settled turn / exit
```

* **Rendering pages in the background.** PDFium serialises every call behind a global lock, so a pool of PDFium threads would only wait on each other. Instead, one raster thread renders pages back to back and hands the expensive post-processing (building the mip chain) to rayon. `PdfEngine::request` replaces the whole queue each time it is called, so prefetch work for spreads you have already flipped past is dropped. Requests that are already in the RAM cache are answered immediately.
* **Resolution tiers.** Pages are rendered at fixed heights of 768, 1280, 1792, 2560, 3584 and 4608 px. The app picks the tier from how many pixels tall a page currently appears on screen (`Camera::page_height_px`), so zooming in triggers a sharper re-render. If a page has no texture yet, a 768 px version is requested first and the sharp one right after it.
* **Prefetch priorities.** Visible pages come first, then both faces of the sheet being turned, then the spread queued flips will land on. After that it reads ahead three spreads forward and one back at a lower resolution.

### How the page curl works (`render_3d/src/geometry.rs`)

Each row of the turning sheet is bent by integrating a tangent-angle field along its arc length:

```
φ(s, v) = clamp(θ + dir · κ(v) · (s/W)^1.7, 0, π)       P(s) = ∫ (cos φ, sin φ) ds
```

* `θ` rotates the sheet about the spine. `κ(v)` is the curl, and it is stronger on the row you grabbed, so a corner drag leads with that corner. `dir` makes the free edge lead in the direction of the turn.
* Integrating angles, instead of moving vertices directly, keeps the paper from ever stretching: every row stays exactly one page wide (a unit test checks this). The clamp to π makes the leading edge land flat first.
* While you drag, the sheet follows the mouse exactly: bisection finds the θ that puts the grabbed edge under the cursor (`solve_theta_for_edge`). When you let go, a quick flick or carrying the edge past the spine completes the turn; otherwise the page falls back.
* Normals are computed from the deformed grid, so the curl is lit correctly. Both faces use one mesh, and the shader picks the front or back texture with `@builtin(front_facing)`.
* The shadow on the pages underneath is analytic. The CPU computes the sheet's X footprint and height, and the shader turns that into an umbra/penumbra with a light-direction offset.

---

## Exact crate versions

These are pinned in the root `Cargo.toml` under `[workspace.dependencies]`. `wgpu` and `winit` are deliberately held at the versions egui 0.38 is built against. egui-wgpu 0.38 requires `wgpu ^30` and `winit ^0.30.13`, even though wgpu 31 and winit 0.31 betas exist.

```toml
[workspace.dependencies]
wgpu              = "30.0.2"
winit             = "0.30.13"
egui              = { version = "0.38.1", features = ["default_fonts", "monochrome_emoji_fonts"] }
egui-wgpu         = { version = "0.38.1", features = ["winit"] }
egui-winit        = "0.38.1"
pollster          = "1.0.3"
pdfium-render     = { version = "0.9.7", default-features = false, features = ["pdfium_latest", "thread_safe"] }
rusqlite          = { version = "0.44.0", features = ["bundled"] }   # pulls libsqlite3-sys 0.41.0
rayon             = "1.12.0"
crossbeam-channel = "0.5.17"
lru               = "0.19.2"
parking_lot       = "0.12.5"
glam              = { version = "0.34.3", features = ["bytemuck"] }
bytemuck          = { version = "1.25.2", features = ["derive"] }
rfd               = "0.18.0"
docx-rs           = "0.4.22"                # Word export
image             = { version = "0.25.10", default-features = false, features = ["jpeg", "png", "gif", "webp", "bmp"] }
ab_glyph          = "0.2.33"                # EPUB typesetting
roxmltree         = "0.21.3"                # EPUB package files
cpal              = "0.18.2"                # sound output
symphonia         = { version = "0.5.5", default-features = false, features = ["ogg", "vorbis", "wav", "pcm", "flac", "mp3"] }
chrono            = { version = "0.4.46", default-features = false, features = ["clock"] }
ureq              = { version = "3.6.0", default-features = false, features = ["rustls-no-provider", "platform-verifier", "gzip"] }
rustls            = { version = "0.23.48", default-features = false, features = ["ring", "std", "tls12", "logging"] }
zip               = { version = "9.10.0", default-features = false, features = ["deflate"] }
sha2              = "0.11.3"
self-replace      = "1.5.1"
serde             = { version = "1.0.230", features = ["derive"] }
serde_json        = "1.0.157"
keyring-core      = "1.1.0"                 # Windows only, with:
windows-native-keyring-store = "1.1.0"
directories       = "6.0.0"
anyhow            = "1.0.105"
thiserror         = "2.0.21"
log               = "0.4.35"
env_logger        = "0.11.13"
```

`Cargo.lock` is committed, so builds are reproducible.

---

## Controls

| Input | Action |
|---|---|
| Drag a page (anywhere, corners curl most) | Turn it by hand. Flick to throw it. |
| Click a page, or mouse wheel | Flip forward or back |
| `→` `PgDn` `Space` / `←` `PgUp` `Backspace` | Flip. Repeated presses queue up and speed the animation. |
| `Home` / `End` | First / last page |
| `Ctrl` + wheel, `+` / `-` | Zoom at the cursor (re-renders the PDF at a higher resolution); in look-around mode, narrows or widens your view |
| Right drag | Orbit around the desk, or turn your head in look-around mode |
| Middle drag | Pan |
| `V` | Look around the room (sit back in the chair) / back to the book |
| `0` | Back to the book, default view |
| `B` | Bookmark the current spread |
| `L` / `C` | Desk lamp / ceiling light on or off |
| `W` | Next weather (clear, cloudy, rain, storm, snow, fog) |
| `M` | Mute or unmute sound |
| `Ctrl` + `,` | Settings (graphics quality, liquid glass, accessibility) |
| `H` | Hide or show the HUD |
| `Ctrl+O` | Open a book (PDF, EPUB or CBZ) |
| `Ctrl+F` | Search the book (`Enter` / `Shift+Enter`: next / previous match) |
| `Ctrl+H`, or hold `Shift` and drag | Highlighter: drag over text to highlight it |
| `T` | Focus timer |
| `R` | Read aloud (turns the pages as it goes) |
| `D` | Dark-ink pages (light text on dark paper) |
| `F11`, `Esc` | Fullscreen; close every open panel |

The HUD has a **top bar** and, with a book open, a **bottom navigator** (first/previous/next/last, page slider, *go to page* box). The top bar wraps onto a second row in narrow windows or at large UI sizes. It holds:

* **Books:** Open, Shelf, the book's title and ☰ Contents & notes.
* **Reading tools:** 🔍 Search, 🖊 Highlight (with the pen colours and the Eraser when it's on) and Bookmark.
* **Room and view:** 🏠 Room, the lamp, Look around and zoom.
* **Study:** ⏱ focus timer, 📊 statistics, 🃏 flashcards and 🎧 read aloud.
* **Settings and help:** ⚙ Settings and ❓ help with controls and updates.

Panels:

* **Reading tools** has four tabs: the table of contents, your bookmarks, your highlights, and a note editor for each visible page plus a list of all notes.
* **Shelf** lists recently opened books with their progress.
* **🏠 Room** chooses where you read, the time of day, the weather (or live weather), the season, the lights, paper modes, the cat, sound and the radio.

**How panels are laid out.** Panels open in the space between the top bar and the bottom navigator, in three places:

* **Left:** Room and Search.
* **Centre:** Shelf, Controls, Focus timer, Statistics and Flashcards.
* **Right:** Reading tools and Settings.

Opening a panel closes any other in the same place, so panels never stack on top of each other. In windows narrower than about 1200 points (for example 1366×768 at 150 % scaling), the centre and the sides take turns too. Tall panels scroll instead of running off screen. Status messages appear just above the bottom navigator.

### The book on the desk

* A book opens **shut** on the desk, its cover printed with the first page and bound in cloth coloured to match it (or a classic bookcloth colour for plain title pages). **Click the cover, drag it open by hand, or press →** to lift it. The pages then riffle back to where you left off. Going back past the first page shuts the book again.
* **Ribbon bookmarks:** up to three satin ribbons for the bookmarks nearest your page. A ribbon lies across the page when its bookmark is open, or hangs out from between the pages at the right depth, trailing onto the desk.
* **Wear:** the more hours you spend in a book, the more its cover corners and edges rub pale and its page edges yellow.
* **The shelf:** your recent books stand on the bookshelf behind you, spines in their cover colours and as thick as the books. In look-around mode (`V`), point at one to see its title and click it to take it down and open it.

### Book formats

* **PDF** pages are drawn by PDFium.
* **EPUB** (2 and 3) books are typeset by Bookify itself as paperback-style pages: justified text in the Literata typeface, chapter headings, italics and bold, quotes, lists, verse line breaks, pictures, a page number on every page and the book's own table of contents. Search, highlights, flashcards and read-aloud work as they do for PDFs. Publisher styling (CSS) isn't applied, and DRM-protected books can't be opened.
* **CBZ** comics: each picture in the archive is a page, in natural name order (`2.jpg` before `10.jpg`). JPEG, PNG, GIF, WebP and BMP are supported. Comics have no text to search.

The installer can add Bookify to the "Open with" menu for each type without taking over your default apps. You can also drop a file on the window.

### Search, highlights and notes

* **🔍 Search** (`Ctrl+F`) looks through the whole book as you type. Every match glows orange on the page, and the list shows each match with its page and some text around it. Click a match to go there. Bookify reads a book's text in the background when you open it, starting at your page, so a big book is searchable within seconds. Scanned PDFs (pictures of pages with no text layer) can't be searched or highlighted.
* **🖊 Highlight** (`Ctrl+H`, or hold `Shift` at any time) turns a drag on the page into a text selection. Releasing the mouse saves the highlight in the chosen pen colour: yellow, green, blue or pink. Highlighting over a highlight of the same colour joins them into one (colours never stack up darker), and a different colour replaces the part it covers. The **Eraser** pen removes highlighting: drag over part of a highlight to erase just that part, or click a highlight to remove it. In the **Highlights** tab you can recolour a highlight, add a note to it, jump to its page or remove it.
* **Page notes** show up as a sticky note in the page's top-right corner. Click it to open the note.
* **Export** (Highlights or Notes tab) saves every highlight, highlight note and page note, grouped by page, as **Markdown** (`.md`) or a **Word document** (`.docx`).

### Study tools

* **⏱ Focus timer** (`T`): Pomodoro-style focus and break sessions (25 and 5 minutes by default, adjustable), with every fourth break three times as long. A soft bell marks each change. On a break the lamp and ceiling light dim and the birds outside (crickets at night) get louder. When focus starts again, the room brightens.
* **📊 Reading statistics**: time read today, your daily streak, the last seven days as a chart, time and pages for this book and for all books, and your reading pace. Time only counts while a book is open, the window is active and you've done something in the last two minutes.
* **🃏 Flashcards**: every highlight becomes a card. A review shows the passage with its key words blanked out. Reveal it (`Space`), then grade yourself: `1` Again, `2` Hard, `3` Good, `4` Easy. Cards come back after a day, then six days, then at longer and longer gaps (spaced repetition, SM-2 style). The button shows how many cards are due.
* **🎧 Read aloud** (`R`) reads the open pages with your computer's built-in voices (Windows' own speech synthesiser, no download needed), then turns the page and carries on. Change the speed in ⚙ Settings. Turning pages yourself makes it continue from the new spread.
* **Dark ink** (`D`, or 🏠 Room): flips the pages to light text on dark paper for reading at night. Pictures keep their colours.

### The room

The book sits on a desk in front of a window. Behind you are a bed, a bookshelf and the door. Everything is procedural: no textures or model files ship with the app.

* **Sky:** a gradient, the sun or moon on a daily arc, stars, drifting clouds, distant hills with a few lit windows at night, and rain streaks, snowflakes, fog and lightning. Raindrops also run down the glass.
* **Sunlight** only enters where the window opening allows. The frame and its bars cast a moving patch of light across the desk, floor and walls through the day.
* **Lighting:** the desk lamp is a spotlight aimed at the book; the ceiling light lights the whole room.
* **Exposure** adapts to the light on the page, so it stays readable in bright sun and by lamplight at night.

### Where you read

🏠 Room → *Where you read* moves the desk to another room. Each has its own furniture, view and sounds:

* **Bedroom:** the original study bedroom, with the bookshelf of recent books.
* **Library:** oak panelling and green walls, floor-to-ceiling shelves, a leather armchair and a globe. Your recent books are on the shelf here too.
* **Café:** terracotta walls and a tiled counter with an espresso machine, little round tables under pendant lights, a street of shops and flats outside, and the murmur of other customers with the odd clink of a cup.
* **Cabin:** log walls, a crackling fire in a stone fireplace, a sheepskin rug, pine forest and snow-capped mountains outside.
* **Train:** a carriage with a bench seat opposite, luggage racks and wall lamps; fields, hills and telegraph poles rush past the window to the rumble and clack of the rails.

Everything is still generated in code (no model files), and all the sounds are synthesised.

### Room life

* **Seasons** follow the calendar (or pick one in 🏠 Room): long, high summer days and short, low winter ones; green hills in spring and summer, russet in autumn, snow lying in winter; autumn leaves and spring blossom drift past on dry days.
* **Live weather** (opt-in, 🏠 Room → *Live weather from my town*): type your town and the window shows the real weather there, refreshed every 15 minutes. Only the town name, and then its coordinates, are sent, to the free [Open-Meteo](https://open-meteo.com) service. Southern-hemisphere towns flip the seasons.
* **The cat** sleeps on the windowsill, breathing slowly, with the odd ear twitch and tail flick. Click it to stroke it and it purrs. It can be sent away in 🏠 Room.
* **Tea:** the mug steams for about 40 minutes. Click it for a fresh cup.
* **Rain on the glass** catches little points of lamplight at night.
* **📻 Radio** (🏠 Room → Sound): *Lofi beats* or *Ambient*. The music is generated as it plays (electric-piano jazz chords, swung drums and vinyl crackle, or slow pads), so it is never the same twice and there is nothing to license. It has its own volume under the main one.

At *Low* graphics quality the cat and steam stand still and no extra frames are drawn for them, to save power.

### Settings, liquid glass and accessibility

**⚙ Settings** (or `Ctrl+,`) has three sections:

* **Graphics quality:** *Auto* (the default), *Low*, *Medium* or *High*. Auto starts from your graphics card's type (dedicated → High, built-in → Medium, software rendering → Low) and steps down by itself if frames stay slow.
  * *Low* turns off anti-aliasing, renders at 75 % resolution, caps the frame rate at 30 fps and uses simpler effects, for older or weak PCs.
* **Liquid glass:** translucent glass panels over the 3D scene.
  * *Auto* adapts to the quality level: a light tint at Low (no blur, nearly free), frosted at Medium (blur computed at ¼ resolution), and frosted with liquid refraction at the rim at High.
  * *Always full* forces the High look at every quality level. *Off* gives plain solid panels.
* **Accessibility:** UI size from 80 % to 200 %, and a high-contrast mode (solid panels, stronger text and outlines). Keyboard navigation uses Tab / Shift+Tab, Space or Enter and Esc.

Bookify also remembers its window size and position, as long as the window still fits on a connected screen.

### Sound

Bookify ships **real CC0 recordings** for every sound: rain, wind, five thunder strikes, a night cricket chorus, morning birdsong, three book page turns, and light-switch clicks. The sources are credited in [`assets/sounds/CREDITS.md`](assets/sounds/CREDITS.md). Each sound plays a **recording** if one is in `assets/sounds/` (built into the exe) or in your `%APPDATA%\bookify\Bookify\data\sounds\` folder (loaded at launch, for trying sounds without rebuilding). Otherwise a **synthesised** fallback plays. File names, formats and licensing rules are in [`assets/sounds/README.md`](assets/sounds/README.md). **❓ → Controls** shows which sounds are recorded.

* **Weather:** rain hiss and droplets, wind that gusts harder in storms and snow, and thunder that rolls in after each lightning flash. Closer strikes are louder and arrive sooner.
* **Time of day:** birds sing in daylight, most around dawn; crickets chirp at night. Both go quiet in bad weather.
* **Book and room:** paper sounds when you pick up and turn a page, and a click from the lamp and ceiling-light switches.
* Outdoor sounds are muffled as if heard through the window glass.
* **🔊 / M** mutes. The volume slider is in the **🏠 Room** panel, and both are remembered between launches.
* With no audio device, the app simply runs silently.

To hear the synthesised fallbacks without the app: `cargo run -p audio --example render_wav -- out_dir` writes WAV files.

---

## Persistence (SQLite)

| Table | Columns |
|---|---|
| `books` | `path` (unique, canonical), `title`, `page_count`, `file_size`, `current_page`, `last_opened`, `cover_rgb` (cover colour from the first page) |
| `bookmarks` | `book_id → books`, `page`, `label` (nearest TOC heading), unique per page |
| `notes` | `book_id → books`, `page`, `body`, `created_at`, `updated_at`, unique per page |
| `reading_log` | `book_id → books`, `day` (local day number), `seconds`, `pages` |
| `cards` | `highlight_id → highlights`, `due` (day), `interval`, `ease`, `reps`, `lapses` |
| `highlights` | `book_id → books`, `page`, `start`/`end` (character range on the page), `text`, `color`, `note`, `created_at` |
| `settings` | `key`, `value`: room settings (`room.theme`, `room.weather`, `room.season`, `room.lamp_on`, `room.cat`, …), live weather (`weather.live`, `weather.city`), radio, focus timer, read-aloud speed, graphics and UI preferences, window placement, highlighter pen |

The schema is versioned with `PRAGMA user_version` (append to `MIGRATIONS` in `library.rs`). WAL mode is on, and foreign keys cascade when a book is removed from the shelf.

---

## Development

```bash
cargo test --workspace                 # 113 unit tests: spreads, SQLite, study, cache, mips, engine, EPUB/CBZ, typesetter, text, curl, turn FSM, camera, room, environment, sound, HUD, updater
cargo clippy --workspace --all-targets

# PDF pipeline without a GPU: prints metadata + outline, writes page.ppm
cargo run -p pdf_loader --example rasterize -- book.pdf 10 page.ppm
# EPUB / CBZ without the app: prints the contents, writes pages as PNG
cargo run -p pdf_loader --example render_book -- book.epub out_dir 0 1 2

# Renderer without a window: renders 10 views of the room and book (times, weather, lights) to PPM
cargo run -p render_3d --example snapshot -- out_dir
```

These examples also work on machines without a GPU. On Linux, install a software Vulkan driver (`mesa-vulkan-drivers`) and set `WGPU_BACKEND=vulkan`.

### TODO markers (tuning and polish)

* `render_3d/src/geometry.rs`: rows bend independently, so very diagonal corner drags shear the sheet slightly. Possible fixes are a cone or cylinder deformation, or moving the curl into a vertex shader.
* `render_3d/src/shaders/book.wgsl`: replace the analytic turn shadow with a shadow map.
* `render_3d/src/texture_cache.rs`: size the VRAM budget from the adapter; pin on-screen pages.
* `pdf_loader/src/pdfium_backend.rs`: password prompt for encrypted PDFs; static PDFium linking.
* `pdf_loader/src/engine.rs`: render tiles instead of whole pages beyond the top resolution tier.
* `book_state/src/library.rs`: identify books by a content hash so moved or renamed files keep their notes.
* `app/src/reader.rs`: per-page aspect ratio for PDFs with mixed page sizes.
* `app/src/gpu.rs`: recover from device loss (driver reset, TDR).
* `app/src/app.rs`: use an async file dialog.

## License

Bookify is licensed under either of

* Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
* MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in this project by you, as defined in the Apache-2.0 license, shall be dual-licensed as above, without any additional terms or conditions.

### Third-party components

* **PDFium** (shipped as `pdfium.dll` in the release zip) is licensed under BSD-3-Clause / Apache-2.0. Its license text is included in the zip as `PDFIUM-LICENSE.txt`.
* **Literata** (the EPUB typeface, `assets/fonts/Literata.ttf`, built into the exe) is © The Literata Project Authors, licensed under the SIL Open Font License 1.1: [`assets/fonts/OFL-Literata.txt`](assets/fonts/OFL-Literata.txt).
* Rust crate dependencies keep their own licenses (mostly MIT and/or Apache-2.0); see `Cargo.lock` for the full list.
