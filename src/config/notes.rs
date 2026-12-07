use laravel::config::Section;
use laravel::http::middleware::LimitUploads;

pub const DEFAULT_ATTACHMENT_MAX_MIB: u32 = 25;
pub const MIN_ATTACHMENT_MAX_MIB: u32 = 1;
pub const MAX_ATTACHMENT_MAX_MIB: u32 = 256;
pub const MULTIPART_SLACK_BYTES: usize = 64 * 1024;
const BYTES_PER_MIB: u64 = 1024 * 1024;

#[derive(Clone, Section)]
pub struct Notes {
    #[env("NOTES_ATTACHMENT_MAX_MIB")]
    pub attachment_max_mib: Option<String>,
}

impl Notes {
    pub fn validate(&self) -> Result<u64, String> {
        let mib = match self.attachment_max_mib.as_deref().map(str::trim) {
            None | Some("") => DEFAULT_ATTACHMENT_MAX_MIB,
            Some(raw) => {
                let parsed: u32 = raw.parse().map_err(|_| {
                    format!(
                        "NOTES_ATTACHMENT_MAX_MIB must be an integer from {MIN_ATTACHMENT_MAX_MIB} to {MAX_ATTACHMENT_MAX_MIB}"
                    )
                })?;
                if !(MIN_ATTACHMENT_MAX_MIB..=MAX_ATTACHMENT_MAX_MIB).contains(&parsed) {
                    return Err(format!(
                        "NOTES_ATTACHMENT_MAX_MIB must be between {MIN_ATTACHMENT_MAX_MIB} and {MAX_ATTACHMENT_MAX_MIB}"
                    ));
                }
                parsed
            }
        };

        let bytes = u64::from(mib) * BYTES_PER_MIB;
        usize::try_from(bytes)
            .ok()
            .and_then(|size| size.checked_add(MULTIPART_SLACK_BYTES))
            .ok_or_else(|| "NOTES_ATTACHMENT_MAX_MIB exceeds platform upload limits".to_owned())?;

        Ok(bytes)
    }

    pub fn attachment_max_bytes(&self) -> u64 {
        self.validate()
            .unwrap_or(u64::from(DEFAULT_ATTACHMENT_MAX_MIB) * BYTES_PER_MIB)
    }

    pub fn upload_route_limit(&self) -> LimitUploads {
        let max = usize::try_from(self.attachment_max_bytes()).unwrap_or(usize::MAX - MULTIPART_SLACK_BYTES);
        LimitUploads::bytes(max.saturating_add(MULTIPART_SLACK_BYTES))
    }
}
