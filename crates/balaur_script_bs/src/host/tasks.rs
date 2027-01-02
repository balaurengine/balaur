// Async methods: one that awaits the engine parks here as a task until the
// engine wakes its token, then runs on from the await.

use super::{BsHost, File, Home, Instance};
use crate::convert::{from_neutral, from_neutral_owned, into_neutral};
use anyhow::{Result, anyhow};
use balaur_bs::Ty;
use balaur_bs::runtime::{Object, RunError, Runtime, Step, Task, Value as L};
use balaur_core::timers::Settled;
use balaur_script::Value;
use std::borrow::Cow;
use std::collections::VecDeque;
use std::rc::Rc;

/// An answer woken before anything awaited its token, kept for the node
/// whose script asked for it until a wait takes it or the node is freed.
pub(super) struct Unclaimed {
    owner: u64,
    payload: Value,
}

/// The answers kept for one node at most; past it the oldest is let go of,
/// so a node that never waits on what it asks for holds a bounded few.
const KEPT_PER_NODE: usize = 256;

/// Wakes the task of `rt` awaiting `token` with `payload`, moved across;
/// false when none awaits it.
fn wake_in(rt: &mut Runtime, token: u64, payload: Value) -> bool {
    let Some(ty) = rt.awaits(token) else {
        return false;
    };
    wake_as(rt, token, &ty, Cow::Owned(payload))
}

/// Wakes `token` in `rt` with `payload` read as `ty`, what it awaits.
fn wake_as(rt: &mut Runtime, token: u64, ty: &Ty, payload: Cow<'_, Value>) -> bool {
    let payload = match payload {
        Cow::Borrowed(v) => from_neutral(v, ty, rt.meta()),
        Cow::Owned(v) => from_neutral_owned(v, ty, rt.meta()),
    };
    rt.wake(token, payload)
}

/// A method suspended on the engine.
pub(super) struct Pending {
    pub(super) node: u64,
    pub(super) path: String,
    pub(super) method: String,
    pub(super) task: Task,
    /// Where an awaiting caller hears the result (`call_on_async`).
    pub(super) done: Option<u64>,
}

/// Every task waiting on the engine. A pass takes them up one at a time and
/// the rest stay here, so what ends a node's or a file's tasks from inside
/// a pass reaches each of them.
#[derive(Default)]
pub(super) struct Parked {
    /// In no pass: parked, or started since the innermost pass began.
    idle: Vec<Pending>,
    /// The passes under way, the innermost last.
    passes: Vec<Pass>,
}

/// One pass over the tasks that were parked when it began.
struct Pass {
    ahead: VecDeque<Pending>,
    polled: Vec<Pending>,
}

impl Parked {
    pub(super) fn push(&mut self, p: Pending) {
        self.idle.push(p);
    }

    fn begin(&mut self) {
        let ahead = VecDeque::from(std::mem::take(&mut self.idle));
        let polled = Vec::with_capacity(ahead.len());
        self.passes.push(Pass { ahead, polled });
    }

    fn next(&mut self) -> Option<Pending> {
        self.passes.last_mut()?.ahead.pop_front()
    }

    fn keep(&mut self, p: Pending) {
        match self.passes.last_mut() {
            Some(pass) => pass.polled.push(p),
            None => self.idle.push(p),
        }
    }

    // A task started meanwhile is filed behind those the pass went through.
    fn end(&mut self) {
        if let Some(mut pass) = self.passes.pop() {
            pass.polled.append(&mut self.idle);
            self.idle = pass.polled;
        }
    }

    fn take_where(&mut self, pick: impl Fn(&Pending) -> bool) -> Vec<Pending> {
        let mut taken = vec![];
        for pass in &mut self.passes {
            taken.extend(pass.polled.extract_if(.., |p| pick(p)));
            // Each comes off the front once, and one that stays goes behind.
            for _ in 0..pass.ahead.len() {
                match pass.ahead.pop_front() {
                    Some(p) if pick(&p) => taken.push(p),
                    Some(p) => pass.ahead.push_back(p),
                    None => break,
                }
            }
        }
        taken.extend(self.idle.extract_if(.., |p| pick(p)));
        taken
    }
}

