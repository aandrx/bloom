# GPUI legal/licensing review packet (step 3)

Status: review-ready inventory for qualified review. Frozen against branch
`client-core-step-1` at commit `1fa3013`. This document is not legal advice and
does not claim clearance, compatibility, or distribution approval. It records
mechanical facts from the committed bundle; only synthetic evidence was
reviewed and no live daemon, engine, account, registration, or credentials were
used.

## 1. Scope and boundary

- **Dependency freeze:** the generated bundle at `1fa3013` records 712 GPUI
  external packages, 485 root Rust external packages, and 52 resolved Dart
  packages. The GPUI manifest is separate from the root Rust manifest.
- **Distribution distinction:** source-only publication ships Bloom source,
  generated bindings, tests, and the generated notice bundle. It does not ship
  dependency object code, a binary package, or the external engine. A staged
  binary prefix (optional `scripts/stage-prefix --with-gui --with-sidecar`)
  adds compiled `bloom`, `bloom-tui`, `bloomd`, optional `bloom-gpui`, the whole
  notice bundle, and sidecar sources. Binary and source obligations differ;
  neither is cleared by this packet.
- **External engine boundary:** the user-supplied OpenBubbles engine may contain
  SSPL and closed-source components. It is never included, copied, downloaded,
  or bundled; the Dart child loads it at runtime through FFI, and the Rust
  daemon has no link dependency. A fresh default `cargo tree` contains no
  `rustpush`. Process separation is an engineering control, not a legal opinion.
- **Engine range:** supported range is exactly the pinned binding tag
  `v1.15.0+205`, commit `852c9910f456492f7f840ac4ff2a8bad7a1ee8c8`. The sidecar
  fails closed on a Flutter Rust Bridge content-hash mismatch; the doctor is
  path-only and no compatibility matrix exists. Other tags are unverified.
- **Evidence boundary:** counts, expressions, and files below were checked
  mechanically on `1fa3013`; no live-account, engine-start, or distribution
  evidence is claimed.

## 2. Mechanical inventory: GPUI bundle

Derived from the committed manifests and fallback records (not stale prose).
`apps/bloom-gpui/Cargo.lock` has 716 packages: 712 registry packages matching
`gpui-manifest.md` by name/version and 4 path workspace packages (`bloom-gpui`,
`bloom-client`, `bloom-domain`, `bloom-ipc`). `cargo metadata --manifest-path
apps/bloom-gpui/Cargo.toml --locked --offline` reported the same 712 external
packages and license expressions.

| Item | Verified count | Source |
| --- | --- | --- |
| GPUI external packages | 712 | `gpui-manifest.md`, lockfile, locked metadata |
| GPUI unique notice files copied | 390 | `licenses/gpui-*` files and manifest refs |
| GPUI packages using fallbacks | 56 | manifest refs and `fallbacks/README.md` (`gpui` rows) |
| GPUI distinct license expressions | 35 | manifest column `License` |
| Baseline MIT/Apache-only rows | 612 | `MIT`, `Apache-2.0`, and MIT/Apache alternative forms |
| Non-baseline/compound/alternative rows | 100 | 27 expression groups below |

### 2.1 GPUI packages with non-baseline/compound/alternative terms

These 100 rows require qualified review, not an automated compatibility
decision. Versions and notice refs are in `gpui-manifest.md`.

