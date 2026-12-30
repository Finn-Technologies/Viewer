# Viewer review handoff

**UI rejected by Oskar. Redesign pending. This snapshot is for review only.**

The standalone implementation is commit `237e26f6c5fc8e9f9fe4e34945b55207a63661fb` on base `79528e58153509698ecb19a1d02672759e200ad3`. Paths below are relative to this app. Keep the Finn SDK pin and shared FinnOS integration untouched.

## Changes

- `src/app.rs` removes search limits, handles repeated matches and text input, refreshes page geometry after rotation, and routes form, annotation, undo and redo actions. GTK prints selected pages on demand.
- `src/engine.rs` retains the daemon protocol. With no override and no default daemon, `src/local_pdf.rs` uses Rust lopdf and Poppler utilities for unencrypted PDFs. It supports highlights, notes, simple text fields, rotation and up to 32 snapshots. Complex forms, signed files and encryption are outside this fallback’s review scope.
- `src/atomic.rs` stages exports beside the destination, rejects original aliases and symlinks, and renames completed output. `src/image_edit.rs` fixes JPEG copy encoding and tests rotated exports.
- `src/redaction.rs` replaces marked pixels before Cairo writes a flattened PDF. Every page becomes an image. Search, links and editable forms are lost. Ordinary printing and saving are blocked while marks are pending.
- App dependencies and the standalone root Cargo.lock changed. No shared pins changed.

## Evidence from the implementation session

Run commands from the repository root. Synthetic review fixtures and test logs are kept outside Git.

- `cargo build --locked` passed. `cargo test --locked` passed 15 tests with two explicit external tests ignored. The archived source independently passed the same unit suite offline.
- `FINN_TEST_PDF=/absolute/path/Garden.pdf cargo test --locked garden_roundtrip -- --ignored` passed with Poppler. The synthetic fixture has 405 pages, six occurrences of “garden” per page and a Reviewer text field. Launching `target/debug/finn-viewer /absolute/path/Garden.pdf` in GTK under Xvfb reached result 2,430 on page 405. Highlight, form fill, rotation, undo, redo and Save Copy were exercised. PyMuPDF confirmed the saved highlight and field value.
- GTK Print to File produced three pages for `1-2,405`. Independent OCR read 001, 002 and 405 in order. Physical printing remains untested.
- On a two-page synthetic sample, PyMuPDF found no test marker in decoded objects or streams, black pixels across its original bounds, and no text layer, widgets, attachments or annotations. Source hashes stayed unchanged. This limited check cannot establish safety for arbitrary sensitive PDFs.
- The explicit CraftLibs test failed at missing `FINN_DOC_ENGINE`. No trusted compatible executable or verified revision was available. Neither CraftLibs nor Office rendering has passed verification.

## Prioritized TODOs

1. **Redesign before UI approval.** Read the repository MIGRATION.md and [Apple Preview guide](https://support.apple.com/guide/preview/get-started-prvw846b61d3/mac). Center a large readable page in calm FinnUI chrome with Fixel. Use a compact icon toolbar with page and zoom controls, Find and one Markup entry. Make thumbnails or contents optional and resizable. Open markup and inspector controls on demand. Closing them must preserve page, zoom and scroll. Avoid two permanent side panels. Use native blur only where supported and provide an opaque fallback.
2. **Keep menus native.** Follow the global menu direction in `04fc81073b063d5cc420724fa5596ac9a61a65f5`. Check `src/menu_export.rs` and the overflow actions with FINN_GLOBAL_MENU disabled. No permanent File/Edit/View strip. Compare matched native screenshots at identical page, zoom and window size. Capture actual light, dark, compact markup, thumbnails, search, form and print states.
3. **Resolve the engine gate.** Provision a trusted official daemon, record its exact revision and run `FINN_DOC_ENGINE=/absolute/path/finn-doc-engine FINN_TEST_PDF=/absolute/path/Garden.pdf cargo test --locked craftlibs_roundtrip -- --ignored`. Verify render, edits, save and reopen with the real daemon, then test Office samples separately.
4. **Before release**, repeat independent redaction checks on rotated, cropped and image-only synthetic documents, check responsiveness on large exports, test hardware printing and verify native compositor behavior. Obtain explicit UI and integration review.
