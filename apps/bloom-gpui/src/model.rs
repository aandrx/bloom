//! Renderer-neutral state for the read-only GPUI client.
//!
//! Domain conversations and messages are converted once into display items so
//! the GPUI layer never needs to inspect transport handles or mutate daemon
//! state. Snapshots replace state by revision, matching the client core's
//! authoritative-read rule.

use bloom_client::daemon::{ConnectionState, Snapshot};
use bloom_domain::{
    Conversation, ConversationId, ConversationKind, DeliveryState, Handle, Message, MessagePart,
    Timestamp,
};
use std::collections::HashMap;

/// The domain exposes only direct and group conversations, not user folders.
/// Rail sections and search labels use this metadata without inventing names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConversationCategory {
    Group,
    Direct,
}

impl ConversationCategory {
    pub const ALL: [Self; 2] = [Self::Group, Self::Direct];

    pub fn from_domain(kind: &ConversationKind) -> Self {
        match kind {
            ConversationKind::Group => Self::Group,
            ConversationKind::Direct => Self::Direct,
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Group => 0,
            Self::Direct => 1,
        }
    }

    pub fn section_label(self) -> &'static str {
        match self {
            Self::Group => "Groups",
            Self::Direct => "Direct messages",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Group => "Groups",
            Self::Direct => "Direct",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConversationItem {
    pub id: ConversationId,
    pub kind: ConversationCategory,
    pub title: String,
    pub preview: String,
    pub time: String,
    pub participant_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageItem {
    pub id: bloom_domain::MessageId,
    pub sender: String,
    pub time: String,
    pub body: String,
    pub outgoing: bool,
    pub edited: bool,
    pub unsent: bool,
    pub delivery: String,
    pub attachments: Vec<String>,
    pub reactions: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct ClientModel {
    pub connection: ConnectionState,
    pub conversations: Vec<ConversationItem>,
    pub selected: Option<ConversationId>,
    pub visible_title: Option<String>,
    pub transcript: Vec<MessageItem>,
    pub loading: bool,
    pub error: Option<String>,
    latest_revision: u64,
    conversation_meta: HashMap<ConversationId, Conversation>,
}

impl Default for ClientModel {
    fn default() -> Self {
        Self {
            connection: ConnectionState::Connecting,
            conversations: Vec::new(),
            selected: None,
            visible_title: None,
            transcript: Vec::new(),
            loading: true,
            error: None,
            latest_revision: 0,
            conversation_meta: HashMap::new(),
        }
    }
}

impl ClientModel {
    pub fn latest_revision(&self) -> u64 {
        self.latest_revision
    }

    /// Apply a snapshot only when it began after the newest state we hold.
    pub fn apply_snapshot(&mut self, snapshot: Snapshot) -> bool {
        if snapshot.revision <= self.latest_revision {
            return false;
        }
        self.latest_revision = snapshot.revision;
        let visible_conversation = snapshot
            .visible
            .as_ref()
            .and_then(|id| snapshot.conversations.iter().find(|item| &item.id == id));
        self.conversation_meta = snapshot
            .conversations
            .iter()
            .map(|conversation| (conversation.id.clone(), conversation.clone()))
            .collect();
        self.conversations = snapshot
            .conversations
            .iter()
            .map(conversation_item)
            .collect();
        self.selected = snapshot.visible;
        self.visible_title = visible_conversation.map(conversation_title);
        self.transcript = snapshot
            .history
            .iter()
            .map(|message| message_item(message, visible_conversation))
            .collect();
        self.loading = false;
        self.error = None;
        true
    }

    pub fn apply_update(&mut self, update: crate::bridge::BridgeUpdate) -> bool {
        match update {
            crate::bridge::BridgeUpdate::Connection(state) => {
                self.connection = state;
                true
            }
            crate::bridge::BridgeUpdate::Snapshot(snapshot) => self.apply_snapshot(snapshot),
            crate::bridge::BridgeUpdate::Message {
                conversation_id,
                message,
            } => self.apply_message(conversation_id, message),
            crate::bridge::BridgeUpdate::Conversations(conversations) => {
                self.apply_conversations(&conversations)
            }
            crate::bridge::BridgeUpdate::Readiness(_)
            | crate::bridge::BridgeUpdate::Session(_)
            | crate::bridge::BridgeUpdate::SendFinished { .. }
            | crate::bridge::BridgeUpdate::StartFinished { .. } => false,
            crate::bridge::BridgeUpdate::Failed(message) => {
                self.error = Some(message);
                self.loading = false;
                true
            }
        }
    }

    /// Apply a live daemon message for the visible conversation. Other chats'
    /// messages are ignored here; selecting them performs a fresh snapshot read.
    pub fn apply_message(&mut self, conversation_id: ConversationId, message: Message) -> bool {
        if self.selected.as_ref() != Some(&conversation_id) {
            return false;
        }
        let item = message_item(&message, self.conversation_meta.get(&conversation_id));
        if let Some(existing) = self
            .transcript
            .iter_mut()
            .find(|existing| existing.id == item.id)
        {
            *existing = item;
        } else {
            self.transcript.push(item);
        }
        if let Some(conversation) = self
            .conversations
            .iter_mut()
            .find(|conversation| conversation.id == conversation_id)
        {
            let preview = message_preview(&message);
            if !preview.is_empty() {
                conversation.preview = preview;
            }
            conversation.time = time_label(Some(message.created_at));
        }
        true
    }

    /// Refresh the conversation list and previews without disturbing the open
    /// transcript or selection. Used for event-driven metadata refreshes.
    pub fn apply_conversations(&mut self, conversations: &[Conversation]) -> bool {
        self.conversation_meta = conversations
            .iter()
            .map(|conversation| (conversation.id.clone(), conversation.clone()))
            .collect();
        let items: Vec<ConversationItem> = conversations.iter().map(conversation_item).collect();
        let changed = items != self.conversations;
        self.conversations = items;
        if let Some(selected) = &self.selected {
            self.visible_title = self
                .conversations
                .iter()
                .find(|conversation| &conversation.id == selected)
                .map(|conversation| conversation.title.clone());
        }
        changed
    }

    /// Mark a listed conversation selected and clear the stale transcript until
    /// its read-only snapshot arrives.
    pub fn begin_select(&mut self, id: ConversationId) -> bool {
        let Some(conversation) = self
            .conversations
            .iter()
            .find(|conversation| conversation.id == id)
        else {
            return false;
        };
        self.selected = Some(id);
        self.visible_title = Some(conversation.title.clone());
        self.transcript.clear();
        self.loading = true;
        self.error = None;
        true
    }
}

pub fn conversation_title(conversation: &Conversation) -> String {
    if let Some(title) = &conversation.title {
        if !title.trim().is_empty() {
            return title.clone();
        }
    }
    for participant in &conversation.participants {
        if participant.is_me {
            continue;
        }
        if let Some(name) = &participant.display_name {
            if !name.trim().is_empty() {
                return name.clone();
            }
        }
        if !participant.handle.value().trim().is_empty() {
            return participant.handle.value().to_string();
        }
    }
    "Untitled conversation".to_string()
}

pub fn conversation_item(conversation: &Conversation) -> ConversationItem {
    ConversationItem {
        id: conversation.id.clone(),
        kind: ConversationCategory::from_domain(&conversation.kind),
        title: conversation_title(conversation),
        preview: conversation.preview.clone().unwrap_or_default(),
        time: time_label(conversation.last_message_at),
        participant_count: conversation.participants.len(),
    }
}

fn message_preview(message: &Message) -> String {
    message
        .parts()
        .iter()
        .filter_map(|part| match part {
            MessagePart::Text(text) => Some(text.as_str()),
            MessagePart::Attachment(_) => Some("[attachment]"),
            MessagePart::Unsupported { .. } => None,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn message_item(message: &Message, conversation: Option<&Conversation>) -> MessageItem {
    let mut body_parts = Vec::new();
    let mut attachments = Vec::new();
    for part in message.parts() {
        match part {
            MessagePart::Text(text) => body_parts.push(text.clone()),
            MessagePart::Attachment(attachment) => {
                let label = match attachment.file_name() {
                    Some(name) if !name.trim().is_empty() => {
                        format!("[attachment: {name}]")
                    }
                    _ => "[attachment]".to_string(),
                };
                attachments.push(label);
            }
            MessagePart::Unsupported { kind } => {
                body_parts.push(format!("[unsupported: {kind}]"));
            }
        }
    }
    MessageItem {
        id: message.id().clone(),
        sender: sender_label(&message.sender, message.from_me, conversation),
        time: time_label(Some(message.created_at)),
        body: body_parts.join("\n"),
        outgoing: message.from_me,
        edited: message.edited_at.is_some(),
        unsent: message.unsent_at.is_some(),
        delivery: delivery_label(&message.delivery),
        attachments,
        reactions: reaction_labels(message),
    }
}

fn sender_label(sender: &Handle, from_me: bool, conversation: Option<&Conversation>) -> String {
    if from_me {
        return "You".to_string();
    }
    if let Some(conversation) = conversation {
        if let Some(participant) = conversation
            .participants
            .iter()
            .find(|participant| !participant.is_me && &participant.handle == sender)
        {
            if let Some(name) = &participant.display_name {
                if !name.trim().is_empty() {
                    return name.clone();
                }
            }
        }
    }
    sender.value().to_string()
}

fn delivery_label(delivery: &DeliveryState) -> String {
    match delivery {
        DeliveryState::Queued => "queued",
        DeliveryState::Sent => "sent",
        DeliveryState::Delivered => "delivered",
        DeliveryState::Read => "read",
        DeliveryState::Failed => "failed",
    }
    .to_string()
}

fn reaction_labels(message: &Message) -> Vec<String> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    let mut positions: HashMap<String, usize> = HashMap::new();
    for reaction in &message.reactions {
        let kind = if reaction.kind.trim().is_empty() {
            "reaction".to_string()
        } else {
            reaction.kind.clone()
        };
        if let Some(position) = positions.get(&kind) {
            counts[*position].1 += 1;
        } else {
            positions.insert(kind.clone(), counts.len());
            counts.push((kind, 1));
        }
    }
    counts
        .into_iter()
        .map(|(kind, count)| format!("{kind} x{count}"))
        .collect()
}

fn time_label(timestamp: Option<Timestamp>) -> String {
    let Some(milliseconds) = timestamp else {
        return String::new();
    };
    let seconds = milliseconds.div_euclid(1000);
    let seconds_in_day = seconds.rem_euclid(86_400);
    let hours = seconds_in_day / 3600;
    let minutes = (seconds_in_day % 3600) / 60;
    format!("{hours:02}:{minutes:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use bloom_domain::{
        AttachmentRef, ConversationKind, HandleKind, MessageId, Participant, Reaction, TransportId,
    };

    fn transport() -> TransportId {
        TransportId::new("openbubbles").unwrap()
    }

    fn handle(value: &str) -> Handle {
        Handle::new(HandleKind::Email, value).unwrap()
    }

    fn conversation(value: &str, title: &str) -> Conversation {
        conversation_with_kind(value, title, ConversationKind::Direct)
    }

    fn conversation_with_kind(value: &str, title: &str, kind: ConversationKind) -> Conversation {
        Conversation {
            id: ConversationId::new(transport(), value).unwrap(),
            remote_id: format!("iMessage;-;{value}"),
            kind,
            title: Some(title.to_string()),
            participants: vec![
                Participant {
                    handle: handle("me@example.invalid"),
                    display_name: None,
                    is_me: true,
                },
                Participant {
                    handle: handle(value),
                    display_name: Some(title.to_string()),
                    is_me: false,
                },
            ],
            created_at: 1_700_000_000_000,
            last_message_at: Some(1_700_000_060_000),
            aliases: Vec::new(),
            preview: Some(format!("preview for {title}")),
        }
    }

    fn message(
        conversation: &Conversation,
        value: &str,
        from_me: bool,
        parts: Vec<MessagePart>,
    ) -> Message {
        Message::new(
            MessageId::new(transport(), value).unwrap(),
            conversation.id.clone(),
            None,
            if from_me {
                handle("me@example.invalid")
            } else {
                handle(conversation.id.value())
            },
            parts,
            1_700_000_060_000,
            Some(1_700_000_060_000),
            DeliveryState::Delivered,
            from_me,
            None,
            vec![
                Reaction {
                    sender: handle("me@example.invalid"),
                    kind: "like".into(),
                    remote_id: None,
                    part: None,
                    timestamp: None,
                },
                Reaction {
                    sender: handle("me@example.invalid"),
                    kind: "like".into(),
                    remote_id: None,
                    part: None,
                    timestamp: None,
                },
            ],
            None,
        )
        .unwrap()
    }

    fn snapshot(
        revision: u64,
        conversations: Vec<Conversation>,
        visible: Option<ConversationId>,
        history: Vec<Message>,
    ) -> Snapshot {
        Snapshot {
            revision,
            visible,
            conversations,
            history,
            token: None,
            bootstrap: None,
        }
    }

    #[test]
    fn snapshot_converts_conversations_and_selected_transcript() {
        let alice = conversation("alice@example.invalid", "Alice");
        let bob = conversation("bob@example.invalid", "Bob");
        let attachment = AttachmentRef::new(
            "synthetic-attachment",
            Some("image/png".into()),
            Some("synthetic.png".into()),
            Some(12),
        )
        .unwrap();
        let history = vec![message(
            &alice,
            "synthetic-message-1",
            false,
            vec![
                MessagePart::Text("Synthetic transcript body".into()),
                MessagePart::Attachment(attachment),
            ],
        )];
        let mut model = ClientModel::default();
        let visible = alice.id.clone();
        assert!(model.apply_snapshot(snapshot(
            1,
            vec![alice.clone(), bob.clone()],
            Some(visible.clone()),
            history,
        )));

        assert_eq!(model.conversations.len(), 2);
        assert_eq!(model.conversations[0].title, "Alice");
        assert_eq!(model.conversations[0].kind, ConversationCategory::Direct);
        assert_eq!(model.conversations[0].preview, "preview for Alice");
        assert_eq!(model.selected, Some(visible));
        assert_eq!(model.visible_title.as_deref(), Some("Alice"));
        assert!(!model.loading);
        assert_eq!(model.transcript.len(), 1);
        assert_eq!(model.transcript[0].sender, "Alice");
        assert_eq!(model.transcript[0].body, "Synthetic transcript body");
        assert_eq!(
            model.transcript[0].attachments,
            vec!["[attachment: synthetic.png]"]
        );
        assert_eq!(model.transcript[0].reactions, vec!["like x2"]);
        assert!(!model.transcript[0].outgoing);
        assert_eq!(model.transcript[0].delivery, "delivered");
    }

    #[test]
    fn conversation_category_preserves_domain_kind_and_labels() {
        let direct = conversation("alice@example.invalid", "Alice");
        let group = conversation_with_kind(
            "weekend@example.invalid",
            "Weekend crew",
            ConversationKind::Group,
        );
        assert_eq!(
            conversation_item(&direct).kind,
            ConversationCategory::Direct
        );
        assert_eq!(
            conversation_item(&direct).kind.section_label(),
            "Direct messages"
        );
        assert_eq!(conversation_item(&direct).kind.short_label(), "Direct");
        assert_eq!(conversation_item(&group).kind, ConversationCategory::Group);
        assert_eq!(conversation_item(&group).kind.section_label(), "Groups");
        assert_eq!(conversation_item(&group).kind.short_label(), "Groups");
        assert_eq!(conversation_item(&group).title, "Weekend crew");
    }

    #[test]
    fn selection_clears_transcript_until_newer_snapshot_arrives() {
        let alice = conversation("alice@example.invalid", "Alice");
        let bob = conversation("bob@example.invalid", "Bob");
        let alice_message = message(
            &alice,
            "synthetic-alice-message",
            false,
            vec![MessagePart::Text("Alice body".into())],
        );
        let bob_message = message(
            &bob,
            "synthetic-bob-message",
            true,
            vec![MessagePart::Text("Bob body".into())],
        );
        let mut model = ClientModel::default();
        let alice_id = alice.id.clone();
        let bob_id = bob.id.clone();
        assert!(model.apply_snapshot(snapshot(
            2,
            vec![alice, bob],
            Some(alice_id),
            vec![alice_message],
        )));

        assert!(model.begin_select(bob_id.clone()));
        assert_eq!(model.selected, Some(bob_id.clone()));
        assert!(model.transcript.is_empty());
        assert!(model.loading);

        // An older revision cannot replace the pending selection.
        let stale = snapshot(
            1,
            vec![conversation("alice@example.invalid", "Alice")],
            None,
            Vec::new(),
        );
        assert!(!model.apply_snapshot(stale));

        assert!(model.apply_snapshot(snapshot(
            3,
            vec![
                conversation("alice@example.invalid", "Alice"),
                conversation("bob@example.invalid", "Bob"),
            ],
            Some(bob_id),
            vec![bob_message],
        )));
        assert_eq!(model.selected.as_ref(), Some(&model.conversations[1].id));
        assert_eq!(model.transcript[0].sender, "You");
        assert_eq!(model.transcript[0].body, "Bob body");
        assert!(model.transcript[0].outgoing);
        assert!(!model.loading);
    }

    #[test]
    fn conversations_refresh_clears_title_when_selected_disappears() {
        let alice = conversation("alice@example.invalid", "Alice");
        let bob = conversation("bob@example.invalid", "Bob");
        let alice_id = alice.id.clone();
        let mut model = ClientModel::default();
        assert!(model.apply_snapshot(snapshot(
            1,
            vec![alice.clone(), bob.clone()],
            Some(alice_id.clone()),
            Vec::new(),
        )));
        assert_eq!(model.visible_title.as_deref(), Some("Alice"));

        assert!(model.apply_conversations(std::slice::from_ref(&bob)));
        assert_eq!(model.visible_title, None);
        assert_eq!(model.selected, Some(alice_id.clone()));

        assert!(model.apply_snapshot(snapshot(
            2,
            vec![alice.clone(), bob.clone()],
            Some(alice_id.clone()),
            Vec::new(),
        )));
        assert_eq!(model.visible_title.as_deref(), Some("Alice"));
        // Re-applying the list a snapshot just established is not a change.
        model.apply_conversations(&[alice, bob]);
        assert_eq!(model.visible_title.as_deref(), Some("Alice"));
    }

    #[test]
    fn unknown_selection_is_rejected_and_errors_are_bounded() {
        let mut model = ClientModel::default();
        let unknown = ConversationId::new(transport(), "missing@example.invalid").unwrap();
        assert!(!model.begin_select(unknown));
        assert!(model.apply_update(crate::bridge::BridgeUpdate::Failed(
            "Read failed: synthetic error".into()
        )));
        assert_eq!(model.error.as_deref(), Some("Read failed: synthetic error"));
        assert!(!model.loading);
    }
}