| Count | License expression | Packages |
| --- | --- | --- |
| 18 | `Unicode-3.0` | icu_collections, icu_locale_core, icu_normalizer, icu_normalizer_data, icu_properties, icu_properties_data, icu_provider, litemap, potential_utf, tinystr, writeable, yoke, yoke-derive, zerofrom, zerofrom-derive, zerotrie, zerovec, zerovec-derive |
| 10 | `BSD-3-Clause` | avif-serialize, bindgen, exr, instant, lebe, ravif, sha1_smol, subtle, tiny-skia, tiny-skia-path |
| 9 | `Zlib OR Apache-2.0 OR MIT` | bytemuck, bytemuck_derive, dispatch2, objc2-app-kit, objc2-core-foundation, objc2-metal, objc2-quartz-core, objc2-ui-kit, tinyvec |
| 7 | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | linux-raw-sys (0.4.15, 0.12.1), rustix (0.38.44, 1.1.6), wasi, wasip2, wit-bindgen |
| 7 | `MIT OR Apache-2.0 OR Zlib` | glow, lru-slab, raw-window-handle, xkeysym, zune-core, zune-inflate, zune-jpeg |
| 7 | `Unlicense OR MIT` | aho-corasick, byteorder, byteorder-lite, globset, memchr, termcolor, winapi-util |
| 5 | `Zlib` | foldhash (0.1.5, 0.2.0), nanorand, slotmap, zlib-rs |
| 4 | `Apache-2.0 OR ISC OR MIT` | hyper-rustls, rustls, rustls-native-certs, rustls-pemfile |
| 4 | `BSD-2-Clause` | arrayref, av1-grain, rav1e, v_frame |
| 3 | `ISC` | libloading, rustls-webpki, untrusted |
| 3 | `MPL-2.0` | cbindgen, dwrote, option-ext |
| 2 | `(MIT OR Apache-2.0) AND Unicode-3.0` | unicode-ident, unicode-properties |
| 2 | `BSD-2-Clause OR Apache-2.0 OR MIT` | zerocopy, zerocopy-derive |
| 2 | `BSD-3-Clause OR Apache-2.0` | moxcms, pxfm |
| 2 | `CC0-1.0` | hexf-parse, tiny-keccak |
| 2 | `MIT OR Apache-2.0 OR LGPL-2.1-or-later` | r-efi (5.3.0, 6.0.0) |
| 2 | `MIT OR Zlib OR Apache-2.0` | miniz_oxide (0.8.9, 0.9.1) |
| 2 | `Unlicense/MIT` | same-file, walkdir |
| 1 | `(Apache-2.0 OR MIT) AND BSD-3-Clause` | encoding_rs |
| 1 | `(MIT OR Apache-2.0) AND NCSA` | libfuzzer-sys |
| 1 | `0BSD OR MIT OR Apache-2.0` | adler2 |
| 1 | `Apache-2.0 AND ISC` | ring |
| 1 | `Apache-2.0 OR BSL-1.0` | ryu |
| 1 | `Apache-2.0 OR GPL-2.0-only` | self_cell |
| 1 | `Apache-2.0 WITH LLVM-exception` | ar_archive_writer |
| 1 | `CC0-1.0 OR Apache-2.0` | imgref |
| 1 | `CC0-1.0 OR MIT-0 OR Apache-2.0` | dunce |

Exact keyword coverage in GPUI: `Unicode-3.0` 20 rows (including 2 compound),
`MPL-2.0` 3 rows and no `MPL-2.0+`, `CC0` 4 rows, `LGPL` 2 rows (both
alternatives), `BSL-1.0` 1 row (alternative), `CDLA-Permissive-2.0` 0 rows,
and `GPL` only as `self_cell`'s alternative. `hexf-parse 0.2.1` is GPUI-only,
not in the root manifest, and uses `fallbacks/CC0-1.0.txt`.

### 2.2 Every GPUI fallback package (56 verified)

Generic fallback texts chosen by the generator, grouped by fallback file and
license expression; each entry is package + version. Totals: 51 MIT, 3
Apache-2.0, 1 MPL-2.0, 1 CC0-1.0.

