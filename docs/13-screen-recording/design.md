# 13-screen-recording: a film of a part of the screen (2026-12-28)

`specs/screenshot/11-screen-recording/SPEC.md` says what it does. This document says how, and what was measured. It comes in
five steps:

1. **Recording and saving**: the region, the bar, the film without sound, and what is left after a crash.
2. **Computer audio and microphone**: a switch for each on the bar and in the settings, and one sound track.
3. **Keys and mouse shown in the film**, and then **annotation while it records**. After that everything
   came on **one bar**, with a choice of the microphone, two volumes and the level of each source (this one).
4. The other switches, a shortcut, and the README.
5. **Recording the same region once more**, and a **GIF** from a film (2027-01-01).

## 1. The parts

| Where | What |
| --- | --- |
| `ft_shot_core::record` | Time, names, reasons, the pointer in the picture and the colours. Pure, and tested without a screen |
| `ft-screenshot/src/record/mod.rs` | The windows, the buttons and what follows what |
| `ft-screenshot/src/record/controls.rs` | The one bar with its panels and notes: what is on it, where that is, and how it looks. Pixels only |
| `ft-screenshot/src/record/mouse.rs` | What the mouse does on the bar and over the region, in the order it happened |
| `ft-screenshot/src/record/bar.rs` | What the notes say, the number before it starts, and the hint with the keys |
| `ft-screenshot/src/record/job.rs` | One recording, on a thread of its own |
| `ft-screenshot/src/record/grab.rs` | The picture of the screen, with the pointer |
| `ft_shot_core::record::sound` | The line of time of a source, the parts of it that are in the film, the mixing, the volumes and the levels. Pure as well |
| `ft-screenshot/src/record/hear.rs` | What the playback device plays and what the microphone hears, by WASAPI, and which microphones there are |
| `ft_shot_core::record::keys` | Which keys are shown, their names, and how long a hint stays. Pure as well |
| `ft_shot_core::record::marks` | The rings, the trail and the sign of the wheel: when they are there, and their pixels. Pure as well |
| `ft-screenshot/src/record/input.rs` | Reads the keys and the mouse by Raw Input, and shows the hint and the marks |
| `ft-screenshot/src/record/annotate.rs` | 标注: the window with the marks and the one that takes the mouse |
| `ft-screenshot/src/record/over.rs` | What the film gets over the screen: marks, trail and hint |
| `ft-screenshot/src/annotate/live.rs` | Marks laid over a picture that keeps changing. Pixels only |
| `ft-screenshot/src/record/encode.rs` | H.264 and AAC in MP4, by Media Foundation |
| `ft_shot_core::record::gif` | Sizes, rates, which pictures of a film a GIF gets, and what is said of it. Pure |
| `ft_shot_core::record::palette` | From one picture to the next: what changed, and its colours. Pure as well |
| `ft-screenshot/src/record/gif.rs` | Makes one GIF from a film, on two threads |
| `ft-screenshot/src/record/told.rs` | The notice at the end, the GIF that is made there, the copy of the file, and what a crash left |
| `ft-screenshot/src/file_clipboard.rs` | Puts a file on the clipboard as a list with one path, to be copied and not moved |
| `ft-screenshot/src/record/files.rs` | The folder, the names and what is left in it |
| `ft-launcher-win/src/app/shot/beside.rs` | Keeps the chosen microphone and the volumes in `recording-sound.json`, and the format with the size and rate of a GIF in `recording-format.json` |

The helper records, not the host, as for all pictures. The film goes from the thread to the disk, and never over the pipe.

## 2. Why it is made this way

- **The picture** comes from desktop duplication. It draws no border around the screen, and says when nothing changed. After
  ten failed tries, or where it does not exist, the region is read as a screenshot is.
- **The clock** is that of the system without its sleep. Each picture has the time it is for. If the computer is late, pictures
  are left out, and the film stays as long as the recording was. A pause takes no time in it. A picture is written when the
  next one comes, for only then it is known how long it lasts, and in this kind of file that is what a player adds up.
