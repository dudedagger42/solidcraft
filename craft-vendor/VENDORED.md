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

Licence: MIT or Apache-2.0, at your choice, like SolidCraft itself (`LICENSE-MIT` and
`LICENSE-APACHE` in the root of this repository).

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
- `ui@0.2`: `collection` is in the wire profile (`craft-channel/src/ui.rs`, both copies of the ui schema, two
  fixtures), read-only with row selection and folding as intents; `craft-addin/src/node.rs` builds lists, trees and
  tables and reads those intents.
- `overlay@0.1`: move sets (`overlay.show_moves`, `overlay.outdated`; `craft-channel/src/overlay.rs`, both copies of the
  schema, four fixtures, `Context::show_moves`, the direction table in `xtask/src/protocol_doc.rs`).
- `core@1`: `Envelope::ok` answers `{}` for a method without a result (`craft-channel/src/message.rs`). It sent `null`,
  which the receiver took for a malformed message, so the host dropped the add-in.
- `design`: `Body::from_mesh` builds the wire body from a host's own arrays (`craft-channel/src/design.rs`).
- `ui@0.3`: `person_only` on an action (`craft-channel/src/ui.rs`, both copies of the ui schema, two fixtures,
  `node::person_only`, `craft_addin::person_only`). The host sends such an action only for the person's own input. The
  SDK sends it disabled to a host that granted a lower minor. The testkit's manifests ask for minor 3, and so must the
  `addin.json` of an add-in built with this SDK. That does not keep it out of an older host: the lower minor is granted.
- `files@0`: file dialogs, a STEP file into the design and "unsaved" (`craft-channel/src/files.rs`, both copies of the
  schema, fixtures, the version and direction tables). The first requests from an add-in to its host: the host crate's
  `Incoming::Request`, `Connection::serve`, `Reply` and `HostInfo::serves`, and the SDK's `Context::ask`, `pick_open`,
  `pick_save`, `insert_step` and `unsaved`.
- Trust: `TrustPolicy::ask_first` and `Pin::allowed_in` (`craft-addin-host/src/trust.rs`). A developer add-in waits for
  the user's yes once per folder instead of being pinned on first use; SolidCraft sets it. The yes is for the build the
  user was asked about (`PinStore::asked`, not saved).
- Trust: `TrustPolicy::shipped` (`craft-addin-host/src/trust.rs`): an add-in whose manifest hash is built into the host
  runs without a pin, a signature or the Developer add-ins switch; its files and folder are checked as always. An
  add-in that only that switch keeps from starting is refused with `Remedy::DeveloperAddins` (host-only, both copies of
  the core schema) instead of "reinstall it".
- `craft-addin` docs (`lib.rs`, `app.rs`): a command is not kept to the person, so what only a person may decide needs the
  add-in's own confirm.
- `craft-addin-host/src/inbox.rs`: what an add-in sent waits in a bounded `Inbox` (`AddinProcess::incoming`) instead of
  an unbounded channel; the reader stops reading while it is full. An add-in's own output is kept in pieces of 16 KiB.
- `craft-addin-host/src/trust.rs`, `craft-verify/src/windows.rs`: a folder that others can change is refused with what to
  do about it, and the usual Windows groups are named.
- `craft-verify`: `create_folder_private`; `craft-addin-host/src/process.rs` makes an add-in's data folder and the folder
  above it with it, so what the settings folder hands down no longer decides whether the add-in starts.
