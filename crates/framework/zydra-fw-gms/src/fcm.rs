//! Clean-room Firebase Cloud Messaging (FCM) stub with deterministic tokens and push queues.

use crate::encoding::{base64url_encode, derive_deterministic_bytes};
use chrono::Utc;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use uuid::Uuid;
use zydra_types::InstanceId;

/// Mock FCM remote push message (`com.google.firebase.messaging.RemoteMessage`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FcmMessage {
    pub message_id: String,
    pub from: String,
    pub to_package: String,
    pub collapse_key: Option<String>,
    pub title: Option<String>,
    pub body: Option<String>,
    pub data: BTreeMap<String, String>,
    pub sent_time_ms: i64,
    pub ttl_seconds: u32,
    pub priority: String,
}

impl FcmMessage {
    pub fn new(to_package: impl Into<String>, from: impl Into<String>) -> Self {
        Self {
            message_id: format!("0:{}%{}", Utc::now().timestamp_millis(), Uuid::new_v4().simple()),
            from: from.into(),
            to_package: to_package.into(),
            collapse_key: None,
            title: None,
            body: None,
            data: BTreeMap::new(),
            sent_time_ms: Utc::now().timestamp_millis(),
            ttl_seconds: 86_400,
            priority: "high".to_string(),
        }
    }

    pub fn with_notification(mut self, title: impl Into<String>, body: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self.body = Some(body.into());
        self
    }

    pub fn with_data(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.data.insert(key.into(), value.into());
        self
    }
}

#[derive(Default)]
struct FcmState {
    token_generations: BTreeMap<String, u64>,
    topics: BTreeMap<String, BTreeSet<String>>,
    delivery_queues: BTreeMap<String, VecDeque<FcmMessage>>,
    inboxes: BTreeMap<String, Vec<FcmMessage>>,
}

/// Per-instance clean-room FCM stub producing deterministic registration tokens
/// and managing mock push message inboxes and delivery queues.
pub struct FcmStub {
    instance_id: InstanceId,
    state: RwLock<FcmState>,
}

impl FcmStub {
    pub fn new(instance_id: InstanceId) -> Self {
        Self {
            instance_id,
            state: RwLock::new(FcmState::default()),
        }
    }

    pub fn instance_id(&self) -> &InstanceId {
        &self.instance_id
    }

    fn format_token(&self, package_name: &str, generation: u64) -> String {
        let gen_bytes = generation.to_be_bytes();
        let prefix_bytes = derive_deterministic_bytes(
            &[
                b"zydra-fcm-id",
                self.instance_id.as_str().as_bytes(),
                package_name.as_bytes(),
                &gen_bytes,
            ],
            16,
        );
        let body_bytes = derive_deterministic_bytes(
            &[
                b"zydra-fcm-secret",
                self.instance_id.as_str().as_bytes(),
                package_name.as_bytes(),
                &gen_bytes,
            ],
            96,
        );
        format!(
            "{}:APA91b{}",
            base64url_encode(&prefix_bytes),
            base64url_encode(&body_bytes)
        )
    }

    /// Return the deterministic mock FCM registration token for `(instance_id, package_name)`.
    pub fn get_token(&self, package_name: &str) -> String {
        let gen = {
            let guard = self.state.read();
            guard.token_generations.get(package_name).copied().unwrap_or(0)
        };
        self.format_token(package_name, gen)
    }

    /// Rotate and return a new deterministic FCM registration token (`FirebaseMessaging.deleteToken`).
    pub fn delete_token(&self, package_name: &str) -> String {
        let new_gen = {
            let mut guard = self.state.write();
            let entry = guard
                .token_generations
                .entry(package_name.to_string())
                .or_insert(0);
            *entry += 1;
            *entry
        };
        self.format_token(package_name, new_gen)
    }

    pub fn subscribe_to_topic(&self, package_name: &str, topic: &str) {
        self.state
            .write()
            .topics
            .entry(package_name.to_string())
            .or_default()
            .insert(topic.to_string());
    }

    pub fn unsubscribe_from_topic(&self, package_name: &str, topic: &str) -> bool {
        let mut guard = self.state.write();
        guard
            .topics
            .get_mut(package_name)
            .map(|set| set.remove(topic))
            .unwrap_or(false)
    }

    pub fn topics_for_package(&self, package_name: &str) -> Vec<String> {
        self.state
            .read()
            .topics
            .get(package_name)
            .map(|set| set.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Enqueue a mock push notification into the target package's delivery queue and inbox.
    pub fn enqueue_push(&self, message: FcmMessage) -> String {
        let id = message.message_id.clone();
        let pkg = message.to_package.clone();
        let mut guard = self.state.write();
        guard
            .delivery_queues
            .entry(pkg.clone())
            .or_default()
            .push_back(message.clone());
        guard.inboxes.entry(pkg).or_default().push(message);
        id
    }

    /// Fan out a push message to every package subscribed to `topic`.
    pub fn send_to_topic(
        &self,
        topic: &str,
        title: Option<String>,
        body: Option<String>,
        data: BTreeMap<String, String>,
    ) -> Vec<String> {
        let subscribers: Vec<String> = {
            let guard = self.state.read();
            guard
                .topics
                .iter()
                .filter_map(|(pkg, set)| set.contains(topic).then_some(pkg.clone()))
                .collect()
        };

        let mut ids = Vec::with_capacity(subscribers.len());
        for pkg in subscribers {
            let mut msg = FcmMessage::new(pkg, format!("/topics/{topic}"));
            msg.title = title.clone();
            msg.body = body.clone();
            msg.data = data.clone();
            ids.push(self.enqueue_push(msg));
        }
        ids
    }

    /// Drain pending push messages waiting to be delivered to `package_name`.
    pub fn poll_delivery_queue(&self, package_name: &str) -> Vec<FcmMessage> {
        let mut guard = self.state.write();
        guard
            .delivery_queues
            .get_mut(package_name)
            .map(|q| q.drain(..).collect())
            .unwrap_or_default()
    }

    /// Peek pending undelivered messages without draining them.
    pub fn peek_delivery_queue(&self, package_name: &str) -> Vec<FcmMessage> {
        self.state
            .read()
            .delivery_queues
            .get(package_name)
            .map(|q| q.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Inspect all historical mock push messages delivered/enqueued for `package_name`.
    pub fn inbox(&self, package_name: &str) -> Vec<FcmMessage> {
        self.state
            .read()
            .inboxes
            .get(package_name)
            .cloned()
            .unwrap_or_default()
    }
}
