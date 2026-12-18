# 08-plugins, pull request 2: the panel in the input window (2026-12-19)

The second pull request of the plug-in work (`design.md` is the first: the model crate). It draws a plug-in's
interface tree as a panel under the input row, in the result lines' place, and ties the plug-ins into the input
window: a typed keyword brings up the plug-in's row, Enter or a click opens the panel, the box becomes the plug-in's
input, Esc closes the panel and then the window. The WebAssembly host is the first pull request's and is not here;
until it is wired in, a plug-in written in Rust against the same protocol (the mock of the test builds) drives the
panel, so this pull request is tested and walked on its own.

## 1. Where things are

| Where | What |
| --- | --- |
| `ft-ui::plugin_panel` | The panel: every component drawn with GPUI in the person's theme, the keyboard, the drops, the state kept by id across trees, the wanted height |
| `ft-ui::input_window` | `Scene::panel` (a `PanelScene` draws the panel instead of the lines), `InputEvent::Panel`, the keys while a panel is open, the replay of a drag's first move |
| `ft-ui::picture` | `Picture::from_encoded`: PNG, JPEG, GIF, BMP and WebP (the kinds a plug-in may send), scaled down to 1,024 pixels a side |
| `ft-launcher-win::app::plugins` | The `Runtime` and `Instance` traits the host crate will implement, the plug-in rows and their selection against the session's picks, the open panel's state (dropped files and their ids, the pictures, the notice), the protocol's messages in both directions |
| `ft-launcher-win::app::plugins::mock` | The mock plug-in (`desktop-tests` and the unit tests): echoes its input, lists the files dropped on it and reads the first back, shows a preview, sends a picture of its own, closes itself |
| `ft-launcher-win::app::gui`, `app.rs` | The rows in the scene, the keys the plug-ins take before the session, the window's height for a panel, the close on hide, the state file's lines |

`ft-ui` and `ft-launcher-win` now depend on `ft-plugin-core` (path, in the workspace). `ft-ui`'s `image` dependency
names the five decoder features; GPUI enables every one of them already, so the lockfile does not move.

## 2. Drawing

The plug-in says what is there and what it says; the panel decides the rest.

| Component | Drawn as |
| --- | --- |
| `column`, `row` | A flex column with an 8 unit gap; a flex row, centred, where a text field, drop zone, list, progress bar or text stretches and a button keeps its width |
| `text` | `body` 15 px in the text colour, `title` 17 px semibold, `hint` 12 px in the secondary colour; line breaks are kept, long lines wrap |
| `button` | 30 units high, a hairline border, the label; the border takes the accent while it has the focus; disabled is drawn in the disabled colour and takes no click |
| `text_field` | The crate's own `text_field` (caret, selection, clipboard, undo, the input method) in a 30 unit bordered box, the value's length limit the model's |
| `drop_zone` | 88 units high, a dashed border, the label centred; the border takes the accent and the box the hover tint while files are dragged over it |
| `list` | Rows 44 units high like the result rows (an icon when any row has one, the title over the subtitle, the right-hand text, the row buttons), at most 6 rows tall and scrolling for the rest (`uniform_list`, so a thousand rows cost what six do); the selected row is filled with the accent while the list has the focus, and the chosen row button is outlined |
| `progress` | A 6 unit track in the placeholder colour with the accent filling `value` of it; with no value a third of the track sweeps across every 1.4 s |
| `picture` | 160 units high, scaled down to fit, the caption under it in the hint style; a placeholder box until the picture is there |
| `divider` | A hairline in the border colour |

The panel has a 12 unit margin, scrolls as a whole when the tree is taller than the window, and ends with a 24 unit
notice strip when the plug-in sent a `notify` (warnings and errors in the warning colour). Every component's box is
recorded as the frame is laid out (the headless tests click components by id through it).

**Height.** The window is sized by the host, so the panel asks for a height it can work out without laying anything
out: `plugin_panel::wanted_height` adds the components up by the sizes above (a text by its line breaks, a list by
its rows up to six). The app sizes the window to the input row plus that, within the placement's maximum height,
and the panel scrolls for whatever wraps longer than the estimate.

## 3. Keyboard and focus

