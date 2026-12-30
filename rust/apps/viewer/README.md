# Viewer (`finn-viewer`)

Standalone FinnOS glass image viewer built on `finn-ui` (`GlassWindow`, `WindowControlsPill`, `finn_ui::media`, `finn_ui::spring`, live dark/light + accent + reduced-motion updates) and `gtk 0.18`.

## Features

- `900×600` edge-to-edge `GlassWindow` (`r=12`) with floating frosted top bar and floating bottom HUD pill
- Pure-Rust in-process decoding for SVG, SVGZ, PNG, JPEG, WebP, and GIF via `finn_ui::media` (zero `glycin` subprocesses)
- Spring-animated zoom (`Fit`, `100%`, `−`, `+`, mouse wheel), drag-to-pan, 90° rotation left/right, and toggleable Info card
- Automatic directory sibling discovery for Prev/Next image browsing
- PDF search with wraparound, page navigation, copy editing and multi-page GTK printing

## PDF backends and safeguards

Viewer uses the existing document daemon when installed. Set `FINN_DOC_ENGINE` to the absolute path of a trusted compatible executable, or install it at `/usr/local/bin/finn-doc-engine`. Explicit engine failures are reported. Office and advanced document tools require the daemon.

When the default daemon is absent and no override is set, Viewer can open unencrypted PDFs with Rust (`lopdf`) and the system Poppler utilities `pdftocairo` and `pdftotext`. This mode supports rotation, highlights, notes and simple editable text fields. Complex, signed, encrypted and dynamic forms are outside its scope. Saving a modified PDF can invalidate signatures. The local history keeps up to 32 private snapshots. Normal edits leave the opened file untouched.

Choose **PDF tools → Redact mark**, drag over the content and export the redacted copy. The flattened copy contains page images only. It loses searchable text, links, forms, annotations as editable objects and source metadata. Review every page for visible information outside the marked rectangles. Pending marks block printing and normal PDF copy export. Use **Clear marks** to cancel. Rendering and export can take time on large documents.

Use **Ctrl+F**, enter a query and press Return. Return advances through results. GTK’s print dialog supports current page and page ranges. Print to File is managed by GTK. Choose a fresh filename.

## Build & Test

```sh
cargo test --manifest-path Cargo.toml
cargo build --release
```


The two external tests require explicit selection. Use only the supplied synthetic review file for the fallback test. The second command requires a verified daemon and fails when its inputs are missing. Run from the Viewer repository root.

```sh
FINN_TEST_PDF=/absolute/path/Garden.pdf cargo test --locked garden_roundtrip -- --ignored
FINN_DOC_ENGINE=/absolute/path/finn-doc-engine FINN_TEST_PDF=/absolute/path/Garden.pdf cargo test --locked craftlibs_roundtrip -- --ignored
```
