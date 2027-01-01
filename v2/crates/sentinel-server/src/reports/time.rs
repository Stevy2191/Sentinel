//! Days and times as reports write them: always in the report's time zone, and
//! the way Americans write them.

use jiff::civil::{Date, Weekday};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan, ZonedDateTime};
use serde::{Deserialize, Serialize};

use super::setup::{Every, Period, Schedule};

/// Some whole days.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    /// The first day.
    pub from: Date,
    /// The day after the last one.
    pub until: Date,
    /// What it is one of: a month, say. `None`: just days.
    pub unit: Option<Every>,
}

fn add(day: Date, unit: Every, n: i32) -> Date {
    let span = match unit {
        Every::Day => n.days(),
        Every::Week => n.weeks(),
        Every::Month => n.months(),
        Every::Quarter => (3 * n).months(),
        Every::Year => n.years(),
    };
    day.saturating_add(span)
}

/// The first day of the month, week and so on that has this day.
fn first(day: Date, unit: Every) -> Date {
    let month = |m: i8| Date::new(day.year(), m, 1).unwrap_or(day);
    match unit {
        Every::Day => day,
        Every::Week => day.saturating_sub(i32::from(day.weekday().to_monday_zero_offset()).days()),
        Every::Month => month(day.month()),
        Every::Quarter => month((day.month() - 1) / 3 * 3 + 1),
        Every::Year => month(1),
    }
}

impl Span {
    /// The days that a period means when today is this day.
    pub fn of(period: &Period, today: Date) -> Result<Self, &'static str> {
        match period {
            Period::Last { last } => {
                let until = first(today, *last);
                Ok(Self {
                    from: add(until, *last, -1),
                    until,
                    unit: Some(*last),
                })
            }
            Period::Days { days } if (1..=731).contains(days) => Ok(Self {
                from: today.saturating_sub(i32::from(*days).days()),
                until: today,
                unit: None,
            }),
            Period::Days { .. } => Err("Enter 1 to 731 days."),
            Period::Dates { from, to } => {
                let day = |d: &str| {
                    d.parse::<Date>()
                        .ok()
                        .filter(|d| (2000..=2200).contains(&d.year()))
                };
                let (Some(from), Some(last)) = (day(from), day(to)) else {
                    return Err("Choose the first and the last day.");
                };
                let until = add(last, Every::Day, 1);
                if last < from {
                    Err("The last day is before the first.")
                } else if days(from, until) > 731 {
                    Err("Choose two years at most.")
                } else {
                    Ok(Self {
                        from,
                        until,
                        unit: None,
                    })
                }
            }
        }
    }

    /// How many days.
    pub fn days(&self) -> i32 {
        days(self.from, self.until)
    }

    /// The one that many before it.
    pub fn before(&self, n: i32) -> Self {
        match self.unit {
            Some(unit) => {
                let from = add(self.from, unit, -n);
                Self {
                    from,
                    until: add(from, unit, 1),
                    unit: self.unit,
                }
            }
            None => {
                let back = n.saturating_mul(self.days()).days();
                Self {
                    from: self.from.saturating_sub(back),
                    until: self.until.saturating_sub(back),
                    unit: None,
                }
            }
        }
    }

    /// `December 2026`, `December 21 to 27, 2026`.
    pub fn text(&self) -> String {
        let last = add(self.until, Every::Day, -1);
        match self.unit {
            Some(Every::Day) => long_day(self.from),
            Some(Every::Month) => self.from.strftime("%B %Y").to_string(),
            Some(Every::Quarter) => {
                format!("{} to {}", self.from.strftime("%B"), last.strftime("%B %Y"))
            }
            Some(Every::Year) => self.from.year().to_string(),
            _ if self.from == last => long_day(self.from),
            _ if self.from.year() != last.year() => {
                format!(
                    "{} to {}",
                    self.from.strftime("%B %-d, %Y"),
                    last.strftime("%B %-d, %Y")
                )
            }
            _ if self.from.month() != last.month() => {
                format!(
                    "{} to {}",
                    self.from.strftime("%B %-d"),
                    last.strftime("%B %-d, %Y")
                )
            }
            _ => format!("{} to {}", self.from.strftime("%B %-d"), last.strftime("%-d, %Y")),
        }
    }

    /// Below a column: `Dec`, `Q4`, `Dec 21`.
    pub fn short(&self) -> String {
        match self.unit {
            Some(Every::Month) => self.from.strftime("%b").to_string(),
            Some(Every::Quarter) => format!("Q{}", (self.from.month() - 1) / 3 + 1),
            Some(Every::Year) => self.from.year().to_string(),
            _ => short_day(self.from),
        }
    }

    /// As what comes before another: `November`, `Week before`.
    pub fn as_before(&self) -> String {
        match self.unit {
            Some(Every::Month) => self.from.strftime("%B").to_string(),
            Some(Every::Quarter | Every::Year) => self.short(),
            Some(Every::Week) => "Week before".to_owned(),
            Some(Every::Day) => "Day before".to_owned(),
            None => "Before".to_owned(),
        }
    }
}

