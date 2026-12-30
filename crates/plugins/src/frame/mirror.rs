//! What the `frame.*` plugins share about their mirrors, see [`Mirrored`]: whether the game side may
//! use the answers, the answers themselves (a `State` each), and what the ring says afterwards. A
//! plugin only says which requests it mirrors and how an answer is made.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use sins_plugin::command::Dispatcher;
use sins_plugin::device::{Device, MirrorEvent, MirrorSpec, RawDevice};
use sins_plugin::{Result, State};

/// The answers that a device has made ahead of time, by the name of their mirror.
///
/// Several threads make them: the game's, when it writes something that they depend on, and
/// the plugin's, when the mux asks for them anew. Whoever makes them says so before it looks at
/// what they are made from ([`Self::make`]), then makes each of them, and of those that do so at
/// the same time, the one that began last is the one whose answers stay: it has seen all that
/// the others have. So everything that changes what an answer is made from is followed by
/// making them, and no lock is held while one is made, which takes as long as plugins do.
pub(super) struct Mirrors {
    commands: Dispatcher,
    /// Whether the game side may use the answers. Held while an answer is set, so that none is
    /// left once it may not: an answer may be on its way when the mux says so.
    enabled: Mutex<bool>,
    /// What the mux says right now, see [`Dispatcher::snapshot`]: `enabled` only follows it.
    said: OnceLock<State>,
    /// How often answers have begun to be made.
    made: AtomicU64,
    answers: Vec<Answer>,
}

struct Answer {
    name: String,
    state: State,
    /// What has begun to be made up to here does not set it any more: it was taken back since.
    barred: AtomicU64,
}

/// Answers that are being made, see [`Mirrors::make`].
pub(super) struct Making(u64);

impl Mirrors {
    /// The states `<prefix><name>` of `frame.<device>::answer`.
    pub fn new(commands: &Dispatcher, prefix: &str, names: &[&str]) -> Result<Self> {
        let mut answers = Vec::with_capacity(names.len());
        for name in names {
            let state = commands.answer_state(&format!("{prefix}{name}"))?;
            answers.push(Answer { name: name.to_string(), state, barred: AtomicU64::new(0) });
        }
        Ok(Self {
            commands: commands.clone(),
            enabled: Mutex::new(false),
            said: OnceLock::new(),
            made: AtomicU64::new(0),
            answers,
        })
    }

    /// For a device with nothing to mirror.
    pub fn detached(commands: &Dispatcher) -> Self {
        Self {
            commands: commands.clone(),
            enabled: Mutex::new(false),
            said: OnceLock::new(),
            made: AtomicU64::new(0),
            answers: Vec::new(),
        }
    }

    /// Begins to make the answers: to be called before looking at anything that they are made
    /// from. Whoever begins after this makes them from what is at least as new, so what this one
    /// sets from then on is left out.
    pub fn make(&self) -> Making {
        Making(self.made.fetch_add(1, Ordering::AcqRel) + 1)
    }

    /// Tells the device which request each answer is for. Again, if the request has changed.
    pub fn bind(&self, device: &Device, specs: &[(&str, MirrorSpec)]) -> Result<()> {
        for (name, spec) in specs {
            if let Some(answer) = self.answers.iter().find(|a| a.name == *name) {
                device.mirror(name, spec, &answer.state)?;
            }
        }
        Ok(())
    }

    /// Whether the game side may use the answers, which is up to the mux.
    pub fn enabled(&self) -> bool {
        *self.enabled.lock().unwrap()
    }

    /// Says whether the game side may use the answers. Once it may not, there are none, and none
    /// comes, whoever is still making one.
    fn allow(&self, enabled: bool) {
        let mut now = self.enabled.lock().unwrap();
        *now = enabled;
        if !enabled {
            self.take_back(|_| true);
        }
    }

    /// Takes answers back, whoever is making them: with `enabled` held.
    fn take_back(&self, which: impl Fn(&Answer) -> bool) {
        let made = self.made.load(Ordering::Acquire);
        for answer in self.answers.iter().filter(|a| which(a)) {
            answer.barred.store(made, Ordering::Release);
            answer.state.release();
        }
    }

    /// The answer `name`, if `making` is still the one to say what it is: with `enabled` held,
    /// so that whoever began later says so later.
    fn answer(&self, making: &Making, name: &str) -> Option<&Answer> {
        let latest = making.0 == self.made.load(Ordering::Acquire);
        let answer = self.answers.iter().find(|a| a.name == name)?;
        (latest && making.0 > answer.barred.load(Ordering::Acquire)).then_some(answer)
    }

    /// Whether an answer may be set now. The mux may have said no a moment ago, or have gone,
    /// which whoever follows it hears later than whoever asks here: then there are no answers
    /// from now on, as when it is heard. An answer that was made for one read alone has the mux
    /// say no before it comes back, so the game side has no older one left to use after it.
    fn may_set(&self, enabled: bool) -> bool {
        let yes = |v: &[u8]| v.first().is_some_and(|&may| may != 0);
        let said = |state: &State| state.value(|v| v.is_some_and(yes));
        let may = enabled && self.said.get().is_none_or(said);
        if enabled && !may {
            self.take_back(|_| true);
        }
        may
    }

