//! Trigger expressions (task D9): conditions over one or more metrics, for
//! cases a threshold cannot express, such as
//! `avg(cpu_util, 15m) > 90 and last(load5) > 8`.
//!
//! Pure: [`parse`] turns text into an [`Expr`]; [`Expr::eval`] evaluates it
//! at a given time against samples the caller supplies ([`Source`]). The
//! same evaluation serves live checks and the expression tester, which
//! replays stored history.
//!
//! The language:
//!
//! - Functions over a metric: `last`, `avg`, `min`, `max`, `sum`, `count`,
//!   `change`, `diff`, `nodata`, `percentile`, `trendline` (see [`Func`]).
//! - A metric is `name`, `name[instance]` (`if_in_bps[Gi1/0/1]`, or quoted
//!   `disk_used["C:\"]`), or on another host `/core-sw-01/name[...]`.
//! - Windows are a time (`30s`, `15m`, `2h`, `7d`, `1w`) or a number of
//!   samples (`#5`).
//! - Numbers, `+ - * /`, comparisons `> >= < <= = <>` (also `!=`), `and`,
//!   `or`, `not`, parentheses. A comparison is 1 or 0; any value other than
//!   0 is true.
//! - A function with no data to work on is *unknown*, and so is anything
//!   built on it, except where the answer does not depend on it:
//!   `unknown and false` is false, `unknown or true` is true.
//!
//! Developer notes: `v2/docs/dev/triggers.md`.

use std::fmt;

/// Longest expression accepted, in characters.
pub const MAX_LEN: usize = 2_000;
/// Most function calls in one expression.
pub const MAX_CALLS: usize = 50;
/// Deepest nesting.
const MAX_DEPTH: usize = 32;
/// Longest time window (31 days).
pub const MAX_WINDOW: i64 = 31 * 86_400;
/// Most samples a `#N` window may ask for.
pub const MAX_COUNT: u32 = 1_000;

/// One measured value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    /// When (Unix seconds).
    pub at: i64,
    /// The value.
    pub value: f64,
}

/// A metric an expression reads.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MetricRef {
    /// Another host by name; `None` for the trigger's own host.
    pub host: Option<String>,
    /// Metric name (`cpu_util`).
    pub metric: String,
    /// Which one (an interface, a disk); `""` when there is one.
    pub instance: String,
}

impl fmt::Display for MetricRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(h) = &self.host {
            write!(f, "/{h}/")?;
        }
        f.write_str(&self.metric)?;
        if !self.instance.is_empty() {
            if self.instance.contains([']', '"']) || self.instance.trim() != self.instance {
                write!(
                    f,
                    "[\"{}\"]",
                    self.instance.replace('\\', "\\\\").replace('"', "\\\"")
                )?;
            } else {
                write!(f, "[{}]", self.instance)?;
            }
        }
        Ok(())
    }
}

/// The samples of each metric, oldest first.
pub trait Source {
    /// Samples of `metric`, sorted by time, oldest first. Samples after the
    /// evaluation time are ignored, so the tester can pass the whole
    /// history once.
    fn samples(&self, metric: &MetricRef) -> &[Sample];
}

/// A window of samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Window {
    /// The samples of the last N seconds.
    Time(i64),
    /// The last N samples.
    Count(u32),
}

impl fmt::Display for Window {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Count(n) => write!(f, "#{n}"),
            Self::Time(s) => f.write_str(&duration_text(s)),
        }
    }
}

fn duration_text(s: i64) -> String {
    for (unit, size) in [("w", 604_800), ("d", 86_400), ("h", 3_600), ("m", 60)] {
        if s % size == 0 && s >= size {
            return format!("{}{unit}", s / size);
        }
    }
    format!("{s}s")
}

/// The functions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Func {
    /// `last(m)` the latest value; `last(m, #3)` the third latest.
    Last,
    /// `avg(m, window)` the mean.
    Avg,
    /// `min(m, window)`.
    Min,
    /// `max(m, window)`.
    Max,
    /// `sum(m, window)`.
    Sum,
    /// `count(m, window)` how many samples; `count(m, window, > 90)` how
    /// many compare true. 0 when there are none.
    Count,
    /// `change(m)` the latest value minus the one before.
    Change,
    /// `diff(m)` 1 when the latest value differs from the one before, else 0.
    Diff,
    /// `nodata(m, window)` 1 when there is no sample in the window, else 0.
    /// Never unknown.
    Nodata,
    /// `percentile(m, window, p)` the p-th percentile (nearest rank), p in
    /// 0 to 100.
    Percentile,
    /// `trendline(m, window, ahead)` the value a straight line fitted to the
    /// window predicts `ahead` from now (disk full in 7 days:
    /// `trendline(disk_used_pct, 1d, 7d) > 100`).
    Trendline,
}