- **The file is made of fragments** while it records. A usual MP4 has its table at the end, and without that nothing plays it.
  At the end the pictures are copied into a usual MP4, without encoding them again, for that is what other programs like best.
  If there is no room or no time for it, the first file is kept under the last name.
- **The recording keeps the time of each picture itself**, and gives it to the usual MP4. A fragment only says how long each
  picture lasts, and the sink can end one before it knows that of the last picture in it. It then takes one thirtieth or sixtieth
  of a second. That was seen with an encoder that was seconds behind: 5.2 seconds became 0.1, and the sound would have been late
  from there on. A film that never ended does not have these times.
- **The writer gets a name, not an open file.** With a byte stream it took every picture and failed at the end. So the name is
  taken first by making an empty file, which fails if there is one.
- **Media Foundation is loaded by name**, and only from the folder of Windows. The N editions do not have it. Named in the
  import table it would keep the helper from starting there, and take screenshots away as well.
- **The names** tell the state: `錄屏 20261228-101112（未完成，錄製中）.mp4` while it records, `錄屏 20261228-101112.mp4` at the
  end, `（未完成）` for one that was found later and told once. No name replaces a file.
- **When the program closes** there are 850 milliseconds to end the film, for the host ends the helper after one second.
- The bar, the border and the countdown are left out of what is read (`WDA_EXCLUDEFROMCAPTURE`). Where Windows can not do that
  the bar has to have room beside the region.
- **Each source has a line of time.** A device tells when each piece of sound was heard, so a piece goes to its place on the
  line. Where there is nothing, as while no program plays, is silence. The film takes from the lines what belongs to each of its
  parts, so a pause is left out of the sound as it is of the picture, and the sound is as long as the film to the sample.
- **The clock of a sound device runs a little differently** from that of the system. When it is 10 ms off, the sound is made
  longer or shorter by a 500th until it is right again. That is 3 hundredths of a semitone. The rest of the time the samples are
  as they came.
- **A source that is late is waited for** for 0.3 seconds. After that it was silent. A device that is gone is looked for twice in
  a second, and so is a new default.
- **The microphone is open only while its switch is on**, before the recording for its level, and it is let go of as soon as the
  last sound is written. A microphone that can not be used turns its switch off and says why, and a countdown goes back.
- **Only the chosen microphone is opened**, also while the list is shown. Opening each of them for a level would take a Bluetooth
  headset out of its good sound, and light the sign that a microphone is in use. If the chosen one is not there, the default of
  Windows is heard and the bar says so. Twice in a second it is looked for again.
- **The volume belongs to the film.** The samples are multiplied as they come, and nothing is changed in Windows. From one volume to
  the next it goes over one piece of sound, for a step would click. What can be too loud then is made softer above 0.8 of the
  whole, as with two sources.
- **The level is that of the film**, after the volume. The note that nothing is heard is about what the device gives, before it, so
  a volume of 0 % does not cause it.
- **What the sound panel keeps is in a file of its own.** A microphone is known by a name that means nothing on another computer,
  so it must not get into a backup, and all that is in `screenshot.json` does.
- **Keys and mouse come by Raw Input**, which Windows gives as a copy. It can neither hold nor change them. The process is
  registered for a device only while the film runs and the switch of that device is on, and a test looks at what is registered.
  What is read goes into what is drawn and nowhere else: not to the host, not into a log.
- **A thread of its own reads and draws them.** The bar is looked at 20 times in a second, which is too slow for a trail. The
  hint and the marks are two windows that let clicks through and never take the focus. The one of the marks is only as large as
  they are, and is made anew for each of their pictures.
- **What lies over the screen is put into the film by the program**, and none of its windows is read from the screen. A
  redaction has to be made of every new picture, below the marks and hints that are above it, and that can only be done with the
  screen as it is without them. So the thread that takes the pictures gets the marks, the trail and the hint, in this order,
  and then the pointer. If a redaction can not be made, for want of memory, the film stays at the picture before.
