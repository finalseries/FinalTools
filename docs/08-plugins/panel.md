# 08-plugins, pull request 2: the panel in the input window (2026-12-19)

The second pull request of the plug-in work (`design.md` is the first: the model crate). It draws a plug-in's
interface tree as a panel under the input row, in the result lines' place, and ties the plug-ins into the input
window: a typed keyword brings up the plug-in's row, Enter or a click opens the panel, the box becomes the plug-in's
input, Esc closes the panel and then the window. Each plug-in is a process of its own (`native.md`, `ft-plugin-host`'s
`Host`), looked after by a thread of its own here; the test builds add a plug-in written in Rust that stands where the
host stands (the mock), so the panel is tested and walked without a process.

"The session" below is what stands on that thread for the plug-in: its `Host`, or the mock.

## 1. Where things are

| Where | What |
| --- | --- |
| `ft-ui::plugin_panel` | The panel: every component drawn with GPUI in the person's theme, the keyboard, the drops, the state kept by id across trees, the wanted height |
| `ft-ui::input_window` | `Scene::panel` (a `PanelScene` draws the panel instead of the lines), `InputEvent::Panel`, the keys while a panel is open, the replay of a drag's first move |
| `ft-ui::picture` | `Picture::from_encoded`: PNG, JPEG, GIF, BMP and WebP (the kinds a plug-in may send), scaled down to 1,024 pixels a side |
| `ft-launcher-win::app::plugins` | The installed plug-ins (`Installed`), the plug-in rows and their selection against the session's picks, the plug-in's thread around its session (`Running`), the open panel's state (the pictures, the reads on their way, the notice), the session's actions carried out (reads, writes, pictures, 打开所在文件夹) and the person's input, events and drops handed to it |
| `ft-launcher-win::app::plugins::answers` | What the plug-ins say in the result list before one is opened (section 5, Answers): who is asked, when, how long the lines wait, and what the keys count for |
| `ft-launcher-win::give` | A plug-in's text for the window before: the write, then the paste (section 5) |
| `ft-launcher-win::app::plugins::mock` | The mock plug-in (`desktop-tests` and the unit tests): echoes its input, lists the files dropped on it and reads the first back, shows a preview, sends a picture of its own, has a masked field, writes a file and shows its folder, runs out of time on 超时, works until stopped on 忙, closes itself |
| `ft-launcher-win::app::gui`, `app.rs` | The rows in the scene, the keys the plug-ins take before the session, the window's height for a panel, the confirm step over a panel, the state file's lines |

`ft-ui` and `ft-launcher-win` now depend on `ft-plugin-core`, and `ft-launcher-win` on `ft-plugin-host` (paths, in
the workspace). `ft-ui`'s `image` dependency names the five decoder features;
GPUI enables every one of them already. No new crate and no new `windows` feature.

## 2. Drawing

The plug-in says what is there and what it says; the panel decides the rest.

| Component | Drawn as |
| --- | --- |
| `column`, `row` | A flex column with an 8 unit gap; a flex row, centred, where a text field or area, select, document, drop zone, list, progress bar, slider or text stretches and anything else keeps its width; what stretches gets at least 64 units, and what has no room beside the others goes on under them |
| `text` | `body` 15 px in the text colour, `title` 17 px semibold, `display` 32 px semibold on lines of 42, `hint` 12 px in the secondary colour; line breaks are kept, long lines wrap |
| `button` | 30 units high, a hairline border, the label; the border takes the accent while it has the focus; disabled is drawn in the disabled colour and takes no click. A `strong` one is filled with the accent, disabled or not, and shows the focus as a line in its text's colour inside a ring (`docs/09-glass`) |
| `text_field` | The crate's own `text_field` (caret, selection, clipboard, undo, the input method) in a 30 unit bordered box, the value's length limit the model's. A `masked` one (a secret such as a service key) draws a dot for each character; its text cannot be copied or cut out (Ctrl+C, Ctrl+X, Ctrl+Insert, Shift+Delete do nothing), the word keys and a double click go to the ends rather than stopping at blanks, and the plug-in still gets the value in its events. A new tree can switch it either way; the typed text stays |
| `drop_zone` | 88 units high, a dashed border, the label centred; the border takes the accent and the box the hover tint while files are dragged over it; a `slim` one is 34 units high, with one line in the small font, cut off where it is too long. When it is the tree's only one, files dragged anywhere over the panel light up both, the zone being maybe out of sight, and are dropped on it |
| `list` | Rows 44 units high (an icon when any row has one, the title over the subtitle, the right-hand text, the row buttons), at most 6 rows tall and scrolling for the rest (`uniform_list`, so a thousand rows cost what six do); the selected row is filled with the accent while the list has the focus, and the chosen row button is outlined |
| `progress` | A 6 unit track in the placeholder colour with the accent filling `value` of it; with no value a third of the track sweeps across every 1.4 s |
| `slider` | 30 units high: the same 6 unit track, filled with the accent up to a round 16 unit thumb, white with an edge and a shadow in every theme (the accent under high contrast), which has a ring in the accent while the slider has the focus (in the text colour under high contrast); the number and its unit at the right when `shown`, in a width that fits the longest, so the track does not change its length, but cut off where the track would get under 64 units; with `sounds` the filled part is the accent at about half its strength (an outline under high contrast), and in it a light in the full accent goes from the left as far as it is loud, at most to the middle of the thumb and with a soft end, 60 times a second until it is quiet; where the system does not animate the light goes all the way while something is heard, and a pause under 0.6 s does not end it; `muted` is filled grey, with its number in the secondary colour; disabled is drawn in the disabled colour and takes no press |
| `choice` | The label in the hint style, then the options side by side in one raised frame, 30 units high and higher where they go on in the next line; the chosen one is a pill of the accent, the frame's border takes the accent while it has the focus. A label over 40% of the width is cut off, and so is an option wider than the frame |
| `select` | The label as a choice's, then a raised box 30 units high with what is chosen, or the placeholder in the secondary colour, and an arrow at its right; the border takes the accent while it has the focus. Its options are a menu under the box, as wide as the box |
| `toggle` | 30 units high, or higher where the label is more than one line: the label, and a 36 by 20 switch at the right end; with `check` an 18 unit box with a tick, before the label. On, the switch or the box is filled with the accent. All of it takes the press; a ring in the text colour is around the switch while it has the focus |
| `text_area` | A raised box `lines` text lines high. The text wraps and scrolls inside it, with a bar at the right while there is more than fits; the wheel over it scrolls it, and at its end the panel |
| `document` | Its blocks under each other: headings of 20, 17 and 15 px semibold, text of 15 px, a dot or a number before an item, a line at the left of a quote, code in Consolas 13 px in a raised box, where a long line wraps; links underlined in the mark colour |
| `actions` | In the window's bar at the bottom, at its right end: the first action (a `danger` one in the warning colour) with `Ctrl+Enter`, and after it, when there is more than one action, 操作 `Ctrl+K`, which opens the menu of them all, each with its keys |
| a kind this program does not know | One line in the hint style: 这一部分要用更新版本的 FinalTools 才能显示 |
| `dials` | Three or more: cards of one width and height side by side, everything in the middle under the rings. One or two: cards that lie, the rings at the left, the words beside them and the buttons in one row. A ring turns to a new number in 0.7 seconds, or at once where the system does not animate. A button is a pill over the card's width; a `strong` one is filled in the accent. A `glow` is drawn around it and under its words (section 5). With `stays` the panel is as high as the tree before it made it, and the cards fill that (the first that say so, where several do); one alone has larger rings then. With a `rest` the cards always stand and are less high, and the small ones are under them, four side by side, each a button |
| `switches` | Cards 84 units high in two columns, 10 apart (`plugin_panel/switches.rs`): a circle of 46 with the sign, and beside it the title in 15 px semibold and the note in 13. With `choices` the first is large, as high as two cards: a circle of 84 with a ring in it, a number of 32 px, and the choices as pills along its bottom; the next two stand one over the other at its right, the others under it. Off, a circle is grey and the sign has the text's colour; on, it is pale orange with an orange sign, red with a white one, or the text's colour with the ground's. Under high contrast on is the system's highlight. The ring turns as a dial's. A press gives the box the focus back. The marked card has a line of 2 units in the accent around it while the box has the focus |
| `rings` | A round middle and up to six rings around it (`plugin_panel/rings.rs`), the first the thickest, each further one thinner and paler. A slice is a piece of a ring with a gap of 1.5 units to the next, as wide everywhere. Eight colours for a light ground and eight for a dark one, the same whatever the accent is; the slices of a `rest` are grey, and under high contrast all are outlines on the system's ground. 260 units high; alone in a large panel as high as everything else leaves room for, at least 240, with a circle of at most 460. The slice that is on, by the pointer or the keyboard, and those it is in keep their colour while the others go faint, and the middle says its label and value; `chosen` has a line in the text colour around it, the keyboard one in the accent. In the `list` the row of `chosen` has the mark of a selected row, or while the keyboard is on another row a frame in the accent. The middle with `back` is a button with an arrow; while `busy` a light goes around it (a faint ring where the system does not animate). To another tree the slices go in 0.45 seconds, from wherever they are; new ones come out of the edge of the one they are in. Where the system does not animate they are there at once |
| `gallery` | Tiles of one size in the plug-in's columns, sharing the width: the picture whole in a place 104 units high, a line in the hint style under it. A `busy` tile has the sweep of a progress bar along its bottom, a `failed` one a mark, over its picture if it has one, and its line in the warning colour. The chosen tile has a frame in the accent, paler while the gallery has not the focus; with none chosen the focus is a frame around them all. It does not scroll by itself |
| `picture` | 160 units high (`large`: 300), scaled down to fit, the caption under it in the hint style; a placeholder box until the picture is there. Its `spots` lie on the picture as it is drawn, not on the room beside it, and there are none until it is there: the pointer over one is a hand and a tint, and the focus is a frame in the accent while the keyboard is what is used. A press counts when it is let go on the spot it began on |
| `icon` | Scaled down to fit a box of 40 by 24 units, the same for all, so that rows of them line up; the box is empty until the picture is there |
| `divider` | A hairline in the border colour |

