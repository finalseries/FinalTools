# 10-screenshot-overlay: the capture screen (2026-12-23)

The owner's request: the glass of `docs/09-glass` for the capture screen, tools and their adjustments apart, one
control for colour and one for size, layers, text recognition on the bar, a better box detection, a pixel grid in the
loupe, and the right button as a way out. This document says what the screen does now and where each part lives.

## 1. The two rows

| Row | Contents, from left to right |
| --- | --- |
| Main, always there | **Capture**, a grip, the nine tools from the arrow on, undo and redo, long picture, text recognition, pin, save, the bin, and select and move at the far right |
| Second, only for a tool or a layer at hand | Size; colour; which layer is selected, one up, one down, delete |

- **Capture** is the one wide, filled button. It copies the picture and closes, as Enter does.
- **The bin** gives the capture up, as Esc does. With marks that were not exported it asks first.
- **Size** is one slider with its number. For a redaction it is the strength and starts at the least one that is safe.
- **Colour** is one button in the colour at hand. It opens the palette: a field for saturation and value, a strip for
  the hue, the six preset colours, and the system's dialog under the last button. A redaction has no colour, so the
  button is not there.
- A name shows beside the button under the pointer. Icons have no other text.
- The bar is centred on the selection and kept inside the monitor.
- It is placed with room for both rows, so the second one never moves the first. It can be dragged by any blank
  glass. Where the monitor is too narrow for it, all of it is scaled down.

## 2. The way out

The right button acts when it is let go, and only if it was pressed on this screen too. It closes the palette if that
is open, and otherwise does what Esc does. Both cancel no more than a running recognition that began on the bar.

## 3. Layers

Every mark is a layer, in the order it was drawn. With the pointer tool a press takes hold of the topmost one there;
the last mark drawn stays selected, so it can be corrected at once.

- A selected layer has a border and handles. So does a mark while it is being drawn, redactions above all: what a
  mosaic covers has to be plain while its edges are still moving.
- Arrow keys move the layer by one pixel, with Shift by ten. Delete removes it. The second row changes its size and
  colour, and puts it above or below its neighbour. Each of these is one step of undo; one drag of a slider is one.
- A redaction works on what is below it. Moving a layer above one shows that layer, and nothing of what is covered.

The border and the handles are never part of a copied, pinned, saved or recognised picture.

## 4. Finding boxes and controls

A click takes the smallest box or control under the cursor. Turning the wheel away goes out from there: the box around it, the
window, the monitor. Turning it back goes in again.

They come from two places.

**Boxes** come from the frozen picture alone (`ft_shot_core::region::boxes`): areas of one colour or a slow gradient,
and whatever lies between those. An area is a box if it reaches most of the way along all four sides of the rectangle
around it. The search runs once for each monitor, after the first frame is up.

**Controls** come from the programs themselves, through UI Automation (`capture/controls.rs`): a button without an
edge, a row of a list, a link. Only rectangles are read, and only of what is on screen: no names, texts, values or types.

- **Both are needed.** Programs do not tell of a card or a coloured area, and the pixels do not show where a row ends.
  Where both find the same area within 3 logical pixels, the box stays, because it is exact.
- **Nothing waits for it.** The reading starts right after the picture is taken, on its own thread: the window under the
  cursor first, then every other one of which a part can be seen. What is not there one second after the trigger is not used.
- **A slow program is asked once.** Windows cannot break off the call: with its own time limit at half a second, one window with
  5,711 controls still took eight. The thread is left behind, and that program is not asked again while it runs.
- **New programs are asked twice.** Browsers and what is built like them prepare the tree only when first asked; the
  second time, 300 ms later, has the rest. That can cost them some memory, which is why there is a setting.
- **Limits.** The picture is frozen and the answer is not, so a page that scrolls in between has its controls a little off.
  Games, programs that draw everything themselves and those run as administrator tell nothing. The window and the
  monitor are always there as the next levels.
- The wallpaper has no boxes: a click on it takes the monitor. The setting that turns detection
  off turns off everything here; the one for controls leaves the boxes.

## 5. The loupe

15 by 9 pixels of the screen, each a block of 16 logical pixels with a line between it and the next. The row and the
column of the cursor are tinted, and the pixel itself has a black and white frame that shows on every colour. Blocks
beyond the edge of the desktop are black, without the tint.

## 6. Recognition on the bar

The button reads the picture as it would be exported, so text under a redaction stays unread. The result opens in a
window with the picture on the left and its text on the right; the line between them can be dragged, and the picture
fits its side. The capture closes. If nothing is found, or it fails or is cancelled, the bar comes back
with every mark. If there are marks that were not exported, it asks before it starts.

### The window of the result

Above the text and the picture is a row of menus; below them are the number of characters and lines, the language that
was read, and 复制全部.

