//! Combined read/send state driven by bridge updates.
//!
//! The window and headless tests share this reducer so readiness, session,
//! snapshot, message and correlated send updates take the same path.

use bloom_domain::ConversationId;

use crate::bridge::BridgeUpdate;
use crate::model::ClientModel;
use crate::send::SendController;

#[derive(Default)]
pub struct ClientState {
    pub model: ClientModel,
    pub send: SendController,
}

impl ClientState {
    pub fn apply_update(&mut self, update: BridgeUpdate) -> bool {
        match update {
            BridgeUpdate::Connection(state) => {
                self.send.observe_connection(state);
                self.model.apply_update(BridgeUpdate::Connection(state))
            }
            BridgeUpdate::Readiness(snapshot) => {
                self.send.observe_readiness(snapshot);
                true
            }
            BridgeUpdate::Session(state) => {
                self.send.observe_session(state);
                true
            }
            BridgeUpdate::Snapshot(snapshot) => {
                self.send.observe_conversations(&snapshot.conversations);
                let applied = self.model.apply_snapshot(snapshot);
                if applied {
                    self.send.set_selected(self.model.selected.clone());
                }
                applied
            }
            BridgeUpdate::Conversations(conversations) => {
                self.send.observe_conversations(&conversations);
                self.model.apply_conversations(&conversations)
            }
            BridgeUpdate::Message {
                conversation_id,
                message,
            } => self.model.apply_message(conversation_id, message),
            BridgeUpdate::SendFinished {
                attempt,
                conversation,
                result,
            } => {
                self.send
                    .finish_send_receipt(attempt, Some(conversation), result);
                true
            }
            BridgeUpdate::StartFinished {
                attempt,
                result,
                resolved,
                ..
            } => {
                match result {
                    Err(failure) => {
                        self.send.finish_start_receipt(attempt, Err(failure));
                    }
                    Ok(message_id) => {
                        self.send.finish_start_receipt(attempt, Ok(message_id));
                        if let Some((target, snapshot)) = resolved {
                            let navigated = self.send.complete_start_navigation(target.clone());
                            self.send.observe_conversations(&snapshot.conversations);
                            if navigated.is_some() {
                                let conversations = snapshot.conversations.clone();
                                if self.model.apply_snapshot(snapshot) {
                                    self.send.set_selected(self.model.selected.clone());
                                } else {
                                    self.model.apply_conversations(&conversations);
                                }
                            } else {
                                self.model.apply_conversations(&snapshot.conversations);
                            }
                        }
                    }
                }
                true
            }
            BridgeUpdate::Failed(message) => self.model.apply_update(BridgeUpdate::Failed(message)),
        }
    }

    /// Mark a listed conversation selected and bind the composer to its draft.
    pub fn select(&mut self, id: ConversationId) -> bool {
        if self.model.begin_select(id.clone()) {
            self.send.select_conversation(id);
            true
        } else {
            false
        }
    }
}