**The menu** of a select or of the actions lies over the panel, inside the window, with 8 items in sight and scrolling for
the rest. What is under it takes no press or wheel while it is open. One is open at most. The item the keys or the
pointer are on has the accent under it; a `danger` one keeps the warning colour then and gets a border in it instead.

The panel has a 12 unit margin, scrolls as a whole when the tree is taller than the window, and ends with a 24 unit
notice strip when the plug-in sent a `notify` (warnings and errors in the warning colour). Every component's box is
recorded as the frame is laid out (the headless tests click components by id through it).

**The bar at the bottom** is the input window's own (`ft_ui::footer`, 40 units high, `docs/01-launcher/design.md`, section 4), so every
plug-in has it and none can take it away. At its left end stand the plug-in's icon and name; a click opens a menu of the program's,
not of the plug-in's. It is short, with what is asked for most at the top (the owner's wish of 2027-01-02): 扩展设置 (its page in 我的扩展),
发送反馈, the same page as in the program's own menu (`docs/01-launcher/design.md`, section 4), 加入 Discord (the invitation in the
README, opened in the default browser), 固定到输入窗 or 取消固定, and 更多…, which brings a second menu in the place of the first:
重新启动扩展, 结束扩展 where the plug-in goes on once its panel closes, 关闭扩展, 应用连接 (its row in 服务, for one that works with a
service) and FinalTools 设置. At its right end stand the panel's `actions`, the one that has the key `esc` last;
where it has none, 返回 `Esc`, but not where the plug-in's own window has
that key for itself. A plug-in's own window (`native.md`) stands over the bar, never on it. The one `action` it may have stands there, with no keys beside it, and 返回 `Esc` stays at
its right.

**Height.** The window is sized by the host, so the panel asks for a height it can work out without laying anything
out: `plugin_panel::wanted_height` adds the components up by the sizes above (a text by its line breaks, a list by
its rows up to six, a document and a toggle by about how wide their characters are). A panel that has a menu is at least 220 units high,
so that the menu has room. The app sizes the window to the input row plus that plus the bar, within the placement's maximum height,
and the panel scrolls for whatever wraps longer than the estimate.

**The way there** (the owner's wish of 2026-12-26: a panel came up with a flash and a jump; `app/glide.rs`). When a panel comes, changes its height or
goes, the window takes its new size in 220, 160 or 170 milliseconds, fast at first, and what is in it is laid out once, at
the size it ends with. A panel comes up out of the ground on the way, and so do the lines when it goes. Until a plug-in that was opened has
something to show, what was there before stays for up to 250 milliseconds, with the plug-in's name in the row and nothing in
it to press; only one that is slower says 正在打开插件…. The lines of a search still have their height at once, and so has
everything while the window is hidden, is dragged, or the person turned 动画效果 off in Windows. The bar at the bottom
is the plug-in's from the moment that is opened, and stays at the window's lower edge while that moves.

**Large panels.** A plug-in whose manifest says `large` gets a window as large as the management centre opens, 980 by 640 units with the
input row and the bar at the bottom (`LARGE_PANEL_SURFACE`), from the moment it opens until its panel closes or a confirm step covers it. It has that size whatever is on
the panel, and is lower or narrower only where the work area has no room for it. The window grows around the middle of the
launcher's own place, across and down, within the work area (`placement::enlarged`): one that stands in the middle of the screen has its panel
there too, whether a strip stood over it or not (the owner's wish of 2026-12-28; before, the input row kept its height and the panel hung low). The place that is
remembered is always the launcher's, for a dragged one the place it comes to where it was let go from (`placement::launcher_corner`). When the tree has one list, the list shows as many rows as everything else leaves room
for where the window is, at least six. When the tree is a `row` of just a `list` and a `column`, the list stands at the side, 248
units wide and as high as the panel, and stays there while the column beside it scrolls: for one thing out of many, as the
talks of a chat. A column with another id is another of them and is shown from its top. A click on a row
gives the focus to the input box, since what is typed next is for what the row brought. In a panel that is not large, and in a program before this one, the two are drawn as in any other row.

**A talk.** A large panel whose tree has a `chat` (`design.md`, section 3) is drawn as one (`plugin_panel/chat.rs`, `plugin_panel/chat/sky.rs`).

- The whole window, with the input row and the bar at the bottom, is in the colours of the one that is chosen, four soft lights drifting on them.
  Its texts are dark whatever the person's theme is (`Theme::talk`).
- The list is at the side, 236 units wide, under the input row: one line for each row, with its icon or, where it has none, a pencil. The
  subtitle and what is at the right of a row are not shown.
- Before anything is asked the chosen sign stands large in the middle, the others beside it, and under it its name, the model and whatever else is in the column.
  Once something was asked the name and the model stand over the talk, the signs small at the right, each always in the same place.
- A question that is taken leaves the box empty where the text in it is still the one that Enter or the first action was pressed with; what was typed after that stays.
- The questions are in bubbles at the right. One of more than six lines or 280 characters is cut short, with 展开 under it. The last one is brought to the top of what is seen when it is asked and when its talk is opened.
- What is in the column and in none of the turns is under the talk, over the bar, and does not scroll with it.

What moves: when another is chosen its colours come over the window the way the person went, in 0.76 seconds: from left to right for one farther right, and from right to left for one farther left, with sparks along the way, and its sign turns into the middle; a row that is
of another only fades to its colours. A question that is taken opens a ring of light from the middle. While an answer comes light runs around the window's edge, and new words come up from pale.
While only the lights drift there are 30 pictures a second, while an answer comes 60, and as many as the screen has while something is on its way.
After 45 seconds without a key or the pointer the lights come to rest and nothing is drawn until there is something new. With 动画效果 off in Windows nothing moves and the colours only change; in high contrast there are no colours.

**A ticket.** A large panel whose tree has a `ticket` (`design.md`, section 3) is drawn as one (`plugin_panel/ticket.rs`).

- The ticket is 760 by 312 units, its stub 250 of them, with round corners and a bite at both ends of the line it is torn along. It is on
  paper whatever the person's theme is, a little darker beside a dark window, with brown ink and an orange red (`Theme::paper`). The stubs of those before are at the bottom, at most five
  side by side; in a dark window they are the paper's shade (`Theme::stub`). In high contrast all of them are lines on the system's ground.
- Buttons and selects on it are words without a frame until the pointer or the focus is on them; only the strong button has a shape.
- A stub's buttons are in the place of its two small lines while the pointer is on it or the keys chose it. The keys are those of any list.
- The next one looks out 42 units from under it.

What moves, in 0.42 seconds each: the stub goes off a little to the right and down when the ticket is torn, and a new one comes from above. What is there when the
panel opens does not move, and with 动画效果 off in Windows nothing does.

## 3. Keyboard and focus

The focus is GPUI's own. The input box, the enabled buttons, sliders, choices, selects and toggles, the text fields and areas, the lists with rows, the galleries with tiles and the rings are the stops,
in the tree's order, each control with a focus handle the panel keeps by its id. The input window takes every key
first (as it did before) and, while a panel is open:

- **Esc** goes to the host wherever the focus is; the host does the action whose shortcut is `esc` (`design.md`, section 4), or closes the panel, and the
  whole window where the panel was opened from what came along with the summon (section 5, Answers).
- **Tab** and **Shift+Tab** move through the box and the controls round and round.
- **Down** and **Up** do the same from the box, a button, a slider or a text field; inside a list they move the selected row
  (and stop at the ends).
- **Left** and **Right** in a list choose between the row and its buttons; the chosen button is kept by its id, so
  a tree that reorders the row's buttons leaves the same one chosen (one that went makes the row the choice).
- **Left** and **Right** in the empty input box move the first slider that is enabled one step; the focus stays in the box.
  With text in the box they move its caret, until Enter: in a panel with such a slider Enter leaves the text selected, and
  the arrows are the slider's while it is, so a number that was typed can be set right with them; what is typed next
  takes its place. Text the panel was opened with is selected in the same way when the first slider comes.
- **Left** and **Right** in the input box choose the option beside in the first enabled choice that has `arrows`, while the caret
  is at the end of the text, as it is after typing, and nothing is selected; the focus and the caret stay. It goes before a
  slider. Held on they are one press. Anywhere else in the text they move the caret; Home, Ctrl+Left or the pointer takes it there.
- **Left** and **Right** move a focused slider one step, **Page Down** and **Page Up** ten, **Home** and **End** to its ends.
  One that is out of sight is brought back by the first key, which does not move it.
- **Left** and **Right** in a choice choose the option beside. In a gallery the four arrows choose the tile beside, above or
  below, which is brought into sight; Up from its first row and Down from its last go on to the next control. Both go from
  what the tree says is chosen. **Enter** in a gallery tells the chosen tile again, once it is in sight, and in a choice does nothing; with none chosen neither tells anything.
- **Tab** stops at each spot of a picture, in their order, and **Enter** presses the focused one, as a button.
- **Rings** are one stop. **Left** and **Right** go from slice to slice in a ring, round and round, **Up** outwards to the largest slice in this one, **Down** inwards and
  from the first ring to the middle, where that leads `back`. They stop at the ends; **Tab** goes on. **Enter** and **Space** press what the keyboard is on, and
  **Backspace** is the middle, where that leads `back`: the Backspace that leaves a panel is the input box's, and that has not the focus then.
  With the focus on their `list`, its selected row has its slice on. The keyboard begins on the `chosen` slice, or on the largest of the first ring.
  A press with the pointer leaves the focus in the input box, as one on the list at the side does. It takes only what is drawn there and stays
  there while the slices move, and the second press of a double one only the slice that the first was on: so a double click goes one step.
- **Space** and **Enter** switch a focused toggle and open a focused select's menu, once however long they are held, and only
  while it is in sight, as for a button below.
- **The first action** is done by **Ctrl+Enter** from anywhere, and by **Enter** in the input box; **Ctrl+K** opens the menu of
  the actions, and an action's own keys do it from anywhere. Each acts once however long it is held, and what is held on
  writes nothing where the focus is then. The panel asks for
  these before anything else, so no field takes them.
- **An open menu** has the focus and every key: **Up**, **Down**, **Home** and **End** move in it past what is off, **Enter** or
  **Space** takes one, **Esc**, **Tab** and a press beside it close it, and Ctrl+K closes it again, or goes on from a select's to the actions'. The keys of an
  action, which the menu shows, do it from there too, and close it. The focus goes back to where it was.
- **In a text area** every key but Tab, Esc and those of the actions is the text's: Enter is a new line (a step of its own to undo), Up and Down go by rows
  as they are drawn, Home and End to the ends of the row and with Ctrl of the text, Page Up and Page Down by what is in
  sight. Ctrl+Enter submits it when the panel has no actions.
- **Page Up** and **Page Down** in the input box scroll the panel, and so do **Up** and **Down** when it has no control to go to: a
  page of text is read with the keys alone. A link in a document is for the pointer only.
- **Enter**, once however long it is held, presses the focused button, submits the focused text field (`submitted` with its text), or takes the
  chosen row (`row_clicked`) or row button (`row_button`); in the input box of a panel without actions it is told to the plug-in with the
  box's text (`entered`, once for each press), which does with it what it says in its panel, or nothing. A focused control scrolled out of sight since it took the focus (by the
  wheel) is not pressed: Enter scrolls it back into sight first. In a list, what must be in sight is the selected
  row itself, not the list around it: the row wholly inside the list's own scrolling area and inside the panel. A
  list taller than the panel, or a selected row the wheel scrolled away (in the list or in the panel), is brought
  into sight by the first Enter, which takes nothing; the next takes it. Down and Up bring the row they move to into
  sight the same way.
- Every other key belongs to the focused field: typing in a panel field reaches that field alone, and the box's
  own keys (Backspace on an empty box, the paste keys) act only while the box has the focus.
- During an input method's composition, in the box or in a panel field, none of these is taken (REQ-54 as before).

A click on a button, a row or a row button gives its control the focus too, so the keyboard carries on from where
the pointer was. A control the keyboard moves the focus to (Tab, Shift+Tab, the arrows, a list's row) is scrolled
into sight by the least amount, by where the last frame drew it, so a long panel always shows what has the focus.

**A slider under the pointer.** A press on the track brings the thumb there; a press on the thumb takes it where it is, so
it does not jump. From then on it follows the pointer, also outside the slider and the window, until the left button is let
go; a release that went to another window is noticed at the next move or press. It never goes against the pointer: from a number between two
steps, to the next one that way. Each number it comes to is told once, and the last
again with `done`. The wheel over a slider scrolls the panel.

**A new tree keeps the state.** A plug-in replaces its whole tree on every change, so the panel keeps by id what the
tree does not say: the text and caret of a text field or a text area while the tree's `value` is the one it had before (a `value` that
changed replaces the text, caret at the end), a slider's number by the same rule, a list's selected row and chosen button, the focused control, the item the
keys are on in an open menu, and the panel's scroll offset. A menu whose select or actions went, or are the
other of the two now, closes; the item is brought into sight when it is elsewhere in the menu. A focused control that is not in the new tree hands the focus back to the box; one whose id
is another kind now keeps it, so a button can turn into the text field it is for, and back. A text field and a text area
that take each other's place go on with what was typed by the same rule, with a blank for each line break in a text
field, which the plug-in is told as a change; a masked text does not go on. A panel that
closed leaves nothing behind.

## 4. Drops

`gpui_platform_windows` 0.3.0 registers an OLE drop target on every window (`RegisterDragDrop`, `IDropTarget` for
`CF_HDROP`), and GPUI turns the platform's drag into one of its own, so a `drop_zone` is a `div` with
`on_drop::<ExternalPaths>` and no new `windows` feature was needed. The zone tells the host every path as the drop
gave it (`PanelEvent::Dropped { id, paths }`) and looks at none: a look at each path (a network drive, thousands of
files) would hold up the window's thread. The host checks that the zone is still in the tree on screen and hands
the paths to the plug-ins' I/O thread, which leaves out the paths whose extension (after the last dot, compared
without case) the zone's `accept` list does not take (every path when the list is empty), then the paths that are
gone and folders, and only then keeps the first of the rest when `multiple` is off, so a gone or unaccepted first
path never pushes out a good second one; at most 256 files are handed on, from the first 4,096 paths. Each file
gets its name and size there, and goes to the plug-in's thread, which checks the zone against the session's latest
tree before the session numbers the files and sends the plug-in `dropped` (section 6).