impl BsHost {
    /// Starts async `method` and runs it to its first await; `Some` when it
    /// finished there.
    pub(super) fn start(
        &self,
        file: &File,
        inst: &Rc<Instance>,
        method: &str,
        args: &[L],
        done: Option<u64>,
    ) -> Result<Option<Value>> {
        let key = format!("{}.{method}", file.ty);
        let mut rt = file
            .home
            .rt
            .try_borrow_mut()
            .map_err(|_| anyhow!("[{}] {method}: the file is busy", inst.path))?;
        let task = rt
            .in_unit(file.unit, |rt| rt.start(&key, args))
            .map_err(|e| anyhow!("[{}] {method}: {e}", inst.path))?;
        let p = Pending {
            node: inst.node,
            path: inst.path.clone(),
            method: method.to_string(),
            task,
            done,
        };
        match self.poll_held(&mut rt, inst, p)? {
            Polled::Waiting(p) => self.inner.tasks.borrow_mut().push(p),
            Polled::Done(v, _) => return Ok(Some(v)),
            Polled::Stopped => {}
        }
        Ok(None)
    }

    /// [`BsHost::start`] on `obj`, from inside the file's engine call.
    pub(super) fn start_inside(
        &self,
        file: &File,
        inst: &Instance,
        method: &str,
        args: &[L],
        obj: &Object,
        done: Option<u64>,
    ) -> Result<Option<Value>> {
        let key = format!("{}.{method}", file.ty);
        let (task, out) = file
            .home
            .reentry
            .start(&key, args, obj)
            .map_err(|e| anyhow!("[{}] {method}: {e}", inst.path))?;
        if let Some(v) = out {
            return Ok(Some(into_neutral(v)));
        }
        let p = Pending {
            node: inst.node,
            // copy: the task outlives this call.
            path: inst.path.clone(),
            method: method.to_string(),
            task,
            done,
        };
        if inst.gone.get() {
            self.end(file, p);
        } else {
            self.inner.tasks.borrow_mut().push(p);
        }
        Ok(None)
    }

    /// Hands `payload` to the instance awaiting `token`, then runs on what can.
    /// An answer nothing awaits yet is kept for the node that asked for it,
    /// and a wait on its token takes it (`claim`).
    pub(super) fn deliver(&self, token: u64, payload: Value) {
        let (token, payload) = match balaur_core::timers::settle(&self.inner.engine, token, payload)
        {
            Settled::Plain(payload) => (token, payload),
            Settled::Into(awaited, answer) => (awaited, answer),
            Settled::Dropped => return,
        };
        let owner = self.inner.engine.take_token_owner(token);
        let mut awaiting: Vec<(Rc<Home>, Ty)> = self
            .homes()
            .into_iter()
            .filter_map(|home| {
                let ty = home.rt.try_borrow().ok()?.awaits(token)?;
                Some((home, ty))
            })
            .collect();
        // The last home is handed the payload itself; the ones before it copy.
        if let Some((last, ty)) = awaiting.pop() {
            for (home, ty) in &awaiting {
                wake_as(
                    &mut home.rt.borrow_mut(),
                    token,
                    ty,
                    Cow::Borrowed(&payload),
                );
            }
            wake_as(&mut last.rt.borrow_mut(), token, &ty, Cow::Owned(payload));
            self.run_tasks();
        } else if let Some(owner) = owner {
            let mut unclaimed = self.inner.unclaimed.borrow_mut();
            if unclaimed
                .values()
                .filter(|kept| kept.owner == owner)
                .count()
                >= KEPT_PER_NODE
            {
                let oldest = unclaimed.iter().find(|(_, kept)| kept.owner == owner);
                if let Some(&oldest) = oldest.map(|(token, _)| token) {
                    unclaimed.shift_remove(&oldest);
                }
            }
            unclaimed.insert(token, Unclaimed { owner, payload });
        }
    }

