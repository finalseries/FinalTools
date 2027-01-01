//! UI-thread owner. Window callbacks only enqueue, even inside a popup's
//! nested message loop. No queue borrow survives a call into USER32.
use super::{
    confirm::{self, Confirm},
    enumerate_displays,
    glow::Glow,
    manager::{self, Manager},
    monitor_work_at_cursor, pin_from_shot, Hud, Notice, PinWindow,
};
use crate::{
    capture::Shot,
    made::{self, Number},
    ocr::Place,
    platform::{now, report},
    save,
};
use ft_screenshot::{
    output::{
        capture::Clipboard,
        copy::{self, DibV5, Pending, Progress},
        dialog,
    },
    pin::PinImage,
};
use ft_shot_core::{
    pin::{
        Command, DisplayLayout, DisplayMonitor, MenuExtension, MenuOptions, PinCollection,
        PinEffect, PinId, PinInput, PinPlacement,
    },
    region::DesktopRect,
    watch::Choice,
    wire::{Action, FromHelper, State, Taken},
};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    rc::Rc,
    sync::{mpsc::TryRecvError, Arc},
};
use windows::Win32::Foundation::HWND;

#[cfg(test)]
mod tests;

pub type Original = (Arc<[u8]>, u32, u32, DesktopRect);
type Inputs = Rc<RefCell<VecDeque<(PinId, PinInput<'static>)>>>;

pub trait MenuProvider {
    fn items(&self, id: PinId) -> &'static [MenuExtension];
    fn selected(&mut self, id: PinId, command: u32);
}

struct PinEntry {
    window: PinWindow,
    /// None if the picture is not of the screen.
    taken: Option<Taken>,
    save: Option<save::Job>,
    copy: Option<Pending<DibV5>>,
    copy_retry_at: Option<u64>,
    glow: Light,
}

/// The light that shows where a pin is.
enum Light {
    /// To come on at the next turn of the loop.
    Due,
    On(Glow),
    Off,
}

impl PinEntry {
    fn cancel(&mut self) {
        if let Some(job) = self.save.take() {
            job.cancel();
        }
        self.copy = None;
        self.copy_retry_at = None;
    }

    fn poll_save(&mut self) {
        let Some(job) = &self.save else { return };
        // It has told the user how it ended.
        if job.try_finish() != Err(TryRecvError::Empty) {
            self.save = None;
        }
    }

    fn poll_copy(&mut self, time: u64, commit: &mut Clipboard) -> Option<Notice> {
        if self.copy_retry_at.is_some_and(|at| time < at) {
            return None;
        }
        match self.copy.take()?.poll(time, commit) {
            Progress::Retry { pending, at_ms } => {
                self.copy = Some(pending);
                self.copy_retry_at = Some(at_ms);
                None
            }
            Progress::Finished(notice) => {
                self.copy_retry_at = None;
                Some(notice)
            }
        }
    }
}

impl Drop for PinEntry {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub struct PinBoard {
    pins: PinCollection,
    // A transient enumeration failure at startup must not break the session.
    layout: Option<DisplayLayout>,
    entries: HashMap<PinId, PinEntry>,
    inputs: Inputs,
    hud: Option<Hud>,
    confirm: Option<Confirm>,
    manager: Option<Manager>,
    clipboard: Option<Clipboard>,
    number: Number,
    menu: Option<Box<dyn MenuProvider>>,
    #[cfg(test)]
    reports: Option<std::sync::mpsc::Sender<FromHelper>>,
}

impl Default for PinBoard {
    fn default() -> Self {
        Self {
            pins: PinCollection::default(),
            layout: enumerate_displays().ok(),
            entries: HashMap::new(),
            inputs: Inputs::default(),
            hud: Hud::acquire(),
            confirm: None,
            manager: None,
            clipboard: None,
            number: Box::new(|| None),
            menu: None,
            #[cfg(test)]
            reports: None,
        }
    }
}

impl PinBoard {
    fn notify(&self, notice: Notice) {
        self.tell(FromHelper::Notice(notice));
    }

    fn tell(&self, message: FromHelper) {
        #[cfg(test)]
        if let Some(tx) = &self.reports {
            tx.send(message).unwrap();
            return;
        }
        report(message);
    }

    pub fn merge_state(&self, mut state: State) -> State {
        let (pins, hidden, dialog) = self.pins.stats(save::dialog_open());
        state.pins = state.pins.saturating_add(pins);
        state.hidden_pins = state.hidden_pins.saturating_add(hidden);
        state.dialog |= dialog;
        state.manager |= self.manager.is_some();
        state
    }

    pub fn dialog_open(&self) -> bool {
        self.pins.confirmation_open()
    }

    pub fn confirm_hwnd(&self) -> Option<HWND> {
        self.confirm.as_ref().map(Confirm::hwnd)
    }

    /// Call before the first pin. Only the event loop attaches the system
    /// clipboard, so no unit test can reach it by accident.
    #[cfg(not(feature = "shot-test-actions"))]
    pub fn set_clipboard(&mut self, clipboard: Clipboard, number: Number) {
        self.clipboard = Some(clipboard);
        self.number = number;
    }

    pub fn set_menu_provider(&mut self, provider: Box<dyn MenuProvider>) {
        self.menu = Some(provider);
        for &id in self.entries.keys() {
            self.refresh_menu(id);
        }
    }

    /// Call when the items for this pin have changed.
    pub fn refresh_menu(&self, id: PinId) {
        let Some(entry) = self.entries.get(&id) else {
            return;
        };
        entry.window.set_menu_options(MenuOptions {
            copy_available: self.clipboard.is_some(),
            extensions: self.menu.as_ref().map_or(&[], |m| m.items(id)),
        });
    }

    pub fn create_from_shot(
        &mut self,
        shot: Shot,
        taken: Taken,
        topmost: bool,
    ) -> Result<PinId, Notice> {
        self.create(|| pin_from_shot(shot), Some(taken), topmost)
    }

    /// From the clipboard or a file. Only the host may know what it is.
    pub fn create_centered(
        &mut self,
        image: PinImage,
        taken: Option<Taken>,
        topmost: bool,
    ) -> Result<PinId, Notice> {
        self.create(
            || {
                monitor_work_at_cursor()
                    .map(|work_area| (image, PinPlacement::CenteredOnMonitor { work_area }))
            },
            taken,
            topmost,
        )
    }

    pub fn create_pin(
        &mut self,
        image: PinImage,
        placement: PinPlacement,
        taken: Taken,
        topmost: bool,
    ) -> Result<PinId, Notice> {
        self.create(|| Ok((image, placement)), Some(taken), topmost)
    }

    fn create(
        &mut self,
        source: impl FnOnce() -> Result<(PinImage, PinPlacement), Notice>,
        taken: Option<Taken>,
        topmost: bool,
    ) -> Result<PinId, Notice> {
        if self.dialog_open() {
            // The public result has no Locked variant. Callers must not
            // report it again. Only real failures below send a notice.
            return Err(Notice::OutOfMemory);
        }
        source()
            .and_then(|(image, placement)| self.insert(image, placement, taken, topmost))
            .inspect_err(|n| self.notify(n.clone()))
    }

    fn insert(
        &mut self,
        image: PinImage,
        placement: PinPlacement,
        taken: Option<Taken>,
        topmost: bool,
    ) -> Result<PinId, Notice> {
        self.entries
            .try_reserve(1)
            .map_err(|_| Notice::OutOfMemory)?;
        if self.layout.is_none() {
            self.layout = Some(enumerate_displays()?);
        }
        let layout = self.layout.as_ref().unwrap();
        let original = image.as_output_image();
        let id = self
            .pins
            .create(original.width, original.height, placement, topmost)
            .map_err(|_| Notice::OutOfMemory)?;
        let inputs = self.inputs.clone();
        let view = *self.pins.get(id).unwrap();
        let window = PinWindow::new(image, view, layout, move |id, input| {
            inputs.borrow_mut().push_back((id, input))
        })
        .inspect_err(|_| {
            // The just-created view is visible and unlocked. Only its id
            // has been published to P1. No existing HWND is touched.
            self.pins.interact(
                id,
                PinInput::Command(Command::Close, MenuOptions::default()),
                layout,
            );
        })?;
        self.entries.insert(
            id,
            PinEntry {
                window,
                taken,
                save: None,
                copy: None,
                copy_retry_at: None,
                glow: Light::Due,
            },
        );
        self.refresh_menu(id);
        Ok(id)
    }

    pub fn pin_image(&self, id: PinId) -> Option<Original> {
        let view = self.pins.get(id)?;
        Some((
            self.entries.get(&id)?.window.image().clone_bgra(),
            view.image_width,
            view.image_height,
            view.content_rect(),
        ))
    }

    #[cfg(test)]
    pub fn menu_options(&self, id: PinId) -> MenuOptions<'static> {
        self.entries[&id].window.menu_options()
    }

    #[cfg(test)]
    pub fn taken(&self) -> Vec<Option<Taken>> {
        self.entries.values().map(|pin| pin.taken.clone()).collect()
    }

    #[cfg(test)]
    pub fn view(&self, id: PinId) -> ft_shot_core::pin::PinView {
        *self.pins.get(id).unwrap()
    }

    /// False once the pin is closed.
    pub fn contains(&self, id: PinId) -> bool {
        self.entries.contains_key(&id)
    }

    /// None once the pin is closed.
    pub fn place(&self, id: PinId) -> Option<Place> {
        let view = self.pins.get(id)?;
        let content = view.content_rect();
        let shown = |m: &&DisplayMonitor| {
            m.monitor
                .intersection(content)
                .map_or(0, |r| i64::from(r.width()) * i64::from(r.height()))
        };
        let screen = self.layout.as_ref()?.monitors().iter().max_by_key(shown)?;
        Some(Place {
            window: self.entries.get(&id)?.window.hwnd(),
            content,
            visible: view.visible(),
            area: screen.work,
            dpi: screen.dpi,
        })
    }

    pub fn visible_content_rects(&self) -> Vec<(HWND, DesktopRect)> {
        self.pins
            .visible_content_rects()
            .into_iter()
            .map(|(id, r)| (self.entries[&id].window.hwnd(), r))
            .collect()
    }

    /// Draws the lights around new pins. True while one of them changes, which
    /// it does more often than the regular tick.
    pub fn glow(&mut self, time: u64) -> bool {
        let mut moves = false;
        for (id, pin) in &mut self.entries {
            if matches!(pin.glow, Light::Due) {
                let view = self.pins.get(*id).filter(|v| v.visible());
                let glow = view
                    .zip(self.layout.as_ref())
                    .and_then(|(view, layout)| Glow::new(view, layout, time));
                pin.glow = glow.map_or(Light::Off, Light::On);
            }
            if let Light::On(glow) = &mut pin.glow {
                match glow.step(time) {
                    Some(changes) => moves |= changes,
                    None => pin.glow = Light::Off,
                }
            }
        }
        moves
    }

    /// Before a capture, to stay out of the picture.
    pub fn put_out_glows(&mut self) {
        for pin in self.entries.values_mut() {
            pin.glow = Light::Off;
        }
    }

    pub fn hide_visible_for_capture(&mut self) -> Vec<PinId> {
        let ids = self.pins.hide_visible_for_capture();
        self.hide(&ids);
        ids
    }

    pub fn restore_after_capture(&mut self, ids: &[PinId]) {
        let show = self.pins.restore_after_capture(ids);
        self.show(show, PinWindow::restore_after_capture);
    }

    fn open_manager(&mut self, trigger: u64) {
        if let Some(dialog) = &self.confirm {
            return dialog.raise();
        }
        if self.manager.is_none() {
            match Manager::new(trigger) {
                Ok(manager) => self.manager = Some(manager),
                Err(n) => return self.notify(n),
            }
        }
        self.list();
        if let Some(manager) = &self.manager {
            manager.raise();
        }
    }

    /// Lets the list follow the pins.
    fn list(&self) {
        let Some(manager) = &self.manager else { return };
        let mut views: Vec<_> = self.pins.views().copied().collect();
        // The newest first. The order on the desktop changes with every click.
        views.sort_unstable_by_key(|v| std::cmp::Reverse(v.id));
        manager.follow(views, self.clipboard.is_some(), |id| {
            self.entries.get(&id).map(|pin| pin.window.image())
        });
    }

    fn manage(&mut self, event: manager::Event) {
        use manager::Event;
        let effect = match event {
            Event::Close => {
                self.manager = None;
                return;
            }
            Event::Hide(only, hide) => self.pins.set_hidden(only, hide),
            Event::CloseAll => {
                let trigger = self.manager.as_ref().map_or(0, |m| m.hwnd().0 as u64);
                return self.handle_run(Action::ClosePins, trigger, false);
            }
            Event::Locate(id) => {
                let Some(layout) = &self.layout else { return };
                let shown = self.pins.set_hidden(Some(id), false);
                if self.pins.reveal(id, layout) == PinEffect::Ignored {
                    return;
                }
                if let Err(n) = self.sync(id) {
                    self.notify(n);
                }
                if let PinEffect::Show(ids) = shown {
                    self.show(ids, PinWindow::show);
                }
                if let Some(manager) = &self.manager {
                    manager.yield_top();
                }
                let pin = self.entries.get_mut(&id).unwrap();
                pin.glow = Light::Due;
                return pin.window.activate();
            }
            Event::Command(id, command) => {
                let (Some(layout), Some(pin)) = (&self.layout, self.entries.get_mut(&id)) else {
                    return;
                };
                pin.glow = Light::Off;
                let options = pin.window.menu_options();
                self.pins.manage(id, command, options, layout)
            }
        };
        match effect {
            PinEffect::Hide(ids) => self.hide(&ids),
            PinEffect::Show(ids) => self.show(ids, PinWindow::show),
            PinEffect::Update(id) => {
                if let Err(n) = self.sync(id) {
                    self.notify(n);
                }
            }
            // A hidden pin cannot be the owner of a dialog that is to be seen.
            PinEffect::Dispatch(id, command) => {
                let owner = self.manager.as_ref().map(Manager::hwnd);
                self.dispatch(id, command, owner);
            }
            PinEffect::CancelJobsThenClose(ids) => self.close(ids),
            _ => (),
        }
    }

    fn hide(&mut self, ids: &[PinId]) {
        if let Some(hud) = &mut self.hud {
            hud.hide_if_expired(u64::MAX);
        }
        for id in ids {
            let pin = self.entries.get_mut(id).unwrap();
            pin.glow = Light::Off;
            pin.window.hide();
        }
    }

    fn show(&self, ids: Vec<PinId>, display: fn(&PinWindow) -> Result<(), Notice>) {
        for id in ids {
            if let Err(n) = self
                .sync(id)
                .and_then(|_| display(&self.entries[&id].window))
            {
                self.notify(n);
            }
        }
    }

    fn sync(&self, id: PinId) -> Result<(), Notice> {
        self.entries[&id]
            .window
            .update(*self.pins.get(id).unwrap(), self.layout.as_ref().unwrap())
    }

    fn ask_to_close(&self, count: u32, trigger: u64) -> Result<Confirm, Notice> {
        let mut ids: Vec<_> = self.entries.keys().copied().collect();
        // The newest first, as they are listed.
        ids.sort_unstable_by_key(|&id| std::cmp::Reverse(id));
        let images: Vec<_> = (ids.iter())
            .map(|id| self.entries[id].window.image())
            .collect();
        let manager = self.manager.as_ref().map(Manager::hwnd);
        let over = manager.filter(|h| h.0 as u64 == trigger);
        Confirm::open(count, &images, over, trigger)
    }

    pub fn handle_run(&mut self, action: Action, trigger_window: u64, overlay_active: bool) {
        let effect = match action {
            Action::ManagePins if !overlay_active => return self.open_manager(trigger_window),
            Action::TogglePins => self.pins.toggle_all(overlay_active, save::dialog_open()),
            Action::ClosePins => self.pins.request_close_all(overlay_active),
            _ => return,
        };
        match effect {
            PinEffect::Hide(ids) => self.hide(&ids),
            PinEffect::Show(ids) => self.show(ids, PinWindow::show),
            PinEffect::Notify(n) => self.notify(n),
            PinEffect::ConfirmClose { count, .. } => match self.ask_to_close(count, trigger_window)
            {
                Ok(dialog) => {
                    self.confirm = Some(dialog);
                    for pin in self.entries.values() {
                        pin.window.lock_input(true);
                    }
                    return;
                }
                Err(n) => {
                    self.pins.answer_close_all(Choice::Cancel);
                    self.notify(n);
                }
            },
            PinEffect::RaiseConfirmation => {
                if let Some(dialog) = &self.confirm {
                    dialog.raise();
                }
                return;
            }
            _ => return,
        }
        confirm::restore(trigger_window);
    }

    pub fn drain_inputs(&mut self) {
        loop {
            let next = self.inputs.borrow_mut().pop_front();
            let Some((id, input)) = next else { break };
            // The person found it.
            if let Some(pin) = self.entries.get_mut(&id) {
                pin.glow = Light::Off;
            }
            let Some(layout) = &self.layout else { continue };
            match self.pins.interact(id, input, layout) {
                PinEffect::Update(id) => {
                    if let Err(n) = self.sync(id) {
                        self.notify(n);
                    }
                }
                PinEffect::ShowPercent { id, percent, .. } => {
                    if let Err(n) = self.sync(id) {
                        self.notify(n);
                        continue;
                    }
                    if let Some(hud) = &mut self.hud {
                        let anchor = self.pins.get(id).unwrap().content_rect();
                        if let Err(n) = hud.show(anchor, layout, percent, now()) {
                            self.notify(n);
                        }
                    }
                }
                PinEffect::Dispatch(_, Command::Manage) => self.open_manager(0),
                PinEffect::Dispatch(id, command) => self.dispatch(id, command, None),
                PinEffect::CancelJobsThenClose(ids) => self.close(ids),
                _ => (),
            }
        }
        if let Some(choice) = self.confirm.as_ref().and_then(Confirm::choice) {
            match self.pins.answer_close_all(choice) {
                PinEffect::CancelJobsThenClose(ids) => self.close(ids),
                PinEffect::CancelConfirmation => {
                    for pin in self.entries.values() {
                        pin.window.lock_input(false);
                    }
                }
                _ => (),
            }
            self.confirm = None;
        }
        while let Some(event) = self.manager.as_ref().and_then(Manager::event) {
            self.manage(event);
        }
        self.list();
    }

    fn close(&mut self, ids: Vec<PinId>) {
        for id in &ids {
            if let Some(pin) = self.entries.get_mut(id) {
                pin.cancel();
            }
        }
        for id in ids {
            self.entries.remove(&id);
        }
        if let Some(hud) = &mut self.hud {
            hud.hide_if_expired(u64::MAX);
        }
    }

    fn dispatch(&mut self, id: PinId, command: Command, owner: Option<HWND>) {
        let pin = self.entries.get_mut(&id).unwrap();
        let image = pin.window.image();
        let original = image.as_output_image();
        match command {
            Command::Save | Command::SaveAs if pin.save.is_none() => {
                let request = save::Request {
                    source: save::Source::Pin,
                    taken: pin.taken.clone(),
                    action: if command == Command::SaveAs {
                        dialog::Action::SaveAs
                    } else {
                        dialog::Action::Save
                    },
                    width: original.width,
                    height: original.height,
                    bgra: image.clone_bgra(),
                };
                let owner = owner.unwrap_or(pin.window.hwnd());
                #[cfg(test)]
                let result = if let Some(tx) = self.reports.clone() {
                    request.start_reporting(owner, move |m| {
                        let _ = tx.send(m);
                    })
                } else {
                    request.start(owner)
                };
                #[cfg(not(test))]
                let result = request.start(owner);
                match result {
                    Ok(job) => pin.save = Some(job),
                    Err(e) if e.kind() == std::io::ErrorKind::OutOfMemory => {
                        self.notify(Notice::OutOfMemory)
                    }
                    Err(_) => self.notify(Notice::SaveFailed {
                        reason: ft_shot_core::notice::SaveError::Write,
                    }),
                }
            }
            Command::Copy if self.clipboard.is_some() && pin.copy.is_none() => {
                match copy::prepare(&original) {
                    Ok(pending) => pin.copy = Some(pending),
                    Err(n) => self.notify(n),
                }
            }
            Command::Extension(cmd) => {
                if let Some(menu) = &mut self.menu {
                    menu.selected(id, cmd);
                    self.refresh_menu(id);
                }
            }
            _ => (),
        }
    }

    pub fn on_display_change(&mut self, layout: DisplayLayout) {
        if self.layout.as_ref() == Some(&layout) {
            return;
        }
        self.put_out_glows();
        self.pins.apply_display_layout(&layout);
        self.layout = Some(layout);
        // A new desktop can also reveal a previously clipped portion of a
        // large pin whose origin did not move. Hidden windows sync on show.
        for (id, _) in self.pins.visible_content_rects() {
            if let Err(n) = self.sync(id) {
                self.notify(n);
            }
        }
    }

    pub fn tick(&mut self, time: u64) {
        if let Ok(layout) = enumerate_displays() {
            self.on_display_change(layout);
        }
        if let Some(hud) = &mut self.hud {
            hud.hide_if_expired(time);
        }
        for pin in self.entries.values_mut() {
            pin.poll_save();
        }
        self.poll_copies(time);
    }

    /// True while a copy waits for its next attempt. Retries are due more
    /// often than the regular tick.
    pub fn poll_copies(&mut self, time: u64) -> bool {
        if let Some(commit) = &mut self.clipboard {
            let mut said = Vec::new();
            for pin in self.entries.values_mut() {
                let Some(notice) = pin.poll_copy(time, commit) else {
                    continue;
                };
                // Before the next pin copies.
                let copied = pin.taken.as_ref().filter(|_| notice == Notice::Copied);
                let made = copied.and_then(|taken| Some(made::copied(taken, (self.number)()?)));
                said.push(FromHelper::Notice(notice));
                said.extend(made);
            }
            for message in said {
                self.tell(message);
            }
        }
        self.entries.values().any(|pin| pin.copy.is_some())
    }
}
