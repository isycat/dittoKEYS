# Release updates

A released dittoKEYS gets its new versions from the signed GitHub releases of its own public repository. The release format, the signing keys and the question asked are the same as in ditto's other programs.

As it starts, the program looks for a newer version and asks.

| Answer | What happens |
|---|---|
| **Now** (Enter) | The download shows how far it is. Then the program restarts as the new version. It asks first if edits are not sent or saved. |
| **For next launch** | The new version comes in unseen. The next start is the new version. |
| **Not today** (Escape) | Nothing, and no question until the date changes. |

The released programs for Windows (x64), Linux (x64) and macOS (Apple silicon) update themselves. A build from source has no version (`DITTOKEYS_VERSION`) and never asks. The web version is always the newest. A program in a directory the person can't write to is left alone.

## What it is safe against

- **A file from someone else.** The SHA-256, size, name, system, version and program of each file are signed with ECDSA on P-256. The program checks that against the two public keys in [lib.rs](src/lib.rs) before it downloads, and the file against that before it runs it. It never takes an older or the same version.
- **A new version that does not start.** It runs once, unseen, before it takes the program's place. It has to say which program and version it is. One that fails is not offered again.
- **One that starts and never gets going.** The version before is kept until the new one has run for ten seconds. After three starts without that, the one before is put back.
- **A download cut off, a full disk or two copies running.** Only a whole, checked file ever takes the program's name, by renaming.

On macOS the program is the bundle `dittoKEYS.app`, replaced whole. Its signature is checked as well.

What one run tells the next is in `.dittoKEYS.update` beside the program, and only while there is something to tell.

## Releasing

1. The repository needs the Actions secret `RELEASE_KEY`, the private key shared by ditto's programs. It is never in a file or on a command line.
2. Push the tag `release-<version>`, such as `release-1.2.0`, on a commit of `main`. A tag anywhere else stops at once.
3. The [release workflow](../.github/workflows/release.yaml) builds the three programs, each on its own system, and checks that they start. It signs them and publishes the release once every file is there: `dittoKEYS.exe`, `dittoKEYS-linux`, `dittoKEYS-mac.zip` and `update.json`.
4. Then it publishes the web configurator to the live site, and [the firmware crates that changed](../release-crates/README.md) to crates.io.

People install the first version that has the updater by hand. Leave old releases where they are. A copy that missed a change of keys comes to the newest through them.

On Linux the file has to be made executable once: `chmod +x dittoKEYS-linux`. It runs on Ubuntu 24.04 and systems as new. The Mac program is signed ad hoc and not notarised, so macOS asks before its first start: allow it under **System Settings › Privacy & Security**. Move it to Applications first. macOS runs a download from a place that can't be written to, where it can neither update itself nor remember a keyboard. An update raises no such question.

## Changing a key

The program has the key in use and the next key. When the next key takes over, put it first in `KEYS`, add the new next key after it, and release. The keys are the same as in the `ReleaseKeys` of ditto's editor host.

## Checks

```powershell
cargo test --locked -p release-updates
```

The tests update a program from a local server with throwaway keys. To try the whole configurator, build two versions that name a server and a public key of your own, and sign the newer one with `sign-release ... --any-key`.

```powershell
$env:DITTOKEYS_VERSION = "1.0.0"
$env:DITTOKEYS_UPDATE_TEST = "http://127.0.0.1:8000 <public key>"
cargo build --locked -p configurator
```

The [release workflow](../.github/workflows/release.yaml) sets no `DITTOKEYS_UPDATE_TEST`, and a running program reads neither variable.
