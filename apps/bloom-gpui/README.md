# Bloom GPUI client skeleton

Read-only GPUI client shell for Bloom. It is a **separate Cargo workspace**,
like `spike/gpui`, and is not a root workspace member.

## What it does

- Connects to the daemon Unix socket named explicitly with `--socket PATH`.
  There is no default path, environment lookup, or daemon discovery; running
  without `--socket` prints usage and exits.
- Reads the conversation list and selected transcript through
  `bloom_client::daemon` and `BloomClient`.
- Shows the conversation list and virtualized transcript in the spike layout,
  with responsive sidebar/details breakpoints and a disabled read-only composer.
- Runs Tokio on a background thread and bridges model updates to GPUI over
  channels.

It has no sending, composer edits, draft writes/deletes, attachment actions,
notifications, packaging, or production visual/accessibility work.

## Build and test

From the Bloom repository root:

```sh
cargo check --manifest-path apps/bloom-gpui/Cargo.toml --all-targets
cargo test --manifest-path apps/bloom-gpui/Cargo.toml
cargo clippy --manifest-path apps/bloom-gpui/Cargo.toml --all-targets -- -D warnings
cargo fmt --manifest-path apps/bloom-gpui/Cargo.toml -- --check
cargo build --manifest-path apps/bloom-gpui/Cargo.toml
```

The workspace pins `gpui = "=0.2.2"` and `libc = "=0.2.186"` because GPUI's
transitive `xattr 0.2.3` still references `libc::ENOATTR`. Its own
`Cargo.lock` is tracked. Linux builds need the normal X11/Wayland development
headers.

## Run against a synthetic fixture

Never point this skeleton at a live Bloom daemon. Start the synthetic fixture
with a temporary socket and store, then pass that socket explicitly:

```sh
TMP=$(mktemp -d)
python3 scripts/stateful-fake-daemon.py \
  --socket "$TMP/ipc.sock" --store "$TMP/store.json" &
apps/bloom-gpui/target/debug/bloom-gpui --socket "$TMP/ipc.sock"
```

The fixture starts with synthetic Alice and Bob conversations and empty
transcripts until its store is seeded. Tests use `tempfile` directories for
both socket and store, preseed synthetic fixtures, and terminate the child.

## Tests

- `args` unit tests cover required explicit socket parsing and reject missing,
  duplicate, empty or unknown arguments.
- `model` unit tests cover snapshot conversion, message display labels,
  selection clearing and stale-revision rejection.
- `bridge` unit tests cover channel failure reporting without a daemon.
- `tests/fake_daemon.rs` starts `scripts/stateful-fake-daemon.py` on an
  isolated temporary socket and store, verifies initial list/transcript loading
  and selection through the bridge/model, and checks the fixture store was not
  mutated.
