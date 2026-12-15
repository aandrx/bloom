//! Renderer-neutral send, draft-ownership and readiness gating for GPUI.
//!
//! The shared [`Outbox`] owns attempt correlation, the single in-flight text
//! send, feedback, parked bodies and recovery records. This module adds the
//! GPUI client's per-conversation composer drafts, readiness/session gate and
//! user-facing refusal/recovery wording, matching the terminal client's rules.

use bloom_client::daemon::ConnectionState;
use bloom_client::outbox::{
    FinishOutcome, Outbox, ParkedBody, RecoveryDraft, SendFailure, SendFeedback,
};
use bloom_domain::{Conversation, ConversationId, MessageId, SessionState};
use bloom_ipc::{ReadinessError, ReadinessOutcome, ReadinessPhase, ReadinessSnapshot};
use std::collections::HashMap;

pub const WAIT_FOR_SEND: &str = "Wait for the current message to finish.";
pub const READ_ONLY_REFUSAL: &str = "This session is read-only. Nothing was sent.";
pub const PREPARING_REFUSAL: &str = "Bloom is still preparing. Nothing was sent.";
pub const BLOCKED_REFUSAL: &str = "Sending to this chat is blocked: its identity conflicts with Bloom's records. Nothing was sent.";
pub const UNCERTAIN_NOTICE: &str = "Outcome uncertain; verify the conversation before retrying.";
pub const RECOVERED_NOTICE: &str = "Recovered failed message.";
pub const CLEAR_DRAFT_RECOVERY: &str = "Clear the current draft before recovery.";
pub const RETURN_TO_CHAT_RECOVERY: &str =
    "Return to the original conversation before recovering this message.";

/// Draft ownership is bound to one existing conversation.
pub type DraftOwner = ConversationId;

