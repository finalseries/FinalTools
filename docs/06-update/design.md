# Updates (PR B)

Implementation notes for the two new crates `ft-update-core` and `ft-update-win`, the app module
`crates/ft-launcher-win/src/app/update.rs`, the two switches on 常规, the status and buttons on 关于, the signed
manifest and the release script's signing step. The owner's decisions of 2026-12-18 (recorded outside the
repository): specs/04's REQ-436 and SAFE-407 ("no update check") are overridden for the update module alone, which
goes online only to `github.com/finalseries/FinalTools`; 自动检查更新 is on by default; a found update is only
reported unless 发现新版本时自动安装 is switched on; the startup entry is never re-pointed; the channel is a signed
manifest; the signing key is ECDSA P-256 whose private half lives in the owner's 1Password; the update's state lives
in `update.json`, outside the preferences and the backup; the owner alone publishes. `specs/` is unchanged.

## What is where

| Piece | Where | Notes |
|---|---|---|
| Versions, manifest, record, texts, the policy | `crates/ft-update-core` | Pure Rust, `#![forbid(unsafe_code)]`, no I/O but the file formats. `policy::Updater` is the one state machine: fed seconds and answered with `Step`s. |
| The one request, SHA-256, the signature, the installer start | `crates/ft-update-win` | WinHTTP (`Win32_Networking_WinHttp`) and CNG (`Win32_Security_Cryptography`), the two features decision 13 approved, plus `Win32_Foundation` as every Windows crate here. The only code of FinalTools that reaches a network. |
| The clock, the threads, the steps, the pages' hooks | `crates/ft-launcher-win/src/app/update.rs` | A timer a minute (`UPDATE_TIMER`), `WM_UPDATE` from the worker threads, `update.json` in the data folder. |
| The switches | `crates/ft-launcher-win/src/settings/general.rs` | 自动检查更新, 发现新版本时自动安装, a note on what a check does, a line for a refused click; through `UpdateHooks` of their own, so `GeneralNow` and the window's own tests are untouched. |
| The status and buttons | `crates/ft-launcher-win/src/settings/more.rs` | The 关于 line "本程序不联网…" is now `text::ABOUT_NOTE`; under it the status line, 检查更新, 立即安装 and 打开下载页面, each shown as the policy's `Status` says. |
| The version | `src/main.rs` → `Options.update.version` | The program's `CARGO_PKG_VERSION`. 关于 and the diagnostics used to read the library's own (`0.0.0`); they now read the handed-over one. |
| The public key | `crates/ft-update-core/src/key.rs` | `PUBLIC_KEY` (64 bytes, X‖Y) and `PUBLIC_KEY_HEX`, the same key; a test checks they agree. |
| The manifest | `releases/latest/download/FinalTools-update.json` | `{"v":1,"version","file","size","sha256","sig"}`; the signed line is `v1\n<version>\n<file>\n<size>\n<sha256>\n`. |
| The release script | `scripts/release.ps1` | Step 8 writes and signs the manifest (below); `-SkipSign` for a dry run, refused with `-Publish`. |

## The flow