    /// Does nothing while the game side may not use the answers.
    pub fn set(&self, making: &Making, name: &str, answer: &[u8]) {
        let enabled = self.enabled.lock().unwrap();
        if !self.may_set(*enabled) {
            return;
        }
        if let Some(of) = self.answer(making, name) {
            of.state.set(answer);
        }
    }

    /// Does nothing while the game side may not use the answers.
    pub fn set_all(&self, making: &Making, answer: &[u8]) {
        let enabled = self.enabled.lock().unwrap();
        if !self.may_set(*enabled) {
            return;
        }
        for name in self.answers.iter().map(|a| &a.name) {
            if let Some(of) = self.answer(making, name) {
                of.state.set(answer);
            }
        }
    }

    /// There is no answer `name` that could be made ahead, as `making` finds.
    pub fn none(&self, making: &Making, name: &str) {
        let _enabled = self.enabled.lock().unwrap();
        if let Some(of) = self.answer(making, name) {
            of.state.release();
        }
    }

    /// Takes the answer `name` back, whoever is making it now: what it was made from is no
    /// more.
    pub fn release(&self, name: &str) {
        let _enabled = self.enabled.lock().unwrap();
        self.take_back(|a| a.name == name);
    }

    /// Takes all answers back, whoever is making them now.
    pub fn release_all(&self) {
        let _enabled = self.enabled.lock().unwrap();
        self.take_back(|_| true);
    }

    /// Logs a command that the game side answered by itself.
    pub fn record(
        &self,
        unit: u32,
        addr: u32,
        opcode: u32,
        request: &[u8],
        reply: &[u8],
        status: u32,
    ) {
        self.commands.record_mirrored(unit, addr, opcode, request, reply, status);
    }
}

/// A device that answers from mirrors.
pub(super) trait Mirrored: RawDevice {
    fn mirrors(&self) -> &Mirrors;

    /// Makes each of the answers, as the game side may use them: what cannot be answered ahead
    /// is [none](Mirrors::none).
    fn publish(&self, making: &Making);

    /// Logs what the game side answered.
    fn recorded(&self, event: &MirrorEvent<'_>);

    /// Brings the answers up to date after something that they depend on has changed.
    fn sync_mirrors(&self) {
        let making = self.mirrors().make();
        if self.mirrors().enabled() {
            self.publish(&making);
        }
    }

    fn overflowed(&self, delta: u64, total: u64) {
        self.mirrors().commands.record_mirror_overflow(delta, total);
    }
}

/// Makes `device` follow whether the game side may use its mirrors.
pub(super) fn follow<D: Mirrored>(commands: &Dispatcher, device: &Arc<D>) -> Result<()> {
    let answers: Vec<&State> = device.mirrors().answers.iter().map(|a| &a.state).collect();
    let _ = device.mirrors().said.set(commands.snapshot()?);
    // With what the mux says now, for a device that comes after it has spoken.
    let device = Arc::downgrade(device);
    commands.on_snapshot(&answers, move |enabled| {
        if let Some(device) = device.upgrade() {
            device.mirrors().allow(enabled);
            device.sync_mirrors();
        }
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::test::TestBus;

    /// Of those that make the answers at the same time, the one that began last sets them, and
    /// an answer that was taken back is not set by whoever was making it then.
    #[test]
    fn the_answers_are_those_of_whoever_began_to_make_them_last() {
        let t = TestBus::new("");
        let (_, ctx) = t.plugin_with("frame", &["frame"], &[]);
        let commands = Dispatcher::provide(ctx, "frame", &[]).unwrap();
        let mirrors = Mirrors::new(&commands, "", &["a", "b"]).unwrap();
        mirrors.allow(true);
        let value = |name: &str| {
            let answer = mirrors.answers.iter().find(|a| a.name == name).unwrap();
            answer.state.value(|v| v.map(<[u8]>::to_vec))
        };

        let (earlier, later) = (mirrors.make(), mirrors.make());
        mirrors.set(&later, "a", &[2]);
        mirrors.set(&earlier, "a", &[1]);
        mirrors.set_all(&earlier, &[1]);
        mirrors.none(&earlier, "a");
        assert_eq!((value("a"), value("b")), (Some(vec![2]), None));

        // What was taken back stays so for whoever was making it, and for that answer alone.
        mirrors.release("a");
        mirrors.set(&later, "a", &[2]);
        mirrors.set(&later, "b", &[2]);
        assert_eq!((value("a"), value("b")), (None, Some(vec![2])));
        mirrors.set(&mirrors.make(), "a", &[3]);
        assert_eq!(value("a"), Some(vec![3]));

        // And all of them once the game side may not use them.
        let making = mirrors.make();
        mirrors.allow(false);
        mirrors.allow(true);
        mirrors.set_all(&making, &[4]);
        assert_eq!((value("a"), value("b")), (None, None));
    }
}
