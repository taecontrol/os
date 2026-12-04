use laravel::config::Section;

#[derive(Clone, Section)]
pub struct Push {
    #[env("VAPID_PRIVATE_KEY")]
    pub private_key: Option<String>,
}
