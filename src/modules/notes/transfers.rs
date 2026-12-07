use laravel::http::middleware::{LimitBody, LimitUploads, Timeout};
use laravel::http::{Json, Request, Response, StatusCode, UploadedFile};
use laravel::prelude::*;
use laravel::validation::ValidRequest;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::attachments::{self, Attached, AttachmentId, Bytes, FileName, Incoming, Stored, UploadKey};
use super::store::{InSpace, NoteId, Within};
use super::tools::{AttachmentReceipt, DownloadNoteAttachment, UploadToNote};
use crate::agents::Agent;
use crate::capabilities;
use crate::gate::{self, Admission, Attempt, Claims, EntryId, Failure, Finished, Gated, Refusal, Target};
use crate::mcp::ToolCall;
use crate::spaces::SpaceId;
use crate::transfers::{self, RedeemedTicket};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct DownloadPayload {
    pub attachment_id: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct UploadPayload {
    pub note_id: i64,
    pub filename: String,
    pub upload_key: String,
}

#[laravel::input]
#[validate(anyone)]
pub struct TransferUpload {
    #[validate(required)]
    file: UploadedFile,
}

pub fn routes(uploads: LimitUploads) -> impl FnOnce(&mut Router) + 'static {
    move |route: &mut Router| {
        route.get("/downloads/{ticket}", download);
        route.post("/uploads/{ticket}", upload).middleware((
            uploads,
            LimitBody::bytes(8_192),
            Timeout::after(5.minutes()),
        ));
    }
}

struct OpenAttachment {
    id: AttachmentId,
}

impl Attempt for OpenAttachment {
    type Output = Stored;

    fn is_valid(&self) -> bool {
        true
    }

    async fn record(&self, _entry: EntryId, _user_id: i64) -> laravel::Result<()> {
        Ok(())
    }

    async fn perform(self, admission: Admission) -> Finished<Self::Output> {
        let within = Within::admitted(&admission);
        match attachments::find(&within, self.id).await {
            Ok(Some(stored)) => match attachments::object_exists(&stored).await {
                Ok(true) => Finished::Succeeded(stored),
                Ok(false) => Finished::Failed(Failure::NotFound),
                Err(error) => {
                    tracing::error!(%error, "OS could not check an attachment object before download");
                    Finished::Failed(Failure::Internal)
                }
            },
            Ok(None) => Finished::Failed(Failure::NotFound),
            Err(error) => {
                tracing::error!(%error, "OS could not look up an attachment for download");
                Finished::Failed(Failure::Internal)
            }
        }
    }
}

struct ReceiveUpload {
    note_id: NoteId,
    filename: FileName,
    upload_key: UploadKey,
    file: UploadedFile,
}

enum UploadOutcome {
    Created(AttachmentReceipt),
    Replayed(AttachmentReceipt),
}

impl Attempt for ReceiveUpload {
    type Output = UploadOutcome;

    fn is_valid(&self) -> bool {
        true
    }

    async fn record(&self, _entry: EntryId, _user_id: i64) -> laravel::Result<()> {
        Ok(())
    }

    async fn perform(self, admission: Admission) -> Finished<Self::Output> {
        let Some(place) = InSpace::admitted(&admission) else {
            return Finished::Failed(Failure::Internal);
        };
        let connection_id = admission.connection_id;
        match attachments::attach(
            &place,
            self.note_id,
            Incoming {
                name: self.filename,
                bytes: Bytes::Received(self.file),
                upload_key: Some(self.upload_key),
                check_module_on: false,
            },
        )
        .await
        {
            Ok(Attached::New(info)) => {
                Finished::Succeeded(UploadOutcome::Created(AttachmentReceipt::of(info, connection_id)))
            }
            Ok(Attached::AlreadyAttached(info)) => {
                Finished::Succeeded(UploadOutcome::Replayed(AttachmentReceipt::of(info, connection_id)))
            }
            Ok(Attached::TooLarge { .. } | Attached::NoteFull | Attached::Expired) => {
                Finished::Failed(Failure::InvalidInput)
            }
            Ok(Attached::NoteMissing) => Finished::Failed(Failure::NotFound),
            Ok(Attached::ModulePaused) => Finished::Failed(Failure::Internal),
            Err(error) => {
                tracing::error!(%error, "OS could not store an uploaded note attachment");
                Finished::Failed(Failure::Internal)
            }
        }
    }
}