One thing GPUI does that had to be worked around: it counts no hitbox as hovered while the last input was a key, so
that keyboard navigation does not light up whatever is under the pointer; and an external drag never brings a real
mouse event (the drag source holds the mouse). After a typed keyword, nothing would take the drop. The input window
replays the drag's first made-up mouse move once, after the dispatch it came in, as a mouse move of its own, so the
pointer is the last input from then on and the zone lights up and takes the drop. The headless test drops right
after keystrokes.

## 5. The input window

- **Line breaks.** The box has one line, and is the plug-in's with many once one is open whose manifest says `lines`. It grows
  with its text to six lines and scrolls for more, and what is under it moves down. Shift+Enter puts a break in. Up and Down
  are the box's while there is a line to go to, and leave it after that. A pasted text of ten lines or more, or of a
  thousand characters or more, stands under the lines as a card (粘贴的文字 · 1,240 字): a press on it puts the text in the box, its × or Backspace in an
  empty box takes it away. There are at most six cards, and 400,000 bytes in all; more is refused with a line that says so, and stays in the box where it was there before the plug-in was open. The row of cards scrolls. The plug-in is told the
  cards and then what is typed, with an empty line between, as one input (`input_window/cards.rs`). What is pasted before the plug-in is open is in
  one line to look at, and the box remembers where it is and its breaks, until something in it is changed: the plug-in gets them if it says `lines`, and blanks in their place if not.
