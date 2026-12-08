use laravel::console::{Console, command};

use crate::config::inbox::Inbox;
use crate::inbox;

#[command(
    "inbox:reap",
    about = "Delete Inbox entries read longer ago than INBOX_RETENTION_DAYS"
)]
pub async fn reap(console: &mut Console) -> laravel::Result<u8> {
    let retention_days = match laravel::config().section::<Inbox>().retention_days() {
        Ok(days) => days,
        Err(problem) => {
            console.error(format!("{problem}. Nothing was deleted."));
            return Ok(1);
        }
    };

    match inbox::reap(retention_days).await {
        Ok(deleted) => {
            console.line(format!(
                "Deleted {deleted} Inbox entr{} read more than {retention_days} day(s) ago.",
                if deleted == 1 { "y" } else { "ies" }
            ));
            Ok(0)
        }
        Err(error) => {
            tracing::error!(%error, "OS could not delete read Inbox entries past retention");
            console.error("OS could not reach the database, so it stopped deleting read Inbox entries.");
            Ok(1)
        }
    }
}
