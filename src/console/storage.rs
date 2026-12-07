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
                console.error(format!(
                    "Reaped {} expired transfer ticket(s) and {} expired storage claim(s), then skipped object deletion because more than half of managed storage objects looked unreferenced.",
                    report.expired_tickets, report.expired_claims
                ));
                return Ok(1);
            }
            if report.failed_objects > 0 {
                console.error(format!(
                    "Reaped {} expired transfer ticket(s), {} expired storage claim(s), and {} unreferenced object(s), but could not delete {} object(s).",
                    report.expired_tickets, report.expired_claims, report.deleted_objects, report.failed_objects
                ));
                return Ok(1);
            }
            console.line(format!(
                "Reaped {} expired transfer ticket(s), {} expired storage claim(s), and {} unreferenced object(s).",
                report.expired_tickets, report.expired_claims, report.deleted_objects
            ));
            Ok(0)
        }
        Err(failure) => {
            tracing::error!(error = %failure.error, "OS could not reap private storage");
            if failure.expired_tickets == 0 && failure.expired_claims == 0 {
                console.error("OS could not reach storage or the database, so nothing was deleted.");
            } else {
                console.error(format!(
                    "Reaped {} expired transfer ticket(s) and {} expired storage claim(s), then stopped before deleting objects because the database failed.",
                    failure.expired_tickets, failure.expired_claims
                ));
            }
            Ok(1)
        }
    }
}