    /// Wakes `task` with the answer kept for the token it now awaits; true
    /// when there was one.
    fn claim(&self, rt: &mut Runtime, task: &Task) -> bool {
        if self.inner.unclaimed.borrow().is_empty() {
            return false;
        }
        let Some(token) = rt.awaited_token(task) else {
            return false;
        };
        if let Some(kept) = self.inner.unclaimed.borrow_mut().shift_remove(&token) {
            return wake_in(rt, token, kept.payload);
        }
        // A race whose watched token answered before the race was asked.
        let engine = &self.inner.engine;
        let Some(watched) = balaur_core::timers::watched_by(engine, token) else {
            return false;
        };
        let Some(kept) = self.inner.unclaimed.borrow_mut().shift_remove(&watched) else {
            return false;
        };
        match balaur_core::timers::settle(engine, watched, kept.payload) {
            Settled::Into(awaited, answer) => wake_in(rt, awaited, answer),
            Settled::Plain(_) | Settled::Dropped => false,
        }
    }

    /// Lets go of every answer kept for `node`, and of the tokens it asked for.
    pub(super) fn release(&self, node: u64) {
        self.inner
            .unclaimed
            .borrow_mut()
            .retain(|_, kept| kept.owner != node);
        self.inner.engine.release_tokens_of(node);
    }

    /// Polls every parked task; one that finishes answers its caller. A
    /// stop freezes the game, and the tasks behind it wait with it, as a task
    /// waits with a node anything else holds. A task one of them ends, its
    /// node freed or its file reloaded, is not polled.
    pub(super) fn run_tasks(&self) {
        let holds = self.holds();
        self.inner.tasks.borrow_mut().begin();
        while let Some(p) = self.next_task() {
            if !self.ticks(p.node, holds) || self.stopped_in(&p.path) {
                self.inner.tasks.borrow_mut().keep(p);
                continue;
            }
            let done = p.done;
            match self.step(p) {
                Ok(Polled::Waiting(p)) => self.inner.tasks.borrow_mut().keep(p),
                Ok(Polled::Done(v, done)) => self.answer(done, v),
                Ok(Polled::Stopped) => {}
                Err(e) => {
                    self.failed(&e);
                    self.answer(done, Value::Nil);
                }
            }
        }
        self.inner.tasks.borrow_mut().end();
    }

    // The task whose turn it is in the pass; the list is let go of before it
    // runs.
    fn next_task(&self) -> Option<Pending> {
        self.inner.tasks.borrow_mut().next()
    }

    /// Ends `p`; a caller awaiting it hears nil.
    pub(super) fn end(&self, file: &File, p: Pending) {
        self.answer(p.done, Value::Nil);
        let ended = match file.home.rt.try_borrow_mut() {
            Ok(mut rt) => rt.cancel(p.task),
            Err(_) => file.home.reentry.cancel(p.task),
        };
        if let Err(e) = ended {
            tracing::error!("[{}] {}: {e}", p.path, p.method);
        }
    }

    pub(super) fn answer(&self, done: Option<u64>, v: Value) {
        if let Some(done) = done {
            balaur_core::timers::wake_next_step(&self.inner.engine, done, v);
        }
    }

    // Busy file or instance: not yet, and the next frame asks again.
    fn step(&self, p: Pending) -> Result<Polled> {
        let file = self.inner.files.borrow().get(&p.path).map(Rc::clone);
        let inst = self.inner.by_node.borrow().get(&p.node).map(Rc::clone);
        let (Some(file), Some(inst)) = (file, inst) else {
            return Err(anyhow!("[{}] {}: the instance is gone", p.path, p.method));
        };
        let Ok(mut rt) = file.home.rt.try_borrow_mut() else {
            return Ok(Polled::Waiting(p));
        };
        let _turn = balaur_core::dependencies::calling(&self.inner.engine, &inst.path, inst.node);
        self.poll_held(&mut rt, &inst, p)
    }

