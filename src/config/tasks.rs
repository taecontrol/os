use laravel::config::Section;
use laravel::time::tz::TimeZone;

pub const DEFAULT_CYCLE_DAYS: i64 = 7;
pub const MIN_CYCLE_DAYS: i64 = 1;
pub const MAX_CYCLE_DAYS: i64 = 28;
pub const DEFAULT_CYCLE_TIMEZONE: &str = "UTC";

#[derive(Clone, Section)]
pub struct Tasks {
    #[env("TASKS_CYCLE_DAYS")]
    pub cycle_days: Option<String>,
    #[env("TASKS_CYCLE_TIMEZONE")]
    pub cycle_timezone: Option<String>,
}

impl Tasks {
    pub fn validate(&self) -> Result<(), String> {
        self.cycle_days()?;
        self.cycle_timezone()?;
        Ok(())
    }

    pub fn cycle_days(&self) -> Result<i64, String> {
        let Some(raw) = self.cycle_days.as_deref() else {
            return Ok(DEFAULT_CYCLE_DAYS);
        };
        raw.trim()
            .parse::<i64>()
            .ok()
            .filter(|days| (MIN_CYCLE_DAYS..=MAX_CYCLE_DAYS).contains(days))
            .ok_or_else(|| {
                format!("TASKS_CYCLE_DAYS must be a whole number of days from {MIN_CYCLE_DAYS} to {MAX_CYCLE_DAYS}")
            })
    }

    pub fn cycle_timezone(&self) -> Result<TimeZone, String> {
        let name = self.cycle_timezone.as_deref().map_or(DEFAULT_CYCLE_TIMEZONE, str::trim);
        TimeZone::get(name)
            .map_err(|_| "TASKS_CYCLE_TIMEZONE must be an IANA time zone name, such as Europe/Madrid".to_owned())
    }
}