/// The composer is the only send origin in the GPUI client. Keeping this an
/// explicit type avoids depending on the terminal client's focus enum.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SendOrigin {
    #[default]
    Composer,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendRequest {
    pub attempt: u64,
    pub conversation: ConversationId,
    pub body: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Draft {
    text: String,
    uncertain: bool,
}

/// Send/composer state for an existing-conversation text send.
#[derive(Debug)]
pub struct SendController {
    outbox: Outbox<DraftOwner, SendOrigin>,
    drafts: HashMap<DraftOwner, Draft>,
    selected: Option<DraftOwner>,
    readiness: Option<ReadinessSnapshot>,
    session: Option<SessionState>,
    connection: ConnectionState,
    read_only: bool,
    error: Option<String>,
    notice: Option<String>,
    aliases: HashMap<ConversationId, Vec<ConversationId>>,
}

impl Default for SendController {
    fn default() -> Self {
        Self {
            outbox: Outbox::new(),
            drafts: HashMap::new(),
            selected: None,
            readiness: None,
            session: None,
            // Until a connection update arrives, readiness is absent anyway;
            // defaulting to Connected keeps unit tests focused on the gate.
            connection: ConnectionState::Connected,
            read_only: false,
            error: None,
            notice: None,
            aliases: HashMap::new(),
        }
    }
}

fn is_identity_conflict(snapshot: &ReadinessSnapshot) -> bool {
    snapshot.phase == ReadinessPhase::Limited
        && snapshot.outcome == Some(ReadinessOutcome::Limited)
        && snapshot.bounded_error == Some(ReadinessError::IdentityConflict)
        && !snapshot.can_send
}

impl SendController {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn outbox(&self) -> &Outbox<DraftOwner, SendOrigin> {
        &self.outbox
    }

    pub fn readiness(&self) -> Option<&ReadinessSnapshot> {
        self.readiness.as_ref()
    }

    pub fn session(&self) -> Option<SessionState> {
        self.session.clone()
    }

    pub fn connection(&self) -> ConnectionState {
        self.connection
    }

    pub fn read_only(&self) -> bool {
        self.read_only
    }

    pub fn set_read_only(&mut self, read_only: bool) {
        self.read_only = read_only;
    }

    pub fn selected(&self) -> Option<&ConversationId> {
        self.selected.as_ref()
    }

    pub fn set_selected(&mut self, selected: Option<ConversationId>) {
        self.selected = selected;
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    pub fn visible_feedback(&self) -> Option<&SendFeedback> {
        self.outbox.visible_send_feedback(self.selected.as_ref())
    }

    pub fn pending_send_attempt(&self) -> Option<u64> {
        self.outbox.pending_send_attempt()
    }

    pub fn deferred_front(&self) -> Option<&RecoveryDraft<DraftOwner, SendOrigin>> {
        self.outbox.deferred_front()
    }

    /// A deferred failure can be recovered explicitly when the original chat is
    /// selected, the composer is empty and no send is still in flight.
    pub fn can_recover_deferred_now(&self) -> bool {
        self.outbox.pending_send_attempt().is_none()
            && self.active_draft().is_empty()
            && self.outbox.deferred_front().is_some_and(|recovery| {
                recovery
                    .target
                    .as_ref()
                    .is_none_or(|target| self.selected.as_ref() == Some(target))
            })
    }

    pub fn observe_connection(&mut self, state: ConnectionState) {
        self.connection = state;
    }

    pub fn observe_session(&mut self, state: SessionState) {
        self.session = Some(state);
    }

    pub fn observe_readiness(&mut self, snapshot: ReadinessSnapshot) {
        if self
            .readiness
            .as_ref()
            .is_some_and(|current| snapshot.revision < current.revision)
        {
            return;
        }
        if is_identity_conflict(&snapshot) {
            // A scoped identity conflict keeps this view read-only, never
            // silently sendable if a later packet looks clean.
            self.read_only = true;
        }
        self.readiness = Some(snapshot);
    }

    pub fn observe_conversations(&mut self, conversations: &[Conversation]) {
        self.aliases = conversations
            .iter()
            .map(|conversation| (conversation.id.clone(), conversation.aliases.clone()))
            .collect();
    }

    /// Outbound admission mirrors the terminal client: the startup/open gate,
    /// daemon sendability, a ready engine, a live connection, a healthy session
    /// and the sticky read-only choice must all allow sending.
    pub fn outbound_allowed(&self) -> bool {
        let Some(readiness) = &self.readiness else {
            return false;
        };
        !self.read_only
            && readiness.can_send
            && readiness.engine_ready
            && self.connection == ConnectionState::Connected
            && !matches!(
                self.session,
                Some(SessionState::Blocked | SessionState::Failed | SessionState::Disconnected)
            )
    }

    /// A chat is blocked when the latest readiness names it or one of its known
    /// aliases.
    pub fn conversation_blocked(&self, id: &ConversationId) -> bool {
        let Some(readiness) = &self.readiness else {
            return false;
        };
        let blocked = &readiness.blocked_conversations;
        if blocked.is_empty() {
            return false;
        }
        if blocked.contains(id) {
            return true;
        }
        self.aliases.iter().any(|(canonical, aliases)| {
            (canonical == id || aliases.contains(id))
                && (blocked.contains(canonical)
                    || aliases.iter().any(|alias| blocked.contains(alias)))
        })
    }

    pub fn selected_blocked(&self) -> bool {
        self.selected
            .as_ref()
            .is_some_and(|id| self.conversation_blocked(id))
    }

    pub fn refuse_blocked(&mut self) {
        self.error = None;
        self.notice = Some(BLOCKED_REFUSAL.to_string());
    }

    pub fn refuse_outbound(&mut self) {
        self.error = None;
        self.notice = Some(
            if self.read_only {
                READ_ONLY_REFUSAL
            } else {
                PREPARING_REFUSAL
            }
            .to_string(),
        );
    }

    pub fn draft(&self, id: &ConversationId) -> &str {
        self.drafts
            .get(id)
            .map(|draft| draft.text.as_str())
            .unwrap_or("")
    }

    pub fn active_draft(&self) -> &str {
        self.selected
            .as_ref()
            .map(|id| self.draft(id))
            .unwrap_or("")
    }

    pub fn active_draft_uncertain(&self) -> bool {
        self.selected
            .as_ref()
            .and_then(|id| self.drafts.get(id))
            .is_some_and(|draft| draft.uncertain)
    }

    pub fn set_active_draft(&mut self, text: String) {
        self.outbox.dismiss_sent_feedback();
        if let Some(id) = self.selected.clone() {
            self.set_draft(id, text);
        }
    }

    pub fn set_draft(&mut self, id: ConversationId, text: String) {
        if text.is_empty() {
            self.drafts.remove(&id);
            return;
        }
        let uncertain = self.drafts.get(&id).is_some_and(|draft| draft.uncertain);
        self.drafts.insert(id, Draft { text, uncertain });
    }

    pub fn clear_draft(&mut self, id: &ConversationId) {
        self.drafts.remove(id);
    }

    /// Validate the gate and ownership, then arm/park the attempt and return the
    /// command payload. Refusals happen before any IPC and leave the draft in
    /// place.
    pub fn submit(&mut self) -> Option<SendRequest> {
        let Some(conversation) = self.selected.clone() else {
            self.error = Some("Open a chat before sending.".to_string());
            self.notice = None;
            return None;
        };
        let entry = self.drafts.get(&conversation).cloned()?;
        if entry.text.trim().is_empty() {
            return None;
        }
        if self.outbox.pending_send_attempt().is_some() {
            self.error = Some(WAIT_FOR_SEND.to_string());
            self.notice = None;
            return None;
        }
        if !self.outbound_allowed() {
            self.refuse_outbound();
            return None;
        }
        if self.conversation_blocked(&conversation) {
            self.refuse_blocked();
            return None;
        }

        let body = entry.text;
        // Retire the active buffer only after every refusal check.
        self.drafts.remove(&conversation);
        let attempt = self.outbox.allocate_attempt();
        let saved = ParkedBody::submitted(body.clone(), false, entry.uncertain);
        if let Some((previous_owner, previous)) =
            self.outbox
                .park_send_draft(conversation.clone(), attempt, saved)
        {
            if !previous.text.is_empty() && !self.drafts.contains_key(&previous_owner) {
                self.drafts.insert(
                    previous_owner,
                    Draft {
                        text: previous.text,
                        uncertain: previous.uncertain,
                    },
                );
            }
        }
        self.outbox.arm_recovery(RecoveryDraft {
            attempt,
            target: Some(conversation.clone()),
            origin: Some(conversation.clone()),
            origin_focus: SendOrigin::Composer,
            address: None,
            body: body.clone(),
            uncertain: entry.uncertain,
        });
        if !self.outbox.begin_send(attempt, Some(conversation.clone())) {
            self.error = Some(WAIT_FOR_SEND.to_string());
            self.notice = None;
            return None;
        }
        self.error = None;
        self.notice = None;
        Some(SendRequest {
            attempt,
            conversation,
            body,
        })
    }

    /// Feed a correlated send result into the outbox. Stale attempts are
    /// ignored. A failure restores immediately only when the same conversation
    /// is still selected with an empty draft; otherwise it stays deferred and
    /// parked until explicit recovery.
    pub fn finish_send_receipt(
        &mut self,
        attempt: u64,
        conversation: Option<ConversationId>,
        result: Result<MessageId, SendFailure>,
    ) {
        let selected = self.selected.clone();
        let expected_target = conversation.clone();
        let draft_empty = selected.as_ref().is_none_or(|id| self.draft(id).is_empty());
        let outcome =
            self.outbox
                .finish_send_receipt(attempt, conversation, result, move |recovery| {
                    recovery.target == expected_target
                        && recovery.origin == selected
                        && recovery.origin_focus == SendOrigin::Composer
                        && draft_empty
                });
        match outcome {
            FinishOutcome::Ignored => {}
            FinishOutcome::Sent => {
                self.error = None;
                self.notice = None;
            }
            FinishOutcome::Failed { message, restored } => {
                if let Some(recovery) = restored {
                    self.restore_send_draft(recovery);
                }
                self.error = Some(message);
            }
        }
    }

    fn restore_send_draft(&mut self, recovery: RecoveryDraft<DraftOwner, SendOrigin>) {
        self.outbox.clear_parked_send(recovery.attempt);
        if let Some(owner) = recovery.target.or(recovery.origin) {
            self.drafts.insert(
                owner,
                Draft {
                    text: recovery.body,
                    uncertain: recovery.uncertain,
                },
            );
        }
        self.error = None;
        self.notice = Some(
            if recovery.uncertain {
                UNCERTAIN_NOTICE
            } else {
                RECOVERED_NOTICE
            }
            .to_string(),
        );
    }

    /// Explicit recovery (Ctrl+R or the Recover button). Never retries the send
    /// itself and never moves a body to a different recipient.
    pub fn recover_deferred(&mut self) -> bool {
        if self.outbox.pending_send_attempt().is_some() {
            return false;
        }
        let Some(recovery) = self.outbox.deferred_front().cloned() else {
            return false;
        };
        if !self.active_draft().is_empty() {
            self.error = None;
            self.notice = Some(CLEAR_DRAFT_RECOVERY.to_string());
            return false;
        }
        if recovery
            .target
            .as_ref()
            .is_some_and(|target| self.selected.as_ref() != Some(target))
        {
            self.error = None;
            self.notice = Some(RETURN_TO_CHAT_RECOVERY.to_string());
            return false;
        }
        let recovery = self.outbox.restore_deferred().expect("checked recovery");
        self.restore_send_draft(recovery);
        true
    }

    /// Mark an unsettled send uncertain, keeping its parked body. Never retries.
    pub fn mark_pending_send_uncertain(&mut self) -> bool {
        let pending = self.outbox.mark_pending_send_uncertain();
        if pending {
            if let Some(owner) = self.outbox.parked_send().map(|parked| parked.owner.clone()) {
                if let Some(draft) = self.drafts.get_mut(&owner) {
                    draft.uncertain = true;
                }
            }
        }
        pending
    }

    pub fn readiness_status(&self) -> String {
        if self.read_only {
            return "Read-only session".to_string();
        }
        if self.selected_blocked() {
            return "Sending blocked for this chat".to_string();
        }
        let Some(readiness) = &self.readiness else {
            return "Checking readiness...".to_string();
        };
        if !readiness.can_send || !readiness.engine_ready {
            return format!("Preparing ({:?})", readiness.phase).to_lowercase();
        }
        if !self.outbound_allowed() {
            return "Sending unavailable".to_string();
        }
        "Ready to send".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bloom_client::outbox::SendPhase;
    use bloom_domain::TransportId;

    fn conversation_id(value: &str) -> ConversationId {
        ConversationId::new(TransportId::new("test").unwrap(), value).unwrap()
    }

    fn readiness(revision: u64, can_send: bool, engine_ready: bool) -> ReadinessSnapshot {
        ReadinessSnapshot {
            generation: 1,
            operation: 1,
            revision,
            phase: if can_send {
                ReadinessPhase::Ready
            } else {
                ReadinessPhase::Refreshing
            },
            outcome: can_send.then_some(ReadinessOutcome::Complete),
            observed_records: 2,
            can_send,
            engine_ready,
            bounded_error: None,
            blocked_conversations: Vec::new(),
        }
    }

    fn ready_controller(selected: ConversationId) -> SendController {
        let mut controller = SendController::new();
        controller.set_selected(Some(selected));
        controller.observe_readiness(readiness(1, true, true));
        controller
    }

    fn failure(message: &str, uncertain: bool) -> SendFailure {
        SendFailure {
            message: message.to_string(),
            uncertain,
        }
    }

    #[test]
    fn attempt_allocation_and_single_in_flight_refusal() {
        let alice = conversation_id("alice@example.invalid");
        let mut controller = ready_controller(alice.clone());
        controller.set_active_draft("first synthetic body".into());
        let first = controller.submit().expect("first send accepted");
        assert_eq!(first.attempt, 1);
        assert_eq!(first.conversation, alice);
        assert_eq!(first.body, "first synthetic body");
        assert_eq!(controller.pending_send_attempt(), Some(1));
        assert_eq!(controller.outbox().next_send_attempt(), 2);

        // A second send while the first is in flight is refused before IPC.
        controller.set_active_draft("second synthetic body".into());
        assert!(controller.submit().is_none());
        assert_eq!(controller.error(), Some(WAIT_FOR_SEND));
        assert_eq!(controller.pending_send_attempt(), Some(1));
        assert_eq!(controller.outbox().next_send_attempt(), 2);
        assert_eq!(controller.active_draft(), "second synthetic body");

        controller.finish_send_receipt(
            first.attempt,
            Some(alice.clone()),
            Err(failure(
                "Bloom rejected the request. The message was not sent.",
                false,
            )),
        );
        // The newer draft was kept, so the failed body stays deferred and
        // parked instead of overwriting the active composer.
        assert_eq!(
            controller.deferred_front().map(|r| r.body.as_str()),
            Some("first synthetic body")
        );
        assert_eq!(controller.active_draft(), "second synthetic body");

        // After clearing the draft, a new accepted send gets the next monotonic
        // attempt; the displaced deferred body moves into saved drafts.
        controller.clear_draft(&alice);
        controller.set_active_draft("third synthetic body".into());
        let second = controller.submit().expect("next send accepted");
        assert_eq!(second.attempt, 2);
        assert_eq!(second.body, "third synthetic body");
        assert_eq!(controller.draft(&alice), "first synthetic body");
    }

    #[test]
    fn stale_result_is_ignored() {
        let alice = conversation_id("alice@example.invalid");
        let mut controller = ready_controller(alice.clone());
        controller.set_active_draft("synthetic body".into());
        let request = controller.submit().unwrap();
        // A result for a retired/unknown attempt changes nothing.
        controller.finish_send_receipt(99, Some(alice.clone()), Err(failure("late", true)));
        assert_eq!(controller.pending_send_attempt(), Some(request.attempt));
        assert_eq!(controller.active_draft(), "");
        assert!(controller.error().is_none());
        assert!(controller.outbox().parked_send().is_some());
        assert!(controller
            .visible_feedback()
            .is_some_and(|f| f.phase == SendPhase::Sending));
    }

    #[test]
    fn per_conversation_drafts_survive_selection_changes() {
        let alice = conversation_id("alice@example.invalid");
        let bob = conversation_id("bob@example.invalid");
        let mut controller = ready_controller(alice.clone());
        controller.set_active_draft("draft for alice".into());
        controller.set_selected(Some(bob.clone()));
        assert_eq!(controller.active_draft(), "");
        controller.set_active_draft("draft for bob".into());
        controller.set_selected(Some(alice.clone()));
        assert_eq!(controller.active_draft(), "draft for alice");
        controller.set_selected(Some(bob.clone()));
        assert_eq!(controller.active_draft(), "draft for bob");
    }

    #[test]
    fn switched_chat_never_receives_or_restores_the_original_body() {
        let alice = conversation_id("alice@example.invalid");
        let bob = conversation_id("bob@example.invalid");
        let mut controller = ready_controller(alice.clone());
        controller.set_active_draft("alice synthetic body".into());
        let request = controller.submit().unwrap();
        controller.set_selected(Some(bob.clone()));
        controller.set_active_draft("bob draft".into());
        controller.finish_send_receipt(
            request.attempt,
            Some(alice.clone()),
            Err(failure("Bloom communication failed.", false)),
        );
        // The failure is deferred to Alice, not restored into Bob.
        assert_eq!(controller.active_draft(), "bob draft");
        assert_eq!(controller.draft(&alice), "");
        assert_eq!(
            controller.deferred_front().map(|r| r.body.as_str()),
            Some("alice synthetic body")
        );
        assert!(controller.outbox().parked_send().is_some());
        assert!(controller.visible_feedback().is_none());

        // Selecting Alice again without clearing Bob's draft is not possible
        // for Alice; she recovers only once her own composer is empty.
        controller.set_selected(Some(alice.clone()));
        assert_eq!(controller.active_draft(), "");
        assert!(controller.recover_deferred());
        assert_eq!(controller.draft(&alice), "alice synthetic body");
        assert_eq!(controller.draft(&bob), "bob draft");
        assert_eq!(controller.notice(), Some(RECOVERED_NOTICE));
        assert!(controller.deferred_front().is_none());
        assert!(controller.outbox().parked_send().is_none());
    }

    #[test]
    fn parked_body_is_kept_until_success_and_then_cleared() {
        let alice = conversation_id("alice@example.invalid");
        let mut controller = ready_controller(alice.clone());
        controller.set_active_draft("parked synthetic body".into());
        let request = controller.submit().unwrap();
        assert_eq!(controller.active_draft(), "");
        let parked = controller.outbox().parked_send().expect("parked copy");
        assert_eq!(parked.owner, alice);
        assert_eq!(parked.attempt, request.attempt);
        assert_eq!(parked.saved.text, "parked synthetic body");

        controller.finish_send_receipt(
            request.attempt,
            Some(alice.clone()),
            Ok(MessageId::new(TransportId::new("test").unwrap(), "sent-1").unwrap()),
        );
        assert!(controller.outbox().parked_send().is_none());
        assert_eq!(controller.active_draft(), "");
        assert!(controller.error().is_none());
        assert!(controller.notice().is_none());
        let feedback = controller.visible_feedback().expect("sent feedback");
        assert_eq!(feedback.phase, SendPhase::Sent);
        assert_eq!(feedback.conversation, Some(alice));
    }

    #[test]
    fn immediate_failure_restores_original_owner_and_does_not_retry() {
        let alice = conversation_id("alice@example.invalid");
        let mut controller = ready_controller(alice.clone());
        controller.set_active_draft("failed synthetic body".into());
        let request = controller.submit().unwrap();
        controller.finish_send_receipt(
            request.attempt,
            Some(alice.clone()),
            Err(failure(
                "Bloom rejected the request. The message was not sent.",
                false,
            )),
        );
        assert_eq!(controller.draft(&alice), "failed synthetic body");
        assert_eq!(controller.notice(), Some(RECOVERED_NOTICE));
        assert_eq!(
            controller.error(),
            Some("Bloom rejected the request. The message was not sent.")
        );
        assert!(controller.pending_send_attempt().is_none());
        assert!(controller.deferred_front().is_none());
        assert!(controller.outbox().parked_send().is_none());
        assert_eq!(controller.outbox().next_send_attempt(), 2);
        // No automatic retry occurred: no pending attempt, no feedback.
        assert!(controller.visible_feedback().is_none());
    }

    #[test]
    fn uncertain_failure_is_explicit_and_never_auto_retried() {
        let alice = conversation_id("alice@example.invalid");
        let mut controller = ready_controller(alice.clone());
        controller.set_active_draft("uncertain synthetic body".into());
        let request = controller.submit().unwrap();
        controller.finish_send_receipt(
            request.attempt,
            Some(alice.clone()),
            Err(failure(
                "Bloom communication failed. Delivery is uncertain.",
                true,
            )),
        );
        assert_eq!(controller.draft(&alice), "uncertain synthetic body");
        assert!(controller.active_draft_uncertain());
        assert_eq!(controller.notice(), Some(UNCERTAIN_NOTICE));
        assert!(controller.pending_send_attempt().is_none());
        assert!(controller.visible_feedback().is_none());
        assert_eq!(controller.outbox().next_send_attempt(), 2);
        // Editing the restored body keeps the uncertainty flag.
        controller.set_active_draft("uncertain synthetic body edited".into());
        assert!(controller.active_draft_uncertain());
    }

    #[test]
    fn deferred_uncertain_recovery_uses_uncertainty_wording() {
        let alice = conversation_id("alice@example.invalid");
        let bob = conversation_id("bob@example.invalid");
        let mut controller = ready_controller(alice.clone());
        controller.set_active_draft("uncertain deferred body".into());
        let request = controller.submit().unwrap();
        controller.set_selected(Some(bob.clone()));
        controller.finish_send_receipt(
            request.attempt,
            Some(alice.clone()),
            Err(failure("Bloom did not respond in time.", true)),
        );
        assert_eq!(controller.active_draft(), "");
        assert!(controller.outbox().parked_send().is_some());
        assert_eq!(
            controller.notice(),
            None,
            "deferred failure carries its save hint in the error"
        );
        assert!(controller
            .error()
            .is_some_and(|message| message.contains("Draft saved; Ctrl+R recovers it")));

        controller.set_selected(Some(alice.clone()));
        assert!(controller.recover_deferred());
        assert_eq!(controller.draft(&alice), "uncertain deferred body");
        assert!(controller.active_draft_uncertain());
        assert_eq!(controller.notice(), Some(UNCERTAIN_NOTICE));
        assert!(controller.error().is_none());
        assert!(controller.outbox().parked_send().is_none());
        assert!(controller.deferred_front().is_none());
    }

    #[test]
    fn deferred_recovery_respects_selection_and_draft_ownership() {
        let alice = conversation_id("alice@example.invalid");
        let bob = conversation_id("bob@example.invalid");
        let mut controller = ready_controller(alice.clone());
        controller.set_active_draft("alice body".into());
        let request = controller.submit().unwrap();
        controller.set_selected(Some(bob.clone()));
        controller.finish_send_receipt(
            request.attempt,
            Some(alice.clone()),
            Err(failure("failed", false)),
        );
        assert!(controller.deferred_front().is_some());

        // Wrong selected conversation refuses and keeps the parked body.
        assert!(!controller.recover_deferred());
        assert_eq!(controller.notice(), Some(RETURN_TO_CHAT_RECOVERY));
        assert!(controller.deferred_front().is_some());
        assert!(controller.outbox().parked_send().is_some());

        // Right conversation, but a non-empty draft refuses first.
        controller.set_selected(Some(alice.clone()));
        controller.set_active_draft("new draft in alice".into());
        assert!(!controller.recover_deferred());
        assert_eq!(controller.notice(), Some(CLEAR_DRAFT_RECOVERY));
        assert!(controller.deferred_front().is_some());
        assert_eq!(controller.draft(&alice), "new draft in alice");

        controller.clear_draft(&alice);
        assert!(controller.can_recover_deferred_now());
        assert!(controller.recover_deferred());
        assert_eq!(controller.draft(&alice), "alice body");
        assert_eq!(controller.notice(), Some(RECOVERED_NOTICE));
    }

    #[test]
    fn readiness_gate_refuses_before_ipc_with_exact_wording() {
        let alice = conversation_id("alice@example.invalid");
        let mut controller = SendController::new();
        controller.set_selected(Some(alice.clone()));
        controller.set_active_draft("gate synthetic body".into());

        // No readiness packet yet.
        assert!(controller.submit().is_none());
        assert_eq!(controller.notice(), Some(PREPARING_REFUSAL));
        assert_eq!(controller.active_draft(), "gate synthetic body");
        assert!(controller.pending_send_attempt().is_none());

        // Closed send gate and unready engine both refuse.
        controller.notice = None;
        controller.observe_readiness(readiness(1, false, true));
        assert!(controller.submit().is_none());
        assert_eq!(controller.notice(), Some(PREPARING_REFUSAL));
        controller.notice = None;
        controller.observe_readiness(readiness(2, true, false));
        assert!(controller.submit().is_none());
        assert_eq!(controller.notice(), Some(PREPARING_REFUSAL));

        // A ready revision opens the gate.
        controller.notice = None;
        controller.observe_readiness(readiness(3, true, true));
        assert!(controller.outbound_allowed());
        // A lower stale revision cannot reopen a closed gate afterwards.
        controller.observe_readiness(readiness(4, false, true));
        controller.observe_readiness(readiness(3, true, true));
        assert!(!controller.outbound_allowed());
        assert_eq!(controller.active_draft(), "gate synthetic body");
    }

    #[test]
    fn session_and_connection_gates_refuse_with_preparing_wording() {
        let alice = conversation_id("alice@example.invalid");
        for state in [
            SessionState::Blocked,
            SessionState::Failed,
            SessionState::Disconnected,
        ] {
            let mut controller = ready_controller(alice.clone());
            controller.set_active_draft("session synthetic body".into());
            controller.observe_session(state);
            assert!(controller.submit().is_none());
            assert_eq!(controller.notice(), Some(PREPARING_REFUSAL));
            assert_eq!(controller.active_draft(), "session synthetic body");
            assert!(controller.pending_send_attempt().is_none());
        }

        let mut controller = ready_controller(alice.clone());
        controller.set_active_draft("connection synthetic body".into());
        controller.observe_connection(ConnectionState::Disconnected);
        assert!(controller.submit().is_none());
        assert_eq!(controller.notice(), Some(PREPARING_REFUSAL));
        assert_eq!(controller.active_draft(), "connection synthetic body");
    }

    #[test]
    fn read_only_refuses_with_read_only_wording() {
        let alice = conversation_id("alice@example.invalid");
        let mut controller = ready_controller(alice.clone());
        controller.set_active_draft("read-only synthetic body".into());
        controller.set_read_only(true);
        assert!(controller.submit().is_none());
        assert_eq!(controller.notice(), Some(READ_ONLY_REFUSAL));
        assert_eq!(controller.active_draft(), "read-only synthetic body");
        assert!(controller.pending_send_attempt().is_none());
    }

    #[test]
    fn identity_conflict_readiness_enters_sticky_read_only() {
        let alice = conversation_id("alice@example.invalid");
        let mut controller = SendController::new();
        controller.set_selected(Some(alice.clone()));
        controller.observe_readiness(ReadinessSnapshot {
            generation: 1,
            operation: 1,
            revision: 1,
            phase: ReadinessPhase::Limited,
            outcome: Some(ReadinessOutcome::Limited),
            observed_records: 2,
            can_send: false,
            engine_ready: true,
            bounded_error: Some(ReadinessError::IdentityConflict),
            blocked_conversations: Vec::new(),
        });
        assert!(controller.read_only());
        controller.observe_readiness(readiness(2, true, true));
        assert!(controller.read_only());
        assert!(!controller.outbound_allowed());
        controller.set_active_draft("identity synthetic body".into());
        assert!(controller.submit().is_none());
        assert_eq!(controller.notice(), Some(READ_ONLY_REFUSAL));
    }

    #[test]
    fn blocked_conversation_is_refused_from_synthetic_readiness() {
        let alice = conversation_id("alice@example.invalid");
        let bob = conversation_id("bob@example.invalid");
        let alias = conversation_id("alice-alias@example.invalid");
        let mut controller = SendController::new();
        controller.observe_conversations(&[Conversation {
            id: alice.clone(),
            remote_id: "iMessage;-;alice@example.invalid".into(),
            kind: bloom_domain::ConversationKind::Direct,
            title: Some("Alice".into()),
            participants: Vec::new(),
            created_at: 1,
            last_message_at: None,
            aliases: vec![alias.clone()],
            preview: None,
        }]);
        let mut snapshot = readiness(1, true, true);
        snapshot.blocked_conversations = vec![alias];
        controller.observe_readiness(snapshot);
        controller.set_selected(Some(alice.clone()));
        controller.set_active_draft("blocked synthetic body".into());
        assert!(controller.selected_blocked());
        assert!(controller.submit().is_none());
        assert_eq!(controller.notice(), Some(BLOCKED_REFUSAL));
        assert_eq!(controller.active_draft(), "blocked synthetic body");
        assert_eq!(controller.pending_send_attempt(), None);
        assert_eq!(controller.outbox().next_send_attempt(), 1);

        // A different, unblocked chat can still send.
        controller.set_selected(Some(bob.clone()));
        controller.set_active_draft("bob synthetic body".into());
        assert!(controller.submit().is_some());
    }

    #[test]
    fn disabled_send_does_not_consume_draft_or_attempt() {
        let alice = conversation_id("alice@example.invalid");
        let mut controller = ready_controller(alice.clone());
        controller.set_active_draft("   ".into());
        assert!(controller.submit().is_none());
        assert_eq!(controller.active_draft(), "   ");
        assert_eq!(controller.outbox().next_send_attempt(), 1);
        assert!(controller.error().is_none());
        assert!(controller.notice().is_none());
    }

    #[test]
    fn displaced_deferred_body_moves_to_saved_drafts_before_next_park() {
        let alice = conversation_id("alice@example.invalid");
        let bob = conversation_id("bob@example.invalid");
        let mut controller = ready_controller(alice.clone());
        controller.set_active_draft("alice deferred".into());
        let first = controller.submit().unwrap();
        controller.set_selected(Some(bob.clone()));
        controller.finish_send_receipt(
            first.attempt,
            Some(alice.clone()),
            Err(failure("failed", false)),
        );
        assert_eq!(
            controller
                .outbox()
                .parked_send()
                .map(|p| p.saved.text.as_str()),
            Some("alice deferred")
        );

        // Sending in Bob displaces the still-parked Alice copy into saved drafts.
        controller.set_active_draft("bob body".into());
        let second = controller.submit().unwrap();
        assert_eq!(second.attempt, 2);
        assert_eq!(controller.draft(&alice), "alice deferred");
        assert_eq!(controller.active_draft(), "");
        assert_eq!(
            controller
                .outbox()
                .parked_send()
                .map(|p| p.saved.text.as_str()),
            Some("bob body")
        );
    }
}
