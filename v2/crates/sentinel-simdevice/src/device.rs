//! One simulated device: its values, which can move and be changed while it
//! runs, and the ways in which it misbehaves.

use std::collections::{BTreeMap, HashMap};
use std::ops::Bound;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use async_snmp::{ErrorStatus, Oid, Value};

use crate::snmprec::Recording;

/// `sysUpTime.0`, which runs by itself.
pub const SYS_UPTIME: [u32; 9] = [1, 3, 6, 1, 2, 1, 1, 3, 0];

/// A value, or how it moves.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    /// Always this.
    Fixed(Value),
    /// A 32-bit counter that grows by `rate` a second and wraps.
    Counter32 {
        /// Where it starts.
        start: f64,
        /// How much it grows in a second.
        rate: f64,
    },
    /// The same with 64 bits.
    Counter64 {
        /// Where it starts.
        start: f64,
        /// How much it grows in a second.
        rate: f64,
    },
}

/// A device's values in OID order.
pub type Tree = BTreeMap<Oid, Cell>;

/// How a device misbehaves.
#[derive(Debug, Clone, Default)]
pub struct Quirks {
    /// A request that touches one of these is refused as a whole.
    pub refuse: Vec<(Oid, ErrorStatus)>,
    /// Says nothing at all, as when it is off.
    pub silent: bool,
    /// Takes this long for each answer.
    pub delay: Duration,
    /// Knows only SNMP v1.
    pub only_v1: bool,
    /// Answers tooBig to a request for more values than this.
    pub max_values: Option<usize>,
    /// Leaves every n-th request without an answer.
    pub lose_every: Option<u64>,
    /// A walk that reaches this goes back to it forever.
    pub loops_at: Option<Oid>,
    /// Says nothing when asked with a community about one of these
    /// contexts (`vlan-20`).
    pub deaf_to: Vec<String>,
}

#[derive(Debug)]
struct Inner {
    tree: Tree,
    contexts: HashMap<String, Tree>,
    quirks: Quirks,
    booted: Instant,
    /// `sysUpTime` at `booted`, in hundredths of a second.
    ticks: u64,
    requests: u64,
}

/// A simulated device. Clones are the same device.
#[derive(Debug, Clone)]
pub struct Device(Arc<RwLock<Inner>>);

impl Device {
    /// A device that answers with this recording.
    pub fn new(rec: Recording) -> Self {
        let ticks = match rec.tree.get(&Oid::from_slice(&SYS_UPTIME)) {
            Some(Cell::Fixed(Value::TimeTicks(t))) => u64::from(*t),
            _ => 0,
        };
        Self(Arc::new(RwLock::new(Inner {
            tree: rec.tree,
            contexts: HashMap::new(),
            quirks: rec.quirks,
            booted: Instant::now(),
            ticks,
            requests: 0,
        })))
    }

    /// A device from the text of a `.snmprec` file.
    pub fn from_text(text: &str) -> anyhow::Result<Self> {
        Ok(Self::new(crate::snmprec::parse(text)?))
    }

