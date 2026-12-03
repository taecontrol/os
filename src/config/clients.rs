use laravel::config::Section;

#[derive(Clone, Section)]
pub struct AllowedClients {
    #[env("ALLOWED_CLIENTS", separator = ",")]
    pub keys: Vec<String>,
}
