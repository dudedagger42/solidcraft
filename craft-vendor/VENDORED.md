# craft-vendor: the add-in host crates

Copies of the Craft platform crates. Make a change in the source repository too, or it is lost at
the next copy (see "Local changes").

- Source: the Craft add-in platform's own repository.
- Rev: `6c9cbe8c48e5de584b813c2e2f079a400359fd1c`.
- Draft protocol, major 0: it will change.

What is here: `crates/` (craft-schema, craft-host-sim, craft-channel, craft-transport, craft-verify,
craft-stdout, craft-addin, craft-addin-host, craft-addin-testkit), `xtask/`, `capabilities/` (the
capability schemas) and the upstream workspace files. Not here: `fuzz/`, `toolkit/` and `docs/`,
which some comments and the README name.

The upstream repository has no licence file yet.

## Use

This folder is its own Cargo workspace. SolidCraft's workspace excludes it (`exclude` in the root
`Cargo.toml`), so SolidCraft's own fmt, clippy and tests never see it. `crates/ui-egui` depends by
path on `craft-addin-host` (feature `addins`) and, in its tests, on `craft-addin`.

    cd craft-vendor
    cargo test --workspace          # channel, transport, verify, host, testkit conformance
    cargo xtask add-files <addin-dir>   # list an add-in folder's files with their SHA-256 in its addin.json

## Copy a newer rev

Replace every upstream file here with the new rev's, put the local changes back that upstream still
lacks, set the rev above, then run the tests above and build SolidCraft with `--features addins`.

## Local changes

- `Cargo.toml`: `rust-version` 1.100, SolidCraft's own (upstream says 1.95). The edition is 2024 in both.
