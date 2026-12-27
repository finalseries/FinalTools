# 11-long-screenshot: a long picture of a page that scrolls (2026-12-24)

The owner's request: a long screenshot (长截图). The owner chose that **the user scrolls**, and that `Esc` cancels while it
lasts. This document says what it does, why it is made this way and what it can not do.

`specs/03-actions.md` leaves this to the screenshot plug-in since its second edition. Its own `截图` action still opens the
screenshot tool of Windows (REQ-336).

## 1. What the user does

1. Select a region on the capture screen, as for any picture, and press **长截图** on the bar.
2. The capture screen goes away. The region keeps a border, and a small bar beside it says how to go on.
3. Scroll down in the program, by any means and at any speed that keeps part of the last view in the region. The bar
   shows the size so far, and a small preview shows the end of the picture.
4. **完成** pins the picture where the region was. If there is no memory for the pin, the picture stays and the user can
   try again. Copying, saving and text recognition are in the menu of the pin.
   **取消** or `Esc` gives it up.

The button is off while there are marks, for they would stay in place over a page that moves, and for a region less than
64 pixels wide or high. Marks on the long picture are not offered.

| The bar says | When |
| --- | --- |
| 请稍候 | There is no first frame yet, for example behind the lock screen |
| 向下滚动页面 | The first frame is there. Nothing was added yet |
| 1200 × 5400 | The size so far |
| 请继续向下滚动 | The view is above the end of the picture, also by many views. Nothing is added twice |
| 接不上，请往回滚一点 | For 0.4 seconds no frame has fitted the picture. The preview marks its end with 滚回这里. Scrolling back to the last part goes on from there. Pressing 完成 within that time shows this first, and pressing it again finishes without the last view. The same goes for the next line |
| 内容可能不全，可再按完成 | After 完成: something that does not scroll was over a part of the page in every view, or a wide part beside the page showed something else and did not go along. Going on in short steps can bring up what was covered. At the end of a page with a floating button this is common. Pressing 完成 again takes the picture as it is |
| 已到长度上限，请完成 | 512 MiB of pixels, the longest side a pin can have, or no more memory. The picture so far is kept, even if the bar can not be drawn again |

**The preview** is 200 logical pixels wide and shows the end of the picture, for that is where something is added. It is
beside the region if there is room, on the other side than the bar if that is there. Else it is over the right edge of the
region, if that is three times as wide, and is left out of what is read as the bar is. If neither works there is none. The
wheel and the pointer go through it. It is drawn at most every 80 milliseconds, from 16 pixels of the picture for each of
its own, so it takes as long for a picture of 30 000 rows as for a short one.

## 2. What it does not do

- **It sends no input.** Scrolling for the user would need simulated input, which the screenshot helper may not send.
- **It hooks nothing.** `Esc` is a hot key of the bar's window (`RegisterHotKey`), only while the bar is there. If another
  program holds that key, the button is the way out and does not name it. Other programs do not get `Esc` for that time.
  FinalTools itself does: while one of its windows is in front, such as the question before it quits, the key is let go.
- **It asks other programs nothing.** It sees pixels and no scroll bars or documents.
- Pictures stay in the memory of the helper, as all captures do.

## 3. The parts

| Where | What |
| --- | --- |
| `ft_shot_core::stitch` | Puts frames together. Pure, and tested without a screen |
| `ft_shot_core::stitch::near` | The second look at frames that do not fit pixel for pixel |
| `ft-screenshot/src/scroll/progress.rs` | What the frames amount to, and what to say |
| `ft-screenshot/src/scroll/bar.rs` | Where the bar and the border go, and how the bar looks |
| `ft-screenshot/src/scroll/preview.rs` | Where the preview goes, and how it looks |
| `ft-screenshot/src/scroll/reader.rs` | Reads the region on a thread of its own |
| `ft-screenshot/src/scroll/mod.rs` | The windows and the hot key |

The region is read again as soon as the last reading is done, or 8 milliseconds later if nothing changed. At most three
frames wait, beside the one that is being added and one that waits for room. The first frame is there before that begins. 完成 asks for one
more reading and adds every frame up to that one. All pins are hidden for that time, whatever the setting says, since one over
the region would be in every frame. The bar goes below the region, above it or at a side. If the region leaves no room, the
bar goes inside and is left out of what is read (`WDA_EXCLUDEFROMCAPTURE`, Windows 10 version 2004 and later). On an older
Windows the button is off for such a region. A change of the monitors ends it with the notice that a capture gives then.

## 4. How frames are put together

Every row is cut into 12 strips and each strip gets a hash. A textured strip that occurs once in both frames votes for the
distance between its two places, once for each row. The distance has to hold for the strips over the whole overlap and on at
least 12 rows, or the frame is dropped. Of several that hold, the one that most strips go along with counts. If the same
strips fit two of them, whichever way they go, the frame is dropped as well. What is there twice has no vote, so at the end
every other distance is tried on the strips that go along: if one fits twice as well, or both fit without a flaw, the frame
is dropped.

- **Headers and footers that stay in place** are seen by strips that match at distance 0. They have no vote, and the seam is
  a row that did scroll, near the middle of the overlap. So a header is in the picture once, at the top, and a footer once, at
  the end.
- **What floats over the page,** such as a button, moves the seam to where the least of it stays. Where the strips under it
  show nothing else, each cell of them is from a frame that shows the page there, and the picture keeps in mind which cells
  are still covered. If a strip has other text beside the thing, that would come out in pieces, so there the seam decides.
  If the header and the footer of a strip together hide a part of the page in both frames, the frame is dropped. If
  the strip shows only a slit of the page between them, the frame is taken and 完成 gives a hint first.