async fn download(request: Request) -> Response {
    let (Some(agent), Some(ticket)) = (
        request.extension::<Agent>().cloned(),
        request.extension::<RedeemedTicket>().cloned(),
    ) else {
        return transfers::json_error(
            StatusCode::FORBIDDEN,
            "ticket_invalid",
            "This transfer link is not valid. Request a new link from OS.",
        );
    };
    if ticket.tool_name != DownloadNoteAttachment::NAME {
        return transfers::json_error(
            StatusCode::FORBIDDEN,
            "ticket_invalid",
            "This transfer link cannot be used for downloads.",
        );
    }
    let Some(payload) = ticket.payload::<DownloadPayload>() else {
        return transfers::json_error(
            StatusCode::FORBIDDEN,
            "ticket_invalid",
            "This transfer link is not valid.",
        );
    };
    let Some(attachment_id) = AttachmentId::parse(payload.attachment_id) else {
        return transfers::json_error(
            StatusCode::FORBIDDEN,
            "ticket_invalid",
            "This transfer link is not valid.",
        );
    };
    if ticket.space_id <= 0 {
        return transfers::json_error(
            StatusCode::FORBIDDEN,
            "ticket_invalid",
            "This transfer link is not valid.",
        );
    }
    let space_id = SpaceId::new(ticket.space_id);
    let Ok(catalog) = capabilities::catalog().await else {
        return transfers::json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "unavailable",
            "OS could not check permissions right now. Try again.",
        );
    };
    let Some(tool) = catalog.tool(DownloadNoteAttachment::NAME).copied() else {
        return transfers::json_error(StatusCode::NOT_FOUND, "not_found", "Notes is not installed on this OS.");
    };

    let gated = match gate::run(
        &agent,
        &tool,
        Target::Space(space_id),
        Claims::default(),
        OpenAttachment { id: attachment_id },
    )
    .await
    {
        Ok(gated) => gated,
        Err(_) => {
            return transfers::json_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "unavailable",
                "OS could not check this connection's permission right now. Try again.",
            );
        }
    };

    match gated {
        Gated::Finished(Finished::Succeeded(stored)) => match attachments::download(&stored) {
            Ok(response) => response,
            Err(error) => {
                tracing::error!(%error, "OS could not build a transfer download response");
                transfers::json_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal",
                    "OS could not stream this attachment right now. Try again.",
                )
            }
        },
        Gated::Refused(refusal) => refusal_response(refusal),
        Gated::InvalidInput => transfers::json_error(
            StatusCode::BAD_REQUEST,
            "invalid_input",
            "OS couldn't accept this transfer request.",
        ),
        Gated::Finished(Finished::Failed(Failure::NotFound)) => transfers::json_error(
            StatusCode::NOT_FOUND,
            "not_found",
            "OS couldn't find that attachment in this Space.",
        ),
        Gated::Finished(Finished::Failed(Failure::TimedOut)) => transfers::json_error(
            StatusCode::GATEWAY_TIMEOUT,
            "timed_out",
            "OS took too long to answer. Try again.",
        ),
        Gated::Finished(Finished::Failed(_)) => transfers::json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "OS could not finish this download right now. Try again.",
        ),
    }
}