- **The marks are drawn once, and laid over each picture.** A mark is drawn on black and on white, and what differs between the
  two is how much shows through. Only the pixels that are not empty are kept. A redaction is made with the code screenshots use.
- **On the screen a redaction follows more slowly.** What is below it is read 15 times in a second, or less often if that takes
  long. The film does not wait for it.
- **The mouse** is taken by a window over the region that is all but clear, and only while the tools are there. The wheel comes
  to it if Windows scrolls the window under the pointer, as it does by default. If that is turned off, the wheel goes to the
  program in front.
- **The keyboard** stays with the program in front. Only the box for a text takes it, and gives it back.
- **The marks of a screenshot go along with everything that was done to them**, so that can still be undone. Where Windows can
  not leave a window out of what is read there is no annotating, and with marks **录屏** on the capture bar is off.
- **There is one bar, and its right side stays.** The size, the time and the countdown share a place that is as wide as each of
  them needs, 完成 is where 开始 was, and the tools unfold to the left. So the bar is put where its upper right corner belongs. The
  notes, the panel and the names of the buttons are plates of their own beside it. All of them are drawn into one window, which is
  clear between them, so a click there goes to what is below.
- **The bar is laid out without a window.** `Plan::of` gets what is on it, the screen and the region, and says where everything is.
  The tests ask it for many screens, regions and buttons at once.
- **The level is drawn over the finished picture of the bar**, 20 times in a second. The rest is only drawn again if it changes.
- **What types a character is not shown** unless all keys are. Whether Ctrl and Alt, or AltGr, type one is asked of the keyboard
  layout of the program in front, and the numbers of the keypad with Alt count as typing as well. A key with Shift alone is
  neither a shortcut nor a single key, so `Shift + Tab` is not shown (SC-REQ-1130).
- **Which keys are shown is chosen in a panel beside their switch** (SC-REQ-1154), for nothing on the bar said that typing is left
  out. Before the recording it is the setting. From the countdown on, this and the switches of the keys and the mouse are for that
  film only, and a countdown that is cancelled brings back what the settings have. All keys bring a line that warns of passwords.
  Where the bar would be in the film and there is no room for that line beside the region, they can not be chosen.
- **A key can go up unseen**, in a program with more rights. After half a second without input the keys and buttons that are held
  are compared with what Windows says of them.
- **The shortcut that ends the recording** is known to the host only. It comes with each action that starts something, and is left
  out of the hints.
- **It sends no input and hooks nothing.** `Esc` is a hot key of the bar, only before the recording begins.
- **A GIF is made from the film**, also when it was chosen before. So a crash or a full disk leaves the film, and the film can be
  made into another GIF. It can be cancelled until the GIF gets its name, also between two names that are tried. A cancel during
  the very rename that succeeds is too late, and the notice says that the GIF is there. The film goes only after that, and only
  that very file as it was, not one that has its name by then. If it can not be deleted, the notice says so.
- **Each picture of a GIF has colours of its own.** Only what changed since the last one is in it, and only those pixels get a
  share of the 255 colours. What did not change stays clear. A difference of up to 2 of 255 counts as none, for an encoder leaves
  such differences everywhere and they would make the file many times as large. What is compared is the picture that was last
  shown, so small differences can not add up.
- **The time of a GIF goes in hundredths of a second.** Each picture begins at the hundredth next to its even time, or
  next to its own time in the film if that is more than 40 ms later, as after a gap in the film. That is counted from the start,
  not one after the other, so the error does not add up. A picture that stays is written once. One that stays for more than 655
  seconds, the most the format has, goes on as a clear picture of one pixel.
- **Two threads make a GIF, with the usual priority.** Below it they got almost nothing while other programs were busy: a GIF that
  takes seconds took minutes. Nobody waits for the one that reads when it is cancelled: the decoder can take seconds to begin then.
