# FinalTools

A native desktop utility for Windows, written in Rust.

## Status

Early development. Releases are built by hand with `scripts/release.ps1` and published as GitHub Releases of this
repository (see "Installing" and "Making a release" below).

## Installing

Download `FinalTools-<version>-Setup.exe` from the latest release and run it. It installs for the current user only,
without administrator rights, into `%LOCALAPPDATA%\Programs\FinalTools`, adds a Start-menu shortcut and an entry in
Apps & features, and starts FinalTools at the end. The installer is not code-signed, so SmartScreen warns about an
unrecognized file the first time: compare its SHA-256 with `SHA256SUMS.txt` from the same release, then choose
「更多信息」→「仍要运行」. Settings and history live in `%LOCALAPPDATA%\FinalTools\launcher`; uninstalling asks whether
to keep them (the default keeps them). Silent install: `FinalTools-<version>-Setup.exe /VERYSILENT /NORESTART`.

## Making a release

Needs Rust (as for any build), Inno Setup 7 (`winget install --id JRSoftware.InnoSetup.7 --exact`) and, to publish,
the GitHub CLI logged in as a maintainer. Set the version in `Cargo.toml`, commit, tag `v<version>` and push the tag,
then run

```
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\release.ps1
```

which builds offline from the lockfile, runs the non-desktop tests, builds `target\installer\FinalTools-<version>-Setup.exe`
and `SHA256SUMS.txt`, and prints the publish command. Publishing is a separate, explicit step:
`scripts\release.ps1 -Publish -Notes <release notes file>`. Details in `docs/05-installer/design.md`.

## How this repository is built

- Behaviour is defined in [`specs/`](specs/). The implementation is written from those specifications,
  this repository and the dependencies in the lockfile.
- Questions the specifications do not answer are recorded in [`specs/GAPS.md`](specs/GAPS.md).
- Every pull request into `main` runs two checks, `cleanroom-diff` and `cleanroom-deps`, from
  [cleanroom-ai](https://github.com/finalseries/cleanroom-ai). The scripts and their policy are in
  [`.github/cleanroom/`](.github/cleanroom/); the dependency license policy is in [`deny.toml`](deny.toml).
- The rules for coding agents working here are in [`AGENTS.md`](AGENTS.md).

## License

Licensed under either of

- Apache License, Version 2.0 ([`LICENSE-APACHE`](LICENSE-APACHE))
- MIT license ([`LICENSE-MIT`](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work
by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms
or conditions.
