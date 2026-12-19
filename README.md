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

## Updates

FinalTools checks for a new version by itself (设置 → 常规 → 自动检查更新, on by default): when it starts and then
every six hours it fetches one small signed file, `FinalTools-update.json`, from the latest release of this
repository and sends nothing but its own name and version. That and the plug-in store below are the only network
requests the program makes; with the switch off the update makes none. An installed copy downloads a new version in
the background and verifies it against the signed manifest; a notice and 设置 → 关于 then offer 重新启动以更新, which installs it at once and starts
the new version. 设置 → 常规 → 自动安装更新（闲置或退出时） is on by default. After a random wait of up to
30 minutes, FinalTools checks every five seconds for five minutes without input, all its windows hidden and
no action, plug-in or screenshot in progress. It then installs silently and restarts. A signed minimum above
the running version skips the random wait. Exiting installs without restarting. If Windows ends the session,
installation waits until next start. Turn automatic installation off to wait for the button instead.
检查更新 and 打开下载页面 are on 关于 too. Retries
on their own are bounded (a cut download hourly, three times; the install at start twice), and 检查更新 always
works. A copy that was not installed by the installer, a development build (`cargo run`) and a test build install
nothing; the last two never contact GitHub. The state lives in `%LOCALAPPDATA%\FinalTools\launcher\update.json`.
Details in `docs/06-update/design.md`.

The plug-in store (设置 → 插件 → 商店) is the one other place the program goes online, and only when asked: opening
the store page, 刷新, 检查插件更新, 安装 or 更新 fetch the signed index or a plug-in package from the public
`finalseries/FinalTools-plugins` repository's releases, with the same name-and-version header and nothing else; a
plug-in is installed only when its package's size and SHA-256 are the index's and its manifest says what the store
showed. 设置 → 常规 → 允许连接插件商店 (on by default) off means the store makes no request at all. A development build
and a test build never contact it. Installed plug-ins live under `%LOCALAPPDATA%\FinalTools\launcher\plugins\<id>\`,
their settings in `plugins.json` beside `update.json`. Details in `docs/08-plugins/store.md`.

## Making a release

Needs Rust (as for any build), Inno Setup 7 (`winget install --id JRSoftware.InnoSetup.7 --exact`) and, to publish,
the GitHub CLI logged in as a maintainer. Set the version in `Cargo.toml`, commit, tag `v<version>` and push the tag,
then run

```
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\release.ps1
```

which builds offline from the lockfile, runs the non-desktop tests, builds `target\installer\FinalTools-<version>-Setup.exe`
and `SHA256SUMS.txt`, writes and signs `FinalTools-update.json` (the release signing key is read from the maintainer's
1Password with one `op read`; `-SkipSign` for a dry run without it), and prints the publish command. Publishing is a
separate, explicit step: `scripts\release.ps1 -Publish -Notes <release notes file>`, which uploads all three files.
Details in `docs/05-installer/design.md` and `docs/06-update/design.md`.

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
