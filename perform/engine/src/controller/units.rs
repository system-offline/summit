//! [units] Several controllers at the same time. Each [`Unit`] has its own map and [`Runner`] (shift, held buttons, soft
//! takeover, 14-bit pairs, MIDI learn), its own port and its own lights. Unit 0 is always there: the controller the
//! engine finds by itself, or the one the app connects. More are added by the app (`unit.add`): the box beside it.
//! The XDJ-AZ has its own path (xdjaz.rs) and runs next to any of them.
//!
//! What one unit does reaches the others only as "this value moved": their knob for it must pass the new value before it
//! takes over (last one wins, no jump). That note is given after the unit's own commands are on their way, and no thread
//! ever holds two units' locks, so a unit's delay does not depend on the others. Nothing here runs on the audio thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use super::map::ControllerMap;
use super::Runner;
use crate::engine::{Engine, Inner};

/// The XDJ-AZ in `tell_units`: it has no unit number.
pub(crate) const AZ: u32 = u32::MAX;
/// Most controllers at once (unit 0 included).
pub const MAX_UNITS: usize = 8;

pub(crate) struct Unit {
    pub id: u32,
    pub mapper: Mutex<Runner>,
    pub force_leds: AtomicBool,
    /// When all its lights are sent once more (`RELIGHT_AFTER`).
    pub relight: Mutex<Vec<std::time::Instant>>,
    /// Off: its port is closed and its messages are dropped until it is switched on again.
    pub on: AtomicBool,
    /// The port wanted. Unit 0 follows the port the engine or the app chose (`MidiIo`).
    pub port: String,
    /// The port its map is for (none: the start map).
    pub mapped: Mutex<Option<String>>,
    /// No real port (tests, simulated units): connected or not, and what would have been sent to it.
    pub virt: Option<Mutex<Virtual>>,
    #[cfg(all(feature = "midi", not(target_os = "android")))]
    pub midi: Mutex<crate::midi_io::MidiIo>,
}

#[derive(Default)]
pub(crate) struct Virtual {
    pub connected: bool,
    pub out: Vec<u8>,
}

impl Unit {
    pub fn new(id: u32, port: &str, runner: Runner, virt: bool, auto: bool) -> Unit {
        let _ = auto;
        Unit {
            id,
            mapper: Mutex::new(runner),
            force_leds: AtomicBool::new(false),
            relight: Default::default(),
            on: AtomicBool::new(true),
            port: port.into(),
            mapped: Mutex::new(None),
            virt: virt.then(Default::default),
            #[cfg(all(feature = "midi", not(target_os = "android")))]
            midi: Mutex::new(if port.is_empty() { crate::midi_io::MidiIo::new(auto) } else { crate::midi_io::MidiIo::exactly(port, auto) }),
        }
    }

    pub fn runner(&self) -> MutexGuard<'_, Runner> {
        self.mapper.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Connected, and the port's name.
    pub fn connection(&self) -> (bool, Option<String>) {
        if let Some(v) = &self.virt {
            let c = v.lock().unwrap_or_else(|e| e.into_inner()).connected;
            return (c, c.then(|| self.port.clone()));
        }
        #[cfg(all(feature = "midi", not(target_os = "android")))]
        {
            let m = self.midi.lock().unwrap_or_else(|e| e.into_inner());
            if m.connected() {
                return (true, m.port.clone());
            }
        }
        (false, None)
    }
}

impl Unit {
    /// All lights again a moment after it was plugged in: some ignore what arrives while they start.
    pub fn relight_when_due(&self) {
        let mut l = self.relight.lock().unwrap_or_else(|e| e.into_inner());
        let (n, now) = (l.len(), std::time::Instant::now());
        l.retain(|t| *t > now);
        if l.len() < n {
            self.force_leds.store(true, Ordering::SeqCst);
        }
    }

    /// The port this unit has or waits for.
    pub fn port_now(&self) -> Option<String> {
        self.connection().1.or_else(|| (!self.port.is_empty()).then(|| self.port.clone())).or_else(|| self.last_port())
    }

    /// The port a switched-off unit had.
    pub fn last_port(&self) -> Option<String> {
        #[cfg(all(feature = "midi", not(target_os = "android")))]
        if !self.on.load(Ordering::SeqCst) {
            return self.midi.lock().unwrap_or_else(|e| e.into_inner()).last.clone();
        }
        None
    }
}

