# Release crates

A [release tag](../release-updates/README.md#releasing) publishes the firmware crates to crates.io: those that changed since their last version there, and no others. Every crate without `publish = false` counts, except the samples in `docs`.

| Compared with crates.io | What happens |
|---|---|
| Not there yet | Published |
| Its files changed and its version is higher | Published |
| Nothing changed | Left alone |
| Its files changed under the same version | The check fails. Raise `version` in its `Cargo.toml` |
| Only its version is higher | The check fails. Put the version back |
| The name is somebody else's | The check fails. Choose another package name, and keep the old one under `[lib]` |

A crate that depends on a dittoKEYS library has `dittokeys-` in front of its name, and the check fails without it. The general-purpose drivers have plain names.

A crate isn't published because one it depends on was. Cargo gives people the newest compatible version of that one by itself. An incompatible version has to be asked for in `Cargo.toml`, which is a change, and the check fails until it is.

## Checks

```powershell
cargo test --locked --manifest-path release-crates/Cargo.toml
cargo run --locked --manifest-path release-crates/Cargo.toml -- check
```

The second command lists every crate and builds the changed ones from their packages. It publishes nothing. It runs on every push to `dev`, and again before a release goes out.

The lockfiles name the versions too. After raising one, run `cargo metadata --format-version 1` without `--locked` in each directory whose build complains.

## Publishing

The [release workflow](../.github/workflows/release.yaml) runs `release-crates publish` with the Actions secret `ISYCAT_CRATES_TOKEN`. A version on crates.io can't be replaced or taken back. crates.io takes five new crates at once and then one every ten minutes, so the tool waits. If the job stops halfway, run it again: it goes on with what is missing.
