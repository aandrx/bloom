//! Renderer-neutral text send-attempt state machine.
//!
//! The outbox tracks the single in-flight text send, its correlated feedback,
//! recovery record and parked body copy. It performs no IO and owns no UI state:
//! `Owner` is the client's draft-owner identity and `Origin` is its focus origin.
//! Results for a stale attempt are ignored, and uncertainty never triggers an
//! automatic retry.

use bloom_domain::{ConversationId, MessageId};
use bloom_ipc::client::ClientError;
use bloom_ipc::DurableDraft;
use std::collections::VecDeque;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendPhase {
    Sending,
    Sent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendFailure {
    pub message: String,
    pub uncertain: bool,
}

impl From<ClientError> for SendFailure {
    fn from(error: ClientError) -> Self {
        Self {
            message: crate::diagnostics::safe_reason(&error).into(),
            uncertain: crate::diagnostics::is_uncertain(&error),
        }
    }
}

impl From<&str> for SendFailure {
    fn from(message: &str) -> Self {
        Self {
            message: message.into(),
            uncertain: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendFeedback {
    pub conversation: Option<ConversationId>,
    pub phase: SendPhase,
}

/// Recovery data for a failed send. `target` is the original recipient owner
/// (`None` for a new chat), `origin` is the owner that was selected when the
/// send was submitted, and `origin_focus` is the focus at that moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryDraft<Owner, Origin> {
    pub attempt: u64,
    pub target: Option<Owner>,
    pub origin: Option<Owner>,
    pub origin_focus: Origin,
    pub address: Option<String>,
    pub body: String,
    pub uncertain: bool,
}

/// The renderer-neutral payload of a parked send body. It mirrors the fields a
/// client keeps for a durable draft without depending on a client type.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParkedBody {
    pub text: String,
    pub cursor: usize,
    pub pasted_body: bool,
    pub uncertain: bool,
}

impl ParkedBody {
    /// Capture a submitted body: the cursor sits at the end of the text.
    pub fn submitted(text: String, pasted_body: bool, uncertain: bool) -> Self {
        let cursor = text.graphemes(true).count();
        Self {
            text,
            cursor,
            pasted_body,
            uncertain,
        }
    }

    /// Convert to the durable draft shape used by [`crate::drafts::DraftMap`].
    pub fn durable(&self) -> DurableDraft {
        DurableDraft {
            body: self.text.clone(),
            cursor: self.cursor.min(self.text.graphemes(true).count()),
            pasted_body: self.pasted_body,
            uncertain: self.uncertain,
        }
    }
}

/// A durable copy of a submitted body kept until its send is acknowledged or
/// its recovery is restored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParkedSend<Owner> {
    pub owner: Owner,
    pub attempt: u64,
    pub saved: ParkedBody,
}

/// An accepted new-chat send awaiting its correlated message and chat metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingStartNavigation<Owner, Origin> {
    pub message_id: MessageId,
    pub origin: Option<Owner>,
    pub origin_focus: Origin,
}