- **Each frame is compared with the last one that was used,** not with the last one read. So a lost place can be found again.
- **A part that moves by itself,** such as a list that rolls on a page that stays, is no scroll. Over a third of the strips
  that tell anything have to move. Strips that show something else tell against it too, and as many of them as move are
  enough to drop the frame, unless that is lower than a quarter of the part, such as a small video. Bars above and below the
  part that moves are left out of that, but they can not take up more rows than it does. If they do, and the part is a
  quarter of the frame or goes to an edge of it, the frame is dropped with a hint. So it is if what stays beside the part is
  twice as wide or more, and the part is a quarter of the width.
- **Rows that do not fit and are under nothing** may not be more than a sixth of the overlap, without those near its ends,
  where a page can shine through a bar.
- **A distance of one row** counts only if no larger one holds and more strips moved than stayed. Browsers move columns that
  stay in place by one pixel while the page scrolls. If a larger one holds for fewer strips, the frame is dropped, and the
  next one tells which it was.

### Frames that do not fit pixel for pixel

One pixel that is off by one changes the hash of its strip. That was the reason for most frames that were dropped: a page
that is drawn between two pixels while it scrolls, a video, the row under the pointer. So a frame that no distance fits gets
a second look (`near`). It cuts each row into 64 parts and compares their mean brightness and colour, and how both lie in
the part, with room for half a row and for small differences.

- **What it does not decide.** If the first look found two distances, or bars that hide a part in both frames, the frame is
  dropped as before.
- **What it asks for.** Two thirds of what changed have to fit the distance. If less does, half of the frame has to be shared,
  with a lot in it that goes along. No other distance may explain half as much, or two thirds of what it shares. Of the
  width, 40 % has to go along, where a third is enough for the first look.
- **It waits for a better frame.** One that is only near is not added at once, since the page is sharp again when it rests. It
  is added when the screen stays as it is, when it went a third of the frame, when 完成 is pressed, or when the next frame
  fits nothing but this one.
- **Views further up.** What the second look needs of some earlier frames is kept, about 800 bytes for each row of the
  picture. A lost frame is compared with one of them, the next one with another, also while the screen rests. If one fits, the user is above the end and has to go on
  down, not back.
- The seam is one row for all strips, where the least is cut. A button that floats over the page can be there more than once
  in a picture that needed this, and 完成 gives a hint first. So it does if something as wide as a strip beside the part that
  goes along shows something else.

## 5. Limits

- Only downwards.
- Next to wide columns that stay, a scroll that leaves only a few lines in common is not taken. A little back, and it goes on.
- What something floats over for as long as it is in the region stays covered. Shorter steps help. The hint for it needs
  strips where little else is unexplained. Next to the thumb of a scroll bar or other text that stays there can be none.
- **A side column that does not scroll is repeated in pieces.** Select just the part that scrolls.
- **A column that scrolls at its own pace** beside a wider page has gaps. The page is right, and 完成 gives a hint first.
- If bars that stay in place take up more of the region than the page, a scroll is not taken. If the page is less than a
  quarter of the region and has bars above and below, it can pass for no scroll, without a hint. Select less of the bars.
- **A large part of the page that is there twice** can fit a view that is further down, above all after a scroll by a whole
  view or more. If all that the two views share looks right, nothing tells the difference.
- Rows that are all alike, such as an empty table or a large blank area, have nothing to tell the distance by.
- Videos and animations: a strip that keeps changing can not be matched. A page that is mostly that does not fit together.
- A scroll of more than three quarters of the region between two readings leaves too little for the second look, and one of
  the whole region leaves nothing. A higher region allows for faster scrolling.
- A page that changes its layout while it loads does not fit what was read before. Begin when it is there.

## 6. Measured on 2026-12-24

- Reading 1200×900 from the screen: median 14.5 ms, 95th percentile 15.7 ms. 1700×950: median 16.8 ms. 30 readings each
  with `BitBlt`, one Windows 11 machine.
- Seven recordings of pages in headless Edge (a local page at 100, 125, 150 and 175 %, and three public documentation and
  encyclopaedia pages at 125 and 150 %), nine wheel steps and 38 frames each: every step is in
  all seven pictures. On one page that still moved while it loaded, the first step was added with the second.
- A window of our own on a real screen at 150 %, moved on by 50 rows eleven times with 0.1 seconds between: the picture was
  right in every pixel, with the bar put over the region on purpose. The foreground window stayed the same.

## 7. Measured on 2026-12-25

Eight public pages in headless Edge, 1500 to 1800 × 900 to 1000 at 125 and 150 %, in steps like those of a wheel: 260
frames, 7 to 62 rows apart. The same frames were then changed as named, and given to the version before (0.9.0) and to
this one. The numbers are frames that did not fit, and the most of them in a row.

| | 0.9.0 | Now |
| --- | --- | --- |
| As they were | 8, up to 6 | 1 |
| Drawn 1/8 to 7/8 of a row further down | 236, up to 30 | 1 |
| One pixel in 50 with one colour a bit off | 258, up to 40 | 5, up to 1 |
| A row of 60 pixels under the pointer 10 % darker | 38, up to 16 | 6, up to 3 |
| A video of a third of the width and height, every 900 rows | 114, up to 29 | 71, up to 20 |

What is left of the last line are two pages with side columns, where the video hides most of the text.

Every picture that came to its end had the height of the one from the frames as they were, give or take a row. About 1000
pairs of views that are three quarters of their height apart or more, with some pixels off, gave no wrong distance.