The focus is GPUI's own. The input box, the enabled buttons, the text fields and the lists with rows are the stops,
in the tree's order, each control with a focus handle the panel keeps by its id. The input window takes every key
first (as it did before) and, while a panel is open:

- **Esc** goes to the host wherever the focus is; the host closes the panel.
- **Tab** and **Shift+Tab** move through the box and the controls round and round.
- **Down** and **Up** do the same from the box, a button or a text field; inside a list they move the selected row
  (and stop at the ends).
- **Left** and **Right** in a list choose between the row and its buttons; the chosen button is kept by its id, so
  a tree that reorders the row's buttons leaves the same one chosen (one that went makes the row the choice).
- **Enter** presses the focused button, submits the focused text field (`submitted` with its text), or takes the
  chosen row (`row_clicked`) or row button (`row_button`); in the input box it is told to the host, which does
  nothing with it while a panel is open. A focused control scrolled out of sight since it took the focus (by the
  wheel) is not pressed: Enter scrolls it back into sight first.
- Every other key belongs to the focused field: typing in a panel field reaches that field alone, and the box's
  own keys (Backspace on an empty box, the paste keys) act only while the box has the focus.
- During an input method's composition, in the box or in a panel field, none of these is taken (REQ-54 as before).

A click on a button, a row or a row button gives its control the focus too, so the keyboard carries on from where
the pointer was. A control the keyboard moves the focus to (Tab, Shift+Tab, the arrows, a list's row) is scrolled
into sight by the least amount, by where the last frame drew it, so a long panel always shows what has the focus.

**A new tree keeps the state.** A plug-in replaces its whole tree on every change, so the panel keeps by id what the
tree does not say: a text field's text and caret while the tree's `value` is the one it had before (a `value` that
changed replaces the text, caret at the end), a list's selected row and chosen button, the focused control, and the
panel's scroll offset. A focused control that is not in the new tree hands the focus back to the box. A panel that
closed leaves nothing behind.

## 4. Drops

`gpui_platform_windows` 0.3.0 registers an OLE drop target on every window (`RegisterDragDrop`, `IDropTarget` for
`CF_HDROP`), and GPUI turns the platform's drag into one of its own, so a `drop_zone` is a `div` with
`on_drop::<ExternalPaths>` and no new `windows` feature was needed. The zone keeps the paths whose extension (after
the last dot, compared without case) is in its `accept` list, every path when the list is empty, folders left out
first, then the first one alone when `multiple` is off, and tells the host `PanelEvent::Dropped { id, paths }`. The host gives each file its
`FileId`, reads its size, keeps the path, and sends the plug-in `dropped`, after checking the drop against the tree
on screen again (section 6); the window reads nothing about a file.

One thing GPUI does that had to be worked around: it counts no hitbox as hovered while the last input was a key, so
that keyboard navigation does not light up whatever is under the pointer; and an external drag never brings a real
mouse event (the drag source holds the mouse). After a typed keyword, nothing would take the drop. The input window
replays the drag's first made-up mouse move once, after the dispatch it came in, as a mouse move of its own, so the
pointer is the last input from then on and the zone lights up and takes the drop. The headless test drops right
after keystrokes.

## 5. The input window

- **Rows.** While no panel is open, the first typed word is compared with every plug-in's keywords (without case).
  A keyword the word begins puts the plug-in's row at the top of the result area, its name as the name and
  `插件 · <keyword>` under it with the typed part marked; the plug-in's icon where an entry's is. The plug-ins whose
  keyword the word equals come first, then the others, each group in the plug-ins' order (a stable sort: with
  `tinyimg` and `tiny` installed, `tiny` puts tiny's row first). A word that equals a keyword selects the first row,
  so Enter opens the panel; a word that only begins one leaves the session's first pick selected. At most three
  rows show (`plugins::MAX_ROWS`), and always one line fewer than the placement has, so the session keeps a line.
- **One visible range.** The rows take their lines from the session's: the app tells the session after every event
  how many lines the rows reserve (`Session::set_reserved_lines`, in `ft-launcher-core`), the session's own lines
  are the placement's less those, and it scrolls its selection inside them. A pick Enter opens is therefore always
  one the window draws. The arrow keys walk the rows and the session's picks as one column, round and round
  (`plugins::move_selection`, tested on its own); the session still owns its selection. A click on a row opens it
  (the press and the release on the same row, as for every line).
- **The rows' selection follows the box.** A text the program puts in the box (Esc clearing it, a showing with a
  kept text) tells no change from the box, so the app updates the rows' selection itself (`set_text`, the show); a
  selection is also only counted while its row shows. Shift+F10 or the menu key on a selected plug-in row opens no
  item menu (the session's pick under it is not the one shown).
- **Opening.** What followed the keyword on the line goes into the box and to the plug-in as its first `input`
  (`关键字 文字`). The chip shows the plug-in's name; every change of the box is sent as `input`, whole. The session
  is left as it was (it still holds the typed line, hidden under the panel).
- **Closing.** Esc, Backspace on the empty box (REQ-330's gesture, on the chip), the plug-in's own `close`, a fault
  of its, and the window's hide each close the panel: the plug-in is told `close` and dropped, the box is emptied,
  the session is told the empty text (so the next Esc hides the window, REQ-04 as before), and the window takes the
  lines' height again. Hiding (a deactivation, a launch, Esc on the empty box) closes the panel before the hide.
  Alt+F4, `SC_CLOSE` and `WM_CLOSE` act as Esc (D10), so with a panel open they close the panel the same way; a
  held Alt+F4 closes nothing more.
- **The window stays while a panel is open** (a change of 01's hide on deactivation, the coordinator's ruling of
  2026-12-19): the person opens the panel and then drags a picture in from File Explorer, whose press takes the
  activation. So while a panel is open, losing the activation to another program's window does not hide the input
  window (it stays topmost over Explorer); Esc, the hotkey, a launch, the tray and the panel's close hide or close
  as before. Once the panel is closed the next deactivation hides again, and a panel that closes while another
  window has the activation (the plug-in's own `close`, a fault) hides the window then, as that deactivation would
  have.
- **A confirm step comes first.** A command hotkey whose action asks first can be pressed while a panel is open; the
  session goes into its confirm step, and at the end of that event the panel yields: it closes (the plug-in is told),
  the box shows the session's text again, and the step is drawn and takes the keys as it does over the result
  lines. The scene also draws a confirm step before a panel, and the plug-in keys leave every key to the step.
- **The notice** a plug-in sends is shown in the strip under the tree, not in the hotkey notice window.
- While a panel is open the item and window menus and the paste of files are not offered; the paste of text is
  the focused field's.

## 6. The protocol from the host's side

`plugins::Plugins` sends `ToPlugin` and acts on every `FromPlugin` in order, each checked with
`FromPlugin::check` and each tree with `Tree::check`; a message that fails either stops the plug-in and closes its
panel, as `design.md` says, and so does a plug-in that answers one message with more than 256 of its own.

| From the plug-in | Done here |
| --- | --- |
| `ui` | The tree replaces the last; the dropped files it shows as pictures are decoded on the plug-ins' thread, once each (files up to 64 MiB); the pictures it no longer shows are let go at once |
| `read` | Answered from the kept path: `refused` without `files: read`, `missing` for an unknown id or a file that is gone, `too_large` over the frame's payload limit, `data` with the bytes as the payload, `failed` otherwise |
| `write` | Answered `declined`: where a written file goes is the host crate's to settle with the person; nothing is written in this build |
| `http` | Answered `unreachable`: the system's HTTP goes through the host crate; nothing is sent from here |
| `picture` | Decoded on the plug-ins' thread (`Picture::from_encoded`) and kept by its id for the tree's `picture` components and row icons; not kept past the pictures' limit (below) |
| `notify` | Shown under the tree until the next one or the close |
| `close` | The panel closes; the host still speaks last (`close`) before the instance is dropped |

**Nothing heavy on the window's thread.** Reads and decodes go to one thread of the plug-ins' (`plugin-io`, started
with the first job), which posts `WM_UI` after each result; the window's thread takes the results in that message
(`Plugins::poll`): a read's bytes go to the plug-in at once, a decoded picture is drawn. A result for a panel that
closed is dropped, and the thread skips the jobs of a closed panel it has not begun. The limits, per open panel:

- **Reads**: at most 16 on their way, and at most 256 MiB counted by the files' sizes when they were dropped (one
  file as large as a frame's payload). A read past either is answered `failed` at once instead of waiting; a file
  that grew past its dropped size since is `failed` too, one larger than the payload limit `too_large`. The protocol
  has no "busy" answer; if the host crate adds one, this is where it goes.
- **Pictures**: at most 64 MiB held by the pictures, decoded (their pixels, at most 1,024 a side) or being decoded
  (counted as the largest a decode gives, plus the encoded bytes a sent picture waits with). Dropped files are
  decoded four at a time, the next ones starting as results come back and only while the limit allows; a picture the
  plug-in sends past the limit is not kept (logged; the protocol has no answer to `picture`), and its component
  shows the placeholder. A file's or a sent picture's decoded copy goes as soon as a tree no longer shows it (a sent
  picture that came before the tree that shows it waits for that tree), and the panel drops it from GPUI's atlas as
  the next frame is drawn.

**Events are checked against the tree on screen.** The window's events wait in the queue behind each other, and the
plug-in may have replaced its tree in between. Before an event is handed on, the component it names must still be
there, of the kind that tells it, a button enabled, a list row and row button its own; a drop must still have its
zone, and the files are filtered again by that zone (folders and gone paths out first, then the extensions, then one
file for a zone that takes one). An event that no longer fits is dropped, and a drop that no longer fits numbers no
file.

The `Runtime` trait (the installed plug-ins, an icon's bytes, a fresh `Instance`) and the `Instance` trait (one
message in, the plug-in's messages out, each with its payload) are the seam the host crate takes over: a release
build has `NoPlugins` behind it until then, a `desktop-tests` build the mock.

## 7. Tests

- `ft-ui`, headless on `TestAppContext`: every component is drawn with a size and a click on a button, a row or a
  row button is told with its ids (a disabled button tells nothing); typing in a panel field tells each change and
  Enter the submission, and leaves the box alone; dropped files are filtered by the zone (the listed extensions,
  one file for a zone that takes one, nothing for a drop elsewhere), right after keystrokes; Esc goes to the host
  and a closed panel gives the box the focus; a new tree keeps the focus, the selected row, the typed text and the
  scroll, replaces a changed value and sends the focus back to the box when the focused control went; the keys walk
  the controls and work the list; the focus scrolls into sight and Enter presses only a control in sight; the chosen
  row button is kept by its id. And, without a window: the zone's filter (a folder does not take the one place),
  the tab stops, the wanted height, the five picture kinds (a TIFF, which GPUI's decoders read, is refused) and the
  size bound.
- `ft-launcher-win`: the keyword match and its marks, the arrow keys over rows and picks, the mock through the whole
  path (opened with a first input, a dropped file numbered and read back, its preview decoded, a row button, the
  sent picture, the close), a fault stopping a plug-in, reads answered by the permission and the ids, the mock's
  manifest passing the check and its BMP decoding. Fix round 1: an exact keyword first (`tiny` before `tinyimg`), the
  rows' cap, a text put in by the program forgetting the selection, a stale event or drop dropped against the new
  tree, a drop's folders out before the one file, reads bounded while on their way, two hundred dropped pictures
  decoded off the thread a few at a time within the limit and let go with the tree, a confirm step closing an open
  panel (`app.rs`, with the real session), a deactivation hiding the window only while no panel is open, Alt+F4 closing a panel and Shift+F10 on a plug-in row (`gui.rs`); and in
  `ft-launcher-core`, reserved lines keeping the session's selection inside the lines left.
- The walk through the release build with `desktop-tests` (the mock): the keyword's row, the panel, a picture
  dragged into the zone, the list and the buttons, Esc twice.

## 8. Set aside

- Choosing files for a drop zone through a file dialog (the model allows a host to offer one): no keyboard way to
  hand a file over yet.
- Writes and HTTP: answered `declined` and `unreachable` here; the host crate carries them out.
- The plug-in's `notify` in the hotkey notice window: it is shown inside the input window.
- A `text_field` whose value a plug-in wants to clear to what it already was (the model keeps the typed text while
  `value` is unchanged): the model crate's matter.
- A "busy" answer to `read` and an answer to a `picture` past the host's limit: the protocol (the model crate's) has
  neither; this pull request answers `failed` and leaves the picture out.
