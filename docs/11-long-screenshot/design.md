# 11-long-screenshot: a long picture of a page that scrolls (2026-12-24)

The owner's request: a long screenshot (长截图). The owner chose that **the user scrolls**, and that `Esc` cancels while it
lasts. This document says what it does, why it is made this way and what it can not do.

`specs/03-actions.md` leaves this to the screenshot plug-in since its second edition. Its own `截图` action still opens the
screenshot tool of Windows (REQ-336).

## 1. What the user does

1. Select a region on the capture screen, as for any picture, and press **长截图** on the bar.
2. The capture screen goes away. The region keeps a border, and a small bar beside it says how to go on.
3. Scroll down in the program, by any means and at any speed that keeps part of the last view in the region. The bar
   shows the size so far.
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
| 请继续向下滚动 | The view is above the end of the picture. Nothing is added twice |
| 接不上，请往回滚一点 | For 0.4 seconds no frame has fitted the picture. Scrolling back to the last part goes on from there. Pressing 完成 within that time shows this first, and pressing it again finishes without the last view. The same goes for the next line |
| 内容可能不全，可再按完成 | After 完成: something that does not scroll was over a part of the page in every view, or a wide part beside the page showed something else and did not go along. Going on in short steps can bring up what was covered. At the end of a page with a floating button this is common. Pressing 完成 again takes the picture as it is |
| 已到长度上限，请完成 | 512 MiB of pixels, the longest side a pin can have, or no more memory. The picture so far is kept, even if the bar can not be drawn again |

## 2. What it does not do

- **It sends no input.** Scrolling for the user would need simulated input, which the screenshot helper may not send.
- **It hooks nothing.** `Esc` is a hot key of the bar's window (`RegisterHotKey`), only while the bar is there. If another
  program holds that key, the button is the way out and does not name it. Other programs do not get `Esc` for that time.
- **It asks other programs nothing.** It sees pixels and no scroll bars or documents.
- Pictures stay in the memory of the helper, as all captures do.

## 3. The parts

| Where | What |
| --- | --- |
| `ft_shot_core::stitch` | Puts frames together. Pure, and tested without a screen |
| `ft-screenshot/src/scroll/progress.rs` | What the frames amount to, and what to say |
| `ft-screenshot/src/scroll/bar.rs` | Where the bar and the border go, and how the bar looks |
| `ft-screenshot/src/scroll/mod.rs` | The windows, the hot key and reading the region |

The region is read about every 30 milliseconds. All pins are hidden for that time, whatever the setting says, since one over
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
- Smooth scrolling that stops between two pixels renders text anew. Those frames are dropped until one fits.

## 6. Measured on 2026-12-24

- Reading 1200×900 from the screen: median 14.5 ms, 95th percentile 15.7 ms. 1700×950: median 16.8 ms. 30 readings each
  with `BitBlt`, one Windows 11 machine.
- Seven recordings of pages in headless Edge (a local page at 100, 125, 150 and 175 %, and three public documentation and
  encyclopaedia pages at 125 and 150 %), nine wheel steps and 38 frames each: every step is in
  all seven pictures. On one page that still moved while it loaded, the first step was added with the second.
- A window of our own on a real screen at 150 %, moved on by 50 rows eleven times with 0.1 seconds between: the picture was
  right in every pixel, with the bar put over the region on purpose. The foreground window stayed the same.
