<div align="center">

<!-- block:hero · logo -->
<img src="assets/brand/app-icon.svg" alt="FinalTools icon" width="128">

# FinalTools

**A native Windows utility in Rust: app launcher, clipboard history, screenshots and extensions, each one shortcut or a few letters away.**

[Download][latest] · [Features][features] · [Updates and privacy][privacy] · [Report a bug][issues] · [Discord][discord]

<!-- block:badges · service -->
[![Latest release][release-badge]][latest]
[![Downloads][downloads-badge]][releases]
[![Cleanroom checks][ci-badge]][ci-url]

</div>

<!-- block:callouts · preview -->
> [!IMPORTANT]
> **FinalTools is very new and changing quickly.** Expect rough edges, and expect things to change between versions.
> If something breaks or could work better, please [open an issue][new-issue] or post a screenshot on [Discord][discord]. Every report helps improve it. Thank you.

<!-- block:demo · light and dark pair -->
<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/clipboard-history-dark.svg">
  <img src="docs/images/clipboard-history-light.svg" alt="The clipboard history window: a searchable list of copied texts, pictures and files on the left, a preview of the selected one on the right" width="760">
</picture>

<sub>Clipboard history with sample data.</sub>

</div>

<!-- block:features -->
## Features

| Feature | What it does | How to open it |
| --- | --- | --- |
| Launcher | Finds local apps, files and folders by name, English initials, pinyin or pinyin initials, and ranks what you use most higher | <kbd>Alt</kbd>+<kbd>Space</kbd> |
| Actions | Lock, sleep, restart or shut down, open a URL or a path, work out a sum such as `128*1.13`, keep a window on top of the others, search the web | Type in the launcher |
| Clipboard history | Keeps copied text, pictures and files, with search, pinning and a preview; skips what an app marks as private | <kbd>Alt</kbd>+<kbd>Shift</kbd>+<kbd>V</kbd> |
| Screenshots | Captures a region, a window or a detected box, with arrows, text, mosaic, blur and editable layers; or a long picture of a page while you scroll it | <kbd>Ctrl</kbd>+<kbd>1</kbd>, or type `Screenshot` in the launcher |
| Pins and text recognition | Pins a picture on top of the screen, and reads text with the recognition built into Windows | From the screenshot toolbar |
| Extensions | Adds small tools from a reviewed, signed store. An extension is a program that runs as you and can reach your files, your network and your other programs, so install only the ones you trust | Extensions → Store in the Management Center |

Click the logo in the launcher to open the Management Center; the gear at its bottom left opens the settings. Every shortcut can be changed there: the launcher and clipboard history ones under Settings → Shortcuts, the screenshot one under Settings → Screenshots & Pins, and those of single commands in the Management Center under Apps & Actions. It is <kbd>Shift</kbd>+<kbd>Alt</kbd>+<kbd>S</kbd> instead of <kbd>Ctrl</kbd>+<kbd>1</kbd> while FinalTools is the default screenshot app in Windows.
The interface is in English and Simplified Chinese. It follows the language of Windows; you can choose another in the installer or under Settings → General. Menu names in this README are those of the English interface.
The windows follow the system's light, dark and high-contrast themes.

## Quickstart

<!-- block:quickstart · installer -->
Requires Windows 10 or 11, 64-bit (x64). No administrator rights are needed.

1. Download `FinalTools-<version>-Setup.exe` from the [latest release][latest] and run it.
2. Choose the language and the extensions to install with it, and check the shortcuts and the default screenshot app in Windows; you can skip all of it.
3. Choose **Open FinalTools**. Press <kbd>Alt</kbd>+<kbd>Space</kbd> and type the name of an app.

> [!WARNING]
> The installer is not code-signed, so SmartScreen warns about it. Compare its SHA-256 with `SHA256SUMS.txt` from the same release, then choose **More info** → **Run anyway**.

<details>
<summary>Silent install, file locations and uninstalling</summary>

- Silent install: `FinalTools-<version>-Setup.exe /VERYSILENT /NORESTART`
- Program: `%LOCALAPPDATA%\Programs\FinalTools`, for the current user only
- Settings, history and extensions: `%LOCALAPPDATA%\FinalTools\launcher`
- Uninstall from Apps & features. It asks whether to keep your data, and keeps it by default.

</details>

## Updates and privacy

FinalTools works in full without an account. By itself it goes online in two places, and each has a switch under Settings → General. Those requests carry the program's name and version and nothing else about you.

| Connection | When | Switch (on by default) |
| --- | --- | --- |
| Updates, from this repository's releases | At start and every hour | Automatically check for updates |
| Extension store, from [FinalTools-plugins][plugins] | Only when you open the Management Center, which starts on the store, or go to the store or your extensions there; when you refresh the store, or check for, install or update an extension; at a start, for extensions you chose in the installer; and, while an extension from the store is installed and Automatically update extensions is on, after a start and every hour | Allow connections to the Extension Store |

