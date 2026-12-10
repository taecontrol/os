use std::time::{Duration, Instant};

use serde::Serialize;

use super::store::Receipt;
use crate::gate::{ACTION_BUDGET, Admission};
use crate::oauth;
use crate::push::{self, DELIVERY_BUDGET, Delivery, Message, Undeliverable};

const SAFETY_MARGIN: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Notified {
    Sent,
    NoPhones,
    NotConfigured,
    Unconfirmed,
    Unreachable,
}

impl Notified {
    pub const fn sentence(self) -> &'static str {
        match self {
            Self::Sent => "OS sent the user a push notification.",
            Self::NoPhones => {
                "No phone of the user has notifications turned on, so the user sees the question when they open Tasks."
            }
            Self::NotConfigured => {
                "Push notifications aren't set up on this OS, so the user sees the question when they open Tasks."
            }
            Self::Unconfirmed => {
                "OS couldn't confirm the push notification reached the user's phone. The question is saved either way."
            }
            Self::Unreachable => "OS couldn't reach the user's phones. The question is saved either way.",
        }
    }
}

pub async fn alert(admission: &Admission, receipt: &Receipt, started: Instant) -> Notified {
    let left = ACTION_BUDGET
        .saturating_sub(started.elapsed())
        .saturating_sub(SAFETY_MARGIN)
        .min(DELIVERY_BUDGET);
    if left.is_zero() {
        return Notified::Unconfirmed;
    }
    let asker = admission
        .agent()
        .map_or(admission.connection_name.as_str(), |agent| agent.name.as_str());
    let title = format!("{asker} is waiting on you");
    let navigate = format!("{}/tasks/{}", oauth::issuer(), receipt.id.get());
    let message = Message {
        title: &title,
        body: &receipt.title,
        navigate: &navigate,
    };
    match tokio::time::timeout(left, push::deliver(admission.user_id, &message, left)).await {
        Ok(Ok(Delivery::Sent)) => Notified::Sent,
        Ok(Ok(Delivery::NoRecipients)) => Notified::NoPhones,
        Ok(Ok(Delivery::Unreachable)) => Notified::Unreachable,
        Ok(Ok(Delivery::TimedOut)) | Err(_) => Notified::Unconfirmed,
        Ok(Err(Undeliverable::NotConfigured)) => Notified::NotConfigured,
        Ok(Err(Undeliverable::Unavailable)) => Notified::Unconfirmed,
    }
}