impl Inner {
    pub(crate) fn units(&self) -> Vec<Arc<Unit>> {
        self.units.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(crate) fn unit(&self, id: u32) -> Result<Arc<Unit>, String> {
        self.units.read().unwrap_or_else(|e| e.into_inner()).iter().find(|u| u.id == id).cloned().ok_or_else(|| format!("no controller {id}"))
    }

    /// Raw MIDI from unit `u` that arrived at host time `t` (seconds).
    pub(crate) fn unit_midi_in(&self, u: &Unit, bytes: &[u8], t: f64) {
        let snap = self.snapshot();
        let (keys, doubles): (Vec<String>, _) = {
            // The lock is kept until the commands are sent: a press can't overtake `unit_gone`'s release.
            let mut r = u.runner();
            if !u.on.load(Ordering::SeqCst) {
                return;
            }
            let cmds = r.feed_at(bytes, &snap, t);
            let keys = cmds.iter().flat_map(Runner::takeover_keys).collect();
            self.controller_commands_at(cmds, t);
            (keys, std::mem::take(&mut r.doubles))
        };
        self.ctl_changed();
        self.tell_units(&keys, Some(u.id));
        // LOAD twice: the deck is doubled here, at once (the app only follows with what it shows).
        for (deck, from) in doubles {
            let _ = self.instant_double(deck, from);
        }
    }

    /// Every other unit's knobs for what moved (`Runner::takeover_keys`) wait until they pass the new value.
    pub(crate) fn tell_units(&self, keys: &[String], from: Option<u32>) {
        if keys.is_empty() {
            return;
        }
        let units = self.units.read().unwrap_or_else(|e| e.into_inner());
        for o in units.iter().filter(|o| Some(o.id) != from) {
            let mut r = o.runner();
            keys.iter().for_each(|k| r.note_other(k));
        }
        drop(units);
        if from != Some(AZ) {
            let mut m = self.az.mapper.lock().unwrap_or_else(|e| e.into_inner());
            keys.iter().for_each(|k| m.note_other(k));
        }
    }

    /// Unit `u` is gone (unplugged, switched off, removed): what its buttons held is let go, the music plays on.
    pub(crate) fn unit_gone(&self, u: &Unit) {
        {
            let mut r = u.runner();
            let up = r.let_go();
            self.controller_commands(up);
        }
        self.ctl_changed();
    }

    /// Unit `u` is there (again): fresh state, all its lights.
    pub(crate) fn unit_back(&self, u: &Unit) {
        self.unit_gone(u);
        {
            let mut r = u.runner();
            r.connected(self.snapshot().decks.iter().any(|d| d.playing));
        }
        u.force_leds.store(true, Ordering::SeqCst);
        *u.relight.lock().unwrap_or_else(|e| e.into_inner()) = crate::engine::RELIGHT_AFTER.iter().map(|d| std::time::Instant::now() + *d).collect();
        self.ctl_changed();
    }

    /// Light bytes of unit `u` that changed since the last call.
    pub(crate) fn unit_leds(&self, u: &Unit) -> Vec<u8> {
        let snap = self.snapshot();
        let force = u.force_leds.swap(false, Ordering::SeqCst);
        u.runner().led_updates(&snap, force)
    }

    /// Add a controller on `port` (its exact name) with its own map; it connects now or when it is plugged in, and
    /// again after every replug. The unit already on that port is returned as it is. `virt`: no real port is opened.
    pub(crate) fn unit_add(&self, port: &str, map: ControllerMap, virt: bool) -> Result<u32, String> {
        if port.is_empty() {
            return Err("a controller needs a port name".into());
        }
        if port.to_uppercase().contains("XDJ-AZ") {
            return Err("the XDJ-AZ connects by itself".into());
        }
        let inner = self;
        if inner.main.connection().1.as_deref() == Some(port) {
            return Err(format!("\"{port}\" is already the main controller"));
        }
        let id = {
            let mut units = inner.units.write().unwrap_or_else(|e| e.into_inner());
            if let Some(u) = units.iter().find(|u| u.id != 0 && u.port == port) {
                return Ok(u.id);
            }
            if units.len() >= MAX_UNITS {
                return Err(format!("at most {MAX_UNITS} controllers"));
            }
            let id = units.iter().map(|u| u.id).max().unwrap_or(0) + 1;
            let mut r = Runner::with_map(map);
            r.live = true;
            units.push(Arc::new(Unit::new(id, port, r, virt, !virt)));
            id
        };
        inner.scan_wake.notify();
        inner.ctl_changed();
        Ok(id)
    }
}

impl Engine {
    /// See `Inner::unit_add`.
    pub fn unit_add(&self, port: &str, map: ControllerMap, virt: bool) -> Result<u32, String> {
        self.inner.unit_add(port, map, virt)
    }