impl Func {
    fn parse(name: &str) -> Option<Self> {
        Some(match name.to_ascii_lowercase().as_str() {
            "last" => Self::Last,
            "avg" => Self::Avg,
            "min" => Self::Min,
            "max" => Self::Max,
            "sum" => Self::Sum,
            "count" => Self::Count,
            "change" => Self::Change,
            "diff" => Self::Diff,
            "nodata" => Self::Nodata,
            "percentile" => Self::Percentile,
            "trendline" => Self::Trendline,
            _ => return None,
        })
    }

    /// The name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Last => "last",
            Self::Avg => "avg",
            Self::Min => "min",
            Self::Max => "max",
            Self::Sum => "sum",
            Self::Count => "count",
            Self::Change => "change",
            Self::Diff => "diff",
            Self::Nodata => "nodata",
            Self::Percentile => "percentile",
            Self::Trendline => "trendline",
        }
    }
}

/// A comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmp {
    /// `>`
    Gt,
    /// `>=`
    Ge,
    /// `<`
    Lt,
    /// `<=`
    Le,
    /// `=`
    Eq,
    /// `<>`
    Ne,
}

impl Cmp {
    fn test(self, a: f64, b: f64) -> bool {
        match self {
            Self::Gt => a > b,
            Self::Ge => a >= b,
            Self::Lt => a < b,
            Self::Le => a <= b,
            Self::Eq => (a - b).abs() <= f64::EPSILON * a.abs().max(b.abs()).max(1.0),
            Self::Ne => !Self::Eq.test(a, b),
        }
    }

    fn text(self) -> &'static str {
        match self {
            Self::Gt => ">",
            Self::Ge => ">=",
            Self::Lt => "<",
            Self::Le => "<=",
            Self::Eq => "=",
            Self::Ne => "<>",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Arith {
    Add,
    Sub,
    Mul,
    Div,
}

/// A function call in an expression.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    /// Which function.
    pub func: Func,
    /// Index into [`Expr::metrics`].
    pub metric: usize,
    /// Its window (`None` for `last`, `change`, `diff`).
    pub window: Option<Window>,
    /// `last(m, #n)`: n; `percentile`: p; `trendline`: seconds ahead.
    pub arg: Option<f64>,
    /// `count(m, w, > 90)`.
    pub filter: Option<(Cmp, f64)>,
}

#[derive(Debug, Clone, PartialEq)]
enum Node {
    Num(f64),
    Call(usize),
    Neg(Box<Node>),
    Not(Box<Node>),
    Arith(Arith, Box<Node>, Box<Node>),
    Cmp(Cmp, Box<Node>, Box<Node>),
    And(Box<Node>, Box<Node>),
    Or(Box<Node>, Box<Node>),
}

/// A parsed expression.
#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    root: Node,
    calls: Vec<Call>,
    metrics: Vec<MetricRef>,
}

/// Why an expression could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExprError {
    /// Character position (0-based) where the problem is.
    pub at: usize,
    /// What is wrong, in plain words.
    pub message: String,
}

impl fmt::Display for ExprError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (at character {})", self.message, self.at + 1)
    }
}

impl std::error::Error for ExprError {}

/// One function call's value at an evaluation, for explaining a result.
#[derive(Debug, Clone, PartialEq)]
pub struct CallValue {
    /// The call as text (`avg(cpu_util, 15m)`).
    pub call: String,
    /// Its value; `None` when unknown (no data).
    pub value: Option<f64>,
}

/// The result of an evaluation.
#[derive(Debug, Clone, PartialEq)]
pub struct Evaluation {
    /// The value; `None` when unknown.
    pub value: Option<f64>,
    /// Each function call's value, in the order they appear.
    pub calls: Vec<CallValue>,
}

impl Evaluation {
    /// True (fires), false, or unknown (`None`).
    pub fn truth(&self) -> Option<bool> {
        self.value.map(|v| v != 0.0)
    }
}

impl Expr {
    /// The metrics it reads, each once, in order of first use.
    pub fn metrics(&self) -> &[MetricRef] {
        &self.metrics
    }

    /// Its function calls, in order.
    pub fn calls(&self) -> &[Call] {
        &self.calls
    }

    /// How much history each metric needs: (metric index, seconds,
    /// samples). Load at least the last `seconds` and the last `samples`
    /// samples before the evaluation time.
    pub fn needs(&self) -> Vec<(usize, i64, u32)> {
        let mut out: Vec<(usize, i64, u32)> = (0..self.metrics.len()).map(|i| (i, 0, 0)).collect();
        for c in &self.calls {
            let entry = &mut out[c.metric];
            match (c.func, c.window) {
                (_, Some(Window::Time(s))) => entry.1 = entry.1.max(s),
                (_, Some(Window::Count(n))) => entry.2 = entry.2.max(n),
                (Func::Last, None) => {
                    entry.2 = entry.2.max(c.arg.map_or(1, |n| n as u32));
                }
                (Func::Change | Func::Diff, None) => entry.2 = entry.2.max(2),
                _ => {}
            }
        }
        out
    }

