# 03-actions: keeping a window on top (2027-01-02)

`specs/03-actions.md`, section 2.11, says what 窗口置顶 and 取消全部置顶 do. This document says how, and what was measured.
The other actions are described where their parts are: the sessions in `docs/01-launcher`, the settings in
`docs/04-preferences`, the screenshots in `docs/10-screenshot-overlay`.

## 1. The parts

| Where | What |
| --- | --- |
| `ft_actions_core::on_top` | Which windows this program keeps on top, what was asked of each, and what an answer of the system means. Pure, and tested with a desk that is none |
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
  is, however often it is asked, until it has been asked once not to be on top. So one that is not on top is asked that first.
- **Two presses in a row.** The second one is for what the first one asked, not for what the window is meanwhile, so two quick
  presses are on and off. The first then says nothing, as it is not what came of it. Each wait has a thread of its own and the
  second may be over first, so the first is marked as taken back at the second press, and not when it is answered.
- **The row goes by the same rule.** It shows what the next Enter does, so it asks the same state, and not the window alone: one
  that has yet to answer says 取消置顶 already.
- **One that refuses to come down** while it has yet to answer to an earlier pin stays this program's: the pin may still come. So
  does one whose wait is over and that did not take the request to stay down.
- **Run as administrator.** The system refuses, and the window's process is of a higher integrity level than this one. That is
  the reason given. Nothing asks for elevation.

## 3. Which window it is

A window handle is used again once its window is gone. A window is therefore known by its handle, process, thread and the
time the process started (SAFE-313). That is read when the person chooses it: when the launcher comes up in front of it, or when
the command hotkey is pressed. It is read again before its order is changed, and one that differs is no window. The same
thread can be given the same handle again, and only the closing tells those apart. So the closing is followed:

- from the summon until the launcher hides, for the window in front at the summon, whatever the person does then: what is
  typed is not known yet;
- from the press of its command hotkey until it ran;
- from before the launcher hides until the answer, for the window it runs for;
- for as long as a window is kept.

Where Windows does not give the hook for that, the window is not chosen and not asked.

What Windows has told and this thread has not heard yet is heard before the window is looked at the last time. A window that is
no longer on top, whoever took it down, is no longer kept by this program.

### Windows that belong together

Windows moves a window together with those it owns, but not always well. Measured on Windows 11 (26300), with a main window
and a tool window it owns that its own program keeps on top:

| Asked of the main window | What happens |
| --- | --- |
| `HWND_TOPMOST`, its tool windows not on top | All go on top, and **the main window over its tool windows** |
| `HWND_TOPMOST`, one tool window on top | **Nothing**: the call succeeds and the main window stays where it was |
| `HWND_NOTOPMOST` | **The tool window comes down too**, also when the main window was not on top |
| Either with `SWP_NOOWNERZORDER` | The main window goes there, and the tool windows stay as they are |

So each window is asked by itself, with `SWP_NOOWNERZORDER`:

- **On top:** the window, and then those it owns, the lowest first. Each goes over those before it, so the tool windows end up
  over their owner and in the order they had.
- **Down:** the window, and then those it owns, except those that were on top before the pin. They are noted at the pin and stay,
  with what they own, until something takes them down. To one that is not on top it is nothing, so none has to be looked at first.

Without a list of all windows nothing is asked, because what is to stay would not be known. One that stays on top when its owner
came down is this program's from then on, if this program put the owner there: it is counted as 仍然置顶, and asked again the next time and at the end. A tool window that
puts itself on top only after the pin cannot be told from one that is there because of its owner, and comes down with it.

A window whose owner is on top cannot come down alone. 窗口置顶 takes the owner down as well, as the system does. 取消全部置顶 and
the end leave such a window alone when somebody else put the owner on top: it goes when the owner goes.

## 4. Following a window

`SetWinEventHook` with `WINEVENT_OUTOFCONTEXT`: nothing of ours runs in another program, and the events arrive as messages of
the window thread. What is told of depends on what is needed:

| While | Told of |
| --- | --- |
| No window is kept, and the launcher is away | Nothing: there is no hook |
| The launcher shows | The closing of windows of one thread, that of the window in front at the summon |
| One is asked, and is not kept | The closing of windows of its thread |
| One is kept, without borders | Also the order of all windows |
| One is kept, with borders | Also the moving, showing, hiding and cloaking of windows of its process, and which window is in front |

The order cannot be followed for one process. Measured on Windows 11 (26300): `EVENT_OBJECT_REORDER` comes for the desktop
window, and under the program that changed the order. Only a change made with `SWP_ASYNCWINDOWPOS` comes under the program whose
window it is. Every other event of that kind, for the parts of a window, is dropped at a comparison. A window that is taken down and put
back before the first event arrives is still taken for one of ours: nothing tells that apart.

The hook for the launcher is put in and taken out in 0.01 ms (measured), with each summon and hide. A thread of another program closes few
windows, and for each the handle is compared and nothing else is done. While the launcher is away and nothing is kept there
is none, so what the spec says of idle (section 3) holds.

There is no timer. An event that comes while the state is in use, inside a wait of the window thread, is not lost: everything
is looked at once more after it.

## 5. The border

- **Four windows, one for each side.** One window over the whole of a maximised window would take the memory of a screen. Each
  is redrawn only when its size or colour changes, so a window that is dragged costs four moves.
- **It takes nothing.** `WS_EX_TRANSPARENT` with `WS_EX_LAYERED` lets a click through to what is under it, and
  `WS_EX_NOACTIVATE` and `WS_EX_TOOLWINDOW` keep it out of the focus, Alt+Tab and the taskbar.
- **Right over its window** in the order of windows, not over all: whatever covers the window covers its border.
- **Not in a picture.** `WDA_EXCLUDEFROMCAPTURE`, for every program's pictures. It needs Windows 10 2004. An earlier one takes
  the call and shows a black patch instead, so the system's build is looked at first. Where a border cannot be left out there
  is none, for REQ-364 keeps it out of pictures before anything else; the window is kept on top all the same.
- **At the edge of the screen** a side goes inside the window, where it can be seen and is not on the next display. A window
  that is all over its display has no border, and is looked at again when the displays change.
- **What fails is not shown.** A side that could not be drawn or placed is hidden, and tried again at the next event.
- **Its colour** is the system's accent colour, read when the first border is made and when Windows says that the colours changed.

## 6. The end

Every way out of the program that it takes itself takes its windows down first: 退出, the restart of an update, and the end of the
session. Windows now and then says yes to a change and does nothing when many windows change their order at once (measured), so the
end looks whether the windows are down and asks again, for 200 ms at most. Their closing is followed until then, and a window that came
down once is left alone. A process that is killed or crashes cannot, and its windows then stay on top until they are closed or taken down
with 窗口置顶.
