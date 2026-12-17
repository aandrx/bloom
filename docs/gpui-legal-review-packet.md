# GPUI legal/licensing review packet (step 3)

Status: review-ready inventory for qualified review of the current
post-migration working-tree bundle on branch `client-core-step-1`. The bundle
covers the migration to GPUI 0.3.0 (including `gpui_platform` 0.3.0) and Rust
1.100.0. This document is not legal advice and does not claim clearance,
compatibility, distribution approval, or permission to distribute. It records
mechanical facts from the current `third-party-notices/` bundle, lockfiles, and
offline locked metadata; only synthetic evidence was reviewed and no live
daemon, engine, account, registration, or credentials were used.

Historical note: an earlier packet was frozen at pre-migration commit `1fa3013`
and recorded 712 GPUI packages, 390 GPUI notice files, 56 GPUI fallbacks, 485
root Rust packages with 48 fallbacks, and 52 Dart packages. That record is
superseded by the current bundle counts below.

## 1. Scope and boundary

- **Dependency freeze:** the current generated bundle records 641 GPUI external
  packages, 485 root Rust external packages, and 52 resolved Dart packages. The
  GPUI manifest is separate from the root Rust manifest.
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
  `v1.15.0+205`, commit `852c9910f456492f7f840ac4ff2a8bad7a1ee8c8` (recorded in
  `ext/bloom-engine-sidecar/ATTRIBUTION`). The sidecar fails closed on a Flutter
  Rust Bridge content-hash mismatch; the doctor is path-only and no
  compatibility matrix exists. Other tags are unverified.
- **Evidence boundary:** counts, expressions, and files below were checked
  mechanically on the current working tree; no live-account, engine-start, or
  distribution evidence is claimed.

## 2. Mechanical inventory: GPUI bundle

Derived from the current manifests and fallback records (not stale prose).
`apps/bloom-gpui/Cargo.lock` has 645 packages: 641 registry packages matching
`gpui-manifest.md` by name/version and 4 path workspace packages (`bloom-gpui`,
`bloom-client`, `bloom-domain`, `bloom-ipc`). Offline locked `cargo metadata`
(Rust 1.100.0) reported the same 641 external packages, 4 path packages, and 33
distinct license expressions.

| Item | Verified count | Source |
| --- | --- | --- |
| GPUI external packages | 641 | `gpui-manifest.md`, lockfile, locked metadata |
| GPUI unique notice files copied | 349 | `licenses/gpui-*` files and manifest refs |
| GPUI packages using fallbacks | 55 | manifest refs and `fallbacks/README.md` (`gpui` rows) |
| GPUI distinct license expressions | 33 | manifest and locked metadata `License` |
| Baseline MIT/Apache-only rows | 540 | 289 `MIT OR Apache-2.0`, 135 `MIT`, 61 `Apache-2.0 OR MIT`, 25 `MIT/Apache-2.0`, 25 `Apache-2.0`, 4 `Apache-2.0/MIT`, 1 `MIT / Apache-2.0` |
| Non-baseline/compound/alternative rows | 101 | 26 expression groups below |

### 2.1 GPUI 0.3 dependency changes visible in the manifests

Compared with the `1fa3013` `gpui-manifest.md`, the current 641-package manifest
adds 115 package names and removes 151. Notable current additions include the
`gpui_platform` family (`gpui_platform`, `gpui_platform_apple`,
`gpui_platform_ios`, `gpui_platform_linux`, `gpui_platform_macos`,
`gpui_platform_web`, `gpui_platform_windows`), renderer/support crates
(`gpui_renderer_d3d11`, `gpui_renderer_wgpu`, `gpui_scheduler`,
`gpui_shared_string`), the AccessKit family (`accesskit` 0.24.1,
`accesskit_atspi_common` 0.19.1, `accesskit_consumer` 0.38.0,
`accesskit_macos` 0.26.3, `accesskit_unix` 0.22.1, `accesskit_windows` 0.34.0),
AT-SPI crates (`atspi` 0.29.0, `atspi-common` 0.13.0, `atspi-proxies` 0.13.0),
ZBus (`zbus` 5.19.0 and 6.6.0), a `wgpu` stack (`wgpu`, `wgpu-core`,
`wgpu-hal`, etc.), and `harfrust`/`fontdb`/`cosmic-text`. Notable removals
include older GPUI support crates (`gpui_collections`, `gpui_media`,
`gpui_perf`, `gpui_semantic_version`, `gpui_util_macros`), the prior
HTTP/TLS stack (`hyper`, `rustls`, `rustls-webpki`, etc.), `blade-*`, the old
`xim-*` crates (replaced by `zed-xim-*`), and `hexf-parse`.

### 2.2 GPUI packages with non-baseline/compound/alternative terms

