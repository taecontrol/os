use laravel::config::Section;

pub const DEFAULT_RETENTION_DAYS: u32 = 30;
pub const MIN_RETENTION_DAYS: u32 = 1;
pub const MAX_RETENTION_DAYS: u32 = 3650;

#[derive(Clone, Section)]
pub struct Inbox {
    #[env("INBOX_RETENTION_DAYS")]
    pub retention_days: Option<String>,
}

impl Inbox {
    pub fn retention_days(&self) -> Result<u32, String> {
        let Some(raw) = self.retention_days.as_deref() else {
            return Ok(DEFAULT_RETENTION_DAYS);
        };

        raw.trim()
            .parse::<u32>()
            .ok()
            .filter(|days| (MIN_RETENTION_DAYS..=MAX_RETENTION_DAYS).contains(days))
            .ok_or_else(|| {
                format!(
                    "INBOX_RETENTION_DAYS must be a whole number of days from {MIN_RETENTION_DAYS} to {MAX_RETENTION_DAYS}"
                )
            })
    }
}