- **Rows.** While no panel is open, the first typed word is compared with every plug-in's keywords (without case).
  A keyword the word begins puts the plug-in's row at the top of the result area, its name as the name and
  `插件 · <keyword>` under it with the typed part marked; the plug-in's icon where an entry's is. The plug-ins whose
  keyword the word equals come first, then those the text begins (below), then the others (with `tinyimg` and `tiny`
  installed, `tiny` puts tiny's row first). In each group a match on a keyword comes before one on a name, then the
  closer match; the plug-ins' own order only settles ties. A word that equals a
  keyword selects the first row, so Enter opens the panel. So does a text of two characters or more that begins a
  keyword or the name as it is written (`histo`; not initials or pinyin, and not `histo rust`), unless the session's
  first pick is one the person has learned for that text, or one that leads the results for it
  (`View::first_is_settled`, asked again at every drawing and key, so an entry found late counts too): then that one
  stays selected, as it does for every other match. At most three
  rows show (`plugins::MAX_ROWS`), and always one line fewer than the placement has, so the session keeps a line.
- **Answers** (the owner's wish of 2026-12-31: a word is explained without being typed, or its plug-in being named). A plug-in with `answers` in its manifest is
  asked while the window shows (`native.md`, section 3), and what it says is one line of the list: the plug-in's icon, what it is about in 15 px semibold with
  the note in grey after it, and the answer under them (`Line::Answer`). It is as high as every line, and each text is one line, cut short where there is
  no room. What a plug-in only `offer`s is drawn as its row is. `app/plugins/answers.rs` decides all of this without a window or a clock.
  - *What came along with the summon*, or was pasted, is asked about at once while nothing is typed and no confirm step is there. The window comes up at once with the
    chip, and the lines wait for all the plug-ins that are asked, 150 ms at most; until then the area is empty and the bar names nothing. This is for the first question of a showing alone.
    The answers stand over all lines and what is offered after them, a plug-in with one row and three rows at most. The first is selected.
    Where the program knows the text itself (打开网址, 前往路径), what a plug-in only offers is no row.
  - *After a keyword* the plug-in's own row says it. The keyword is typed whole and a text follows it. No line comes or goes and none changes its height; without an answer
    the row is as it always was.
  - *A sum that came along* (03's 2.9): what it comes to stays the first line and is selected, and the answers are right under it (`Rows::under_sum`). A sum that is
    typed is asked of nobody, and has no plug-in's row.
  - *A text typed alone* is asked about where no plug-in's row, entry, named action, address or path goes by it, and nothing is attached. A row
    comes over the others once there is an answer, and is selected. Notes, files and web searches do not count.
  - After a paste of what a password manager marked (02's REQ-210, REQ-211) nothing typed in the box is asked about, until the window comes up with an empty box. The marks are looked at at the paste key;
    where the clipboard's number is another once the text is in the box, they may be of another copy, and it is taken as marked.
  - What is typed is asked about once it has stood still for 60 ms. While the person types on, a row that had something to say stays with the new text and an empty
    second line until the new answer is there, so that the window does not go up and down.
  - *What the person did before counts for what they saw.* An answer that comes later goes to the top and is selected only while no key, button or wheel was used since the
    question. Text typed on does not make a row seen: Enter, an arrow or a click made before a frame showed the new row (`Shown::answers`, `Plugins::answers_shown`) is for what was selected or stood there
    then, and Enter made before any line was drawn is for nothing.
  - Enter opens the panel with the whole text in the box, and the plug-in is told which answer it is opened from. In the bar Enter is what the plug-in calls it, or 打开.
    A row that is only an answer cannot be pinned and has no menu; the plug-in's row after its keyword has both.
    Of what came along, the chip goes and nothing of it is kept, and Esc, or Alt+F4, puts panel and window away at once and gives the focus back: the list
    under it was not asked for. The × and Backspace close the panel alone.
  - *The process* is started for the first question and is the one the panel and the settings use. It ends 15 seconds after the window has gone, unless its panel or its
    settings are open or it runs in the background anyhow. One that does not start, ends, or says nothing for 2 seconds has no answer, no notice is shown, and it is not asked again
    before the next summon; its panel opens as ever. One that is switched off or changed by the store loses its row at once.
  - The log has the plug-in, the kind of question, how long the text was and how long the answer took, never what was said.
- **A text for the window before** (`paste`, `crates/ft-launcher-win/src/give.rs`). It goes onto the clipboard first, with the panel still there (02's REQ-286: while
  another program holds the clipboard nothing is lost). Then the window hides and gives the focus back, the panel closes, and the text is pasted once by the history's own way
  (`ft_clip_win::paste::deliver`). Where that window has gone or does not come to the front nothing is sent anywhere, and a notice says 已复制，请手动粘贴（Ctrl+V）。Where another program put something
  else on the clipboard since (its number is not that of the write) nothing is sent either, and the notice says that it changed. A person who hid the
  window, called it again, closed the panel or typed something else meanwhile gets nothing pasted (`Gives::call_off`); a panel its plug-in closes changes nothing. The write is the program's own: the history has it once, and no later summon brings it in. One at a time.
  A text that the plug-in gives only after the person changed the text of the box or of a field again is left out: closing the panel would lose what they typed.
- **A word for plug-ins lists them all** (the owner's wish of 2026-12-28). The names of the named action 我的扩展
  (`Named::MyPlugins`: `插件`, `扩展`, `外掛`, `plugin`, `extension`, `add-on` and the like), typed whole or in full pinyin, bring up
  a row for every plug-in that can be opened, one with that very keyword first, then in the plug-ins' own order. The first is
  selected, unless a result is learned for the text. The rows take all lines but one here, and the arrow keys and the wheel
  scroll the others in (`plugins::Rows`); the session's lines come after them, 我的扩展 itself among them. It opens the
  我的扩展 page of the settings window, where those switched off are too; it can be pinned and given a shortcut like any named
  action.
- **One visible range.** The rows take their lines from the session's: the app tells the session after every event
  how many lines the rows reserve (`Session::set_reserved_lines`, in `ft-launcher-core`), the session's own lines
  are the placement's less those, and it scrolls its selection inside them. A pick Enter opens is therefore always
  one the window draws. The arrow keys walk the rows and the session's picks as one column, round and round
  (`plugins::move_selection`, tested on its own); the session still owns its selection. A click on a row opens it
  (the press and the release on the same row, as for every line).
- **The rows' selection follows the box.** A text the program puts in the box (Esc clearing it, a showing with a
  kept text) tells no change from the box, so the app updates the rows' selection itself (`set_text`, the show); a
  selection is also only counted while its row shows. Shift+F10 or the menu key on a selected plug-in row opens
  that row's menu, not that of the session's pick under it, which is not the one shown.
- **A plug-in can be pinned.** Its row's menu (right-click, Shift+F10, the menu key) has 固定 or 取消固定, and Ctrl+P does
  the same. The pin is kept with the others (`Session::replace_plugins` tells the session which plug-ins there are) under
  the key `plugin|<id>`, is drawn with the plug-in's icon among them, and opens the plug-in as its row does with nothing
  typed. While the plug-in is switched off, withheld by the store or not installed the pin does not show, and keeps its
  place. A pinned plug-in's row has the mark of a pin at its end.
- **A plug-in that was opened is a recent one** (01's REQ-92), first in 最近 with its own icon, wherever it was opened from: its
  row, its pin, an answer of it, its gauge or strip, 我的扩展. The plug-in's thread tells the window once the plug-in answered that
  it is open (`Back::Opened`), so one that could not start is none, nor one that runs for its settings, its answers or in the
  background; one with windows of its own that was done at once, and ended with 0, is. The window hands it to the session as
  `Event::PluginOpened`, which keeps it under the pin's key and learns nothing. Pinned, it shows among the pins alone; switched
  off or not installed it does not show, and keeps its place. Its menu there has 从最近区移除 too.
- **A plug-in that runs can be ended from its menu** (the owner's wish of 2027-01-02): 重新启动扩展 and 结束扩展 stand after the other
  items of its row, its pin and its place in 最近, and behind 更多… in the menu at the bottom left of its panel. They do what the two buttons of
  运行状态 do, by the same rule (04's REQ-463): with a window or its panel open, at work, or with `close_first`, the person is asked first,
  in the window's own confirm step with 取消 chosen (`Event::EndPluginAsked`), and so they are about a process that came in the place of
  the one the menu was shown for. The host adds the items as it shows the menu and ends the plug-in itself (`app/ending.rs`); the
  session only asks. Over a panel the step covers it, and what cancels the step leaves the panel as it was. One kept in the
  background starts again there; any other, and one that had its panel open, is opened again. What has no other sign is told in a notice.
- **What a first install pins keeps its place until it is there.** 音量, 显示器亮度 and LocalSend 互传 (`guide::PINNED`)
  are pinned as `plugin|+<id>`, and show their icon faintly with the mark of a download (`Plugins::pins`; the icons are in `assets/plugins`); a press
  installs it through the store as the installer's choices are, with a notice at the start and at the end. 取消固定 takes
  it away. Once the plug-in is there its own pin, `plugin|<id>`, takes the place (`Session::replace_plugins`), and is then
  like any other: removed or switched off, it does not show, as a pin the person made does not. After them an empty place, a dashed box with a
  plus (`session::PIN_PLACE`), shows that something can be pinned; a press on it says how, and the first thing the person
  pins takes it away. Whoever had FinalTools before is offered the same once, at the first start of a version that does
  (`setup::offer_pins`, the owner's wish of 2026-12-26): after their own pins, as far as there is room for them to show, and the
  empty place only where nothing was pinned. `offered_pins` in `userdata.json` says that it was done, so what they take away stays away.
- **Opening.** What followed the keyword on the line goes into the box and to the plug-in as its first `input`
  (`关键字 文字`), and then as `entered`: the Enter or the click that opened the panel was made with that text there. The chip shows the plug-in's name; every change of the box is sent as `input`, whole. The session
  is left as it was (it still holds the typed line, hidden under the panel).
- **Closing.** Only what the person does to the panel, or the plug-in itself, closes it: the × beside the plug-in's
  name in the box's row (`InputEvent::ChipClosed`; the chip of an attachment has none), Backspace on the empty box
  twice (REQ-330's gesture, on the chip: the first is easily one too many after the text, so it lights the chip and says
  what the next one does; any other key takes that back), Esc, the plug-in's own `close`, a fault of its, and the store
  changing, removing or switching off the plug-in. A plug-in at work then (a call on its thread not answered
  yet) is stopped at once with its session's `Stop`; an idle one is told `close`, and stopped if it has not finished
  in two seconds (`plugins::CLOSE_GRACE`). Either way its process ends, everything it started with it, and then its
  thread; the window never waits for it. Opened again before that, it starts once the one before is gone, for they share a
  folder. The box is emptied,
  the session is told the empty text (so the next Esc hides the window, REQ-04 as before), and the window takes the
  lines' height again.
  Alt+F4, `SC_CLOSE` and `WM_CLOSE` act as Esc (D10), so with a panel open they close the panel the same way; a
  held Alt+F4 closes nothing more.
- **A hide keeps the panel** (the owner's ruling of 2026-12-22, for every plug-in). The hotkey, a launch, a tool or
  the settings opening hide the window and leave the panel open: the plug-in goes on with what it is doing, its
  requests, reads and writes are answered, and its new trees are kept. The next summon shows the panel as it is then,
  with the box holding the plug-in's input, however long the window was hidden (01's input retention is about the
  session's text, which is not in the box). A plug-in that closes itself while the window is hidden leaves the
  launcher's empty box for the next summon. The panel's memory is held until it closes, and so is the update's idle
  install (`Plugins::busy`): a restart would close the panel. The install at 退出 and at the next start is as before,
  and ending the program ends the plug-in. A plug-in kept in the background goes on when its panel closes (`native.md`,
  section 4).
- **A press elsewhere hides the window, and the panel is kept** (the owner's wish of 2026-12-28, in place of the
  coordinator's ruling of 2026-12-19 that the window stays while a panel is open). Losing the activation to another
  program's window hides the input window as it does without a panel (01's REQ-02), and what is above holds for that hide: the
  panel is there again at the next summon. A panel that closes meanwhile (the plug-in's own `close`, a fault) hides the window
  too. Two things are not the person going elsewhere, so the window looks at what is in front, first after 10 ms and then
  every 30 ms until it is settled (`app/away.rs`), instead of hiding inside the deactivation:
  - *The plug-in's own window* in front: any window of a program that runs from the plug-in's folder, its panel (section 5) or a
    file dialog it opened. From there to another program's window the input window goes.
  - *Files on their way in.* Where the panel takes files (it has a `drop_zone`, or it is the plug-in's own window) and the
    main button is down, the press may be the beginning of a drag from File Explorer. Let go over the input window it was, and
    the window stays for more of them, until the next press ends elsewhere or yet another window is in front. Let go anywhere
    else it hides. What was dropped counts though the panel then shows its work and no `drop_zone`; a press elsewhere hides
    the window at once from then on. So files are dragged in from a window that shows beside the panel.
- **A confirm step comes first.** A command hotkey whose action asks first can be pressed while a panel is open, the
  window shown or hidden. The step is drawn and takes the keys, the presses and the typing as it does over the result
  lines, and the box shows empty (D8). The panel stays open under it (`cover_with_step`), and what the person typed and
  chose in it is kept (`Scene::covered`); a press in it told before the step's first frame does nothing. When the step goes (取消, Esc, a click elsewhere, typing, a summon) the panel
  and the plug-in's input are back, or the window hides again if it was hidden. Losing the activation hides the window
  with the step, as it does without a panel. A panel that closes under a step leaves the step standing, and the
  session's query comes back after it.
- **A summon while a panel is open keeps the box.** The hotkey pressed while the window shows a panel but another
  program is in front brings the window forward with the panel and the box as they are: the session's showing
  carries its text (the query the panel opened with), which would put back the line the plug-in no longer has, so
  while a panel is open a showing leaves the box, the plug-in's input, alone.
- **Gauges** (the owner's wish of 2026-12-25: seen without a click). What background plug-ins send as `gauges` (`design.md`,
  section 3) stands at the end of the input row, right of a pinned icon's name, in the order of the list of plug-ins and
  at most six in all (the owner's wish of 2026-12-29). They show while the box is empty with no chip, no panel and no step, and give way first where
  the window is too narrow. While the pointer is on one, its text stands in a card under it, over
  what the line there shows (the owner's wish of 2026-12-25), or left of them in the row where the window is the row alone and a card would be cut off. One with a `card` says it one thing under another instead, in a small window
  of its own (`ft_ui::strip::card`): the icon, whose it is, each limit with how much is left as a bar and when it starts anew, and a last
  line in the colour of the glow (the owner's wish of 2026-12-26). It hangs under the gauge, past the input window's end where that is low, and
  over the row where the screen ends; the pointer goes through it, and it goes when the pointer leaves the gauge. A click opens the plug-in's panel. The outer
  of the rings, of which there are up to three, is about twice as thick as the next one (the owner's wish of 2026-12-29: it is what is read at a glance). In high contrast every
  ring has the text's colour and the way left empty is a hairline. They go with the plug-in's process. Nothing is asked of
  a plug-in for them while the window comes up: the last ones sent are drawn, and `shown` follows the first frame.
  A `badge` stands at the upper left, outside the rings, as low as it can without covering one. A gauge with `others` (the owner's wish of 2026-12-29: one ring for each company, its other
  accounts only when they are looked for) has them over it while the pointer is on it, in another small window (`ft_ui::strip::stack`) that comes and goes with
  the card: their rings over the gauge's own, the nearest at the foot, and what each is at the left. It lies over the strip where there is one, and
  over the card where that is over the row. As many are there as the screen has room for, and a line says how many are not. When the card of a gauge names
  somebody else than before, the new one comes from above; a badge that comes to one that had none fades in.
- **A halo** is light that breathes around a gauge or a card, slowly: this asks to be seen, and nothing is over soon. Blue at `info`, orange at `warning`,
  red at `error`, and outside the rings as a glow is. Where there is a glow it is not drawn. It stands still with the system's animation off, and in high contrast it is
  a line in the system's colour.
- **The strip** (the owner's wish of 2026-12-26: the music that plays, over the box and not in it). What a background plug-in sends as
  `strip` (`design.md`, section 3) stands 8 units over the input window, as wide as that and 72 high for the original fields, 40 to 128 high for a layout, in a window of its own
  (`ft_ui::strip`, `app/strip.rs`): the input window keeps its size, place and height, and every plug-in can have one with no
  drawing of its own. There is one strip: with several, that of the first in the list of plug-ins.
  - It follows the input window: shown after its first frame, moved and hidden with it. While a panel or a confirm step has the
    window it is not there, nor over the clipboard history. At the top of a monitor the input window goes down for it, and the place that is
    remembered stays the launcher's; where that would cost the window its height, there is no strip.
  - The launcher stands in the middle of the work area, across and down, at its full height (`centred`). With a strip at the summon the two
    are in the middle together (`centred_under`), and the window keeps that place until the next summon: a strip that comes or goes
    in between does not move the row being typed in, and one that comes where it has no room waits for that summon. Where the person has dragged the window to, it stays.
  - When a panel comes, or it has nothing more to show, it goes down into the input window's top in 120 milliseconds, and comes out of it
    in 190 when the panel goes. It is there at once with the input window itself, and with the system's animation off.
  - Neither it nor its list is ever activated or has the keyboard: the box goes on taking what is typed, with the strip over the results too.
  - An update places it again without bringing the input window up along with it, so a menu that is open over that stays in sight.
  - The original fields become a block tree before drawing. In that form the picture, the title and 展开 open the plug-in as choosing it does. The capsule opens the list under it, 324 wide, which scrolls
    from 340 high on; typing, another key or a press in the input window takes the list away, and Esc the list alone.
  - Its bars, and a breath of its ground, have the colour there is most of in the picture the plug-in sent; a grey picture, or none,
    leaves them as they are, and so does high contrast.
  - What a button does is said in the second line while the pointer is on it. The second line changes by going up, at once with
    the system's animation off. Nothing is drawn while it is hidden, and else only when a line is due or every half second for the bar.
  - In a layout the host owns the frame, clipping, tint and motion. It uses the actual height plus the gap at summon, and
    remembers that height for centring until the next summon. At the top edge a dragged window makes room for the current
    height without writing a different remembered position. Folding clips the contents from above.
  - Moving over the surface switches all hover blocks together. A local toggle keeps them open until the view is closed
    or its leave delay expires. Returning cancels the deadline. A drag keeps its value over a replacement tree, and
    scroll offsets and open views survive by id, including in the inactive branches. No toggle, hover or scroll waits
    for a process round trip. The input row keeps Space and the rest of the keyboard.
  - To try the example, install a development copy of Echo with `background` and `strip` true. Put `blocks normal` in
    its data folder's `on-start.txt` with an optional `strip.png` beside it. Or enter `!blocks normal` in its panel
    and leave the panel. Try `muted`, `steps`, `long`, `empty` and `group` in place of `normal`, or `!strip Title`
    for the original fields. The 96-high example uses a 316-wide row with a 72-square picture and a column of title,
    hover controls and remaining time. A divider separates a three-line view from that row. Toggle the room name
    to replace those lines with the scrolling list for as long as the pointer is there and another 500 ms.
- **A window of the plug-in's own** (the owner's wish of 2026-12-26: a plug-in that draws what the components cannot is in the panel
  all the same, with no second window). The tree is a `window` alone (`design.md`, section 4), and that window stands over the place
  under the input row, with a notice's strip left free under it (`app/hosted.rs`).
  - The host places it, shows it and hides it: with the input window, wherever that is dragged, and not under a confirm step. It stays right on top of
    the input window, which goes under it whenever it comes up. All of this is asked of it without waiting for an answer: one that hangs holds nothing
    up, and × and the switch from the panel are the host's. Neither window is the other's parent or owner, which would make
    one input queue of the two programs'.
  - It comes once the input window is nearly as large as it will be, and is given its place once, not on every frame of the way there.
  - The host shows a window of the plug-in's own process and no other, a top-level one, and asks again each time whether it still is that.
  - It is never activated, so that the box keeps the keyboard: the plug-in's window has `WS_EX_NOACTIVATE` and answers
    `WM_MOUSEACTIVATE` with `MA_NOACTIVATE`. What is typed is `input`. The keys the box has no use for are `key` events: the arrows up
    and down, Page Up and Down, Enter, Tab, the F keys, and what is held with Ctrl or Alt and edits no text; on the empty box
    Space, Left, Right, Home, End and Delete too. Enter is such a key and no `entered`. Esc closes the panel unless the tree says `back`: then it is the
    plug-in's, as is Backspace on the empty box. With `keys` in the tree every key is told, once however long it is held, and none is typed:
    for a plug-in that has a shortcut set by pressing it. × and Alt+F4 always close it.
  - Without a frame and with a transparent ground it looks like any panel: FinalTools' own ground, its corners and its edge show through.
    The plug-in leaves the lower corners free. Its window takes the size it is given, also when the scale changes.
  - Pressed while another program is in front, it cannot take the keyboard; the plug-in sends `front`, and the input window comes forward.
  - A plug-in that stops takes its window with it, and what is left of the panel says why.
- **A glow** says that something is over soon, on a gauge and on a dial's button, in the look the plug-in asks for. It covers
  nothing of a gauge's rings: all of it stands outside them. Yellow at step 1, orange at 2, red at 3. `stripes`: a band of warning
  stripes and a sign, at a gauge's lower right and a button's upper right. `crumble`: it falls to crumbs, as far as time is gone.
  `dust`: grains go round it, and fall in at step 3. `count`: a mark for each day left, or each hour at step 3, and at a gauge the
  number, `2D` or `19H`. `fuse`: a fuse burns around it, as far as time is gone. It is drawn again thirty times a second at step 1, else sixty,
  and not at the screen's pace; not at all while hidden. With the system's animation off each look stands still. In high contrast every look is the
  sign alone, in the system's colours.
- **The notice** a plug-in sends is shown in the strip under the tree, not in the hotkey notice window.
- While a panel is open the item and window menus and the paste of files are not offered; the paste of text is
  the focused field's.

## 6. The plug-in's thread and the session's actions

**Installed plug-ins.** When the program starts it reads the data folder's `plugins/<id>/` folders
(`plugins::Installed::scan`) through the store's own scan (`ft_plugin_store::install::scan`): each folder named like
an id, its `plugin.json` within the manifest's limit (64 KiB, read at most one byte past it, never whole) and checked
by `manifest::decode`, its id the folder's name, its program there. A folder that fails any of these is one the 我的扩展 page shows as not loading (`BrokenNow`), and it
has no row. A plug-in whose id is on the list in `plugins/disabled.txt` (one id a line, which the 我的扩展 page's
停用 writes) is left out too, each with a line in the log. The keywords the person saved on the 我的扩展 page
(`plugins.json`, written by the store) are the row's keywords in place of the manifest's, when they belong to this
installation (the settings name the folder's mark, `.install`) and pass the store's check of keywords again
(`record::check_keywords`); otherwise, or when `plugins.json` cannot be read (or is longer than 1 MiB), the
manifest's. A plug-in put into `plugins/` by hand has no mark of the store's: it is left out until the person
allows it on the 我的扩展 page (`store.md`, section 6), and keywords saved for it there are not used by the input window.
A `disabled.txt` that is there but cannot be read, or is longer than 64 KiB, leaves the last list read in force
(`plugins::Disabled`), with the reason in the log, rather than switching every plug-in on; before any list was read
that is none switched off, and a file that is not there is none switched off.
The rows come from that list, sorted by id; an icon the manifest names is read from the folder (at most 1 MiB). The
`desktop-tests` build lists the mock after them.

**Reading them again.** `app::plugins_changed()` says the installed plug-ins changed. The store (#60) calls it at the
end of each step that changes them, whether the step succeeded or not (`plugins::installed_changed`):
- a package installed or updated (`install_package`);
- a plug-in removed (`remove`);
- 停用 or 启用 (`set_enabled`);
- keywords saved on the 我的扩展 page.

It is also called once after the store's start, which may have put back or cleared what an unfinished step left
after the input window first read the folder.

**Before the store changes a plug-in.** An install or update, a removal and 停用 change the plug-in's files or take it
off the list, and the input window reads the list again only after: in between, the old list's manifest could go
with the new folder's program, and a program that runs on would do so unseen beside the new one. So before each of those steps changes the disk, the store, on the window's thread,
withdraws the plug-in from the input window (`gui::withdraw_plugin`, `Plugins::withdraw`): its open panel closes
there and then and the plug-in is stopped at once (`Stop`); a panel of it closed a moment ago, whose plug-in is
still in its `Close`'s grace, has that plug-in stopped at once too (the window keeps the `Stop` of each plug-in in
its grace, by id), and a `Close` not yet begun is not begun; its generation ends, so what is queued for it is dropped
and an opener not yet run is not run (one already starting the program checks the `Stop` again and ends it); and its rows are withheld from the list as it was read, neither shown nor opened, from the typed text or by
their place, until a list read by a rescan started after the withdraw comes (a rescan already on its way may have
read the folder before the change, and leaves them withheld). The process of each is waited for, two seconds at most; then the step goes on, and its `plugins_changed()`
brings the list that shows the plug-in as it now is. 启用 and saved keywords change no program and withdraw nothing.
Known limit: the rescan is not tried again when it cannot be started (its thread fails to start); the rows withheld
wait for the next rescan that comes back, at the store's next step. Any thread may call it: it sets a flag and posts `WM_UI`, and the window's thread, in that
message, starts `Plugins::rescan`, which reads the folder and decodes the icons on a thread of its own (`plugin
scan`), with the same scan as at the start; several calls before the window takes them are one rescan, and only the
latest rescan's list is taken. When the list comes (`Plugins::poll`, `rows_changed`), it replaces the old one at
once, no restart: the rows for the text in the box are made again, an exact keyword selecting its row as typing
does, and take their lines from the session's. The open panel's plug-in, if it is still in the list as it was (the
same manifest, whatever keywords the person gave it since), keeps its panel. If it was removed, switched off or
updated (its manifest is another, a new version among it), its panel closes and it is stopped at once (`Stop`), as
a close of a plug-in at work, and the box is emptied as on any close: the old program does not run on, and the next
open starts the new one.

**A thread for each open panel.** Opening a panel starts a thread for the plug-in, which starts its program and tells it
`open` (under a `Stop` the window keeps), so neither happens on the window's thread; the panel shows 正在打开插件… until the
first tree. The window hands the thread its calls in order (the input, each event, each drop, the answers to reads
and writes), and a newer input replaces one still waiting. An event or a drop carries the number of the tree on
screen when it was made, and the thread checks it against the latest tree the session gave before the session gets
it (section "Generations" below). The thread sends back what the plug-in did, asked or
not, and wakes the window (`WM_UI`), which carries it out (`Plugins::poll`); it sends the next batch only once the window
took the last, so a plug-in that never stops sending waits for the window and not the other way round; the dropped files a tree's pictures
name and the bytes of a picture the plug-in sent, which only the session holds, are sent along. The session itself
checks every message and tree, the request numbers and the budgets (`design.md`, section 5); the
window checks each tree again before it is drawn.

| The session's action | Done here |
| --- | --- |
| `Ui` | The tree replaces the last; the dropped files it shows as pictures are decoded on the I/O thread, once each (files up to 64 MiB); the pictures it no longer shows are let go at once |
| `Read` | The file is read on the I/O thread and handed to the session (`file_read`): `data` with the bytes, `missing` for a file that went, `too_large` over the payload limit, `failed` otherwise, within the limits below |
| `Write` | Written on the I/O thread by the rule below and answered (`written`) with the path as written, or `failed` |
| `Reveal` | 打开所在文件夹: the file's folder in Explorer with the file selected (`SHOpenFolderAndSelectItems`, through `ft-actions-win`), on the I/O thread, which holds a COM apartment; never the file itself. The session lets one through for each event, in answer to the person's action, for a file this plug-in wrote |
| `Http` | Sent on one of the plug-ins' HTTP threads through the update module's WinHTTP (`ft_update_win::http::plugin_request`, a function for plug-ins beside the update's own, which are unchanged) to the address the session checked (`https`, `ft_plugin_core::url`'s parse), with the plug-in's method, headers and body; automatic redirects, cookies and authentication off and the automatic sign-in at its highest level, so a `3xx` comes back as it is and nothing of the person's goes with it. Answered `response` with the status, the headers and the body whatever the status, `too_large` for a body past the payload limit the host's `Limits` give a frame (not kept past it), `unreachable` for no connection, no name, a TLS failure or a timeout (the name, the connection and each round sent 15 seconds each, as for the update; the answer and each round of it the request's own `wait`). A `desktop-tests` build sends nothing and answers `unreachable` (a test build reaches no network, the update's rule 2) |
| `Save` | Written on the plug-in's own thread as the session asks, by the rule below, and answered (`saved`) |
| `Picture` | Its header read on the plug-in's thread for its width and height; decoded on the I/O thread (`Picture::from_sent`: at most 4,096 pixels a side and 64 MiB to decode, tighter than a dropped photograph's 16,384 and 512 MiB) and kept by its id for the tree's `picture` and `icon` components and row icons; one past the limits (below) is not decoded. The same picture sent more than once in one batch is decoded once, with its last bytes. An installed plug-in's icon takes the same tighter limits |
| `Notify` | Shown under the tree until the next one or the close |
| `Close` | The panel closes; the plug-in's thread has ended with it |

**Faults.** A plug-in that runs past the time for one message (`Fault::Time`, two minutes by default) is ended and
leaves its panel up with 插件处理超时，已停止 in the notice strip, over the last tree it drew; it takes nothing more,
and Esc closes the panel as usual. In the same way the panel says 插件意外退出 of one whose process ended by itself, and
插件无法启动 of one that did not start or ended before its first answer. A stop the program made while the panel stays (none
does today) says 插件已停止. Any other fault (a bad message, a budget passed) ends the plug-in and closes the panel, with a
line in the log.

**Writes.** A file the plug-in writes goes into the folder of the dropped file it names (`beside`), and when it
names none, into the person's Downloads folder (the known folder `FOLDERID_Downloads`); there is no setting. It is
never written over a file that is there: the name the plug-in asked for (already checked by the protocol: a plain
name, no folder, no device name, no blocked extension) is created only if it is free, otherwise `name (1).ext`,
`name (2).ext`... up to 999, so the dropped file itself is never overwritten. Each written file carries the mark of
the web, a `Zone.Identifier` stream with `ZoneId=3`, so Windows treats it as downloaded (SmartScreen, Office's
protected view) whatever its extension; a file that cannot carry the stream (a drive without streams) is removed
again and the write is answered `failed`. The plug-in is told the name as written and a number it may reveal it by.

**Records.** What a plug-in saves is one file, `plugin-data/<id>.bin` in the data folder, beside `plugins/` and not in it,
because an update replaces the plug-in's own folder whole. It is encrypted with DPAPI for the person's Windows account,
the plug-in's id mixed in, since it may hold a service key; another account, another computer or another plug-in's id
does not open it. That keeps it from other people and from a copy of the folder, not from a program running as the same
person. Inside, the bytes follow the mark of the installation that saved them (`store.md`): an update keeps the mark
and so the record, and a plug-in removed and installed again starts with nothing. A folder put there by hand has no such
mark and is given one, the file `.kept`, when it is first opened; nothing else in it is touched, and an update from the
store carries it over, so the record stays. A panel saves only while
its plug-in's folder has the mark it was opened with, so one replaced by hand under an open panel gets nothing of it. The file is written whole beside the
old one and renamed over it. Removing the plug-in deletes it (on a
thread of its own, and only a record saved by the installation removed; one that cannot be read is left to the next start), a start deletes those of plug-ins that are gone (only when
the start could read every plug-in there is), and uninstalling FinalTools deletes it with the data folder.
A save is done on the plug-in's thread before its answer is handed to the window, so a panel closed right after loses
nothing. It is not done once the plug-in was stopped or opened again (whether or not that panel is still open), nor
when the folder's mark could not be read or made (`open` says `failed` then), and reads, saves and removals wait for one
another, so a new panel never reads a record an old one is still writing.

**Nothing heavy on the window's thread.** Reads, writes, decodes, a drop's look at its paths and 打开所在文件夹 go to
one thread of the plug-ins' (`plugin-io`, started with the first job), and HTTP requests to others (`plugin-http`,
so a slow server holds up no read or write): one more is started with each request until there are 8, as many as a
plug-in may have on their way, so no request waits for another; each posts `WM_UI` after each
result, and the window's thread takes the results in that message: a read's bytes and an answer go to the plug-in,
a decoded picture is drawn. A request on its way when its generation ends (below) is cancelled: WinHTTP runs it in
its asynchronous mode and the thread looks at the generation every 50 ms while it waits, so it ends with its connection
closed even while a server that says nothing has minutes left.

**Generations.** Each open panel's session has a generation, a number the window gives it when it opens; the
plug-in's thread and the I/O and HTTP threads share the live one. It ends (no generation is live) when the panel
closes (Esc, the ×, the plug-in's own close, a fault that closes it), when the plug-in runs out of
time or is stopped while the panel stays (`Time`, `Cancelled`; the plug-in's thread ends it itself, before the window
hears of the fault), and when a rescan finds the plug-in removed, switched off or updated. A rescan that finds it
still installed as it was keeps the generation: its session goes on, and the answers it waits for are its own. Every piece of work
queued for a session carries the generation it was made in, and an event or a drop the number of the tree it was
made on: an event, a drop, a read, a decode, a write, a request, 打开所在文件夹. Before it is handed on or carried out
it is checked against the latest: a job of a generation that is not the live one is not carried out (nothing is
read, written, shown or sent for a session that stopped) and comes back skipped; a result of one is dropped; what
the work held goes with it as it is skipped or dropped (and the calls still waiting for a plug-in whose thread ended
go with that thread); nothing but its `Close` is handed to a session whose generation ended. An event is checked twice: by the window against the tree on screen (the component it names still there, of
the kind that tells it, a button enabled, a list row and row button its own; a drop's zone still there), and by the
plug-in's thread against the latest tree the session gave, which may be newer than the one on screen: two clicks
on 开始 queued behind each other both pass the window's check, and the second, made on the tree the first one
replaced (开始 disabled), is dropped there and never reaches the session. A drop is checked the same way after the
I/O thread looked at its paths.

**The limits, per open panel.** Each session has books of its own, shared by every thread its data passes through:
its plug-in's thread, the window's, and the I/O and HTTP threads. What is counted is held by the data itself, a
count that goes with it from thread to thread and is let go wherever the data goes: taken by the session, written,
decoded into the picture kept, or dropped (a job not carried out, a result of a generation that ended, a call to a
plug-in that stopped). So there is no moment when data the host holds is uncounted, whichever thread or channel it
waits in, and however long the window waits to take it:

- What the session asks for (a read, a write's bytes, a request's body, a picture's bytes) is counted on its
  plug-in's thread, as its actions come, before they are handed to the window. One past the limits holds no data on
  its way: its bytes are let go there, and the window answers it at once.
- A request's body counts until the request is done; then, on the HTTP thread and in one step of the books, the
  answer's body takes its place, and counts until the session has taken it. An answer past what may wait is told
  `too_large` there, its body let go on the HTTP thread.
- A read counts until the session has taken its answer; a write until it is written; a picture by what decoding it
  takes until it is decoded, then by its pixels while it is kept.
- An answer's count (a read's or a request's) goes as soon as the session's handler returns, before what the session
  asks for in return is counted: a plug-in that reads one large file after another, each in answer to the last, or
  asks for a request in the place of each answer, is not refused for the answer it has just taken.

Answers waiting for a slow plug-in count as much as work on its way. Beside the limits of each kind, the host holds
at most 512 MiB for one plug-in in all (twice a frame's payload: any one kind may be used up to its own limit, not
all of them at once); a piece past it is refused as one past its own limit is.

- **Reads**: at most 16 on their way or answered and not yet taken by the session, and at most 256 MiB counted by
  the files' sizes when they were dropped (one file as large as a frame's payload). A read past either is answered
  `failed` at once, with no bytes; a file that grew past its dropped size since is `failed` too, one larger than the
  payload limit `too_large`. The protocol has no "busy" answer; if the model adds one, this is where it goes.
- **HTTP requests**: at most 8 on their way or answered and not yet taken, at most 256 MiB of the bodies on their
  way, and at most 256 MiB of the answers' bodies waiting for the session. A request past the first two is answered
  `unreachable` at once (the protocol has no "busy" answer; `unreachable` is the one that says the request did not
  get to a server); an answer past the third is told `too_large`, its body let go. The answers still arriving, of all
  requests together, take at most 256 MiB more: one that would pass it ends there, `too_large`.
- **Records**: at most 8 MiB, on the plug-in's thread only.
- **Writes**: at most 16 on their way and 256 MiB of their bytes together; a write past either is answered `failed`
  at once.
- **Pictures**: at most 64 MiB held by the pictures, decoded (their pixels, at most 1,024 a side) or being decoded:
  a dropped file counted as the largest a decode gives, a sent picture by its encoded bytes plus what its header
  says decoding takes (width × height × 4), each decode by itself, so a picture sent again while an older decode of
  it waits counts both until the older comes back (its result is then dropped for the newer). A sent picture is
  counted when the session sends it, while the pictures a tree in the same batch stops showing still count: they go
  only as the window draws that tree. Dropped files are decoded four at a time, the next ones starting as results
  come back and only while the limit allows (and the whole: a file waiting for room starts once counts go, the
  window looking at the waiting files again after every result and every answer of the plug-in's); a picture the plug-in sends past the limit is not kept (logged; the protocol has no answer to `picture`), and its component
  shows the placeholder. A file's or a sent picture's decoded copy goes as soon as a tree no longer shows it (a sent
  picture that came before the tree that shows it waits for that tree), and the panel drops it from GPUI's atlas as
  the next frame is drawn.

## 7. Tests

- `ft-ui`, headless on `TestAppContext`: every component is drawn with a size and a click on a button, a row or a
  row button is told with its ids (a disabled button tells nothing); typing in a panel field tells each change and
  Enter the submission, and leaves the box alone; dropped files are told as dropped, every path, whatever the zone
  takes (the host filters them off the window's thread), nothing for a drop elsewhere, right after keystrokes; Esc goes to the host
  and a closed panel gives the box the focus; a new tree keeps the focus, the selected row, the typed text and the
  scroll, replaces a changed value and sends the focus back to the box when the focused control went; the keys walk
  the controls and work the list; the focus scrolls into sight and Enter presses only a control in sight; the chosen
  row button is kept by its id; a masked field draws dots, still tells the value, and shows the text once a new
  tree unmasks it. And, without a window: a masked text field lets nothing be copied or cut and its word keys go to
  the ends; the zone's extensions by name alone (nothing looked at on disk),
  the tab stops, the wanted height, the five picture kinds (a TIFF, which GPUI's decoders read, is refused) and the
  size bound.
- `ft-ui`, the parts of a form and a page: a toggle and a select told once by the pointer and by the keys, not when off or out
  of sight; the menu's keys, its focus given back, a tree that changes under it; the first action by Enter in the box and
  Ctrl+Enter elsewhere, the shortcuts, none of them while a key is held; a text area's rows, its keys, its undo, its scrolling
  and the panel's past its end; a document's link told, its height; the actions in the bar at the bottom however far the panel is scrolled; the
  line for a kind that is not known. In `ft-plugin-core`: `released.jsonl` read line by line, a document's marks, every limit.
- `ft-launcher-win`: the keyword match and its marks, the arrow keys over rows and picks, the mock through the whole
  path on its own thread (opened with a first input, a dropped file numbered and read back, its preview decoded, a
  row button, the sent picture, its own close), a fault stopping a plug-in, 正在打开插件… until the first tree, the
  mock's manifest and tree passing their checks and its BMP decoding. The host's part: closing a plug-in at work
  stops it and its thread ends at once; an idle one is told `close` and one that hangs in it is stopped after the
  grace; a plug-in out of time leaves its panel up saying so and takes nothing more; and through real
  processes, with the example plug-in: its whole use, the time limit, an exit, a panic and a program that is none each
  leaving the panel up to say so, a close while it spins ending it at once, and the next one waiting for it to be gone. Writes: beside the dropped file or in Downloads, the next free name, never over
  the dropped file or a folder, the mark of the web on each; the mock's write answered and its folder shown. The
  installed plug-ins read from a data folder (a folder whose manifest names another id, a broken manifest and a
  switched-off plug-in left out, the icon read) and the test builds' list of the installed ones and the mock. HTTP
  against a server of the test's own on 127.0.0.1 (the address plain `http`, which the session never lets through
  and the transport takes the same way): a `POST` with its headers and a body of 70,000 bytes answered with the
  status, headers and body, a `302` come back as it is and not followed, closing the panel cancelling a request
  whose body is on its way (the server can no longer send) with nothing answered, requests past the limit answered
  `unreachable` at once, and the program's own system refusing an address that is not `https` without a connection;
  in `ft-update-win`, the plug-in request alone: method, path and query, the plug-in's headers and the body as sent,
  no cookie sent back, an error status with its body, a redirect not followed, the body's limit, a cancel before
  the connection and on the way, and no server. Reading again: a plug-in installed after the start showing in the
  input window's rows (its exact keyword selecting it) after a rescan, switched off and removed leaving them, a
  fixed list not read again; an open panel of another plug-in staying through a rescan, and one whose plug-in is
  switched off closing with the plug-in (spinning in the host) stopped at once; `plugins_changed` asking for one
  rescan however often it is called, and the scan reading the folder each time. Through the store's own steps (#60,
  the store's state over a temporary data folder, its completion points counted): a package installed getting its
  row; 停用 closing the plug-in's open panel with it stopped at once (it spins in the host) and taking its row, 启用
  bringing it back, 移除 while its panel is open doing the same as 停用; an update closing the open panel with the
  old one stopped, the row and the next open the new version's; a folder the 我的扩展 page shows as not loading (its
  program missing) having no row; keywords saved on the 我的扩展 page being the row's keywords with the open panel
  staying, and 恢复默认关键字 bringing the manifest's back. Before the store's change (review of #61 on #60): an update
  of the plug-in whose panel is open has the panel closed and the plug-in stopped while the files on disk are still
  the old version's; between the change and the new list the row is neither shown nor opened, by Enter or by its
  place, and a list read by a rescan started before the change does not bring it back, the one after does and opens
  the new version; an opener on its way when the store changes the files is not run; 停用 and 移除 withdraw before
  `disabled.txt` lists the plug-in and while its folder is there, 启用 withdraws nothing; saved keywords that no
  longer pass `record::check_keywords` give the manifest's. Round 2 of that review: a plug-in in its `Close`'s
  grace (spinning there) stopped at once, well within the grace, when the store updates it, removes it or switches it
  off, before the disk changes; a `Close` not yet begun when the store withdraws the plug-in not begun; 停用 that
  would make `disabled.txt` longer than its limit, and settings that would make `plugins.json` longer than its, refused
  with the page saying so and the files as they were. Fix
  round 1: an exact keyword first (`tiny` before `tinyimg`), the
  rows' cap, a text put in by the program forgetting the selection, a stale event or drop dropped against the new
  tree, a drop's folders out before the one file, reads bounded while on their way, two hundred dropped pictures
  decoded off the thread a few at a time within the limit and let go with the tree, a confirm step over an open
  panel keeping it (`app.rs`, with the real session), the answers with a clock of their own, with the mock and a real session
  and with a real process (`app/plugins/answers.rs`), a text for the window before with the keys stood in for (`give.rs`), a press elsewhere told from files on their way in (`app/away.rs`), Alt+F4 closing a panel (`gui.rs`), a plug-in pinned by its row; and in
  `ft-launcher-core`, reserved lines keeping the session's selection inside the lines left. Fix round 2: two clicks
  queued with no settle between them, only the first reaching the plug-in, and every stale event and drop behind it
  dropped by the plug-in's thread; a drop filtered on the I/O thread before the one file is taken (a gone or
  unaccepted first path not pushing out a good second, at most 256 files); `Time` and `Cancelled` with a write, a
  request and 打开所在文件夹 queued, none carried out whether the window had handed them on before the stop or after,
  and nothing still counted; a plug-in asking for 16 more reads for every answer while it takes its time, never more
  than the reads' limit waiting; HTTP answers waiting for the session bounded and one past the bytes told
  `too_large`; the same picture three times in a batch decoded once and a second batch's decode counted beside the
  first's; a small PNG that says 5,000 pixels a side not decoded; an unreadable `disabled.txt` keeping the last list;
  the box empty during a confirm step over a panel and the plug-in's input back after Esc, typing or a summon, and a summon while a panel is open
  keeping the plug-in's input (`app.rs`, through the session's own effects). Fix round 3: answers counted from the
  moment the HTTP thread has them, before the window polls (three answers of 10 bytes waiting in the channel to
  the window are 30 bytes counted); with most of what may wait already waiting, request after request finishing
  while the window takes nothing, the answers waiting never past their limit, each request keeping its place from
  body to answer and the ones past it told `too_large`; writes and a sent picture counted while their batch waits for
  the window, a write past the writes' limit holding nothing; a hide keeping the panel and its input, for a day and
  with a confirm step shown from hidden in between (`app.rs`); in `ft-ui`, the × told once and drawn for a plug-in's
  chip only, and a covered panel coming back with what was typed in it. Fix round 4: exactly 512 MiB held across three
  kinds, one byte more of any kind refused and an answer one byte past it told `too_large`, and what was let go held
  again; three reads one after another, each asked for in answer to the last and each counted as just over half the
  reads' limit, all answered; a request asked for in answer to each of the first answers while every request's
  place is taken, none answered `unreachable`; a dropped file waiting to be decoded while the whole is held, decoded
  once the session took the read that held it. And the property test
  (`no_interleaving_breaks_the_generations_or_the_books`): every loop (the plug-in's, the I/O and HTTP threads', a
  rescan, a close's grace) runs as turns a seeded generator orders, with clicks, row clicks, drops, inputs, the
  plug-in's own trees, reads, writes, requests, pictures and stops (out of time, stopped, its own close, a close,
  a removal by a rescan) in between, 300 trials of 80 steps; no request, write or 打开所在文件夹 may be carried out
  for a session that stopped, no event or drop of a replaced tree may reach the session, no count may go below
  nothing or pass its limit, the host may hold no more than 512 MiB, and once nothing is on its way nothing may
  still be counted. The test keeps a ledger of its own, apart from the program's books: the answers its HTTP gave
  each session and those the session was handed; at every step the answers the books count for the live session
  are, piece by piece and byte by byte, those the ledger has given and not yet handed. Taking out each guard in turn
  (the skip of a stopped generation's jobs, the plug-in thread's check of the latest tree, the release of a taken
  answer, the release at a stop) made it fail in round 2; in round 3, an answer left uncounted on the HTTP thread
  makes the ledger's check fail, and the two tests before the window polls with it. In `ft-ui`: Enter on a list row only while the row itself is in sight, with a list taller than
  the panel and with the list or the panel scrolled away; the sent picture's header read before decoding and its
  tighter limits. In `ft-update-win`: only `localhost` and a literal loopback address go without the proxy
  (`127.evil.com` goes through it).
- The walk through the release build with `desktop-tests` (the mock): the keyword's row, the panel, a picture
  dragged from File Explorer into the zone, the list and the buttons, Alt+F4, Esc twice, a deactivation hiding the
  window once the panel is closed; the masked field, the written file and 打开所在文件夹, 超时 and the panel saying
  so, and Esc while 忙 works.
- Requests side by side: 8 at the system's HTTP together, and the same loops serving the next 8; answers arriving
  together sharing one limit. In `ft-update-win`: a silent server waited for as long as the request says and no longer,
  a wait of minutes ended by a cancel at once, many requests waiting together. Records: back as saved and not readable on
  disk, the longest one, a damaged one, one of another installation or of another plug-in, one the disk does not give
  (kept, never written over), saved before the panel closes and not after a stop, kept by an update and gone with a
  removal, swept at a start.

## 8. Set aside

- Choosing files for a drop zone through a file dialog (the model allows a host to offer one): no keyboard way to
  hand a file over yet.
- The plug-in's `notify` in the hotkey notice window: it is shown inside the input window.
- A `text_field` whose value a plug-in wants to clear to what it already was (the model keeps the typed text while
  `value` is unchanged): the model crate's matter.
- A "busy" answer to `read` and an answer to a `picture` past the host's limit: the protocol (the model crate's) has
  neither. A read past the limits is answered `failed` at once, so the plug-in does not wait, but it is not told it
  was the limit; a picture past the limit is left out with no answer, as the protocol has none for `picture` (a
  plug-in does not wait on one either: `picture` is not a request). Telling the plug-in why takes a change of the
  model crate's types; set aside for the coordinator.