These 101 rows require qualified review, not an automated compatibility
decision. Versions and notice refs are in `gpui-manifest.md`; versions are
shown below where a package appears more than once in the group.

| Count | License expression | Packages |
| --- | --- | --- |
| 22 | `Unicode-3.0` | icu_collections, icu_locale_core, icu_locale_fallback, icu_locale_fallback_data, icu_normalizer, icu_normalizer_data, icu_properties, icu_properties_data, icu_provider, icu_segmenter, icu_segmenter_data, litemap, potential_utf, tinystr, writeable, yoke, yoke-derive, zerofrom, zerofrom-derive, zerotrie, zerovec, zerovec-derive |
| 16 | `Zlib OR Apache-2.0 OR MIT` | bytemuck, bytemuck_derive, dispatch2, objc2-app-kit, objc2-core-foundation, objc2-core-graphics, objc2-core-text, objc2-core-video, objc2-io-surface, objc2-metal, objc2-quartz-core, objc2-security, objc2-ui-kit, objc2-uniform-type-identifiers, objc2-user-notifications, tinyvec |
| 11 | `Unlicense OR MIT` | aho-corasick, byteorder, byteorder-lite, jiff, jiff-core, jiff-static, jiff-tzdb, jiff-tzdb-platform, memchr, termcolor, winapi-util |
| 8 | `BSD-3-Clause` | avif-serialize, exr, lebe, ravif, sha1_smol, subtle, tiny-skia, tiny-skia-path |
| 6 | `MIT OR Apache-2.0 OR Zlib` | glow, raw-window-handle, xkeysym, zune-core, zune-inflate, zune-jpeg |
| 5 | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | linux-raw-sys, rustix, wasi, wasip2, wit-bindgen |
| 4 | `BSD-2-Clause` | arrayref, av1-grain, rav1e, v_frame |
| 3 | `MPL-2.0` | cbindgen, dwrote, option-ext |
| 3 | `Zlib` | foldhash, slotmap, zlib-rs |
| 2 | `Apache-2.0 OR MIT OR Zlib` | macro_rules_attribute, macro_rules_attribute-proc_macro |
| 2 | `BSD-2-Clause OR Apache-2.0 OR MIT` | zerocopy, zerocopy-derive |
| 2 | `BSD-3-Clause OR Apache-2.0` | moxcms, pxfm |
| 2 | `MIT OR Apache-2.0 OR LGPL-2.1-or-later` | r-efi (5.3.0), r-efi (6.0.0) |
| 2 | `MIT OR Zlib OR Apache-2.0` | miniz_oxide (0.8.9), miniz_oxide (0.9.1) |
| 2 | `Unlicense/MIT` | same-file, walkdir |
| 1 | `(Apache-2.0 OR MIT) AND BSD-3-Clause` | encoding_rs |
| 1 | `(MIT OR Apache-2.0) AND NCSA` | libfuzzer-sys |
| 1 | `(MIT OR Apache-2.0) AND Unicode-3.0` | unicode-ident |
| 1 | `0BSD OR MIT OR Apache-2.0` | adler2 |
| 1 | `Apache-2.0 OR BSL-1.0` | ryu |
| 1 | `Apache-2.0 OR GPL-2.0-only` | self_cell |
| 1 | `BSD-2-Clause OR MIT OR Apache-2.0` | mach2 |
| 1 | `CC0-1.0` | tiny-keccak |
| 1 | `CC0-1.0 OR Apache-2.0` | imgref |
| 1 | `CC0-1.0 OR MIT-0 OR Apache-2.0` | dunce |
| 1 | `ISC` | libloading |

Exact keyword coverage in GPUI (rows, counting expressions containing the
keyword): `Unicode-3.0` 23 rows (22 plain plus `unicode-ident`'s compound
expression), `MPL-2.0` 3 rows and no `MPL-2.0+`, `CC0` 3 rows (`tiny-keccak`,
`imgref`, `dunce`), `LGPL` 2 rows (both `r-efi` versions, as alternatives),
`BSL-1.0` 1 row (`ryu`, as an alternative), `CDLA-Permissive-2.0` 0 rows, and
`GPL` only as `self_cell`'s `GPL-2.0-only` alternative (the 2 `r-efi` rows are
`LGPL`, not `GPL`). Other exact keyword counts: `LLVM-exception` 5 rows,
`Unlicense` 13 rows, `Zlib` 29 rows, `ISC` 1 row (`libloading`), and `BSD`
terms 19 rows across the BSD expressions above. `hexf-parse` is absent from the
current GPUI manifest, so the bundle has no `CC0-1.0` fallback row or file;
`scripts/third-party-fallbacks/CC0-1.0.txt` and the generator's CC0 fallback
support still exist in the generator source for future use.

