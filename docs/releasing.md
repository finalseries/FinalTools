# Making a release

Needs Rust (as for any build), Inno Setup 7 (`winget install --id JRSoftware.InnoSetup.7 --exact`) and, to publish,
the GitHub CLI logged in as a maintainer. First read what merged without the owner since the last release:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\release.ps1 -Review
```

It lists the commits and files behind each `release` rule of
[redline-rust-desktop.txt](../.github/cleanroom/redline-rust-desktop.txt): the installer, plug-in installation, files kept on
the user's disk, startup and build scripts. It builds and publishes nothing.

Then set the version in `Cargo.toml`, commit, tag `v<version>` and push the tag, then run

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\release.ps1
```

which builds offline from the lockfile, runs the non-desktop tests, builds `target\installer\FinalTools-<version>-Setup.exe`
and `SHA256SUMS.txt`, writes and signs `FinalTools-update.json` (the release signing key is read from
1Password with one `op read`, by the service account in `%LOCALAPPDATA%\op-agent` where there is one, else by the
maintainer; `-SkipSign` for a dry run without it), and prints the publish command. The service account asks nobody, so
sign only for a release the owner has asked for.

Publishing is a separate, explicit step. Before it builds anything, it checks that the `tests` workflow run of the
tagged commit on `main` has concluded `success`, and stops otherwise (no run, a run still going, a red run, or a `gh`
that cannot read it). Then it uploads all three files and has the website
([finalseries.app](https://github.com/finalseries/finalseries.app)) built again, so that it shows the new version:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\release.ps1 -Publish -Notes <release notes file>
```

Details are in [05-installer/design.md](05-installer/design.md) and [06-update/design.md](06-update/design.md).
