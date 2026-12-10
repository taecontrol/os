use laravel::time::civil::{Date, date};
use laravel::time::tz::TimeZone;
use laravel::time::{Timestamp, ToSpan};
use serde::Serialize;

use crate::config::tasks::{DEFAULT_CYCLE_DAYS, Tasks};

const ANCHOR: Date = date(2024, 1, 1);

#[derive(Clone, Debug)]
pub struct Calendar {
    days: i64,
    zone: TimeZone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cycle {
    pub starts_on: Date,
    pub ends_on: Date,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Which {
    This,
    Next,
}

impl Calendar {
    pub fn configured() -> Self {
        let config = laravel::config();
        let tasks = config.section::<Tasks>();
        Self::new(
            tasks.cycle_days().unwrap_or(DEFAULT_CYCLE_DAYS),
            tasks.cycle_timezone().unwrap_or(TimeZone::UTC),
        )
    }

    pub const fn new(days: i64, zone: TimeZone) -> Self {
        Self { days, zone }
    }

    pub fn today(&self, now: Timestamp) -> Date {
        now.to_zoned_datetime(self.zone.clone()).date()
    }

    pub fn containing(&self, day: Date) -> Cycle {
        let elapsed = (day - ANCHOR).get_days().into();
        let index = i64::div_euclid(elapsed, self.days);
        self.starting(ANCHOR + (index * self.days).days())
    }

    pub fn current(&self, now: Timestamp) -> Cycle {
        self.containing(self.today(now))
    }

    pub fn pick(&self, now: Timestamp, which: Which) -> Cycle {
        let current = self.current(now);
        match which {
            Which::This => current,
            Which::Next => self.after(current),
        }
    }

    pub fn starts_at(&self, cycle: Cycle) -> Timestamp {
        cycle
            .starts_on
            .to_zoned_datetime(self.zone.clone())
            .map_or_else(|_| Timestamp::MIN, |zoned| zoned.timestamp())
    }

    pub fn after(&self, cycle: Cycle) -> Cycle {
        self.starting(cycle.ends_on + 1.day())
    }

    fn starting(&self, starts_on: Date) -> Cycle {
        Cycle {
            starts_on,
            ends_on: starts_on + (self.days - 1).days(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    Last,
    This,
    Next,
    Closed,
}

impl Placement {
    pub fn of(closed: bool, cycle_starts_on: Date, current: Cycle) -> Self {
        if closed {
            Self::Closed
        } else if cycle_starts_on < current.starts_on {
            Self::Last
        } else if cycle_starts_on > current.ends_on {
            Self::Next
        } else {
            Self::This
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Last => "from last cycle",
            Self::This => "this cycle",
            Self::Next => "next cycle",
            Self::Closed => "closed",
        }
    }
}

impl Cycle {
    pub fn holds(&self, day: Date) -> bool {
        self.starts_on <= day && day <= self.ends_on
    }
}
