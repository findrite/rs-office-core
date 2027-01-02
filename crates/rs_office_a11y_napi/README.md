# rs_office_a11y_napi

Node-API bindings of [`rs_office_a11y`](../rs_office_a11y), the accessibility
engine for DOCX, PPTX and XLSX packages and for live Office and Google editor
snapshots. It is the desktop counterpart of the browser module
[`rs_office_a11y_wasm`](../rs_office_a11y_wasm) and exports the same surface,
with a numeric document handle in place of the `OfficeSession` object.

- Bytes and JSON text in, bytes and JSON text out. The addon takes no file
  path, credential or network address and opens no file or socket. The caller
  reads the document and passes its bytes, and writes the bytes `bytes()`
  returns.
- `checkHost` and every call that takes a handle return a promise and run on
  the libuv pool. Only `engineInfo` and `closeDocument` are synchronous.
- A failure rejects with an `Error` whose message is `CODE: message`, using
  the engine's codes (`LIMIT_EXCEEDED`, `REVISION_STALE`, …). A panic in the
  engine is caught in the worker and rejects with `INTERNAL_ERROR`; the handle
  it happened on is refused from then on.
- At most 16 documents are open at once. Opening a 17th rejects with
  `LIMIT_EXCEEDED`; nothing is evicted. Call `closeDocument` when done.
- Documents are opened under the native limits (`Limits::default()`), which
  `engineInfo()` reports.

The typings are in [`index.d.ts`](index.d.ts), written by hand.

## Build

Needs the Rust toolchain of `rust-version` in `Cargo.toml`. No Node packages
and no `@napi-rs/cli`: the addon is the crate's `cdylib`, renamed.

```sh
cargo build -p rs_office_a11y_napi --release
```

Build with the `release` profile. `release-small` sets `panic = "abort"`,
under which a panic ends the host process instead of rejecting a promise.

Then copy the library to a `.node` file:

| OS      | Built file                                     | Copy to               |
| ------- | ---------------------------------------------- | --------------------- |
| macOS   | `target/release/librs_office_a11y_napi.dylib`  | `rs_office_a11y.node` |
| Linux   | `target/release/librs_office_a11y_napi.so`     | `rs_office_a11y.node` |
| Windows | `target/release/rs_office_a11y_napi.dll`       | `rs_office_a11y.node` |

```sh
cp target/release/librs_office_a11y_napi.dylib rs_office_a11y.node
```

With `--target <triple>` the file is under `target/<triple>/release/`. The
addon is specific to one OS and CPU; build it once per platform the app ships
for. `engineInfo()` reports the commit it was built from
(`RS_OFFICE_SOURCE_COMMIT` overrides the lookup outside a checkout).

## Smoke test

```sh
cargo build -p rs_office_a11y_napi --release
cargo run -p rs_office_a11y_napi --example make_fixture -- target/a11y-napi/fixture.docx
node crates/rs_office_a11y_napi/smoke/smoke.mjs target/a11y-napi/fixture.docx
```

`make_fixture` writes a synthetic DOCX with one paragraph and the same picture
placed twice. The script copies the built library to
`target/a11y-napi/rs_office_a11y.node` (or loads the addon given as a second
argument), then: reads `engineInfo`, opens the document, checks that both
pictures fail `docx.object.alt-text`, sets alternative text on the second
picture only, applies and confirms the change was committed and verified,
takes the bytes, reopens them and checks that the first picture still fails
and the second passes, confirms the diff is one changed part, exercises undo,
redo, relocate, `checkHost`, the rejection codes and the 16-document bound.
It prints one line per check and exits 1 when any fails.

## Loading it in the desktop app

The desktop app (`prep-workspace`) already loads one addon,
`rs_pdf_core_napi.node`. A second one has to follow the same path:

1. **Location.** Stage it per platform beside the existing addon, outside the
   asar: `resources/engine/bin/<platform>/rs_office_a11y.node`, where
   `<platform>` is `macos-arm64`, `macos-x64`, `windows-x64` or `linux-x64`
   (`platformDistFolder()` in `electron/src/engine/config.ts`). Packaged, that
   is `process.resourcesPath/engine/bin/<platform>/`.
2. **Resolver.** Add a resolver next to `resolveNativeAddon()` in
   `electron/src/engine/config.ts`: an environment override for development,
   the per-platform candidate then `engine/bin/`, and `assertEngineIntegrity`
   on the file found. The integrity check reads the engine manifest baked into
   the bundle, so the new file has to be in that manifest or a packaged build
   will refuse to load it.
3. **Loader.** Pass the resolved absolute path to `loadNativeAddon<T>(path)`
   in `electron/src/local-mode/engine-interface/load-addon.ts`. It is a plain
   `require()` of whatever path it is given, so it needs no change; it logs
   path, platform, arch and whether the file exists when loading fails. Type
   the result with `index.d.ts`.
4. **Build and staging.** `scripts/build-napi.js` and
   `scripts/release-desktop.sh` build and copy `rs_pdf_core_napi` only; the
   same steps are needed for this crate from this repository.
5. **Signing and packaging.** The macOS pack hooks
   (`build/hooks/before-pack.js`, `after-pack.js`) and the Windows signing
   lists name `rs_pdf_core_napi.node` explicitly. The new `.node` has to be
   added wherever that one is named, or it ships unsigned and macOS
   notarisation or the Windows verification step fails.
6. **Windows runtime.** The addon links the MSVC runtime dynamically, like
   the existing one, so it needs `VCRUNTIME140.dll` on the machine; the
   import check in `scripts/preflight-win-release.js` should cover it too.

The addon needs no `init` call, no asset directory and no models.