    /// The call as text.
    pub fn call_text(&self, i: usize) -> String {
        let c = &self.calls[i];
        let mut s = format!("{}({}", c.func.name(), self.metrics[c.metric]);
        match (c.func, c.window, c.arg) {
            (Func::Last, None, Some(n)) => s.push_str(&format!(", #{n}")),
            (_, Some(w), _) => s.push_str(&format!(", {w}")),
            _ => {}
        }
        if let Some((cmp, v)) = c.filter {
            s.push_str(&format!(", {} {}", cmp.text(), num_text(v)));
        }
        match (c.func, c.arg) {
            (Func::Percentile, Some(p)) => s.push_str(&format!(", {}", num_text(p))),
            (Func::Trendline, Some(a)) => s.push_str(&format!(", {}", duration_text(a as i64))),
            _ => {}
        }
        s.push(')');
        s
    }

    /// Evaluates at `now` (Unix seconds): samples after `now` are ignored.
    pub fn eval(&self, data: &dyn Source, now: i64) -> Evaluation {
        let values: Vec<Option<f64>> = (0..self.calls.len())
            .map(|i| self.call_value(i, data, now))
            .collect();
        Evaluation {
            value: node_value(&self.root, &values),
            calls: values
                .iter()
                .enumerate()
                .map(|(i, v)| CallValue {
                    call: self.call_text(i),
                    value: *v,
                })
                .collect(),
        }
    }

    fn call_value(&self, i: usize, data: &dyn Source, now: i64) -> Option<f64> {
        let c = &self.calls[i];
        let all = data.samples(&self.metrics[c.metric]);
        let upto = &all[..all.partition_point(|s| s.at <= now)];
        let window = |w: Option<Window>| -> &[Sample] {
            match w {
                Some(Window::Time(secs)) => &upto[upto.partition_point(|s| s.at <= now - secs)..],
                Some(Window::Count(n)) => &upto[upto.len().saturating_sub(n as usize)..],
                None => upto,
            }
        };
        let values = |w| window(w).iter().map(|s| s.value);
        match c.func {
            Func::Last => {
                let n = c.arg.map_or(1, |n| n as usize);
                upto.len().checked_sub(n).map(|k| upto[k].value)
            }
            Func::Avg => {
                let w = window(c.window);
                (!w.is_empty()).then(|| w.iter().map(|s| s.value).sum::<f64>() / w.len() as f64)
            }
            Func::Min => values(c.window).reduce(f64::min),
            Func::Max => values(c.window).reduce(f64::max),
            Func::Sum => {
                let w = window(c.window);
                (!w.is_empty()).then(|| w.iter().map(|s| s.value).sum())
            }
            Func::Count => Some(
                values(c.window)
                    .filter(|v| c.filter.is_none_or(|(cmp, x)| cmp.test(*v, x)))
                    .count() as f64,
            ),
            Func::Change => {
                let n = upto.len();
                (n >= 2).then(|| upto[n - 1].value - upto[n - 2].value)
            }
            Func::Diff => {
                let n = upto.len();
                (n >= 2).then(|| f64::from(u8::from(Cmp::Ne.test(upto[n - 1].value, upto[n - 2].value))))
            }
            Func::Nodata => Some(f64::from(u8::from(window(c.window).is_empty()))),
            Func::Percentile => {
                let mut v: Vec<f64> = values(c.window).collect();
                if v.is_empty() {
                    return None;
                }
                v.sort_by(f64::total_cmp);
                let p = c.arg.unwrap_or(50.0);
                let rank = ((p / 100.0) * v.len() as f64).ceil().max(1.0) as usize;
                Some(v[rank.min(v.len()) - 1])
            }
            Func::Trendline => {
                let w = window(c.window);
                if w.len() < 2 {
                    return None;
                }
                // Least squares on time relative to now, to keep precision.
                let n = w.len() as f64;
                let xs = w.iter().map(|s| (s.at - now) as f64);
                let mx = xs.clone().sum::<f64>() / n;
                let my = w.iter().map(|s| s.value).sum::<f64>() / n;
                let sxx: f64 = xs.clone().map(|x| (x - mx) * (x - mx)).sum();
                if sxx == 0.0 {
                    return None;
                }
                let sxy: f64 = w
                    .iter()
                    .map(|s| ((s.at - now) as f64 - mx) * (s.value - my))
                    .sum();
                let slope = sxy / sxx;
                Some(my + slope * (c.arg.unwrap_or(0.0) - mx))
            }
        }
    }
}

