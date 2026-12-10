use laravel::auth::Authenticated;
use laravel::prelude::*;
use laravel::validation::invalid;

use super::cycles::Calendar;
use super::store::{self, Patch, Place, TaskId, Written};
use super::text::{COMMENT_MAX_CHARS, Paragraphs, REASON_MAX_CHARS, Status};
use crate::models::User;

pub fn routes(route: &mut Router) {
    route.post("/tasks/{task}/answer", answer);
    route.post("/tasks/{task}/comments", comment);
    route.post("/tasks/{task}/status", close);
    route.post("/tasks/{task}/move", move_here);
}

#[laravel::input]
#[validate(authenticated)]
pub struct Answer {
    #[validate(required, min_value(1))]
    question: Option<i64>,
    body: Option<String>,
}

#[laravel::input]
#[validate(authenticated)]
pub struct NewComment {
    body: Option<String>,
}

#[laravel::input]
#[validate(authenticated)]
pub struct Closing {
    #[validate(required, min_value(1))]
    expected_version: Option<i64>,
    status: Option<String>,
}

#[laravel::input]
#[validate(authenticated)]
pub struct Moving {
    #[validate(required, min_value(1))]
    expected_version: Option<i64>,
    reason: Option<String>,
}

pub async fn answer(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<i64>,
    Valid(input): Valid<Answer>,
) -> laravel::Result<Redirect> {
    let (id, place) = owned(&user, id).await?;
    let Ok(body) = Paragraphs::comment(input.body.as_deref().unwrap_or_default()) else {
        invalid!(body => format!("Write your answer first, in up to {COMMENT_MAX_CHARS} characters."));
    };
    let current = Calendar::configured().current(laravel::now().timestamp());
    let written = store::answer(&place, id, input.question.unwrap_or_default(), &body, current).await?;
    settle(written)
}

pub async fn comment(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<i64>,
    Valid(input): Valid<NewComment>,
) -> laravel::Result<Redirect> {
    let (id, place) = owned(&user, id).await?;
    let Ok(body) = Paragraphs::comment(input.body.as_deref().unwrap_or_default()) else {
        invalid!(body => format!("Write a comment first, in up to {COMMENT_MAX_CHARS} characters."));
    };
    settle(store::comment(&place, id, &body).await?)
}

pub async fn close(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<i64>,
    Valid(input): Valid<Closing>,
) -> laravel::Result<Redirect> {
    let (id, place) = owned(&user, id).await?;
    let status = match input.status.as_deref().and_then(Status::of) {
        Some(status @ (Status::Done | Status::Dropped)) => status,
        _ => invalid!(status => "Choose done or dropped."),
    };
    let current = Calendar::configured().current(laravel::now().timestamp());
    let written = store::update(
        &place,
        id,
        input.expected_version.unwrap_or_default(),
        &Patch::status(status),
        current,
    )
    .await?;
    settle(written)
}

pub async fn move_here(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<i64>,
    Valid(input): Valid<Moving>,
) -> laravel::Result<Redirect> {
    let (id, place) = owned(&user, id).await?;
    let Ok(reason) = Paragraphs::reason(input.reason.as_deref().unwrap_or_default()) else {
        invalid!(reason => format!("Say why it moves, in up to {REASON_MAX_CHARS} characters."));
    };
    let current = Calendar::configured().current(laravel::now().timestamp());
    let written = store::update(
        &place,
        id,
        input.expected_version.unwrap_or_default(),
        &Patch::moving(reason),
        current,
    )
    .await?;
    settle(written)
}

async fn owned(user: &User, id: i64) -> laravel::Result<(TaskId, Place)> {
    let Some(id) = TaskId::parse(id) else {
        laravel::abort!(404);
    };
    let Some(place) = Place::owned(user, id).await? else {
        laravel::abort!(404);
    };
    Ok((id, place))
}

fn settle<T>(written: Written<T>) -> laravel::Result<Redirect> {
    match written {
        Written::Done(_) => Ok(Redirect::back()),
        Written::NotFound => laravel::abort!(404),
        Written::VersionConflict | Written::NotWaiting | Written::NotLeftover => {
            invalid!(task => "This task changed since you opened it. Check it, then try again.");
        }
        Written::QuestionChanged => {
            invalid!(question => "The question changed. Read the new one, then send your answer again.");
        }
        Written::Closed => invalid!(task => "This task is closed now."),
        Written::Leftover => {
            invalid!(task => "This task is from last cycle. Move it into this cycle or drop it first.");
        }
        Written::OpenSubtasks(open) => {
            let count = open.len();
            invalid!(task => format!("Not yet. {count} subtask{} still open.", if count == 1 { "" } else { "s" }));
        }
        Written::MoveParent => invalid!(task => "A subtask moves with its parent. Move the parent task instead."),
        Written::UnknownOwner(_)
        | Written::ParentNotFound
        | Written::ParentClosed
        | Written::ParentIsSubtask
        | Written::ParentLeftover => laravel::abort!(500),
    }
}