- `fallbacks/Apache-2.0.txt` - `Apache-2.0`: spirv 0.3.0+sdk-1.3.268.0, stacksafe 0.1.4, stacksafe-macro 0.1.4
- `fallbacks/CC0-1.0.txt` - `CC0-1.0`: hexf-parse 0.2.1
- `fallbacks/MPL-2.0.txt` - `MPL-2.0`: dwrote 0.11.5
- `fallbacks/MIT.txt` - `MIT`: blade-graphics 0.7.1, blade-macros 0.3.0, blade-util 0.3.0, block 0.1.6, block2 0.6.2, convert_case 0.4.0, dispatch 0.2.0, malloc_buf 0.0.6, objc-foundation 0.1.1, objc2 0.6.5, objc2-encode 4.1.0, objc2-foundation 0.3.2, objc_exception 0.1.2, objc_id 0.1.1, seahash 4.1.0, taffy 0.9.0, wayland-protocols-plasma 0.2.0, xim-ctext 0.3.0, xim-parser 0.2.2
- `fallbacks/MIT.txt` - `Apache-2.0 OR MIT`: dtor 0.0.6, dtor-proc-macro 0.0.5, leak 0.1.2
- `fallbacks/MIT.txt` - `MIT / Apache-2.0`: leaky-cow 0.1.1
- `fallbacks/MIT.txt` - `MIT OR Apache-2.0`: gloo-timers 0.3.0, gpu-alloc 0.6.2, gpu-alloc-ash 0.7.1, gpu-alloc-types 0.3.1, lyon 1.0.19, lyon_algorithms 1.0.22, lyon_geom 1.0.20, lyon_path 1.0.19, lyon_tessellation 1.0.23, naga 25.0.1, pathfinder_simd 0.5.7, profiling 1.0.18, profiling-procmacros 1.0.18, screencapturekit 0.2.8, screencapturekit-sys 0.2.8
- `fallbacks/MIT.txt` - `MIT OR Apache-2.0 OR LGPL-2.1-or-later`: r-efi 5.3.0, r-efi 6.0.0
- `fallbacks/MIT.txt` - `MIT/Apache-2.0`: mac 0.1.1, pathfinder_geometry 0.5.1, svg_fmt 0.4.5, winapi-i686-pc-windows-gnu 0.4.0, winapi-x86_64-pc-windows-gnu 0.4.0
- `fallbacks/MIT.txt` - `Zlib OR Apache-2.0 OR MIT`: dispatch2 0.3.1, objc2-app-kit 0.3.2, objc2-core-foundation 0.3.2, objc2-metal 0.3.2, objc2-quartz-core 0.3.2, objc2-ui-kit 0.3.2

## 3. Root Rust and Dart summary

- **Root Rust:** 485 external packages, 299 unique notice files, 34 distinct
  license expressions, 48 fallback packages (27 MIT, 17 Apache-2.0, 4 MPL-2.0),
  matching `fallbacks/README.md` `root` rows. The lockfile has 493 packages:
  485 registry plus 8 path workspace packages. Root-only review items already
  recorded in [source-publication-licenses.md](source-publication-licenses.md):
  20 packages with Unicode-3.0 terms, 7 with MPL-2.0/MPL-2.0+ (`as_variant`,
  `eyeball`, `eyeball-im`, `imbl`, `imbl-sized-chunks`, `readlock`,
  `readlock-tokio`), `CDLA-Permissive-2.0` (`webpki-root-certs`), `BSL-1.0`
  (`xxhash-rust`, plus `ryu` alternative), `r-efi` LGPL alternative, CC0
  expressions (`blake3`, `constant_time_eq`, `dunce`), and compound
  `aws-lc-rs`/`aws-lc-sys` ISC expressions. `hexf-parse` is not in root.
- **Combined fallback total:** 104 packages (48 root + 56 GPUI); all lists
  match the manifests by name/version/expression.
- **Dart:** 52 external packages from the sidecar package configuration
  (53 entries minus owned `bloom_engine_sidecar`), 25 unique notice files, no
  fallbacks, and no `NO FILE` entries. Dart packages are resolved by the
  operator for `dart pub get`; they are not vendored in this repository.
