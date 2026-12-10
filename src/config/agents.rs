use laravel::config::Section;

pub const DEFAULT_MAX_PER_USER: u32 = 50;
pub const MIN_MAX_PER_USER: u32 = 1;
pub const MAX_MAX_PER_USER: u32 = 1000;

#[derive(Clone, Section)]
pub struct Agents {
    #[env("AGENTS_MAX_PER_USER")]
    pub max_per_user: Option<String>,
}

impl Agents {
    pub fn max_per_user(&self) -> Result<u32, String> {
        let Some(raw) = self.max_per_user.as_deref() else {
            return Ok(DEFAULT_MAX_PER_USER);
        };

        raw.trim()
            .parse::<u32>()
            .ok()
            .filter(|count| (MIN_MAX_PER_USER..=MAX_MAX_PER_USER).contains(count))
            .ok_or_else(|| {
                format!("AGENTS_MAX_PER_USER must be a whole number from {MIN_MAX_PER_USER} to {MAX_MAX_PER_USER}")
            })
    }
}