fn node_value(n: &Node, calls: &[Option<f64>]) -> Option<f64> {
    let truth = |v: Option<f64>| v.map(|x| x != 0.0);
    let bit = |b: bool| f64::from(u8::from(b));
    match n {
        Node::Num(v) => Some(*v),
        Node::Call(i) => calls[*i],
        Node::Neg(a) => node_value(a, calls).map(|v| -v),
        Node::Not(a) => truth(node_value(a, calls)).map(|b| bit(!b)),
        Node::Arith(op, a, b) => {
            let (a, b) = (node_value(a, calls)?, node_value(b, calls)?);
            let v = match op {
                Arith::Add => a + b,
                Arith::Sub => a - b,
                Arith::Mul => a * b,
                Arith::Div if b == 0.0 => return None,
                Arith::Div => a / b,
            };
            v.is_finite().then_some(v)
        }
        Node::Cmp(op, a, b) => Some(bit(op.test(node_value(a, calls)?, node_value(b, calls)?))),
        Node::And(a, b) => match (truth(node_value(a, calls)), truth(node_value(b, calls))) {
            (Some(false), _) | (_, Some(false)) => Some(0.0),
            (Some(true), Some(true)) => Some(1.0),
            _ => None,
        },
        Node::Or(a, b) => match (truth(node_value(a, calls)), truth(node_value(b, calls))) {
            (Some(true), _) | (_, Some(true)) => Some(1.0),
            (Some(false), Some(false)) => Some(0.0),
            _ => None,
        },
    }
}

fn num_text(v: f64) -> String {
    let s = format!("{v}");
    s.strip_suffix(".0").map_or(s.clone(), str::to_owned)
}

// ---------------------------------------------------------------------------
// Parsing

/// `src` with `/host/metric` written as plain `metric` wherever it names
/// `host` (any case): the trigger's own host. For copying a trigger that
/// names its own host to another one.
pub fn without_host(src: &str, host: &str) -> Result<String, ExprError> {
    let (_, p) = read(src)?;
    let mut chars = p.chars;
    for (span, name) in p.hosts.into_iter().rev() {
        if name.eq_ignore_ascii_case(host) {
            chars.drain(span);
        }
    }
    Ok(chars.into_iter().collect())
}

/// Reads an expression.
pub fn parse(src: &str) -> Result<Expr, ExprError> {
    read(src).map(|(e, _)| e)
}

fn read(src: &str) -> Result<(Expr, Parser), ExprError> {
    if src.chars().count() > MAX_LEN {
        return Err(ExprError {
            at: MAX_LEN,
            message: format!("An expression can be at most {MAX_LEN} characters."),
        });
    }
    if src.trim().is_empty() {
        return Err(ExprError {
            at: 0,
            message: "Enter an expression, such as avg(cpu_util, 15m) > 90.".to_owned(),
        });
    }
    let mut p = Parser {
        chars: src.chars().collect(),
        pos: 0,
        depth: 0,
        calls: Vec::new(),
        metrics: Vec::new(),
        hosts: Vec::new(),
    };
    let root = p.or()?;
    p.skip_space();
    if p.pos < p.chars.len() {
        return Err(p.error("Unexpected text here: is an \"and\" or \"or\" missing?"));
    }
    if p.calls.is_empty() {
        return Err(ExprError {
            at: 0,
            message: "The expression reads no metric: use a function such as last(cpu_util).".to_owned(),
        });
    }
    let e = Expr {
        root,
        calls: std::mem::take(&mut p.calls),
        metrics: std::mem::take(&mut p.metrics),
    };
    Ok((e, p))
}

fn error_at(at: usize, message: &str) -> ExprError {
    ExprError {
        at,
        message: message.to_owned(),
    }
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    depth: usize,
    calls: Vec<Call>,
    metrics: Vec<MetricRef>,
    /// Where each `/host/` is written, and the host it names.
    hosts: Vec<(std::ops::Range<usize>, String)>,
}

impl Parser {
    fn error(&self, message: &str) -> ExprError {
        ExprError {
            at: self.pos,
            message: message.to_owned(),
        }
    }

    /// The position of the next token.
    fn here(&mut self) -> usize {
        self.skip_space();
        self.pos
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn skip_space(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.pos += 1;
        }
    }

    /// Consumes `s` if it comes next (after spaces).
    fn eat(&mut self, s: &str) -> bool {
        self.skip_space();
        let n = s.chars().count();
        let next: String = self.chars.iter().skip(self.pos).take(n).collect();
        if next == s {
            self.pos += n;
            true
        } else {
            false
        }
    }