- **A copy is the file, not its pictures** (`CF_HDROP` and `Preferred DropEffect`), so it can be pasted into a folder or a chat. It
  is written by the helper as the picture of a screenshot is, and tried again for one second while another program has the
  clipboard. The clipboard history of the host takes it as any other copied file.
- **While a GIF is made, its name is that of a file put in order** (`（整理中）`, `.tmp`). What is left of one after a crash is
  removed with those at the next start.
- **Recording once more starts from the running recording**: the film is thrown away, and the countdown begins with the same
  marks, switches, keys to show and volumes. From the notice at the end it is a new bar, with the marks and the settings as they were. That is
  only possible while the screens are the same as at the end.

## 3. Measured

On 2026-12-28, on a screen of 2560 × 1440 at 144 Hz with the encoder of the graphics card, 10 seconds each. The time is that for
one picture, from reading it to handing it to the encoder. The screen was mostly still.

| Film | Longest | There is | Late |
| --- | --- | --- | --- |
| 1280 × 720, 30 per second | 4.0 ms | 33.3 ms | 0 |
| 1920 × 1080, 30 per second | 4.7 ms | 33.3 ms | 0 |
| 1920 × 1080, 60 per second | 4.3 ms | 16.7 ms | 0 |
| 2560 × 1440, 60 per second | 11.4 ms | 16.7 ms | 0 |

A film that was cut off after 60 seconds by ending the process could be played, with 1796 of 1800 pictures. Putting a film of 60
seconds in order took 0.22 seconds.

Sound against picture, on 2026-12-29. A test or a window flashes and beeps by the same clock, and the film is read again.

| Film | Sound against picture | Length of the film and of its sound |
| --- | --- | --- |
| 20 seconds with a pause, 320 × 240, sound of the system | 13 ms at most | 20.03 and 20.05 s |
| 30 minutes with a pause, the same | 12 ms, once 34 ms, all 2572 beeps there | 1800.03 and 1800.04 s |
| 19 seconds with a pause, recorded with the bar from a window | 13 to 51 ms early | 19.03 and 19.05 s |

One picture lasts 33 ms, and a flash is seen in the first picture after it. A window draws its flash late as well. Putting the 30
minutes in order took 2.6 seconds. A microphone was open after 31 to 69 ms, a headset
after 633 ms.

The marks, on 2026-12-29: a picture of them takes 15 ms on a screen of 2560 × 1440 if the pointer goes around the whole screen in
half a second. That is the most there is, and the film does not wait for it.

What lies over the screen, on the same day, for each picture of 2560 × 1440:

| On it | Time for one picture |
| --- | --- |
| 20 boxes, nearly as large as the screen | 0.5 ms |
| A mosaic of 640 × 360, and of the whole screen | 0.2 and 2.4 ms |
| A blur of 640 × 360, and of the whole screen | 2.4 and 44 ms |

To draw a mark for the first time takes 6 ms if it is as large as the screen. With a blur over all of such a screen the film has
fewer pictures than it should, and the bar says so. None of them shows what is below.

A GIF, on 2027-01-01, from films of 15 seconds at 1920 × 1080 and 30 per second, at full size and 15 per second. Other programs
used nearly all of the processor meanwhile:

| Film | Time | Size |
| --- | --- | --- |
| Typing | 6.0 s | 1.9 MB |
| Scrolling through a page | 4.8 s | 22 MB |

## 4. Limits

- One monitor, and at least 64 × 64 pixels.
- While a program uses the microphone of a Bluetooth headset, Windows gives silence for what is played on that headset, and for
  some seconds after. That was seen with one that is the default playback device, also with a capture that was opened anew. The
  computer audio is then missing in the film. With another microphone it is there.
- What a program keeps from being captured is black or missing in the film.
- A film of a screen that shows HDR has the colours Windows gives for a usual screen.
- In a program that runs as administrator no key and no click is shown, for Windows does not give them.
- A GIF has at most 255 new colours in each picture, so photos and gradients can show steps. Scrolling makes it large.
- A finger or a pen on the screen was not tried. Only what comes as a mouse has marks.