fn days(from: Date, until: Date) -> i32 {
    until
        .duration_since(from)
        .as_hours()
        .div_euclid(24)
        .try_into()
        .unwrap_or(0)
}

/// `Dec 9`.
pub fn short_day(d: Date) -> String {
    d.strftime("%b %-d").to_string()
}

/// `Wednesday, December 9, 2026`.
pub fn long_day(d: Date) -> String {
    d.strftime("%A, %B %-d, %Y").to_string()
}

/// Writes moments in one time zone.
#[derive(Debug, Clone)]
pub struct Clock(TimeZone);

impl Clock {
    /// For a time zone such as `America/Chicago`; `None` when there is none.
    pub fn new(zone: &str) -> Option<Self> {
        TimeZone::get(zone).ok().map(Self)
    }

    fn at(&self, at: i64) -> ZonedDateTime {
        Timestamp::from_second(at)
            .unwrap_or(Timestamp::UNIX_EPOCH)
            .to_zoned_datetime(self.0.clone())
    }

    /// The day.
    pub fn day(&self, at: i64) -> Date {
        self.at(at).date()
    }

    /// When a day begins (Unix seconds).
    pub fn start(&self, day: Date) -> i64 {
        day.to_zoned_datetime(self.0.clone())
            .map_or(0, |z| z.timestamp().as_second())
    }

    /// From when to when these days are.
    pub fn bounds(&self, s: &Span) -> (i64, i64) {
        (self.start(s.from), self.start(s.until))
    }

    /// `1:48 PM`.
    pub fn time(&self, at: i64) -> String {
        self.at(at).strftime("%-I:%M %p").to_string()
    }

    /// `Dec 9, 1:48 PM`.
    pub fn moment(&self, at: i64) -> String {
        self.at(at).strftime("%b %-d, %-I:%M %p").to_string()
    }

    /// `Dec 9, 2026, 1:48 PM CST`.
    pub fn full(&self, at: i64) -> String {
        self.at(at).strftime("%b %-d, %Y, %-I:%M %p %Z").to_string()
    }

    /// Reads what someone typed, `2026-12-09T13:48`, as a moment here.
    pub fn read(&self, typed: &str) -> Option<i64> {
        let t: jiff::civil::DateTime = typed.parse().ok()?;
        (2000..=2200).contains(&t.year()).then_some(())?;
        Some(t.to_zoned_datetime(self.0.clone()).ok()?.timestamp().as_second())
    }