| Menu | What it does |
| --- | --- |
| 语言 | Reads the same picture again in another installed language. |
| 版面 | Puts the words together again without reading: as the lines stand, as paragraphs, in one line, as a table with tabs between its columns, or with the spaces kept. |
| 整理 | Blank lines, spaces, full-width letters, Chinese marks, upper and lower case, simplified and traditional characters. Of the selection if there is one, else of everything. |
| 提取 | The links, mail addresses and phone numbers in the text; choosing one copies it. |
| 设置 | Copy at once, show the picture, frame the words in it, the size of the text. |

Each change of the text is one step for Ctrl+Z. A language and a layout count for the window alone until 以后都用 is
chosen in their menu; the items of 设置 are kept at once. The same five preferences are on the settings page 截图与贴图,
under the names `ocr_layout`, `ocr_copy`, `ocr_picture`, `ocr_marks` and `ocr_size`, beside the language that was there
before. The helper sends a change to the host, which alone writes the file; a backup from before these keys is read
with their defaults.

The words, their places and the layouts are in `ft-shot-core`, `ocr/page.rs` and `ocr/tidy.rs`; the window in
`ft-screenshot`, `result_window/`. Reading stays the system's own and on this computer: nothing is sent anywhere, so
there is no translation and no search here.

### The pins' own window

贴图管理 in the input window lists every pin with a small picture. Each can be shown or hidden, found (it comes to the
front), kept on top or not, copied, saved and closed; all together can be shown, hidden or closed. The helper draws the window
and keeps the pictures (`pin_window/manager.rs`); the host asks only for the window to open and is told no picture and no text.

While there are pins, hidden ones counted, the end of the input row has a pin with their number, before what plug-ins show
there and under the same rule: the box is empty, nothing is attached and no panel is open. The pointer on it brings how many there are and how
many are hidden; a click opens the window above. It goes with the last pin. The host knows the numbers from the state the helper sends anyway
(`ft-launcher-win`, `app/shot/launcher.rs`; drawn in `ft-ui`, `gauge.rs`).

### The light around a new pin

A pin lies exactly over what it is a picture of, so nothing would show that it is there. A light in the accent of the
capture screen comes on around it, breathes three times and stands. It goes at the first click, drag, turn of the wheel or key on
the pin, or fades after ten seconds; a new capture, hiding the pin and a change of the screens put it out too. Found
from 贴图管理, a pin has it again. On a side with no room, as around a picture of the whole screen, it goes inwards from the edge
of the screen. It takes no input, never the focus, and is in no picture that is copied or saved. Without
动画效果 in Windows' settings it only comes and goes. When and how strong: `ft-shot-core`, `pin/glow.rs`; its windows:
`ft-screenshot`, `pin_window/glow.rs`.

### The key

With no key of the person's own, a capture starts by Alt+Shift+S while FinalTools is Windows' screenshot program, and by
Ctrl+1 while it is not (`shot_settings.rs`, `follow_system`). A hotkey is taken from every program, so Ctrl+1 no longer
reaches a browser, say; 清除 leaves the capture without a key, and that stays so. When the person gave that combination
to another action of the plug-in, theirs counts: the capture has no key, the page and a notice say so, and it is back as
soon as the combination is free. An imported backup is read by the same rule. The choice in Windows
is followed while FinalTools runs, by the shell's notice of a changed association (`snip.rs`); it is also read again at the
page and at a capture. A question Windows does not answer leaves the last answer in place.

## 7. The glass

The helper draws this glass itself (`ft-screenshot`, `glass.rs`), because it has the picture that lies behind: the
blur is real and the rim bends what is behind it. White text has at least 4.5:1 on it over any picture; the tests in
`glass.rs` check that over the hardest ones. The bar is dark in both themes, since it lies on a picture and not on a
window of the theme.

The questions before a loss and the system's colour dialog are still Win32 windows.

## 8. Where it lives

| Part | Place |
| --- | --- |
| Layers, undo, size, style | `ft-shot-core`, `annotate.rs` and `annotate/` |
| Boxes; levels | `ft-shot-core`, `region/boxes.rs`; `region/detect.rs` and `region/selection.rs` |
| Rows, palette, hit test; their painting | `ft-screenshot`, `overlay/toolbar.rs`; `overlay/toolbar/paint.rs` |
| Glass and icons | `ft-screenshot`, `glass.rs` and `glass/icon.rs` |
| Border, handles, the labels for size and hints | `ft-screenshot`, `overlay/frame.rs` |
| Mouse, wheel and keys on the bar and the layers | `ft-screenshot`, `overlay/interaction.rs` |

The preferences that go between the host and the helper gained a strength for redactions, the host can ask for the
pins' window, and the preferences of recognition go both ways, so the protocol's version is 13 (`ft-shot-core`, `wire.rs`). Host and helper of different versions do not work together. No dependency was added.

## 9. Looking at it

`cargo run --release -p ft-screenshot --example shot-boxes -- <in.png> <out.png> [dpi]` draws the boxes found in a
picture into a copy of it and prints how long the search took.
