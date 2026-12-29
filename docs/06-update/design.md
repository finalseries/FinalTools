# Updates (PR B)

Implementation notes for the two new crates `ft-update-core` and `ft-update-win`, the app module
`crates/ft-launcher-win/src/app/update.rs`, the two switches on 常规, the status and buttons on 关于, the signed
manifest and the release script's signing step. The owner's decisions of 2026-12-18 (recorded outside the
repository): specs/04's REQ-436 and SAFE-407 ("no update check") are overridden for the update module alone, which
goes online only to `github.com/finalseries/FinalTools`; 自动检查更新 is on by default; decision 20 (which replaced
decision 6): an installed copy downloads and verifies a found release in the background, 重新启动以更新 on 关于
installs it at once. Decision 21 (2026-12-19) adds idle installation to the same default-on switch as exit and
next-start installation. The startup entry is never re-pointed and no Run or RunOnce value is written
anywhere; the channel is a signed manifest; the signing key is ECDSA P-256 whose private half lives in the owner's
1Password; the update's state lives in `update.json`, outside the preferences and the backup; the owner alone
publishes. `specs/` is unchanged.

## What is where

| Piece | Where | Notes |
|---|---|---|
| Versions, manifest, record, texts, the policy | `crates/ft-update-core` | Pure Rust, `#![forbid(unsafe_code)]`, no I/O but the file formats. `policy::Updater` is the one state machine: fed seconds and answered with `Step`s. |
| The one request, SHA-256, the signature, the installer start | `crates/ft-update-win` | WinHTTP (`Win32_Networking_WinHttp`) and CNG (`Win32_Security_Cryptography`), the two features decision 13 approved (`Win32_Foundation` was dropped on 2026-12-18: nothing in the crate named it). The only code of FinalTools that reaches a network: the update's requests, and since 08-plugins a plug-in's (`http::plugin_request`, a function of its own; the update's are unchanged) to the `https` hosts its manifest lists. |
| The clock, the threads, the steps, the exit, the start, the pages' hooks | `crates/ft-launcher-win/src/app/update.rs` | A timer a minute (`UPDATE_TIMER`) and one tick at start, `WM_UPDATE` from the worker threads, `update.json` in the data folder, `at_exit`, `session_ending`, `pending_at_start`. |
| The switches | `crates/ft-launcher-win/src/centre/general.rs` (常规) | 自动检查更新 and 自动安装更新（闲置或退出时） retain their defaults and saved keys, including `install_on_exit`. |
| The status and buttons | `crates/ft-launcher-win/src/centre/more.rs` (the 关于 page) | The 关于 line "本程序不联网…" is now `text::ABOUT_NOTE`; under it the status line, 检查更新, 重新启动以更新 and 打开下载页面, each shown as the policy's `Status` says. |
| The version | `src/main.rs` → `Options.update.version` | The program's `CARGO_PKG_VERSION`. 关于 and the diagnostics used to read the library's own (`0.0.0`); they now read the handed-over one. |
| The public key | `crates/ft-update-core/src/key.rs` | `PUBLIC_KEY` (64 bytes, X‖Y) and `PUBLIC_KEY_HEX`, the same key; a test checks they agree. |
| The manifest | `releases/latest/download/FinalTools-update.json` | `{"v":1,"version","file","size","sha256","sig"}`; the signed line is `v1\n<version>\n<file>\n<size>\n<sha256>\n`. |
| The installer's `/NOSTART=1` | `installer/FinalTools.iss` | The `[Run]` entry has `Check: not NoStart`; `NoStart` reads `{param:NOSTART|0}`. An update installed as FinalTools exits passes it, so the new version is not started behind the person's 退出. |
| The release script | `scripts/release.ps1` | Step 8 writes and signs the manifest (below); `-SkipSign` for a dry run, refused with `-Publish`. |

## The rules (the review of PR B; `policy.rs` keeps them, `rules_1_to_5_hold_over_random_event_sequences` proves them)

1. **No request without consent.** A step that reaches the network (a check, a download) is given only while
   自动检查更新 is on, or as the direct answer to 检查更新 or 重新启动以更新 in this run. With the switch off nothing
   follows on its own: no check, no download, no retry; a result that still comes back is recorded and shown. The
   background download needs 自动检查更新 and an installed copy. Automatic installs require 自动安装更新（闲置或退出时）.
   Tests: `rule_1_with_the_switch_off_no_step_reaches_the_network`,
   `rule_1_a_manual_check_with_the_switch_off_downloads_nothing_on_its_own`.
2. **Never the real server outside a release.** A development build (03's gate, so every `cargo run`) and a test build
   without `update-test.txt` are `Place::Development`: no step reaches the network, 检查更新 and 重新启动以更新 are not
   shown, the page is offered. A test build reaches only the loopback address its file names; any other address in
   the file is refused. Test: `rule_2_a_development_build_reaches_nothing_even_when_asked`.
3. **Saved and live state agree.** A switch's record (`Updater::record_with`) is written before the policy takes the
   switch (`set_switches`); a write that fails changes nothing and the 常规 line says so. Every other change of the
   record comes with a `Save` step, and a write that fails is said before the 关于 line until one succeeds. Test:
   `rule_3_the_record_to_save_is_known_before_the_switch_takes_effect`.
4. **Always a way forward.** 检查更新 works from every state that is not under way, a downloaded file waiting
   included (the check holds the file and comes back to it unless a newer release is found). At start, a stored
   result, held-back version, notice or waiting installer that is not newer than the running version is dropped; a
   newer stored result is shown as "上次检查发现新版本 …，点击「检查更新」确认" with the page, never with a button that
   is not there. Retries on their own are bounded: a cut download is tried again after an hour (a check on its own meanwhile does
   not shorten that), at most 3 times per version and run, then the version is held back until 检查更新 (关于 says 多次下载更新失败); a start begins by
   installing the waiting file at most 2 times, then the file returns to Ready. An installer that
   did not close FinalTools is said and not started again on its own. A manifest naming a version no newer than the
   running one is "up to date"; one that did not verify is remembered and not downloaded again on its own. Tests:
   `rule_4_after_an_upgrade_the_stored_result_is_dropped_at_start`,
   `rule_4_ready_allows_a_recheck_and_a_cached_result_offers_the_check_and_the_page`,
   `rule_4_automatic_retries_are_bounded`, `a_waiting_file_is_installed_at_the_next_start_or_resumed`.
5. **Install while idle or on request.** In Ready, `idle::Schedule` draws a uniform delay of 0–1800 seconds
   using rejection sampling. The separate `IDLE_TIMER` checks at the deadline and every five seconds after.
   A failed input query blocks installation. Elapsed input time uses wrapping subtraction of Windows ticks.
   Installation needs five minutes without session input, no visible window, no pending action or plug-in work
   and no screenshot helper control window. It uses the button's `Step::Install` and the verified file.
   The user's 退出 uses `Step::InstallAtExit` instead. Neither runs while Windows ends the session.

## The flow

1. Start, before any window (`pending_at_start`): when `update.json` names a waiting installer (`pending`), this is
   an installed copy, automatic installation is on and fewer than 2 starts have begun with it, the file in `updates` is checked against the
   manifest's size and SHA-256; when whole, the start count is written, the installer is started with the silent
   command line (below) and this process ends; the installer starts the new version. Otherwise the start goes on.
   While that installer runs, any other start of the older version ends at once: it neither starts a second
   installer nor stays in the way of the files. The mark is a named mutex that only the installer's process holds
   (`instance::begin_install`, `Installing::hand_to`), so it goes with the installer, whether it succeeds or not. The new version goes on:
   to it the record holds no newer installer. An install as FinalTools exits is not marked, since that installer
   starts nothing.
2. Start: `update.json` is read (a file that does not decode logs and takes the defaults; what is not newer than this
   version is dropped), stale `.part` files in `updates` are removed, the copy is placed (`policy::place`: a
   development build is `Development`; installed only when the executable is
   `%LOCALAPPDATA%\Programs\FinalTools\finaltools.exe` and no `--data-dir` was given), a waiting file that is still
   whole makes the run Ready again (otherwise the record forgets it), the timer starts and one tick runs now.
3. Every tick the policy gets the time and the uptime. A check is due with 自动检查更新 on at start and then when
   the last check is an hour old or there was none (the owner's, 2026-12-29; six hours before). The minimum version is in
   the same manifest, so it is as fresh. Off means no step that reaches the network, ever.
4. A check is one `GET` of the manifest on a thread of its own (`WinHttpOpen` with `WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY`;
   a loopback host, which only tests use, gets `WINHTTP_ACCESS_TYPE_NO_PROXY`: `localhost` or a literal loopback
   address, `127.0.0.0/8` or `::1`, compared as an address, so a name such as `127.example.com` goes through the
   proxy), with `User-Agent: FinalTools/<version>`
   and nothing else of the person. 15 s timeouts, 64 KiB body limit. The status decides first: `404` is "no
   release"; another status than `200` is said with its number and its body is never read; only a `200`'s body is
   read, and one that does not decode or does not verify is 更新信息无法验证 and the version it names is held back; a
   manifest naming a version no newer than the running one is 已是最新版本.
5. A found update: an installed copy with 自动检查更新 on downloads it at once (关于 says 将在后台自动下载); with the
   switch off 关于 offers 重新启动以更新, which downloads and then installs; any other copy is told once in a notice
   that points at 关于 (the version told is in `update.json`, so a restart does not tell again) and offered the page.
6. The download: `GET` of `releases/download/v<version>/FinalTools-<version>-Setup.exe` streamed to
   `<data>\updates\<name>.part` with the exact size the manifest says, then SHA-256 (`BCryptHash`) against the
   manifest, then renamed. A wrong hash deletes the file and holds that version back; a cut download is tried again
   an hour later, three times at most (rule 4). A file already there with the right size and hash is taken as it is.
   A verified file is written to `update.json` as `pending` with its manifest, the person is told once
   (新版本 … 已下载) and 关于 says 等待闲置或退出时自动安装。点击「重新启动以更新」立即安装。 With automatic installation off,
   only the button installs. At exit a transfer under way is stopped (a flag the thread reads before every chunk, two
   seconds' grace) and the partial file removed.
7. The install. 重新启动以更新, or 立即更新 in the input window: the installer starts with `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART
   /LOG=<data>\updates\install.log`; it closes FinalTools itself (its `[Code]` posts `WM_CLOSE`) and starts the new
   version at its end (decision 15). An installer that has not closed the program within 3 minutes counts as failed,
   关于 says so, and the file waits. 退出 (the tray) with automatic installation on uses the same command line plus
   `/NOSTART=1`, started as FinalTools exits, so the install happens behind the exit and the new version is not
   started. A success clears the text of an earlier failure.
8. The session ending. On `WM_QUERYENDSESSION` FinalTools returns `TRUE` ("Applications should respect the user's
   intentions and return TRUE", Microsoft Learn, WM_QUERYENDSESSION, read 2026-12-18) and on `WM_ENDSESSION` it
   writes what waits and returns zero; the page says "the session can end any time after all applications have
   returned from processing this message" and "Applications that have unsaved data could save the data to a
   temporary location and restore it the next time the application starts" (WM_ENDSESSION, the same day). So no
   installer is started once either message was seen: the file stays in `update.json` as `pending` and the next
   start installs it before anything else (step 1), then the new version starts. No Run or RunOnce value is written
   for that; `src/gate.rs`'s tripwire still allows startup writes in `autostart.rs` alone.
9. The window after it. When the person started the install (重新启动以更新, 立即更新), `update-show.txt`
   in the data folder names the version and the time before the installer starts. The new version removes the file at its
   start, whatever it says, and shows the input window if it names this version and is at most 15 minutes old. An install
   on its own (idle, at exit, at the next start) marks the file `unasked`: nothing comes up then, and the first input window
   the person calls up says it, however late ("In the input window", below).
10. Every change of the record is written to `update.json` whole (a temporary file renamed over it).

## In the input window

立即更新 (2026-12-28, the owner's; `app/renew.rs`, drawn by `ft-ui`'s `footer.rs`) stands in the bar at the bottom of the
input window, right of the mark, while there is an update that a press can bring in: a release the policy has found, is
fetching unasked or holds ready in an installed copy (`Updater::bar`), or plug-ins that 全部更新 would update
(`docs/08-plugins/store.md`, section 5). It says 更新 for plug-ins alone and 更新并重启 where the program is among it, and beside
that what there is: the version, how many plug-ins, or both. It is not there while a check (in an installed copy) or a step of the store is under way,
in a confirm step, under a plug-in's panel, or while the bar has something else to say. A plug-in whose update the person
confirms on its own (one that starts to run all the time or does more with a service, or a folder put there by hand) does not
bring it up.

One press brings in all of it. The plug-ins go first, as with 全部更新, and need no restart. Then the program, as with
重新启动以更新: fetched if it is not here, checked, installed, and started again. A release that was on its way unasked is not
fetched twice: the person's press takes it over (`Updater::install_asked`), and it is installed as soon as it is here; if it is
cut it still counts as one of the three tries on their own (rule 4). The program is updated only where the button named that very
version, and the same goes for each plug-in: what is found meanwhile is offered afterwards, and 重试 asks for no more than the first
press did. The rules above hold: the button is one more place to give
the answer rule 1 asks for.

The look (the owner's choice of the same day) is one outline, like that of a key in the bar, which stays while what is in it
changes: a sign, then a ring, then a check. One ring fills over all that the press brings in, by bytes: the packages as they
come and the program's `.part` file. It goes only forwards and takes a third of a second at least. While the program restarts it
turns. What comes to nothing is said there too, for six seconds, 更新失败 with why under a resting pointer, and a press tries
again, except while a check or a step of the store is under way; where the window is not up, or something goes on or did come in, a notice says it.

Once it is in, the input window says so: 已更新到 0.14.0, or the plug-in's name and version, or how many, for seven seconds from the
first frame that shows it. The check is drawn, a light runs along the bar's edge and the window's edge shines in the accent, once,
for a second and a half, over no text (`input_window/fresh.rs`). Where Windows is told not to animate, and under high contrast,
only the edge shines. For the program that is the window the new version shows at its start (step 9 above), so also after
重新启动以更新. After plug-ins the window comes up if it is hidden.

A window that comes up by itself does not take the foreground or the keyboard, for the person may be typing elsewhere, and takes
in nothing that was copied. It goes again when its words are gone, unless the person has clicked it, called it or moved the pointer
onto it. It does not come up where a summon would be refused (a full-screen program), or while the history or a question of ours
is up; then the next showing within ten minutes tells it. 全部更新 pressed on the pages shows none of this.

What came in on its own (2026-12-29, the owner's; before that it was not said here, and a button the person had seen was gone
without a word): no window comes up and nothing shines. The next input window says it where the button was, for the same seven
seconds and however late: 「Roon」已自动更新到 0.11.2, or how many plug-ins, or the program's version, or both. A window that goes within
two seconds leaves it to the next one. It stands before an offer meanwhile, but not before an update that is under way or has
failed, nor in a confirm step, under a plug-in's panel, or while the bar has something else to say. A plug-in that has gone or changed since is not named. That of plug-ins is kept
in memory alone: a restart before the window was up forgets it, and the 插件 pages say it no longer either.

## The signature

`scripts/release.ps1 -MinimumVersion X.Y.Z` optionally adds `minimum_version` and `minimum_sig`.
The latter signs the original v1 bytes followed by `minimum_version=X.Y.Z\n`, using the same key.
Existing clients ignore unknown JSON fields and still verify the unchanged v1 line with `sig`.
New clients require both fields together and verify both signatures. Running below that minimum skips only
the random delay. The idle checks and automatic installation switch still apply. The verified minimum
is cached next to the pending installer in `update.json`, so a resumed file retains the exemption.

ECDSA P-256 over SHA-256 of the signing line. The app imports the public key as a `BCRYPT_ECCPUBLIC_BLOB` (magic
`BCRYPT_ECDSA_PUBLIC_P256_MAGIC`, `cbKey` 32, then X and Y, "unsigned integers encoded in big-endian format", the
BCRYPT_ECCKEY_BLOB page) and calls `BCryptVerifySignature` with the 64-byte r‖s signature and no padding ("When
dwFlags is 0, this parameter must be NULL"). `base64` and `hex` are decoded strictly (canonical padding, zero pad
bits). The script reads the PKCS#8 private key from 1Password with one `op read` (by the
read-only service account where the machine has it, since 2026-12-29, else by the owner), imports it with
`CngKey.Import(..., Pkcs8PrivateBlob)` (a key name is not given, so the key is not persisted: "If a name is not
provided, the key will not be persisted", CngKey.Create's page), exports its public blob and compares X‖Y with
`PUBLIC_KEY_HEX`, stopping on any difference, then signs with `ECDsaCng.SignData` ("hashing the input data using the
HashAlgorithm property, and then signing the result"; the default algorithm is Sha256), checks the signature is 64
bytes and verifies it, and clears the key bytes. Losing the 1Password item means a new key in the next installer
and a manual download for older installs, which then show 更新信息无法验证 with the page.

## The installer's part

`installer/FinalTools.iss`: the `[Run]` entry that starts FinalTools at the end keeps `nowait postinstall` (the
wizard shows it as a checked box; a silent run executes it, no `skipifsilent`) and gains `Check: not NoStart`.
`NoStart` is `ExpandConstant('{param:NOSTART|0}') = '1'`: "{param:ParamName|DefaultValue}" "Embeds a command-line
parameter value" (the Inno Setup 7 help, Constants); a `Check` parameter takes "boolean expressions" and "If a check
function (or the boolean expression) returns True, the entry is processed otherwise it's skipped" (Check Parameters).
`tests/installer.rs` and `tests/update_install.rs` build the `/DTEST` variant, which has no `[Run]` section at all.

## Tests

- `ft-update-core`: versions, hex and base64, the manifest's shape (and a release back into its manifest), the
  record's file, the texts, the key, the command lines, and the policy (36 tests in the crate): the check at start
  and every hour, the background download, the install on the button, at exit and at the next start, a version
  that did not verify or hash is not retried on its own, a cut download waits an hour, the install timeout, 检查更新 as
  a retry, a restart that does not announce again, a retry that clears the old failure; the five rules as named tests
  (listed above) and `rules_1_to_5_hold_over_random_event_sequences`: 2000 random sequences of 60 events each (ticks,
  every check outcome, every download result, installer starts, switch changes with failing writes, the two
  buttons, exits and restarts from the saved record in any place with the file whole or not), the rules asserted
  after every event.
- `ft-update-win` (the desktop lock, as for every `ft-*-win` crate): SHA-256 vectors, a key pair made in the test
  signs and verifies (and nothing else verifies), and `tests/local_server.rs`: a `TcpListener` on 127.0.0.1 serves
  a signed manifest, a redirect, 404, 429, 500, an oversize body, a half manifest, a cut connection; the request
  names the program and nothing else; a `500` with a large body and a manifest under a `503` are their status; the
  download is kept only when whole and matching, a damaged file on disk is fetched again, a cancelled download makes
  no request and leaves nothing, and stale partials go.
- `tests/desktop/update.rs` (u01 to u06): the real launcher against a server of the test's own, pointed at by
  `update-test.txt` in the data folder (a test build reads it at start; a normal build never does; it may also say
  `fast`, the waits in seconds, and `installed`): the check at start, the pages and the file, one manual check and
  its headers, the download page handed to the browser seam; a check on its own tells once and off means no request;
  an installed copy downloads in the background, starts nothing while running, records the silent start on the
  button, gives up after the install wait and records the `/NOSTART=1` start at 退出; a foreign signature, a wrong
  hash and no release each say so; without the file a test build reaches nothing, says so, and offers the real page;
  a waiting installer is installed at the next start, at most twice, and not at an exit with the switch off. Since
  the management centre (2026-12-18) the tests read the centre's state lines; they are kept but were not run again
  in the GPUI clean-up (`docs/07-gpui/design.md`, section 6).
- `tests/update_install.rs`: the `/DTEST` installer run with exactly `installer::args`, into a temporary folder,
  writes its log where the update looks for it; then a silent uninstall.
- `src/gate.rs`'s scans still pass: no registry function, no Run key path, no new inclusion, the writer's module as
  it was.

## By hand (what no test can do)

1. With a release published, 关于 → 检查更新 against GitHub: 已是最新版本 for the current version.
2. Publish the next patch, start FinalTools or press 检查更新: the download in the background, the notice, then
   重新启动以更新 (the silent install, the new version started) or 退出 (the install behind the exit, nothing
   started) or a sign-out with the file waiting (the install at the next start, then the new version); the log in
   `%LOCALAPPDATA%\FinalTools\launcher\updates\install.log`.
3. `scripts/release.ps1` reads the key from 1Password once (the owner is asked only where there is no service
   account); a key.rs that does not match stops it before anything is signed.