    /// When a schedule runs next after this moment.
    pub fn next(&self, s: &Schedule, after: i64) -> Option<i64> {
        let time: jiff::civil::Time = s.time.parse().ok()?;
        let today = self.day(after);
        let every = match s.every {
            Every::Year => return None,
            e => e,
        };
        let mut start = first(today, every);
        // The next one is in this week, month or quarter, or in the one after it.
        for _ in 0..3 {
            let day = match every {
                Every::Week => {
                    let at = weekday(&s.weekday)?.to_monday_zero_offset();
                    start.saturating_add(i32::from(at).days())
                }
                Every::Month | Every::Quarter => {
                    let last = start.last_of_month().day();
                    Date::new(start.year(), start.month(), s.day.clamp(1, last)).ok()?
                }
                _ => start,
            };
            let at = day.to_datetime(time).to_zoned_datetime(self.0.clone()).ok()?;
            let at = at.timestamp().as_second();
            if at > after {
                return Some(at);
            }
            start = add(start, every, 1);
        }
        None
    }
}

/// The day of the week for `mon` to `sun`.
pub fn weekday(key: &str) -> Option<Weekday> {
    Some(match key {
        "mon" => Weekday::Monday,
        "tue" => Weekday::Tuesday,
        "wed" => Weekday::Wednesday,
        "thu" => Weekday::Thursday,
        "fri" => Weekday::Friday,
        "sat" => Weekday::Saturday,
        "sun" => Weekday::Sunday,
        _ => return None,
    })
}

/// `48 min`, `4 h 36 min`, `3 d 2 h`.
pub fn lasted(seconds: i64) -> String {
    let minutes = seconds.max(0) / 60;
    let two = |a: i64, x: &str, b: i64, y: &str| match b {
        0 => format!("{a} {x}"),
        _ => format!("{a} {x} {b} {y}"),
    };
    match minutes {
        0 if seconds > 0 => "under 1 min".to_owned(),
        0..60 => format!("{minutes} min"),
        60..2_880 => two(minutes / 60, "h", minutes % 60, "min"),
        _ => two(minutes / 1_440, "d", minutes % 1_440 / 60, "h"),
    }
}

/// `1 incident`, `2 incidents`.
pub fn counted(n: usize, one: &str) -> String {
    let many = plural(one);
    format!("{} {}", thousands(n), if n == 1 { one } else { &many })
}

/// `Access switch` becomes `access switches`; `UPS` becomes `UPSes`.
pub fn plural(one: &str) -> String {
    let ends = |e: &[&str]| e.iter().any(|e| one.to_lowercase().ends_with(e));
    if ends(&["s", "x", "ch", "sh"]) {
        format!("{one}es")
    } else if ends(&["ay", "ey", "oy", "uy"]) || !ends(&["y"]) {
        format!("{one}s")
    } else {
        format!("{}ies", one.trim_end_matches(['y', 'Y']))
    }
}

