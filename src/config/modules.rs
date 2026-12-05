use laravel::config::Section;

#[derive(Clone, Section)]
pub struct InstalledModules {
    #[env("MODULES", separator = ",")]
    pub keys: Vec<String>,
}