async fn upload(input: ValidRequest<TransferUpload>) -> Response {
    let (body, request) = input.into_parts();
    let (Some(agent), Some(ticket)) = (
        request.extension::<Agent>().cloned(),
        request.extension::<RedeemedTicket>().cloned(),
    ) else {
        return transfers::json_error(
            StatusCode::FORBIDDEN,
            "ticket_invalid",
            "This transfer link is not valid. Request a new link from OS.",
        );
    };
    if ticket.tool_name != UploadToNote::NAME {
        return transfers::json_error(
            StatusCode::FORBIDDEN,
            "ticket_invalid",
            "This transfer link cannot be used for uploads.",
        );
    }
    let Some(payload) = ticket.payload::<UploadPayload>() else {
        return transfers::json_error(
            StatusCode::FORBIDDEN,
            "ticket_invalid",
            "This transfer link is not valid.",
        );
    };
    let (Some(note_id), Ok(filename), Some(upload_key)) = (
        NoteId::parse(payload.note_id),
        FileName::parse(&payload.filename),
        UploadKey::parse(&payload.upload_key),
    ) else {
        return transfers::json_error(
            StatusCode::FORBIDDEN,
            "ticket_invalid",
            "This transfer link is not valid.",
        );
    };
    if ticket.space_id <= 0 {
        return transfers::json_error(
            StatusCode::FORBIDDEN,
            "ticket_invalid",
            "This transfer link is not valid.",
        );
    }
    let space_id = SpaceId::new(ticket.space_id);
    let Ok(catalog) = capabilities::catalog().await else {
        return transfers::json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "unavailable",
            "OS could not check permissions right now. Try again.",
        );
    };
    let Some(tool) = catalog.tool(UploadToNote::NAME).copied() else {
        return transfers::json_error(StatusCode::NOT_FOUND, "not_found", "Notes is not installed on this OS.");
    };

    let file = body.file;
    let file_size = file.size();
    let max_bytes = attachments::max_bytes();

    let gated = match gate::run(
        &agent,
        &tool,
        Target::Space(space_id),
        Claims::default(),
        ReceiveUpload {
            note_id,
            filename,
            upload_key,
            file,
        },
    )
    .await
    {
        Ok(gated) => gated,
        Err(_) => {
            return transfers::json_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "unavailable",
                "OS could not check this connection's permission right now. Try again.",
            );
        }
    };

    match gated {
        Gated::Finished(Finished::Succeeded(UploadOutcome::Created(attachment))) => (
            StatusCode::CREATED,
            Json(json!({
                "outcome": "attached",
                "attachment": attachment,
            })),
        )
            .into_response()
            .with_header("cache-control", "no-store"),
        Gated::Finished(Finished::Succeeded(UploadOutcome::Replayed(attachment))) => (
            StatusCode::OK,
            Json(json!({
                "outcome": "already_attached",
                "attachment": attachment,
            })),
        )
            .into_response()
            .with_header("cache-control", "no-store"),
        Gated::Refused(refusal) => refusal_response(refusal),
        Gated::InvalidInput | Gated::Finished(Finished::Failed(Failure::InvalidInput)) => {
            if file_size > max_bytes {
                (
                    StatusCode::PAYLOAD_TOO_LARGE,
                    Json(json!({
                        "outcome": "not_attached",
                        "reason": "invalid_input",
                        "max_bytes": max_bytes,
                        "message": "This file is larger than the configured maximum.",
                    })),
                )
                    .into_response()
                    .with_header("cache-control", "no-store")
            } else {
                (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    Json(json!({
                        "outcome": "not_attached",
                        "reason": "invalid_input",
                        "message": "OS couldn't attach this file to the note.",
                    })),
                )
                    .into_response()
                    .with_header("cache-control", "no-store")
            }
        }
        Gated::Finished(Finished::Failed(Failure::NotFound)) => (
            StatusCode::NOT_FOUND,
            Json(json!({
                "outcome": "not_attached",
                "reason": "not_found",
                "message": "OS couldn't find that note in this Space.",
            })),
        )
            .into_response()
            .with_header("cache-control", "no-store"),
        Gated::Finished(Finished::Failed(Failure::TimedOut)) => (
            StatusCode::GATEWAY_TIMEOUT,
            Json(json!({
                "outcome": "not_attached",
                "reason": "timed_out",
                "message": "OS took too long to finish storing this file. Try again.",
            })),
        )
            .into_response()
            .with_header("cache-control", "no-store"),
        Gated::Finished(Finished::Failed(_)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({
                "outcome": "not_attached",
                "reason": "internal",
                "message": "OS could not finish this upload right now. Try again.",
            })),
        )
            .into_response()
            .with_header("cache-control", "no-store"),
    }
}

fn refusal_response(refusal: Refusal) -> Response {
    match refusal {
        Refusal::ModuleOff => transfers::json_error(
            StatusCode::CONFLICT,
            "module_off",
            "Notes is turned off on this OS right now.",
        ),
        Refusal::ConnectionRevoked => transfers::json_error(
            StatusCode::UNAUTHORIZED,
            "connection_revoked",
            "This connection is no longer active on OS.",
        ),
        Refusal::ConnectionExpired => transfers::json_error(
            StatusCode::UNAUTHORIZED,
            "connection_expired",
            "This connection has expired on OS.",
        ),
        Refusal::ClientBlocked => transfers::json_error(
            StatusCode::UNAUTHORIZED,
            "client_blocked",
            "This client is blocked on OS.",
        ),
        Refusal::NotGranted => transfers::json_error(
            StatusCode::FORBIDDEN,
            "not_granted",
            "This connection isn't allowed to perform this action in that Space.",
        ),
        Refusal::DeniedByGrant => transfers::json_error(
            StatusCode::FORBIDDEN,
            "denied_by_grant",
            "This connection isn't allowed to perform this action in that Space.",
        ),
        Refusal::ApprovalUnavailable => transfers::json_error(
            StatusCode::FORBIDDEN,
            "approval_unavailable",
            "OS refused this transfer.",
        ),
    }
}