    // One poll of `p` with its instance's object; in an instance with probes a
    // stop holds both, and a trap may hold its stack.
    fn poll_held(&self, rt: &mut Runtime, inst: &Rc<Instance>, mut p: Pending) -> Result<Polled> {
        let Some(mut obj) = inst.obj.borrow_mut().take() else {
            return Ok(Polled::Waiting(p));
        };
        // A call back into the node while the task runs is lent a holder of
        // the object, as one while a plain method runs is.
        *inst.lent.borrow_mut() = rt.share(&obj);
        let before = rt.steps();
        let steppable = rt.steppable() && !self.is_held();
        let mut step = poll(rt, steppable, &mut p.task, &mut obj);
        // An answer that came before the task awaited it was kept.
        while matches!(step, Ok(Step::Waiting)) && self.claim(rt, &p.task) {
            step = poll(rt, steppable, &mut p.task, &mut obj);
        }
        self.charge(&p.path, before, rt.steps());
        let step = match step {
            Ok(Step::Paused(paused)) => {
                self.hold(inst, obj, Some(p), paused);
                return Ok(Polled::Stopped);
            }
            other => other,
        };
        if let Some(lent) = inst.lent.borrow_mut().take() {
            rt.drop_object(lent);
        }
        *inst.obj.borrow_mut() = Some(obj);
        match step {
            // Its method took the script off the node, when `cancel` had no
            // task here to end.
            Ok(Step::Waiting) if inst.gone.get() => {
                self.answer(p.done, Value::Nil);
                rt.cancel(p.task)
                    .map_err(|e| anyhow!("[{}] {}: {e}", p.path, p.method))?;
                Ok(Polled::Stopped)
            }
            Ok(Step::Waiting) => Ok(Polled::Waiting(p)),
            Ok(Step::Done(v)) => Ok(Polled::Done(into_neutral(v), p.done)),
            Ok(Step::Paused(_)) => unreachable!("held above"),
            Err(e) => {
                let e = anyhow!("[{}] {}: {e}", p.path, p.method);
                self.hold_error(rt, p.node, &p.path, &e);
                Err(e)
            }
        }
    }

    pub(super) fn has_tasks(&self) -> bool {
        !self.inner.tasks.borrow().idle.is_empty()
    }

    /// Ends what `node` was running; a caller awaiting one hears nil.
    pub(super) fn cancel(&self, node: u64) {
        let ended = self.inner.tasks.borrow_mut().take_where(|p| p.node == node);
        for p in ended {
            let file = self.inner.files.borrow().get(&p.path).map(Rc::clone);
            match file {
                Some(file) => self.end(&file, p),
                None => self.answer(p.done, Value::Nil),
            }
        }
    }

    /// Drops what `key` was running: a reload replaces the memory it ran in.
    /// Its instances are owed `on_hot_reload` for it, whatever rebuilt them:
    /// what a task was to do next is theirs to start again.
    pub(super) fn forget(&self, key: &str) {
        let dropped = self.inner.tasks.borrow_mut().take_where(|p| p.path == key);
        if !dropped.is_empty() {
            tracing::warn!("{key}: a reload ended {} running task(s)", dropped.len());
            let mut owed = self.inner.reload_owed.borrow_mut();
            if !owed.iter().any(|owed| owed == key) {
                owed.push(key.to_string());
            }
        }
        for p in dropped {
            self.answer(p.done, Value::Nil);
        }
    }
}

/// What a poll left.
enum Polled {
    Waiting(Pending),
    /// The result, and who awaits it.
    Done(Value, Option<u64>),
    /// Nothing to file: a debugger stop holds the task, or it ended with its
    /// script.
    Stopped,
}

fn poll(
    rt: &mut Runtime,
    steppable: bool,
    task: &mut Task,
    obj: &mut Object,
) -> Result<Step, RunError> {
    if steppable {
        rt.poll_steppable(task, Some(obj))
    } else {
        Ok(rt.poll(task, Some(obj))?.map_or(Step::Waiting, Step::Done))
    }
}