    fn read<T>(&self, f: impl FnOnce(&Inner) -> T) -> T {
        f(&self.0.read().unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    fn write<T>(&self, f: impl FnOnce(&mut Inner) -> T) -> T {
        f(&mut self.0.write().unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Sets one value.
    pub fn set(&self, oid: &str, cell: Cell) -> anyhow::Result<()> {
        let oid = Oid::parse(oid)?;
        self.write(|d| d.tree.insert(oid, cell));
        Ok(())
    }

    /// Changes the values as a whole, for ports that move.
    pub fn change(&self, f: impl FnOnce(&mut Tree)) {
        self.write(|d| f(&mut d.tree));
    }

    /// Changes how it misbehaves.
    pub fn quirks(&self, f: impl FnOnce(&mut Quirks)) {
        self.write(|d| f(&mut d.quirks));
    }

    /// The values of another context (`vlan-10`), which community
    /// `name@10` reaches too.
    pub fn context(&self, name: &str, tree: Tree) {
        self.write(|d| d.contexts.insert(name.to_owned(), tree));
    }

    /// The names of its other contexts.
    pub fn context_names(&self) -> Vec<String> {
        self.read(|d| d.contexts.keys().cloned().collect())
    }

    /// Restarts it: uptime and counters begin at zero.
    pub fn restart(&self) {
        self.write(|d| {
            d.booted = Instant::now();
            d.ticks = 0;
            for cell in d.tree.values_mut() {
                match cell {
                    Cell::Counter32 { start, .. } | Cell::Counter64 { start, .. } => *start = 0.0,
                    Cell::Fixed(_) => {}
                }
            }
        });
    }

    /// Makes time go by, so that a test need not wait.
    pub fn pass(&self, time: Duration) {
        self.write(|d| {
            if let Some(t) = d.booted.checked_sub(time) {
                d.booted = t;
            } else {
                d.ticks += u64::try_from(time.as_millis() / 10).unwrap_or_default();
            }
        });
    }

    /// Requests it was sent so far, also those it did not answer.
    pub fn requests(&self) -> u64 {
        self.read(|d| d.requests)
    }

    /// Counts a request; `None` when it gets no answer, else how long the
    /// answer takes.
    pub(crate) fn request(&self) -> Option<Duration> {
        self.write(|d| {
            d.requests += 1;
            let lost = d.quirks.lose_every.is_some_and(|n| d.requests.is_multiple_of(n));
            (!d.quirks.silent && !lost).then_some(d.quirks.delay)
        })
    }

    pub(crate) fn quirks_now(&self) -> Quirks {
        self.read(|d| d.quirks.clone())
    }

    /// One value, or `None`.
    pub fn get(&self, context: &str, oid: &Oid) -> Option<Value> {
        self.read(|d| d.tree(context)?.get(oid).map(|c| d.value(oid, c)))
    }

    /// Whether anything is below this OID's object, to tell
    /// `noSuchInstance` from `noSuchObject`.
    pub(crate) fn has_object(&self, context: &str, oid: &Oid) -> bool {
        let Some(object) = oid.parent() else { return false };
        self.next(context, &object)
            .is_some_and(|(o, _)| o.starts_with(&object))
    }

    /// The first value after `oid`.
    pub fn next(&self, context: &str, oid: &Oid) -> Option<(Oid, Value)> {
        self.read(|d| {
            if d.quirks.loops_at.as_ref() == Some(oid) {
                return d.tree(context)?.get(oid).map(|c| (oid.clone(), d.value(oid, c)));
            }
            d.tree(context)?
                .range((Bound::Excluded(oid.clone()), Bound::Unbounded))
                .next()
                .map(|(o, c)| (o.clone(), d.value(o, c)))
        })
    }
}

impl Inner {
    fn tree(&self, context: &str) -> Option<&Tree> {
        if context.is_empty() {
            Some(&self.tree)
        } else {
            self.contexts.get(context)
        }
    }

    // Values wrap as they do on a device.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn value(&self, oid: &Oid, cell: &Cell) -> Value {
        let up = self.booted.elapsed();
        if oid.arcs() == SYS_UPTIME {
            let ticks = u128::from(self.ticks) + up.as_millis() / 10;
            return Value::TimeTicks((ticks % (1 << 32)) as u32);
        }
        let grown = |start: f64, rate: f64| (start + rate * up.as_secs_f64()).max(0.0);
        match cell {
            Cell::Fixed(v) => v.clone(),
            Cell::Counter32 { start, rate } => {
                Value::Counter32((grown(*start, *rate) % 4_294_967_296.0) as u32)
            }
            Cell::Counter64 { start, rate } => Value::Counter64(grown(*start, *rate) as u64),
        }
    }
}