    /// Consumes a keyword (any case) if it comes next as a whole word.
    fn keyword(&mut self, word: &str) -> bool {
        self.skip_space();
        let n = word.len();
        let next: String = self.chars.iter().skip(self.pos).take(n).collect();
        let after = self.chars.get(self.pos + n).copied();
        if next.eq_ignore_ascii_case(word) && !after.is_some_and(|c| c.is_alphanumeric() || c == '_') {
            self.pos += n;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, s: &str, message: &str) -> Result<(), ExprError> {
        if self.eat(s) {
            Ok(())
        } else {
            Err(self.error(message))
        }
    }

    fn deeper(&mut self) -> Result<(), ExprError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.error("The expression is nested too deeply."));
        }
        Ok(())
    }

    fn or(&mut self) -> Result<Node, ExprError> {
        let mut left = self.and()?;
        while self.keyword("or") {
            let right = self.and()?;
            left = Node::Or(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn and(&mut self) -> Result<Node, ExprError> {
        let mut left = self.not()?;
        while self.keyword("and") {
            let right = self.not()?;
            left = Node::And(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn not(&mut self) -> Result<Node, ExprError> {
        if self.keyword("not") {
            self.deeper()?;
            let inner = self.not()?;
            self.depth -= 1;
            return Ok(Node::Not(Box::new(inner)));
        }
        self.comparison()
    }

    fn cmp_op(&mut self) -> Option<Cmp> {
        for (s, op) in [
            (">=", Cmp::Ge),
            ("<=", Cmp::Le),
            ("<>", Cmp::Ne),
            ("!=", Cmp::Ne),
            ("==", Cmp::Eq),
            (">", Cmp::Gt),
            ("<", Cmp::Lt),
            ("=", Cmp::Eq),
        ] {
            if self.eat(s) {
                return Some(op);
            }
        }
        None
    }

    fn comparison(&mut self) -> Result<Node, ExprError> {
        let left = self.sum()?;
        if let Some(op) = self.cmp_op() {
            let right = self.sum()?;
            let at = self.here();
            if self.cmp_op().is_some() {
                return Err(error_at(
                    at,
                    "Comparisons cannot be chained: join them with \"and\".",
                ));
            }
            return Ok(Node::Cmp(op, Box::new(left), Box::new(right)));
        }
        Ok(left)
    }

    fn sum(&mut self) -> Result<Node, ExprError> {
        let mut left = self.product()?;
        loop {
            let op = if self.eat("+") {
                Arith::Add
            } else if self.eat("-") {
                Arith::Sub
            } else {
                return Ok(left);
            };
            let right = self.product()?;
            left = Node::Arith(op, Box::new(left), Box::new(right));
        }
    }

    fn product(&mut self) -> Result<Node, ExprError> {
        let mut left = self.unary()?;
        loop {
            let op = if self.eat("*") {
                Arith::Mul
            } else if self.eat("/") {
                Arith::Div
            } else {
                return Ok(left);
            };
            let right = self.unary()?;
            left = Node::Arith(op, Box::new(left), Box::new(right));
        }
    }

    fn unary(&mut self) -> Result<Node, ExprError> {
        if self.eat("-") {
            self.deeper()?;
            let inner = self.unary()?;
            self.depth -= 1;
            return Ok(Node::Neg(Box::new(inner)));
        }
        self.atom()
    }

    fn atom(&mut self) -> Result<Node, ExprError> {
        self.skip_space();
        match self.peek() {
            Some('(') => {
                self.pos += 1;
                self.deeper()?;
                let inner = self.or()?;
                self.depth -= 1;
                self.expect(")", "A closing parenthesis is missing.")?;
                Ok(inner)
            }
            Some(c) if c.is_ascii_digit() || c == '.' => Ok(Node::Num(self.number()?)),
            Some(c) if c.is_ascii_alphabetic() => self.call(),
            None => Err(self.error("The expression ends too soon.")),
            Some(_) => Err(self.error("Expected a number, a function such as avg(...), or \"(\".")),
        }
    }

    fn number(&mut self) -> Result<f64, ExprError> {
        self.skip_space();
        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.') {
            self.pos += 1;
        }
        let text: String = self.chars[start..self.pos].iter().collect();
        text.parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or(ExprError {
                at: start,
                message: "This is not a number.".to_owned(),
            })
    }

    fn word(&mut self) -> String {
        let start = self.pos;
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
        {
            self.pos += 1;
        }
        self.chars[start..self.pos].iter().collect()
    }

    fn call(&mut self) -> Result<Node, ExprError> {
        let start = self.pos;
        let name = self.word();
        let Some(func) = Func::parse(&name) else {
            self.pos = start;
            return Err(self.error(&format!(
                "Unknown function \"{name}\". Use last, avg, min, max, sum, count, change, diff, nodata, percentile or trendline."
            )));
        };
        if self.calls.len() >= MAX_CALLS {
            return Err(self.error(&format!("At most {MAX_CALLS} functions in one expression.")));
        }
        self.expect(
            "(",
            &format!("{name} needs its arguments in parentheses, such as {name}(cpu_util, 5m)."),
        )?;
        let metric = self.metric()?;
        let mut call = Call {
            func,
            metric,
            window: None,
            arg: None,
            filter: None,
        };
        match func {
            Func::Last => {
                if self.eat(",") {
                    let at = self.here();
                    match self.window()? {
                        Window::Count(n) => call.arg = Some(f64::from(n)),
                        Window::Time(_) => {
                            return Err(error_at(at, "last takes a sample number such as #2, not a time."));
                        }
                    }
                }
            }
            Func::Change | Func::Diff => {}
            Func::Avg
            | Func::Min
            | Func::Max
            | Func::Sum
            | Func::Count
            | Func::Percentile
            | Func::Trendline
            | Func::Nodata => {
                self.expect(
                    ",",
                    &format!(
                        "{name} needs a window, such as {name}({}, 15m).",
                        self.metrics[metric]
                    ),
                )?;
                let at = self.here();
                let w = self.window()?;
                if func == Func::Nodata && matches!(w, Window::Count(_)) {
                    return Err(error_at(at, "nodata needs a time window, such as 10m."));
                }
                if func == Func::Trendline && matches!(w, Window::Count(_)) {
                    return Err(error_at(at, "trendline needs a time window, such as 1d."));
                }
                call.window = Some(w);
                match func {
                    Func::Count if self.eat(",") => {
                        let Some(op) = self.cmp_op() else {
                            return Err(self.error("Expected a comparison such as > 90."));
                        };
                        let neg = self.eat("-");
                        let v = self.number()?;
                        call.filter = Some((op, if neg { -v } else { v }));
                    }
                    Func::Percentile => {
                        self.expect(
                            ",",
                            "percentile needs the percentile, such as percentile(rtt_avg, 1h, 95).",
                        )?;
                        let p = self.number()?;
                        if !(0.0..=100.0).contains(&p) {
                            return Err(self.error("The percentile must be from 0 to 100."));
                        }
                        call.arg = Some(p);
                    }
                    Func::Trendline => {
                        self.expect(
                            ",",
                            "trendline needs how far ahead, such as trendline(disk_used_pct, 1d, 7d).",
                        )?;
                        match self.window()? {
                            Window::Time(s) => call.arg = Some(s as f64),
                            Window::Count(_) => {
                                return Err(self.error("How far ahead is a time, such as 7d."));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        self.expect(
            ")",
            "A closing parenthesis is missing, or there are too many arguments.",
        )?;
        self.calls.push(call);
        Ok(Node::Call(self.calls.len() - 1))
    }

    fn metric(&mut self) -> Result<usize, ExprError> {
        self.skip_space();
        let mut host = None;
        if self.peek() == Some('/') {
            self.pos += 1;
            let start = self.pos;
            while self
                .peek()
                .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
            {
                self.pos += 1;
            }
            let h: String = self.chars[start..self.pos].iter().collect();
            if h.is_empty() || self.peek() != Some('/') {
                return Err(self.error("Write another host's metric as /host-name/metric."));
            }
            self.pos += 1;
            self.hosts.push((start - 1..self.pos, h.clone()));
            host = Some(h);
        }
        if !self.peek().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') {
            return Err(self.error("Expected a metric name, such as cpu_util."));
        }
        let metric = self.word();
        let mut instance = String::new();
        if self.peek() == Some('[') {
            self.pos += 1;
            if self.peek() == Some('"') {
                self.pos += 1;
                loop {
                    match self.peek() {
                        None => return Err(self.error("A closing quote is missing.")),
                        Some('"') => {
                            self.pos += 1;
                            break;
                        }
                        Some('\\') => {
                            self.pos += 1;
                            let Some(c) = self.peek() else {
                                return Err(self.error("A closing quote is missing."));
                            };
                            instance.push(c);
                            self.pos += 1;
                        }
                        Some(c) => {
                            instance.push(c);
                            self.pos += 1;
                        }
                    }
                }
            } else {
                while let Some(c) = self.peek().filter(|c| *c != ']') {
                    instance.push(c);
                    self.pos += 1;
                }
                instance = instance.trim().to_owned();
            }
            if self.peek() != Some(']') {
                return Err(self.error("A closing ] is missing."));
            }
            self.pos += 1;
            if instance.chars().any(char::is_control) || instance.chars().count() > 255 {
                return Err(self.error("The instance is too long or has control characters."));
            }
        }
        let r = MetricRef {
            host,
            metric,
            instance,
        };
        Ok(match self.metrics.iter().position(|m| *m == r) {
            Some(i) => i,
            None => {
                self.metrics.push(r);
                self.metrics.len() - 1
            }
        })
    }

    fn window(&mut self) -> Result<Window, ExprError> {
        self.skip_space();
        let start = self.pos;
        if self.eat("#") {
            let n = self.number()?;
            if n.fract() != 0.0 || !(1.0..=f64::from(MAX_COUNT)).contains(&n) {
                return Err(ExprError {
                    at: start,
                    message: format!("A sample count is #1 to #{MAX_COUNT}."),
                });
            }
            return Ok(Window::Count(n as u32));
        }
        let n = self.number()?;
        let unit = self.peek();
        let size = match unit {
            Some('s') => 1,
            Some('m') => 60,
            Some('h') => 3_600,
            Some('d') => 86_400,
            Some('w') => 604_800,
            _ => {
                return Err(self
                    .error("Give the window a unit: s, m, h, d or w (such as 15m), or a count such as #5."));
            }
        };
        self.pos += 1;
        let secs = n * f64::from(size);
        if n.fract() != 0.0 || secs < 1.0 || secs > MAX_WINDOW as f64 {
            return Err(ExprError {
                at: start,
                message: "A window is a whole number from 1s to 31d.".to_owned(),
            });
        }
        Ok(Window::Time(secs as i64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Data(HashMap<MetricRef, Vec<Sample>>);

    impl Source for Data {
        fn samples(&self, metric: &MetricRef) -> &[Sample] {
            self.0.get(metric).map_or(&[], Vec::as_slice)
        }
    }

    fn m(name: &str) -> MetricRef {
        MetricRef {
            host: None,
            metric: name.to_owned(),
            instance: String::new(),
        }
    }

    /// One sample a minute ending at t = 600, from `values`.
    fn series(values: &[f64]) -> Vec<Sample> {
        let n = values.len() as i64;
        values
            .iter()
            .enumerate()
            .map(|(i, v)| Sample {
                at: 600 - (n - 1 - i as i64) * 60,
                value: *v,
            })
            .collect()
    }

    fn data(list: &[(&str, &[f64])]) -> Data {
        Data(list.iter().map(|(k, v)| (m(k), series(v))).collect())
    }

    fn value(src: &str, d: &Data) -> Option<f64> {
        parse(src)
            .unwrap_or_else(|e| panic!("{src}: {e}"))
            .eval(d, 600)
            .value
    }

    #[test]
    fn functions() {
        let d = data(&[("cpu", &[10.0, 20.0, 30.0, 40.0, 100.0]), ("flat", &[5.0, 5.0])]);
        assert_eq!(value("last(cpu)", &d), Some(100.0));
        assert_eq!(value("last(cpu, #2)", &d), Some(40.0));
        assert_eq!(value("last(cpu, #9)", &d), None);
        // Window 3m: samples at 480, 540, 600 (420 is not inside).
        assert_eq!(value("avg(cpu, 3m)", &d), Some((30.0 + 40.0 + 100.0) / 3.0));
        assert_eq!(value("avg(cpu, #2)", &d), Some(70.0));
        assert_eq!(value("min(cpu, 1h)", &d), Some(10.0));
        assert_eq!(value("max(cpu, 1h)", &d), Some(100.0));
        assert_eq!(value("sum(cpu, 2m)", &d), Some(140.0));
        assert_eq!(value("count(cpu, 1h)", &d), Some(5.0));
        assert_eq!(value("count(cpu, 1h, >= 30)", &d), Some(3.0));
        assert_eq!(value("count(cpu, 1h, < -1)", &d), Some(0.0));
        assert_eq!(value("change(cpu)", &d), Some(60.0));
        assert_eq!(value("diff(cpu)", &d), Some(1.0));
        assert_eq!(value("diff(flat)", &d), Some(0.0));
        assert_eq!(value("nodata(cpu, 5m)", &d), Some(0.0));
        assert_eq!(value("nodata(missing, 5m)", &d), Some(1.0));
        assert_eq!(value("percentile(cpu, 1h, 50)", &d), Some(30.0));
        assert_eq!(value("percentile(cpu, 1h, 95)", &d), Some(100.0));
        assert_eq!(value("percentile(cpu, 1h, 0)", &d), Some(10.0));
        // A straight line: 1 a minute, so 10 more in 10 minutes.
        let line = data(&[("disk", &[50.0, 51.0, 52.0, 53.0])]);
        let t = value("trendline(disk, 1h, 10m)", &line).unwrap_or_default();
        assert!((t - 63.0).abs() < 1e-9, "{t}");
        assert_eq!(
            value("trendline(disk, 30s, 1d)", &line),
            None,
            "one sample is no line"
        );
        // No data at all: unknown, except where it does not matter.
        assert_eq!(value("avg(missing, 5m) > 1", &d), None);
        assert_eq!(value("avg(missing, 5m) > 1 and last(cpu) > 500", &d), Some(0.0));
        assert_eq!(value("avg(missing, 5m) > 1 or last(cpu) > 50", &d), Some(1.0));
        assert_eq!(value("count(missing, 5m)", &d), Some(0.0));
    }

    #[test]
    fn arithmetic_and_logic() {
        let d = data(&[("a", &[4.0]), ("b", &[2.0]), ("z", &[0.0])]);
        assert_eq!(value("last(a) + last(b) * 3", &d), Some(10.0));
        assert_eq!(value("(last(a) + last(b)) * 3", &d), Some(18.0));
        assert_eq!(value("last(a) / last(b) - 1", &d), Some(1.0));
        assert_eq!(
            value("last(a) / last(z)", &d),
            None,
            "division by zero is unknown"
        );
        assert_eq!(value("-last(a) < 0", &d), Some(1.0));
        assert_eq!(value("last(a) > 3 and last(b) > 3", &d), Some(0.0));
        assert_eq!(value("last(a) > 3 AND not last(b) > 3", &d), Some(1.0));
        assert_eq!(value("last(a) = 4 or last(b) <> 2", &d), Some(1.0));
        assert_eq!(value("last(a) != 4", &d), Some(0.0));
        assert_eq!(value("last(a) > 1 and last(b) > 1 or last(z) > 1", &d), Some(1.0));
        assert_eq!(value("last(a) >= 4 and last(b) <= 2", &d), Some(1.0));
        assert_eq!(value("last(a) == 4.0", &d), Some(1.0));
    }

    #[test]
    fn time_matters() {
        let d = data(&[("cpu", &[10.0, 20.0, 30.0, 40.0, 100.0])]);
        let e = parse("last(cpu) > 50").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(e.eval(&d, 600).truth(), Some(true));
        assert_eq!(
            e.eval(&d, 599).truth(),
            Some(false),
            "the last sample is not yet there"
        );
        assert_eq!(e.eval(&d, 0).truth(), None, "nothing yet");
    }

    #[test]
    fn a_host_can_be_taken_out() {
        let out = |s: &str| without_host(s, "Web-01").unwrap_or_default();
        assert_eq!(
            out("last(/web-01/load5) / avg(/db-01/load5, 5m) > 2 and last( /WEB-01/disk[/web-01/x]) > 1"),
            "last(load5) / avg(/db-01/load5, 5m) > 2 and last( disk[/web-01/x]) > 1"
        );
        assert_eq!(out("last(load5) > 2"), "last(load5) > 2");
        assert!(without_host("last(", "x").is_err());
    }

    #[test]
    fn metrics_hosts_and_instances() {
        let e = parse(r#"last(/core-sw-01/if_in_bps[Gi1/0/1]) > 0 and avg(disk_used["C:\\"], 5m) > avg(disk_used["C:\\"], 1h) and last(if_in_bps[ Gi1/0/1 ])"#)
            .unwrap_or_else(|e| panic!("{e}"));
        let shown: Vec<String> = e.metrics().iter().map(ToString::to_string).collect();
        assert_eq!(
            shown,
            vec![
                "/core-sw-01/if_in_bps[Gi1/0/1]",
                "disk_used[C:\\]",
                "if_in_bps[Gi1/0/1]"
            ]
        );
        assert_eq!(e.metrics()[0].host.as_deref(), Some("core-sw-01"));
        assert_eq!(e.metrics()[1].instance, "C:\\");
        assert_eq!(e.needs(), vec![(0, 0, 1), (1, 3_600, 0), (2, 0, 1)]);
        assert_eq!(e.call_text(1), "avg(disk_used[C:\\], 5m)");
        let q = parse(r#"last(x["a ] b"])"#).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(q.metrics()[0].to_string(), r#"x["a ] b"]"#);
        assert_eq!(
            parse(&q.call_text(0)).map(|p| p.metrics()[0].clone()).ok(),
            Some(q.metrics()[0].clone())
        );
    }

    #[test]
    fn explanations() {
        let d = data(&[("cpu", &[95.0, 97.0]), ("load5", &[2.0])]);
        let e = parse("avg(cpu_x, 15m) > 90 or avg(cpu, 15m) > 90 and last(load5) > 8")
            .unwrap_or_else(|e| panic!("{e}"));
        let r = e.eval(&d, 600);
        assert_eq!(r.truth(), None);
        assert_eq!(
            r.calls,
            vec![
                CallValue {
                    call: "avg(cpu_x, 15m)".to_owned(),
                    value: None
                },
                CallValue {
                    call: "avg(cpu, 15m)".to_owned(),
                    value: Some(96.0)
                },
                CallValue {
                    call: "last(load5)".to_owned(),
                    value: Some(2.0)
                },
            ]
        );
        for s in [
            "count(cpu, 1h, > 90)",
            "percentile(rtt, 1h, 95)",
            "trendline(disk, 1d, 1w)",
            "last(cpu, #3)",
            "nodata(cpu, 90s)",
            "max(cpu, 2w)",
        ] {
            assert_eq!(parse(s).map(|e| e.call_text(0)).as_deref(), Ok(s), "{s}");
        }
    }

    #[test]
    fn mistakes_are_explained() {
        for (src, at, words) in [
            ("", 0, "Enter an expression"),
            ("avg(cpu) > 90", 7, "needs a window"),
            ("avg(cpu, 15) > 90", 11, "unit"),
            ("avg(cpu, 32d)", 9, "1s to 31d"),
            ("last(cpu, 5m)", 10, "sample number"),
            ("nodata(cpu, #3)", 12, "time window"),
            ("percentile(cpu, 1h, 101)", 23, "0 to 100"),
            ("foo(cpu)", 0, "Unknown function \"foo\""),
            ("last(cpu) > 1 2", 14, "is an \"and\""),
            ("1 > 0", 0, "reads no metric"),
            ("(last(cpu) > 1", 14, "closing parenthesis"),
            ("last(cpu) > 1 > 0", 14, "chained"),
            ("last(/host/)", 11, "metric name"),
            ("last(x[\"a)", 10, "closing quote"),
            ("last(cpu) >", 11, "ends too soon"),
            ("count(cpu, 1h, 90)", 15, "comparison"),
        ] {
            let e = parse(src).err().unwrap_or_else(|| panic!("{src} parsed"));
            assert!(e.message.contains(words), "{src}: {e}");
            assert_eq!(e.at, at, "{src}: {e}");
        }
        assert!(parse(&"(".repeat(40)).is_err_and(|e| e.message.contains("nested")));
        let many = vec!["last(a)"; MAX_CALLS + 1].join(" + ");
        assert!(parse(&many).is_err_and(|e| e.message.contains("At most")));
        assert!(parse(&"x".repeat(MAX_LEN + 1)).is_err());
    }
}