If you choose to sign in, FinalTools also connects to yohaneowo.com. You sign in and allow it in your browser; the program never sees a password. It sends this computer's name, so you can tell which sign-in you are allowing, and reads your name and picture, again now and then when you open the window. Your settings, history and extensions stay on this computer. An extension that sends files with your account has to ask you first: it gets a pass that ends within an hour, never your sign-in, name or picture, and you can remove its access on the Account page. The files you send with it go to yohaneowo.com. The sign-in is kept encrypted for your Windows account until you sign out, here or in the site's account settings.

An extension you install is a program of its own and can connect wherever it wants. One made to run in the background starts with FinalTools; you can turn that off, or end it, under Extensions → My Extensions.

An installed copy downloads a new version in the background and verifies it against a signed manifest. It installs when the computer has been idle for five minutes with no FinalTools window open, or when you exit.
To decide yourself, turn off "Automatically install updates (when idle or when you quit)" and use "Restart to Update" under Settings → About, or the update button at the bottom left of the search window. That button also updates your extensions. The full rules are in the [update design][update-design] and the [store design][store-design].

## Build from source

Requires Rust 1.100 or later with the MSVC toolchain. The screenshot tool and the file search are programs of their own, so build all three:

```powershell
cargo build --release --locked -p finaltools --bin finaltools
cargo build --release --locked -p ft-screenshot --bin ft-screenshot
cargo build --release --locked -p ft-files --bin ft-files
```

All of them are written to `target\release`. A copy you build yourself never updates itself.

### Testing in local worktrees

For trusted branches in the same clone, [cargo-local.ps1](scripts/cargo-local.ps1) reuses compiled dependencies between worktrees. Run it from PowerShell with one or more package names.

```powershell
.\scripts\cargo-local.ps1 check ft-ui
.\scripts\cargo-local.ps1 test ft-screenshot ft-shot-core
.\scripts\cargo-local.ps1 clippy ft-clip-core
```

For shorter logs in an agent session, add `-Quiet`. It passes `--quiet` to Cargo even when the shared cache is busy. The test harness prints dots for passing tests and keeps failure details and the result summary. Omit the switch to see individual test names and build progress.

```powershell
.\scripts\cargo-local.ps1 -Quiet test ft-actions-core
```

The first run builds into `ft-local-cache-v1` under the common Git directory. Switching worktrees rebuilds workspace crates so the tests use the current checkout. If another run holds the cache, the script uses ordinary Cargo. All three commands use `--locked`. Use Cargo directly for custom flags or profiles.

## Where things live

| You want to | Go to |
| --- | --- |
| Read what each module must do | [specs/][specs] |
| Read how it is built | [docs/][docs] |
| Write a plug-in | [Plug-in design][plugin-design] and the [echo example][echo] |
| Make a release | [docs/releasing.md][releasing] |
| Work on the code, as a person or an agent | [AGENTS.md][agents] |
| Replay agent failures and compare tooling changes | [Agent evaluation guide][agent-eval] |

## How this repository is built

The code is written from the specifications in [specs/][specs], this repository and the dependencies in the lockfile. Questions the specifications leave open are recorded in [specs/GAPS.md][gaps].
Every pull request into `main` runs the `tests` job, and `cleanroom-diff`, `cleanroom-deps` and `redline-guard` from [cleanroom-ai][cleanroom]. `redline-guard` holds changes to sensitive files until the owner approves them. The policy of these three is in [.github/cleanroom/][cleanroom-policy], and the dependency license policy is in [deny.toml][deny].

## License

Licensed under the [Apache License, Version 2.0][apache]. Redistributions keep the attribution in [NOTICE][notice].

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be licensed as above, without any additional terms or conditions.

<!-- Reference links: every Markdown link URL in this file is declared once, here. -->
[features]: #features
[privacy]: #updates-and-privacy
[latest]: https://github.com/finalseries/FinalTools/releases/latest
[releases]: https://github.com/finalseries/FinalTools/releases
[issues]: https://github.com/finalseries/FinalTools/issues
[new-issue]: https://github.com/finalseries/FinalTools/issues/new
[discord]: https://discord.gg/HBupZNBK5g
[plugins]: https://github.com/finalseries/FinalTools-plugins
[cleanroom]: https://github.com/finalseries/cleanroom-ai
[release-badge]: https://img.shields.io/github/v/release/finalseries/FinalTools
[downloads-badge]: https://img.shields.io/github/downloads/finalseries/FinalTools/total
[ci-badge]: https://github.com/finalseries/FinalTools/actions/workflows/cleanroom-gate.yml/badge.svg
[ci-url]: https://github.com/finalseries/FinalTools/actions/workflows/cleanroom-gate.yml
[update-design]: docs/06-update/design.md
[store-design]: docs/08-plugins/store.md
[plugin-design]: docs/08-plugins/design.md
[echo]: examples/plugins/echo/
[releasing]: docs/releasing.md
[specs]: specs/
[gaps]: specs/GAPS.md
[docs]: docs/
[agents]: AGENTS.md
[agent-eval]: tools/agent-eval/README.md
[cleanroom-policy]: .github/cleanroom/
[deny]: deny.toml
[apache]: LICENSE-APACHE
[notice]: NOTICE