/// Result of feeding a correlated send completion into the outbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FinishOutcome<Owner, Origin> {
    Ignored,
    Sent,
    Failed {
        message: String,
        /// Present when the failed body was restored immediately; `None` means
        /// the recovery was deferred (or no recovery record was armed).
        restored: Option<RecoveryDraft<Owner, Origin>>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outbox<Owner, Origin> {
    send_feedback: Option<SendFeedback>,
    recoverable_send: Option<RecoveryDraft<Owner, Origin>>,
    parked_send: Option<ParkedSend<Owner>>,
    deferred_sends: VecDeque<RecoveryDraft<Owner, Origin>>,
    next_send_attempt: u64,
    pending_send_attempt: Option<u64>,
    pending_start_navigation: Option<PendingStartNavigation<Owner, Origin>>,
}

impl<Owner, Origin> Default for Outbox<Owner, Origin> {
    fn default() -> Self {
        Self {
            send_feedback: None,
            recoverable_send: None,
            parked_send: None,
            deferred_sends: VecDeque::new(),
            next_send_attempt: 1,
            pending_send_attempt: None,
            pending_start_navigation: None,
        }
    }
}

impl<Owner, Origin> Outbox<Owner, Origin> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Allocate the next monotonic send attempt, starting at 1.
    pub fn allocate_attempt(&mut self) -> u64 {
        let attempt = self.next_send_attempt;
        self.next_send_attempt += 1;
        attempt
    }

    pub fn next_send_attempt(&self) -> u64 {
        self.next_send_attempt
    }

    pub fn pending_send_attempt(&self) -> Option<u64> {
        self.pending_send_attempt
    }

    pub fn send_feedback(&self) -> Option<&SendFeedback> {
        self.send_feedback.as_ref()
    }

    /// Feedback is only shown for the conversation it belongs to. Feedback with
    /// no conversation is session-wide.
    pub fn visible_send_feedback(
        &self,
        selected: Option<&ConversationId>,
    ) -> Option<&SendFeedback> {
        self.send_feedback.as_ref().filter(|feedback| {
            feedback
                .conversation
                .as_ref()
                .is_none_or(|conversation| Some(conversation) == selected)
        })
    }

    pub fn clear_send_feedback(&mut self) {
        self.send_feedback = None;
    }

    /// Dismiss a completed (`Sent`) status line on the next interaction.
    pub fn dismiss_sent_feedback(&mut self) -> bool {
        if self
            .send_feedback
            .as_ref()
            .is_some_and(|feedback| feedback.phase == SendPhase::Sent)
        {
            self.send_feedback = None;
            true
        } else {
            false
        }
    }

    /// Show `Sent` feedback for a resolved conversation, for example after a
    /// new-chat navigation has correlated its target.
    pub fn set_sent_feedback(&mut self, conversation: Option<ConversationId>) {
        self.send_feedback = Some(SendFeedback {
            conversation,
            phase: SendPhase::Sent,
        });
    }

    pub fn arm_recovery(&mut self, recovery: RecoveryDraft<Owner, Origin>) {
        self.recoverable_send = Some(recovery);
    }

    pub fn recoverable_send(&self) -> Option<&RecoveryDraft<Owner, Origin>> {
        self.recoverable_send.as_ref()
    }

    pub fn parked_send(&self) -> Option<&ParkedSend<Owner>> {
        self.parked_send.as_ref()
    }

    pub fn deferred_sends(&self) -> &VecDeque<RecoveryDraft<Owner, Origin>> {
        &self.deferred_sends
    }

    pub fn deferred_front(&self) -> Option<&RecoveryDraft<Owner, Origin>> {
        self.deferred_sends.front()
    }

    pub fn pending_start_navigation(&self) -> Option<&PendingStartNavigation<Owner, Origin>> {
        self.pending_start_navigation.as_ref()
    }

    pub fn clear_pending_start_navigation(&mut self) {
        self.pending_start_navigation = None;
    }

    /// Park the submitted body for an attempt. An earlier parked body with
    /// non-empty text is returned so the caller can move it into its normal
    /// drafts map before this send's parked copy takes its place.
    pub fn park_send_draft(
        &mut self,
        owner: Owner,
        attempt: u64,
        saved: ParkedBody,
    ) -> Option<(Owner, ParkedBody)> {
        let displaced = self.parked_send.take().and_then(|previous| {
            if previous.saved.text.is_empty() {
                None
            } else {
                Some((previous.owner, previous.saved))
            }
        });
        self.parked_send = Some(ParkedSend {
            owner,
            attempt,
            saved,
        });
        displaced
    }

    /// A quit that could not settle a send leaves the parked draft marked
    /// uncertain. Returns whether a send was pending. Never retries the send.
    pub fn mark_pending_send_uncertain(&mut self) -> bool {
        if self.pending_send_attempt.is_some() {
            if let Some(parked) = self.parked_send.as_mut() {
                parked.saved.uncertain = true;
            }
            true
        } else {
            false
        }
    }

    pub fn clear_parked_send(&mut self, attempt: u64) {
        if self
            .parked_send
            .as_ref()
            .is_some_and(|parked| parked.attempt == attempt)
        {
            self.parked_send = None;
        }
    }

    /// Pop the oldest deferred recovery and retire its parked copy. Refusal
    /// checks belong to the client and must run before this call.
    pub fn restore_deferred(&mut self) -> Option<RecoveryDraft<Owner, Origin>> {
        let recovery = self.deferred_sends.pop_front()?;
        self.clear_parked_send(recovery.attempt);
        Some(recovery)
    }

    /// Begin one text send. A second begin while one is pending is a no-op and
    /// returns false.
    pub fn begin_send(&mut self, attempt: u64, conversation: Option<ConversationId>) -> bool {
        if self.pending_send_attempt.is_some() {
            return false;
        }
        self.pending_start_navigation = None;
        self.pending_send_attempt = Some(attempt);
        self.send_feedback = Some(SendFeedback {
            conversation,
            phase: SendPhase::Sending,
        });
        true
    }

    /// Preserve the daemon's accepted message identity for safe new-chat
    /// navigation, then finish the correlated send.
    pub fn finish_send_receipt(
        &mut self,
        attempt: u64,
        conversation: Option<ConversationId>,
        result: Result<MessageId, SendFailure>,
        can_restore: impl FnOnce(&RecoveryDraft<Owner, Origin>) -> bool,
    ) -> FinishOutcome<Owner, Origin>
    where
        Owner: Clone,
        Origin: Clone,
    {
        if self.pending_send_attempt != Some(attempt) {
            return FinishOutcome::Ignored;
        }
        let navigation = if conversation.is_none() {
            result.as_ref().ok().and_then(|message_id| {
                self.recoverable_send
                    .as_ref()
                    .filter(|draft| draft.attempt == attempt && draft.target.is_none())
                    .map(|draft| PendingStartNavigation {
                        message_id: message_id.clone(),
                        origin: draft.origin.clone(),
                        origin_focus: draft.origin_focus.clone(),
                    })
            })
        } else {
            None
        };
        let outcome = self.finish_send(attempt, conversation, result.map(|_| ()), can_restore);
        self.pending_start_navigation = navigation;
        outcome
    }

    /// Finish an in-flight send. Stale attempts are ignored. On success the
    /// parked copy is retired and `Sent` feedback is shown. On failure the
    /// armed recovery is marked with the failure uncertainty and either
    /// restored immediately (according to `can_restore`) or queued as deferred;
    /// a deferred failure keeps its parked body until restoration or
    /// acknowledgment.
    pub fn finish_send(
        &mut self,
        attempt: u64,
        conversation: Option<ConversationId>,
        result: Result<(), SendFailure>,
        can_restore: impl FnOnce(&RecoveryDraft<Owner, Origin>) -> bool,
    ) -> FinishOutcome<Owner, Origin> {
        if self.pending_send_attempt != Some(attempt) {
            return FinishOutcome::Ignored;
        }
        self.pending_send_attempt = None;
        let recovery = self.recoverable_send.take();
        match result {
            Ok(()) => {
                self.clear_parked_send(attempt);
                self.send_feedback = Some(SendFeedback {
                    conversation,
                    phase: SendPhase::Sent,
                });
                FinishOutcome::Sent
            }
            Err(error) => {
                self.send_feedback = None;
                let mut message = error.message;
                let mut restored = None;
                if let Some(mut recovery) = recovery.filter(|r| r.attempt == attempt) {
                    // Keep the parked copy while recovery is deferred; only a
                    // restored composer (or a later send) retires it.
                    recovery.uncertain = error.uncertain;
                    if can_restore(&recovery) {
                        self.clear_parked_send(attempt);
                        restored = Some(recovery);
                    } else {
                        self.deferred_sends.push_back(recovery);
                        message.push_str(" Draft saved; Ctrl+R recovers it in the original chat.");
                    }
                }
                FinishOutcome::Failed { message, restored }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bloom_domain::TransportId;

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum TestOwner {
        Chat(u32),
        NewChat(Option<String>),
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum TestFocus {
        Composer,
        Sidebar,
    }

    fn conversation(value: &str) -> ConversationId {
        ConversationId::new(TransportId::new("test").unwrap(), value).unwrap()
    }

    fn message_id(value: &str) -> MessageId {
        MessageId::new(TransportId::new("test").unwrap(), value).unwrap()
    }

    fn recovery(
        attempt: u64,
        target: Option<TestOwner>,
        origin: Option<TestOwner>,
        address: Option<&str>,
        body: &str,
    ) -> RecoveryDraft<TestOwner, TestFocus> {
        RecoveryDraft {
            attempt,
            target,
            origin,
            origin_focus: TestFocus::Composer,
            address: address.map(str::to_owned),
            body: body.into(),
            uncertain: false,
        }
    }

    #[test]
    fn attempts_are_allocated_monotonically_from_one() {
        let mut outbox = Outbox::<TestOwner, TestFocus>::new();
        assert_eq!(outbox.next_send_attempt(), 1);
        assert_eq!(outbox.allocate_attempt(), 1);
        assert_eq!(outbox.allocate_attempt(), 2);
        assert_eq!(outbox.allocate_attempt(), 3);
        assert_eq!(outbox.next_send_attempt(), 4);
    }

    #[test]
    fn second_begin_while_pending_is_a_no_op() {
        let first = conversation("first");
        let second = conversation("second");
        let mut outbox = Outbox::<TestOwner, TestFocus>::new();
        assert!(outbox.begin_send(1, Some(first.clone())));
        assert!(!outbox.begin_send(2, Some(second.clone())));
        assert_eq!(outbox.pending_send_attempt(), Some(1));
        assert_eq!(
            outbox.send_feedback(),
            Some(&SendFeedback {
                conversation: Some(first),
                phase: SendPhase::Sending,
            })
        );
    }

    #[test]
    fn stale_finish_and_stale_receipt_are_ignored() {
        let target = conversation("target");
        let mut outbox = Outbox::<TestOwner, TestFocus>::new();
        outbox.park_send_draft(
            TestOwner::Chat(1),
            2,
            ParkedBody::submitted("second".into(), false, false),
        );
        outbox.arm_recovery(recovery(
            2,
            Some(TestOwner::Chat(1)),
            Some(TestOwner::Chat(1)),
            None,
            "second",
        ));
        assert!(outbox.begin_send(2, Some(target.clone())));

        assert_eq!(
            outbox.finish_send(1, Some(target.clone()), Ok(()), |_| true),
            FinishOutcome::Ignored
        );
        assert_eq!(
            outbox.finish_send_receipt(1, Some(target.clone()), Ok(message_id("stale")), |_| {
                true
            }),
            FinishOutcome::Ignored
        );
        assert_eq!(outbox.pending_send_attempt(), Some(2));
        assert!(outbox.parked_send().is_some());
        assert!(outbox.recoverable_send().is_some());
        assert_eq!(
            outbox.send_feedback().map(|feedback| feedback.phase),
            Some(SendPhase::Sending)
        );
        assert!(outbox.pending_start_navigation().is_none());
    }

    #[test]
    fn success_clears_parked_body_and_sets_sent_feedback() {
        let target = conversation("target");
        let mut outbox = Outbox::<TestOwner, TestFocus>::new();
        outbox.park_send_draft(
            TestOwner::Chat(1),
            1,
            ParkedBody::submitted("body".into(), false, false),
        );
        outbox.arm_recovery(recovery(
            1,
            Some(TestOwner::Chat(1)),
            Some(TestOwner::Chat(1)),
            None,
            "body",
        ));
        assert!(outbox.begin_send(1, Some(target.clone())));
        assert_eq!(
            outbox.finish_send(1, Some(target.clone()), Ok(()), |_| true),
            FinishOutcome::Sent
        );
        assert!(outbox.parked_send().is_none());
        assert!(outbox.recoverable_send().is_none());
        assert!(outbox.deferred_sends().is_empty());
        assert_eq!(outbox.pending_send_attempt(), None);
        assert_eq!(
            outbox.send_feedback(),
            Some(&SendFeedback {
                conversation: Some(target),
                phase: SendPhase::Sent,
            })
        );
    }

    #[test]
    fn failure_with_immediate_restore_returns_recovery_and_clears_parked() {
        let target = conversation("target");
        let mut outbox = Outbox::<TestOwner, TestFocus>::new();
        outbox.park_send_draft(
            TestOwner::Chat(1),
            1,
            ParkedBody::submitted("body".into(), false, false),
        );
        outbox.arm_recovery(recovery(
            1,
            Some(TestOwner::Chat(1)),
            Some(TestOwner::Chat(1)),
            None,
            "body",
        ));
        assert!(outbox.begin_send(1, Some(target.clone())));
        let outcome = outbox.finish_send(1, Some(target), Err("rejected".into()), |_| true);
        let FinishOutcome::Failed { message, restored } = outcome else {
            panic!("expected failure outcome");
        };
        assert_eq!(message, "rejected");
        let restored = restored.expect("immediate restore");
        assert_eq!(restored.body, "body");
        assert!(!restored.uncertain);
        assert!(outbox.parked_send().is_none());
        assert!(outbox.recoverable_send().is_none());
        assert!(outbox.deferred_sends().is_empty());
        assert!(outbox.send_feedback().is_none());
    }

    #[test]
    fn failure_with_deferred_recovery_keeps_parked_copy_until_restoration() {
        let target = conversation("target");
        let mut outbox = Outbox::<TestOwner, TestFocus>::new();
        outbox.park_send_draft(
            TestOwner::Chat(1),
            1,
            ParkedBody::submitted("body".into(), true, false),
        );
        outbox.arm_recovery(recovery(
            1,
            Some(TestOwner::Chat(1)),
            Some(TestOwner::Chat(1)),
            None,
            "body",
        ));
        assert!(outbox.begin_send(1, Some(target.clone())));
        let outcome = outbox.finish_send(
            1,
            Some(target.clone()),
            Err(ClientError::Timeout.into()),
            |_| false,
        );
        let FinishOutcome::Failed { message, restored } = outcome else {
            panic!("expected failure outcome");
        };
        assert!(restored.is_none());
        assert!(message.contains("uncertain"));
        assert!(message.ends_with(" Draft saved; Ctrl+R recovers it in the original chat."));

        assert_eq!(outbox.deferred_sends().len(), 1);
        let deferred = outbox.deferred_front().expect("deferred recovery");
        assert_eq!(deferred.body, "body");
        assert!(deferred.uncertain);
        let parked = outbox.parked_send().expect("parked copy kept");
        assert_eq!(parked.attempt, 1);
        assert_eq!(parked.saved.text, "body");
        assert!(parked.saved.pasted_body);

        let restored = outbox.restore_deferred().expect("restored deferred");
        assert_eq!(restored.body, "body");
        assert!(restored.uncertain);
        assert!(outbox.deferred_sends().is_empty());
        assert!(outbox.parked_send().is_none());
    }

    #[test]
    fn parked_copy_survives_deferred_failure_until_acknowledgment() {
        let target = conversation("target");
        let mut outbox = Outbox::<TestOwner, TestFocus>::new();
        outbox.park_send_draft(
            TestOwner::Chat(1),
            1,
            ParkedBody::submitted("kept".into(), false, false),
        );
        outbox.arm_recovery(recovery(
            1,
            Some(TestOwner::Chat(1)),
            Some(TestOwner::Chat(1)),
            None,
            "kept",
        ));
        assert!(outbox.begin_send(1, Some(target.clone())));
        outbox.finish_send(1, Some(target), Err("rejected".into()), |_| false);
        assert_eq!(outbox.deferred_sends().len(), 1);
        assert_eq!(
            outbox
                .parked_send()
                .map(|parked| parked.saved.text.as_str()),
            Some("kept")
        );
        outbox.clear_parked_send(99);
        assert!(outbox.parked_send().is_some());
        outbox.clear_parked_send(1);
        assert!(outbox.parked_send().is_none());
        assert_eq!(
            outbox.deferred_front().map(|draft| draft.body.as_str()),
            Some("kept"),
            "acknowledging the parked copy does not discard the recovery record"
        );
    }

    #[test]
    fn earlier_deferred_parked_copy_is_moved_out_before_new_parking() {
        let target = conversation("first");
        let mut outbox = Outbox::<TestOwner, TestFocus>::new();
        outbox.park_send_draft(
            TestOwner::Chat(1),
            1,
            ParkedBody::submitted("older body".into(), true, true),
        );
        outbox.arm_recovery(recovery(
            1,
            Some(TestOwner::Chat(1)),
            Some(TestOwner::Chat(1)),
            None,
            "older body",
        ));
        assert!(outbox.begin_send(1, Some(target)));
        outbox.finish_send(1, None, Err("rejected".into()), |_| false);
        assert_eq!(outbox.deferred_sends().len(), 1);

        let displaced = outbox.park_send_draft(
            TestOwner::Chat(2),
            2,
            ParkedBody::submitted("newer body".into(), false, false),
        );
        let (owner, saved) = displaced.expect("earlier parked copy displaced");
        assert_eq!(owner, TestOwner::Chat(1));
        assert_eq!(saved.text, "older body");
        assert!(saved.pasted_body);
        assert!(saved.uncertain);
        let parked = outbox.parked_send().expect("new parked copy");
        assert_eq!(parked.owner, TestOwner::Chat(2));
        assert_eq!(parked.attempt, 2);
        assert_eq!(parked.saved.text, "newer body");
    }

    #[test]
    fn empty_earlier_parked_copy_is_not_displaced() {
        let mut outbox = Outbox::<TestOwner, TestFocus>::new();
        outbox.park_send_draft(
            TestOwner::Chat(1),
            1,
            ParkedBody::submitted(String::new(), false, false),
        );
        let displaced = outbox.park_send_draft(
            TestOwner::Chat(2),
            2,
            ParkedBody::submitted("body".into(), false, false),
        );
        assert!(displaced.is_none());
    }

    #[test]
    fn uncertainty_only_marks_while_pending_and_never_auto_retries() {
        let target = conversation("target");
        let mut outbox = Outbox::<TestOwner, TestFocus>::new();
        outbox.park_send_draft(
            TestOwner::Chat(1),
            1,
            ParkedBody::submitted("body".into(), false, false),
        );
        assert!(!outbox.mark_pending_send_uncertain());
        assert!(!outbox.parked_send().unwrap().saved.uncertain);

        assert!(outbox.begin_send(1, Some(target)));
        let next_before = outbox.next_send_attempt();
        assert!(outbox.mark_pending_send_uncertain());
        assert!(outbox.parked_send().unwrap().saved.uncertain);
        assert_eq!(outbox.pending_send_attempt(), Some(1));
        assert_eq!(outbox.next_send_attempt(), next_before);
        assert!(outbox.deferred_sends().is_empty());
        assert_eq!(
            outbox.send_feedback().map(|feedback| feedback.phase),
            Some(SendPhase::Sending)
        );
    }

    #[test]
    fn uncertainty_can_be_marked_while_pending_without_a_parked_copy() {
        let mut outbox = Outbox::<TestOwner, TestFocus>::new();
        assert!(outbox.begin_send(1, None));
        assert!(outbox.mark_pending_send_uncertain());
        assert_eq!(outbox.pending_send_attempt(), Some(1));
    }

    #[test]
    fn feedback_is_visible_only_for_correlated_conversation() {
        let first = conversation("first");
        let second = conversation("second");
        let mut outbox = Outbox::<TestOwner, TestFocus>::new();
        assert!(outbox.begin_send(1, Some(first.clone())));
        assert_eq!(
            outbox.visible_send_feedback(Some(&first)).map(|f| f.phase),
            Some(SendPhase::Sending)
        );
        assert!(outbox.visible_send_feedback(Some(&second)).is_none());
        assert!(outbox.visible_send_feedback(None).is_none());

        outbox.finish_send(1, Some(first.clone()), Ok(()), |_| true);
        assert_eq!(
            outbox.visible_send_feedback(Some(&first)).map(|f| f.phase),
            Some(SendPhase::Sent)
        );
        assert!(outbox.visible_send_feedback(Some(&second)).is_none());
        assert!(outbox.dismiss_sent_feedback());
        assert!(outbox.send_feedback().is_none());
        assert!(!outbox.dismiss_sent_feedback());

        assert!(outbox.begin_send(2, None));
        assert_eq!(
            outbox.visible_send_feedback(Some(&second)).map(|f| f.phase),
            Some(SendPhase::Sending)
        );
        outbox.finish_send(2, None, Err("transport unavailable".into()), |_| false);
        assert!(outbox.send_feedback().is_none());
    }

    #[test]
    fn dismiss_sent_feedback_keeps_sending_feedback() {
        let mut outbox = Outbox::<TestOwner, TestFocus>::new();
        assert!(outbox.begin_send(1, None));
        assert!(!outbox.dismiss_sent_feedback());
        assert_eq!(
            outbox.send_feedback().map(|feedback| feedback.phase),
            Some(SendPhase::Sending)
        );
    }

    #[test]
    fn receipt_accepted_id_propagates_to_new_chat_navigation() {
        let origin = TestOwner::Chat(7);
        let mut outbox = Outbox::<TestOwner, TestFocus>::new();
        outbox.park_send_draft(
            TestOwner::NewChat(Some("mailto:new@example.test".into())),
            1,
            ParkedBody::submitted("hello".into(), false, false),
        );
        outbox.arm_recovery(RecoveryDraft {
            attempt: 1,
            target: None,
            origin: Some(origin.clone()),
            origin_focus: TestFocus::Sidebar,
            address: Some("mailto:new@example.test".into()),
            body: "hello".into(),
            uncertain: false,
        });
        assert!(outbox.begin_send(1, None));
        let sent = message_id("accepted-id");
        let outcome = outbox.finish_send_receipt(1, None, Ok(sent.clone()), |_| true);
        assert_eq!(outcome, FinishOutcome::Sent);
        assert_eq!(
            outbox.pending_start_navigation(),
            Some(&PendingStartNavigation {
                message_id: sent,
                origin: Some(origin),
                origin_focus: TestFocus::Sidebar,
            })
        );
        assert_eq!(
            outbox.send_feedback(),
            Some(&SendFeedback {
                conversation: None,
                phase: SendPhase::Sent,
            })
        );
        assert!(outbox.parked_send().is_none());
    }

    #[test]
    fn receipt_for_existing_conversation_does_not_create_start_navigation() {
        let target = conversation("existing");
        let mut outbox = Outbox::<TestOwner, TestFocus>::new();
        outbox.arm_recovery(recovery(
            1,
            Some(TestOwner::Chat(1)),
            Some(TestOwner::Chat(1)),
            None,
            "hi",
        ));
        assert!(outbox.begin_send(1, Some(target.clone())));
        let outcome =
            outbox.finish_send_receipt(1, Some(target.clone()), Ok(message_id("sent")), |_| true);
        assert_eq!(outcome, FinishOutcome::Sent);
        assert!(outbox.pending_start_navigation().is_none());
        assert_eq!(
            outbox.send_feedback(),
            Some(&SendFeedback {
                conversation: Some(target),
                phase: SendPhase::Sent,
            })
        );
    }

    #[test]
    fn start_receipt_failure_does_not_preserve_navigation() {
        let mut outbox = Outbox::<TestOwner, TestFocus>::new();
        outbox.arm_recovery(RecoveryDraft {
            attempt: 1,
            target: None,
            origin: None,
            origin_focus: TestFocus::Composer,
            address: Some("mailto:new@example.test".into()),
            body: "hello".into(),
            uncertain: false,
        });
        assert!(outbox.begin_send(1, None));
        let outcome = outbox.finish_send_receipt(1, None, Err("rejected".into()), |_| false);
        let FinishOutcome::Failed { restored, .. } = outcome else {
            panic!("expected failure outcome");
        };
        assert!(restored.is_none());
        assert!(outbox.pending_start_navigation().is_none());
        assert_eq!(outbox.deferred_sends().len(), 1);
    }

    #[test]
    fn begin_send_clears_pending_start_navigation() {
        let mut outbox = Outbox::<TestOwner, TestFocus>::new();
        outbox.arm_recovery(RecoveryDraft {
            attempt: 1,
            target: None,
            origin: None,
            origin_focus: TestFocus::Composer,
            address: None,
            body: "hello".into(),
            uncertain: false,
        });
        assert!(outbox.begin_send(1, None));
        outbox.finish_send_receipt(1, None, Ok(message_id("sent")), |_| true);
        assert!(outbox.pending_start_navigation().is_some());

        assert!(outbox.begin_send(2, None));
        assert!(outbox.pending_start_navigation().is_none());
        assert_eq!(outbox.pending_send_attempt(), Some(2));
        assert_eq!(
            outbox.send_feedback().map(|feedback| feedback.phase),
            Some(SendPhase::Sending)
        );
    }

    #[test]
    fn sent_feedback_can_be_retargeted_after_start_navigation() {
        let target = conversation("resolved");
        let mut outbox = Outbox::<TestOwner, TestFocus>::new();
        outbox.set_sent_feedback(Some(target.clone()));
        assert_eq!(
            outbox.visible_send_feedback(Some(&target)).map(|f| f.phase),
            Some(SendPhase::Sent)
        );
        assert!(outbox.visible_send_feedback(None).is_none());
        outbox.clear_send_feedback();
        assert!(outbox.send_feedback().is_none());
    }

    #[test]
    fn send_failure_converts_client_error_and_static_reason() {
        let failure = SendFailure::from(ClientError::Timeout);
        assert!(failure.uncertain);
        assert!(failure.message.contains("uncertain"));
        let failure = SendFailure::from(ClientError::Connect);
        assert!(!failure.uncertain);
        assert!(failure.message.contains("not sent"));
        let failure = SendFailure::from("rejected");
        assert_eq!(
            failure,
            SendFailure {
                message: "rejected".into(),
                uncertain: false,
            }
        );
    }

    #[test]
    fn parked_body_captures_grapheme_cursor_and_durable_fields() {
        let body = ParkedBody::submitted("hi e\u{301}".into(), true, true);
        assert_eq!(body.cursor, 4);
        assert_eq!(body.text, "hi e\u{301}");
        assert!(body.pasted_body);
        assert!(body.uncertain);
        let durable = body.durable();
        assert_eq!(durable.body, body.text);
        assert_eq!(durable.cursor, body.cursor);
        assert!(durable.pasted_body);
        assert!(durable.uncertain);
    }
}