    /// Take a controller away (not unit 0).
    pub fn unit_remove(&self, id: u32) -> Result<(), String> {
        if id == 0 {
            return Err("the main controller stays; switch it off instead".into());
        }
        let u = self.inner.unit(id)?;
        self.unit_switch(id, false)?;
        // What it still had to tell the app ("nothing waits any more") goes out with the main controller's events.
        let left = u.runner().take_events();
        self.inner.main.runner().events_from(left);
        // Not back by itself a second later.
        let mut k = self.inner.known.lock().unwrap_or_else(|e| e.into_inner());
        let mut p = k.prefs(&u.port);
        p.auto = false;
        k.prefs.insert(u.port.clone(), p);
        drop(k);
        self.inner.units.write().unwrap_or_else(|e| e.into_inner()).retain(|x| x.id != u.id);
        self.inner.ctl_changed();
        Ok(())
    }

    /// Switch a controller off (lights out, port closed, nothing stays held) or on again.
    pub fn unit_switch(&self, id: u32, on: bool) -> Result<(), String> {
        let u = self.inner.unit(id)?;
        if u.on.swap(on, Ordering::SeqCst) == on {
            return Ok(());
        }
        if on {
            if u.virt.is_some() {
                self.inner.unit_back(&u);
            }
            self.inner.scan_wake.notify();
        } else {
            #[cfg(all(feature = "midi", not(target_os = "android")))]
            {
                let closing = u.midi.lock().unwrap_or_else(|e| e.into_inner()).close();
                drop(closing); // outside the lock: closing waits for a callback that may be running
            }
            self.inner.unit_gone(&u);
        }
        self.inner.ctl_changed();
        Ok(())
    }

    /// A simulated unit was plugged in or pulled out.
    pub fn unit_plug(&self, id: u32, connected: bool) -> Result<(), String> {
        let u = self.inner.unit(id)?;
        let v = u.virt.as_ref().ok_or("not a simulated controller")?;
        {
            let mut v = v.lock().unwrap_or_else(|e| e.into_inner());
            v.connected = connected;
            v.out.clear();
            if connected {
                v.out.extend(u.runner().hello());
            }
        }
        if connected { self.inner.unit_back(&u) } else { self.inner.unit_gone(&u) }
        Ok(())
    }

    /// Raw MIDI from a simulated unit, at host time `t` (seconds; None = now).
    pub fn unit_midi_in(&self, id: u32, bytes: &[u8], t: Option<f64>) -> Result<(), String> {
        let u = self.inner.unit(id)?;
        let v = u.virt.as_ref().ok_or("not a simulated controller")?;
        if v.lock().unwrap_or_else(|e| e.into_inner()).connected {
            let t = t.unwrap_or_else(|| crate::state::host_seconds(crate::state::host_ticks()));
            self.inner.unit_midi_in(&u, bytes, t);
        }
        Ok(())
    }

    /// What would have been sent to a simulated unit since the last call.
    pub fn unit_take_out(&self, id: u32) -> Result<Vec<u8>, String> {
        let u = self.inner.unit(id)?;
        let v = u.virt.as_ref().ok_or("not a simulated controller")?;
        let mut v = v.lock().unwrap_or_else(|e| e.into_inner());
        if v.connected && u.on.load(Ordering::SeqCst) {
            u.relight_when_due();
            let leds = self.inner.unit_leds(&u);
            v.out.extend(leds);
        }
        Ok(std::mem::take(&mut v.out))
    }
}
