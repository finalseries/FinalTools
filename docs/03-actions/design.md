# 03-actions: keeping a window on top (2027-01-02)

`specs/03-actions.md`, section 2.11, says what 窗口置顶 and 取消全部置顶 do. This document says how, and what was measured.
The other actions are described where their parts are: the sessions in `docs/01-launcher`, the settings in
`docs/04-preferences`, the screenshots in `docs/10-screenshot-overlay`.

## 1. The parts

| Where | What |
| --- | --- |
| `ft_actions_core::on_top` | Which windows this program keeps on top, which of them were used last, and what an answer of the system means. Pure, and tested with a desk that is none |
| `ft-launcher-win/src/on_top.rs` | The system's side: the order of a window is asked for and read, and the windows kept are followed by the events Windows tells |
| `ft-launcher-win/src/on_top/border.rs` | The border: its shape, and the four windows it is made of |
| `ft-launcher-win/src/app/on_top.rs` | The two actions, and what the row and the notices say |
| `ft-actions-core/src/settings.rs` | `pinned_border` in `actions.json`, on when it is absent. 置顶窗口的边框, the last row of 设置 › 动作 |

## 2. Asking, and the answer

- **Asked on the window thread, waited for on another.** `SetWindowPos` with `SWP_ASYNCWINDOWPOS` returns before the window has
  moved, so a program that hangs holds up nothing here. An action thread then waits until the window has the style, for a
  second at most.
- **The answer is the window's state.** `WS_EX_TOPMOST` is read after the wait, whatever the call returned (REQ-367). The row
  reads it too, so a window another program keeps on top says 取消置顶, and Enter does that.
- **First off, then on.** "To use SetWindowPos to bring a window to the top, the process that owns the window must have
  SetForegroundWindow permission" (the page of `SetWindowPos`). The window in front has it. One that is not in front, as when
  the focus could not be handed back, was measured on Windows 11 (26300): the call succeeds and the window stays where it
  is, however often it is asked, until it has been asked once not to be on top. So that is asked first, every time.
- **Two presses in a row.** The second one is for what the first one asked, not for what the window is meanwhile, so two quick
  presses are on and off. The first then says nothing, as it is not what came of it.
- **Run as administrator.** The system refuses, and the window's process is of a higher integrity level than this one. That is
  the reason given. Nothing asks for elevation.

## 3. Which window it is

A window handle is used again once its window is gone. A window is therefore known by its handle, process, thread and the
time the process started, all read again before its order is changed (SAFE-313), and it is forgotten when Windows tells that
it closed. A window that is no longer on top, whoever took it down, is no longer kept by this program.

## 4. Following a window

`SetWinEventHook` with `WINEVENT_OUTOFCONTEXT`: nothing of ours runs in another program, and the events arrive as messages of
the window thread. What is told of depends on what is needed:

| While | Told of |
| --- | --- |
| No window is kept | Nothing: there is no hook |
| One is kept, without borders | The closing of windows of its process |
| One is kept, with borders | Also the moving, showing, hiding, cloaking and reordering of windows of its process, and which window is in front |

There is no timer. An event that comes while the state is in use, inside a wait of the window thread, is not lost: everything
is looked at once more after it.

## 5. The border

- **Four windows, one for each side.** One window over the whole of a maximised window would take the memory of a screen. Each
  is redrawn only when its size or colour changes, so a window that is dragged costs four moves.
- **It takes nothing.** `WS_EX_TRANSPARENT` with `WS_EX_LAYERED` lets a click through to what is under it, and
  `WS_EX_NOACTIVATE` and `WS_EX_TOOLWINDOW` keep it out of the focus, Alt+Tab and the taskbar.
- **Right over its window** in the order of windows, not over all: whatever covers the window covers its border.
- **Not in a picture.** `WDA_EXCLUDEFROMCAPTURE`, for every program's pictures. It needs Windows 10 2004. Where it is refused there
  is no border, for REQ-364 keeps it out of pictures before anything else; the window is kept on top all the same.
- **At the edge of the screen** a side goes inside the window, where it can be seen and is not on the next display. A window
  that is all over its display has no border.
- **Its colour** is the system's accent colour, read when the first border is made and when Windows says that the colours changed.

## 6. The end

Every way out of the program that it takes itself takes its windows down first: 退出, the restart of an update, and the end of the
session. A process that is killed or crashes cannot, and its windows then stay on top until they are closed or taken down
with 窗口置顶.