- **Generated OpenBubbles bindings:** five Dart files under
  `ext/bloom-engine-sidecar/dart/lib/upstream/` come from tag `v1.15.0+205`,
  commit `852c9910f456492f7f840ac4ff2a8bad7a1ee8c8`, under Apache-2.0.
  `lib/upstream/LICENSE` is the Apache-2.0 text; `NOTICE` is Bloom's
  attribution (the pinned upstream root had no `NOTICE`); `ATTRIBUTION` records
  the pin. One file is byte-identical to upstream and four had reproducible
  formatting differences; the refresh helper added per-file modification
  headers while original bodies and attribution files remained byte-identical.

## 4. Review worksheet for qualified legal review

1. Are the 56 GPUI fallbacks and 48 root fallbacks sufficient, or are
   package-specific copyright notices required? Generic MIT/Apache/MPL/CC0
   text does not name each copyright holder.
2. For the 3 GPUI MPL-2.0 packages and 7 root MPL-2.0/MPL-2.0+ packages, does
   binary/object-code distribution trigger source-availability or modification
   duties, and are any files modified?
3. What attribution and compatibility requirements apply to Unicode-3.0 (20
   GPUI and 20 root packages), CDLA-Permissive-2.0 (root `webpki-root-certs`),
   BSL-1.0 (`ryu`, `xxhash-rust`), LGPL alternatives (`r-efi`), and CC0
   (`hexf-parse`, `tiny-keccak`, `imgref`, `dunce`)?
4. For every `OR`/`AND` expression, which alternative is selected for the
   distribution, and how are notice and source obligations recorded? This
   includes GPUI `self_cell` (`Apache-2.0 OR GPL-2.0-only`), `libfuzzer-sys`
   (`NCSA`), `encoding_rs` (`BSD-3-Clause`), `ring` (`Apache-2.0 AND ISC`),
   and the Zlib/Unlicense/LLVM-exception/BSD alternatives listed in 2.1.
5. Do the generated binding headers, `LICENSE`, `NOTICE`, and `ATTRIBUTION`
   meet Apache-2.0 notice and modification conditions for the planned
   distribution?
6. Does distributing Bloom binaries/sidecar source that interact with an
   external SSPL/closed engine create obligations for Bloom, or is the engine
   solely the installer's responsibility? What must be stated about the
   exact-tag-only range (`v1.15.0+205`)?
7. What is the owner's copyright-holder wording, and should the separate
   `spike/gpui` and `spike/matrix` crates carry metadata or be excluded?
8. Design/artwork: [design-preview-review.md](design-preview-review.md) records
   the 12 PNGs, mockup provenance limits, owner confirmation of fictional
   content and artwork rights (2026-10-28), and the absence of a design-specific
   asset license note. Confirm whether any separate asset attribution is
   needed; the dependency notice bundle is not an artwork inventory.

## 5. Owner decisions/status and engineering checks

### Owner decisions/status (separate from qualified review)

| Item | Current state | Status |
| --- | --- | --- |
| Copyright holder in root `LICENSE` | "Bloom contributors" | Owner confirmation required |
| Root MIT license and Apache-2.0 upstream license/NOTICE | Present and staged | Artifact present; holder confirmation above |
| Spikes `spike/gpui`, `spike/matrix` | No package-level license metadata | Owner decision |
| Owned Dart package license copy | Root MIT applies; no package-level file | Optional portability improvement |
| Design previews/artwork | Owner confirmed fictional content and artwork rights | Recorded in design-preview-review; no clearance claim |
| GPUI client support / binary distribution | Step 3 unsupported; no binary distribution | Owner/step 3 decision |
| Engine artifact | External user-supplied; not bundled or staged | Not approved for bundling |
| Qualified review packet | This document | Open; no legal advice or clearance |

### What engineering checks prove - and do not prove