### 2.3 Every GPUI fallback package (55 verified)

Generic fallback texts chosen by the generator, grouped by fallback file and
license expression; each entry is package + version. Totals by text: 51 MIT, 3
Apache-2.0, 1 MPL-2.0, 0 CC0-1.0. Totals by expression: 18 `MIT`, 13
`MIT OR Apache-2.0`, 13 `Zlib OR Apache-2.0 OR MIT`, 5 `MIT/Apache-2.0`, 3
`Apache-2.0`, 2 `MIT OR Apache-2.0 OR LGPL-2.1-or-later`, 1 `MPL-2.0`.

- `fallbacks/Apache-2.0.txt` - `Apache-2.0` (3): gl_generator 0.14.0, khronos_api 3.1.0, spirv 0.4.0+sdk-1.4.341.0
- `fallbacks/MPL-2.0.txt` - `MPL-2.0` (1): dwrote 0.11.5
- `fallbacks/MIT.txt` - `MIT` (18): block2 0.5.1, block2 0.6.2, harfrust 0.5.2, objc-sys 0.3.5, objc2 0.5.3, objc2 0.6.5, objc2-app-kit 0.2.2, objc2-core-data 0.2.2, objc2-core-image 0.2.2, objc2-encode 4.1.0, objc2-foundation 0.2.2, objc2-foundation 0.3.2, objc2-metal 0.2.2, objc2-quartz-core 0.2.2, seahash 4.1.0, taffy 0.16.1, zed-xim-ctext 0.3.0, zed-xim-parser 0.3.0
- `fallbacks/MIT.txt` - `MIT OR Apache-2.0` (13): accesskit 0.24.1, accesskit_atspi_common 0.19.1, accesskit_consumer 0.38.0, accesskit_macos 0.26.3, accesskit_unix 0.22.1, accesskit_windows 0.34.0, jni-sys-macros 0.4.1, lyon_geom 1.0.20, lyon_path 1.0.19, ndk-sys 0.6.0+11769913, pathfinder_simd 0.5.7, profiling 1.0.18, profiling-procmacros 1.0.18
- `fallbacks/MIT.txt` - `MIT/Apache-2.0` (5): mac-notification-sys 0.6.16, pathfinder_geometry 0.5.1, svg_fmt 0.4.5, winapi-i686-pc-windows-gnu 0.4.0, winapi-x86_64-pc-windows-gnu 0.4.0
- `fallbacks/MIT.txt` - `Zlib OR Apache-2.0 OR MIT` (13): dispatch2 0.3.1, objc2-app-kit 0.3.2, objc2-core-foundation 0.3.2, objc2-core-graphics 0.3.2, objc2-core-text 0.3.2, objc2-core-video 0.3.2, objc2-io-surface 0.3.2, objc2-metal 0.3.2, objc2-quartz-core 0.3.2, objc2-security 0.3.2, objc2-ui-kit 0.3.2, objc2-uniform-type-identifiers 0.3.2, objc2-user-notifications 0.3.2
- `fallbacks/MIT.txt` - `MIT OR Apache-2.0 OR LGPL-2.1-or-later` (2): r-efi 5.3.0, r-efi 6.0.0

## 3. Root Rust and Dart summary

- **Root Rust:** 485 external packages, 299 unique notice files, 34 distinct
  license expressions, 48 fallback packages (27 MIT, 17 Apache-2.0, 4 MPL-2.0),
  matching `fallbacks/README.md` `root` rows. `Cargo.lock` has 493 packages:
  485 registry plus 8 path workspace packages. Offline locked `cargo metadata`
  matches the manifest. Root-only review items verified unchanged from
  `1fa3013`: 20 packages with Unicode-3.0 terms, 7 with MPL-2.0/MPL-2.0+
  (`as_variant`, `eyeball`, `eyeball-im`, `imbl`, `imbl-sized-chunks`,
  `readlock`, `readlock-tokio`), `CDLA-Permissive-2.0` (`webpki-root-certs`),
  `BSL-1.0` (`xxhash-rust`, plus the `ryu` alternative), `r-efi` LGPL
  alternative, CC0 expressions (`blake3`, `constant_time_eq`, `dunce`), and
  compound `aws-lc-rs`/`aws-lc-sys` ISC expressions. `hexf-parse` is not in the
  root manifest.
- **Combined fallback total:** 103 packages (48 root + 55 GPUI); all lists match
  the manifests by name/version/expression/workspace and match
  `fallbacks/README.md` exactly. Combined by text: 78 MIT, 20 Apache-2.0, 5
  MPL-2.0, 0 CC0-1.0.
- **Dart:** `dart-manifest.md` lists 52 external packages, 25 unique notice
  files, no fallbacks, and no `NO FILE` entries. Dart packages are resolved by
  the operator for `dart pub get`; they are not vendored in this repository.