1. Start: `update.json` is read (a file that does not decode logs and takes the defaults), the copy is placed
   (`policy::place`: installed only when the executable is `%LOCALAPPDATA%\Programs\FinalTools\finaltools.exe`,
   03's gate finds no development build, and no `--data-dir` was given), and the timer starts.
2. Every tick the policy gets the time, the uptime, the idle time and whether FinalTools is in use. A check is due
   with 自动检查更新 on, 3 minutes after start, when the last check is older than a day or there was none, then once
   a day. Off means no step that reaches the network, ever.
3. A check is one `GET` of the manifest on a thread of its own (`WinHttpOpen` with `WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY`;
   a loopback host, which only tests use, gets `WINHTTP_ACCESS_TYPE_NO_PROXY`), with `User-Agent: FinalTools/<version>`
   and nothing else of the person. 15 s timeouts, 64 KiB body limit. `404` is "no release"; another status is said
   with its number; a body that does not decode or does not verify is 更新信息无法验证 and the version it names is
   held back; a manifest naming a version no newer than the running one is 已是最新版本.
4. A found update: automatic checks tell once per version in a notice that points at 关于; 关于 shows 发现新版本 with
   立即安装 (an installed copy) or the download page (any other copy). With 发现新版本时自动安装 on, an installed copy
   downloads at once.
5. The download: `GET` of `releases/download/v<version>/FinalTools-<version>-Setup.exe` streamed to
   `<data>\updates\<name>.part` with the exact size the manifest says, then SHA-256 (`BCryptHash`) against the
   manifest, then renamed. A wrong hash deletes the file and holds that version back; a cut download is tried again
   an hour later. A file already there with the right size and hash is taken as it is.
6. The install: automatic only when FinalTools is not in use (no surface shown, no settings window, no menu, prompt
   or dialog, no action running) and the person has been idle 2 minutes (`GetLastInputInfo` against
   `GetMessageTime`); 立即安装 right away. The installer starts with `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART
   /LOG=<data>\updates\install.log`; it closes FinalTools itself (its `[Code]` posts `WM_CLOSE`) and starts the new
   version at its end (decision 15). An installer that has not closed the program within 3 minutes counts as failed
   and 关于 says so.
7. Every change of the record is written to `update.json` whole (a temporary file renamed over it).

## The signature

ECDSA P-256 over SHA-256 of the signing line. The app imports the public key as a `BCRYPT_ECCPUBLIC_BLOB` (magic
`BCRYPT_ECDSA_PUBLIC_P256_MAGIC`, `cbKey` 32, then X and Y, "unsigned integers encoded in big-endian format", the
BCRYPT_ECCKEY_BLOB page) and calls `BCryptVerifySignature` with the 64-byte r‖s signature and no padding ("When
dwFlags is 0, this parameter must be NULL"). `base64` and `hex` are decoded strictly (canonical padding, zero pad
bits). The script reads the PKCS#8 private key from 1Password with one `op read`, imports it with
`CngKey.Import(..., Pkcs8PrivateBlob)` (a key name is not given, so the key is not persisted: "If a name is not
provided, the key will not be persisted", CngKey.Create's page), exports its public blob and compares X‖Y with
`PUBLIC_KEY_HEX`, stopping on any difference, then signs with `ECDsaCng.SignData` ("hashing the input data using the
HashAlgorithm property, and then signing the result"; the default algorithm is Sha256), checks the signature is 64
bytes and verifies it, and clears the key bytes. Losing the 1Password item means a new key in the next installer
and a manual download for older installs, which then show 更新信息无法验证 with the page.

## Tests

- `ft-update-core`: versions, hex and base64, the manifest's shape, the record's file, the texts, and the policy:
  the day slot, deferral while in use, tell-only against install, a version that did not verify or hash is not
  retried on its own, a cut download waits an hour, the install timeout, 检查更新 as a retry.
- `ft-update-win` (the desktop lock, as for every `ft-*-win` crate): SHA-256 vectors, a key pair made in the test
  signs and verifies (and nothing else verifies), and `tests/local_server.rs`: a `TcpListener` on 127.0.0.1 serves
  a signed manifest, a redirect, 404, 429, 500, an oversize body, a half manifest, a cut connection; the request
  names the program and nothing else; the download is kept only when whole and matching, and a damaged file on disk
  is fetched again.
- `tests/desktop/update.rs` (u01 to u04): the real launcher against a server of the test's own, pointed at by
  `update-test.txt` in the data folder (a test build reads it at start; a normal build never does; it may also say
  `fast`, the waits in seconds, and `installed`): the pages and the file, one manual check and its headers, the
  download page handed to the browser seam; a check on its own tells once and off means no request; an installed
  copy with automatic install waits until the input window is hidden, records the silent start, and gives up after
  the install wait; a foreign signature, a wrong hash and no release each say so.
- `tests/update_install.rs`: the `/DTEST` installer run with exactly `installer::args`, into a temporary folder,
  writes its log where the update looks for it; then a silent uninstall.
- `src/gate.rs`'s scans still pass: no registry function, no Run key path, no new inclusion, the writer's module as
  it was.

## By hand (what no test can do)

1. With a release published, 关于 → 检查更新 against GitHub: 已是最新版本 for the current version.
2. Publish the next patch, wait for the daily check or press 检查更新: the notice, 立即安装, the silent install,
   the new version started; the log in `%LOCALAPPDATA%\FinalTools\launcher\updates\install.log`.
3. `scripts/release.ps1` prompts 1Password once; a key.rs that does not match stops it before anything is signed.