Engineering checks prove: manifest row counts, package/version and license
expression consistency with lockfiles/metadata, notice-file existence and
deduplication counts, fallback-list consistency, absence of absolute paths in
the bundle, and that the synthetic staging/doctor checks do not start the engine
or create state. They do **not** prove: legal sufficiency of notices or
fallbacks, license compatibility, copyright-holder completeness, MPL/LGPL/CC0
obligations, Apache-2.0 compliance, SSPL/closed-engine obligations, engine ABI
compatibility, or permission to distribute.

## 6. Reproduction commands

Read-only count check (no files written):

```sh
python3 scripts/test-third-party-notices.py
```

Fallback/package counts without regenerating:

```sh
python3 - <<'PY'
from pathlib import Path
import re
B = Path('third-party-notices')
rows = lambda p: [l for l in p.read_text().splitlines()
                  if l.startswith('| ') and not l.startswith(('| Package ', '| --- '))]
for name in ('rust-manifest.md', 'gpui-manifest.md', 'dart-manifest.md'):
    r = rows(B / name)
    refs = {x for line in r for x in re.findall(r'`((?:licenses|fallbacks)/[^`]+)`', line)}
    print(name, len(r), 'packages,', len(refs), 'unique refs,',
          sum('`fallbacks/' in line for line in r), 'fallback rows')
print('fallbacks/README.md rows:', len(rows(B / 'fallbacks/README.md')))
PY
```

Regenerate the notice bundle (do **not** run in a review checkout unless
intentional; it deletes/rewrites its output and needs resolved Dart package
configuration; no network access):

```sh
python3 scripts/generate-third-party-notices
# Or compare into a fresh dedicated temp directory; output is deleted first:
python3 scripts/generate-third-party-notices --output /tmp/bloom-notices-check
```

Staging tests (synthetic unit suite; opt-in smokes are skipped unless env is
set):

```sh
python3 scripts/test-staging.py
# Doctor smoke with a prebuilt real launcher:
BLOOM_STAGING_LAUNCHER="$PWD/target/debug/bloom" python3 scripts/test-staging.py
# Synthetic real-binary staged-prefix smoke (bin dir must contain all four
# binaries; for example assemble symlinks to the built outputs):
SMOKE_BIN=$(mktemp -d /var/tmp/bloom-smoke-bin.XXXXXX)
for name in bloom bloom-tui bloomd; do
  ln -s "$PWD/target/debug/$name" "$SMOKE_BIN/$name"
done
ln -s "$PWD/apps/bloom-gpui/target/debug/bloom-gpui" "$SMOKE_BIN/bloom-gpui"
TMPDIR=/var/tmp BLOOM_STAGING_BIN_DIR="$SMOKE_BIN" \
BLOOM_STAGING_LAUNCHER="$PWD/target/debug/bloom" \
python3 scripts/test-staging.py
rm -rf "$SMOKE_BIN"
```

## 7. Verification and limitations

Checked on `1fa3013`: `cargo metadata --manifest-path
apps/bloom-gpui/Cargo.toml --locked --offline` (712 external, expressions match
manifest) and root `cargo metadata --locked --offline` (485 external,
expressions match); Cargo.lock registry/path counts; `dart-manifest.md` against
the resolved sidecar package configuration (52 external names match); bundle
notice-ref existence (302 root, 394 GPUI, 25 Dart unique refs; 0 missing);
fallback README/manifest consistency (48 root, 56 GPUI, 104 total); fallback
text file presence; and `python3 scripts/test-third-party-notices.py` (OK:
485 Rust, 712 GPUI, 52 Dart). `git diff --check` was run on this packet change.

Limitations: no legal review or advice; no distribution, install, engine
start, live account, or live compatibility test; the inventory is tied to
`1fa3013` and would need re-verification if lockfiles, the generator, or the
sidecar package resolution change. Existing older records
(`packaging-4c-release-paperwork.md`, `source-publication-licenses.md`,
`remaining-plans.md`) still describe the pre-GPUI 485/52 bundle in places;
this packet does not rewrite them.