- **Generated OpenBubbles bindings:** five Dart files under
  `ext/bloom-engine-sidecar/dart/lib/upstream/` come from tag `v1.15.0+205`,
  commit `852c9910f456492f7f840ac4ff2a8bad7a1ee8c8`, under Apache-2.0.
  `lib/upstream/LICENSE` is the Apache-2.0 text; `NOTICE` is Bloom's
  attribution (the pinned upstream root had no `NOTICE`); `ATTRIBUTION` records
  the pin. One file is byte-identical to upstream and four had reproducible
  formatting differences; the refresh helper added per-file modification
  headers while original bodies and attribution files remained byte-identical.

## 4. Review worksheet for qualified legal review

1. Are the 55 GPUI fallbacks and 48 root fallbacks sufficient, or are
   package-specific copyright notices required? Generic MIT/Apache/MPL/CC0
   text does not name each copyright holder.
2. For the 3 GPUI MPL-2.0 packages and 7 root MPL-2.0/MPL-2.0+ packages, does
   binary/object-code distribution trigger source-availability or modification
   duties, and are any files modified?
3. What attribution and compatibility requirements apply to Unicode-3.0 (23
   GPUI rows and 20 root packages), CDLA-Permissive-2.0 (root
   `webpki-root-certs`), BSL-1.0 (`ryu`, `xxhash-rust`), LGPL alternatives
   (`r-efi`), and CC0 (`tiny-keccak`, `imgref`, `dunce` in GPUI; `blake3`,
   `constant_time_eq`, `dunce` in root)?
4. For every `OR`/`AND` expression, which alternative is selected for the
   distribution, and how are notice and source obligations recorded? This
   includes GPUI `self_cell` (`Apache-2.0 OR GPL-2.0-only`), `libfuzzer-sys`
   (`NCSA`), `encoding_rs` (`BSD-3-Clause`), and the
   Zlib/Unlicense/LLVM-exception/BSD alternatives listed in 2.2 (`ring` is no
   longer in the current GPUI manifest).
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

Read-only bundle test (current manifest minimum thresholds are 400 root Rust,
640 GPUI, 40 Dart; at least 100 fallback rows):

```sh
python3 scripts/test-third-party-notices.py
git diff --check
```

Fallback/package counts without regenerating (run from the repo root; uses only
the current bundle files):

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

Offline metadata cross-check with Rust 1.100.0:

```sh
cargo --version
cargo metadata --manifest-path apps/bloom-gpui/Cargo.toml --locked --offline --format-version 1
cargo metadata --locked --offline --format-version 1
```

Regenerate the notice bundle (do **not** run in a review checkout unless
intentional; it deletes/rewrites its output, invokes `cargo metadata`, and needs
a resolved sidecar `.dart_tool/package_config.json`; it may resolve registry
metadata depending on the environment):

```sh
python3 scripts/generate-third-party-notices
# Or compare into a fresh dedicated temp directory; output is deleted first:
python3 scripts/generate-third-party-notices --output /tmp/bloom-notices-check
```

Staging tests (synthetic unit suite; opt-in smokes are skipped unless env is
set; synthetic smoke does not start the engine or use live state):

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

Checked on the current post-migration working tree with `cargo 1.100.0` and
`rustc 1.100.0`: `cargo metadata --manifest-path
apps/bloom-gpui/Cargo.toml --locked --offline` (641 external, 4 path, 33
expressions matching `gpui-manifest.md`) and root `cargo metadata --locked
--offline` (485 external, 8 path, 34 expressions matching `rust-manifest.md`);
Cargo.lock registry/path counts (GPUI 645 = 641 + 4; root 493 = 485 + 8);
`dart-manifest.md` (52 external, 25 notice files, 0 fallbacks, 0 `NO FILE`);
bundle notice-ref existence (352 GPUI refs = 349 license files + 3 fallback
files, 302 root refs = 299 license files + 3 fallback files, 25 Dart refs; 0
missing); fallback README/manifest consistency (48 root, 55 GPUI, 103 total,
exact set match); fallback text file presence (MIT, Apache-2.0, MPL-2.0 present;
CC0-1.0 absent by design in this bundle); and `python3
scripts/test-third-party-notices.py` (OK: 485 Rust, 641 GPUI, 52 Dart
packages). `git diff --check` was run on this packet change.

Limitations: no legal review or advice; no distribution, install, engine start,
live account, or live compatibility test; the inventory is tied to the current
working-tree bundle and would need re-verification if lockfiles, the generator,
or sidecar package resolution change. Existing older records
(`packaging-4c-release-paperwork.md`, `source-publication-licenses.md`,
`remaining-plans.md`) may still describe earlier bundles in places; this packet
does not rewrite them.