/// `1,234`.
pub fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn span(last: Every, today: Date) -> Span {
        Span::of(&Period::Last { last }, today).unwrap()
    }

    #[test]
    fn a_period_is_whole_days_before_today() {
        let today = date(2027, 1, 1);
        let s = span(Every::Month, today);
        assert_eq!((s.from, s.until, s.days()), (date(2026, 12, 1), today, 31));
        assert_eq!((s.text().as_str(), s.short().as_str()), ("December 2026", "Dec"));
        assert_eq!(s.before(1).as_before(), "November");
        assert_eq!(s.before(10).text(), "February 2026");
        assert_eq!(s.before(10).days(), 28);

        let s = span(Every::Quarter, date(2027, 2, 14));
        assert_eq!(
            (s.text().as_str(), s.short().as_str()),
            ("October to December 2026", "Q4")
        );
        assert_eq!(s.before(4).short(), "Q4");
        assert_eq!(span(Every::Year, today).text(), "2026");
        assert_eq!(span(Every::Day, today).text(), "Thursday, December 31, 2026");
        // Friday: last week is Monday to Sunday before it.
        let s = span(Every::Week, today);
        assert_eq!((s.from, s.until), (date(2026, 12, 21), date(2026, 12, 28)));
        assert_eq!(s.text(), "December 21 to 27, 2026");
        assert_eq!(s.before(3).text(), "November 30 to December 6, 2026");
        assert_eq!(s.before(-1).text(), "December 28, 2026 to January 3, 2027");
    }

    #[test]
    fn chosen_days_are_checked() {
        let of = |from: &str, to: &str| {
            Span::of(
                &Period::Dates {
                    from: from.to_owned(),
                    to: to.to_owned(),
                },
                date(2027, 1, 1),
            )
        };
        let s = of("2026-12-05", "2026-12-14").unwrap();
        assert_eq!((s.days(), s.text().as_str()), (10, "December 5 to 14, 2026"));
        assert_eq!(s.before(1).text(), "November 25 to December 4, 2026");
        assert_eq!(
            of("2026-12-05", "2026-12-05").unwrap().text(),
            "Saturday, December 5, 2026"
        );
        assert!(of("", "").is_err());
        assert!(of("2026-12-05", "2026-12-04").is_err());
        assert!(of("2020-01-01", "2026-12-04").is_err());
        assert!(Span::of(&Period::Days { days: 0 }, date(2027, 1, 1)).is_err());
        assert_eq!(
            Span::of(&Period::Days { days: 30 }, date(2027, 1, 1))
                .unwrap()
                .days(),
            30
        );
    }

    #[test]
    fn a_schedule_runs_at_its_time_in_its_zone() {
        let clock = Clock::new("America/Chicago").unwrap();
        let schedule = |every, weekday: &str, day, time: &str| Schedule {
            on: true,
            every,
            weekday: weekday.to_owned(),
            day,
            time: time.to_owned(),
            zone: "America/Chicago".to_owned(),
        };
        let at = |t: &str| clock.read(t).unwrap();
        let next = |s: &Schedule, after: &str| clock.full(clock.next(s, at(after)).unwrap());

        let monthly = schedule(Every::Month, "mon", 1, "07:00");
        assert_eq!(next(&monthly, "2026-12-31T18:00"), "Jan 1, 2027, 7:00 AM CST");
        assert_eq!(next(&monthly, "2027-01-01T06:59"), "Jan 1, 2027, 7:00 AM CST");
        assert_eq!(next(&monthly, "2027-01-01T07:00"), "Feb 1, 2027, 7:00 AM CST");
        // The 31st is the last day of a shorter month.
        let last = schedule(Every::Month, "mon", 31, "07:00");
        assert_eq!(next(&last, "2027-02-01T00:00"), "Feb 28, 2027, 7:00 AM CST");
        let weekly = schedule(Every::Week, "sun", 1, "22:30");
        assert_eq!(next(&weekly, "2026-12-31T18:00"), "Jan 3, 2027, 10:30 PM CST");
        assert_eq!(next(&weekly, "2027-01-03T22:30"), "Jan 10, 2027, 10:30 PM CST");
        let quarterly = schedule(Every::Quarter, "mon", 15, "08:00");
        assert_eq!(next(&quarterly, "2027-01-20T00:00"), "Apr 15, 2027, 8:00 AM CDT");
        // An hour that the clocks skip is not lost.
        let daily = schedule(Every::Day, "mon", 1, "02:30");
        assert_eq!(next(&daily, "2027-03-13T12:00"), "Mar 14, 2027, 3:30 AM CDT");
        assert_eq!(clock.next(&schedule(Every::Day, "mon", 1, "25:00"), 0), None);
    }

    #[test]
    fn times_and_numbers_read_well() {
        for (seconds, text) in [
            (0, "0 min"),
            (20, "under 1 min"),
            (2_880, "48 min"),
            (3_600, "1 h"),
            (16_560, "4 h 36 min"),
            (266_400, "3 d 2 h"),
        ] {
            assert_eq!(lasted(seconds), text);
        }
        assert_eq!(counted(1, "incident"), "1 incident");
        assert_eq!(counted(1_234_567, "access switch"), "1,234,567 access switches");
        assert_eq!(counted(2, "UPS"), "2 UPSes");
        assert_eq!(counted(3, "battery"), "3 batteries");
        assert_eq!(counted(3, "gateway"), "3 gateways");
    }
}
