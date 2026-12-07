use laravel::console::{Console, command};

use crate::storage_claims;

#[command(
    "storage:reap",
    about = "Delete expired transfer tickets and unreferenced private storage objects"
)]
pub async fn reap(console: &mut Console) -> laravel::Result<u8> {
    match storage_claims::reap().await {
        Ok(report) => {
            if report.skipped_blast_radius {
                console.error(
                    "Skipped object deletion because more than half of managed storage objects looked unreferenced.",
                );
                return Ok(1);
            }
            console.line(format!(
                "Reaped {} expired transfer ticket(s), {} expired storage claim(s), and {} unreferenced object(s).",
                report.expired_tickets, report.expired_claims, report.deleted_objects
            ));
            Ok(0)
        }
        Err(error) => {
            tracing::error!(%error, "OS could not reap private storage");
            console.error("OS could not reach storage or the database, so nothing was deleted.");
            Ok(1)
        }
    }
}
