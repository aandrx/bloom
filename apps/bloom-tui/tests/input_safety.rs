use bloom_domain::{ConversationId, TransportId};
use bloom_ipc::{ReadinessError, ReadinessOutcome, ReadinessPhase, ReadinessSnapshot};
use bloom_tui::app::{Action, App, Focus};
use bloom_tui::startup::StartupState;
use bloom_tui::ui;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEventKind};
use ratatui::{backend::TestBackend, Terminal};

fn chat() -> ConversationId {
    ConversationId::new(TransportId::new("test").unwrap(), "a").unwrap()
}
fn enter(app: &mut App) -> Action {
    app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
}

#[test]
fn paste_preserves_body_text_and_sanitizes_controls() {
    let mut app = App {
        selected: Some(chat()),
        ..Default::default()
    };
    app.paste(" /new\r\n\nend\x1b\t");
    assert_eq!(app.draft, " /new\n\nend    ");
    assert!(app.pasted_body);
    assert!(app.outbox.pending_send_attempt().is_none());
    assert!(
        matches!(enter(&mut app), Action::SendMessage { body, .. } if body == " /new\n\nend    ")
    );
}

#[test]
fn pasted_slash_never_runs_command_and_typing_after_clear_still_does() {
    let mut app = App {
        selected: Some(chat()),
        ..Default::default()
    };
    app.paste("/new");
    assert!(!app.command_menu);
    assert!(matches!(enter(&mut app), Action::SendMessage { body, .. } if body == "/new"));
    app.handle_key(KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE));
    assert!(app.command_menu);
}

#[test]
fn recipient_paste_separates_lines_instead_of_concatenating_addresses() {
    let mut app = App {
        new_conversation: true,
        ..Default::default()
    };
    app.paste("first@example.invalid\r\nsecond@example.invalid");
    assert_eq!(app.draft, "first@example.invalid second@example.invalid");
    assert!(!app.pasted_body);
}

#[test]
fn newline_keys_are_edits_not_submission_or_popup_activation() {
    for key in [
        KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL),
        KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT),
        KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT),
    ] {
        let mut app = App {
            selected: Some(chat()),
            draft: "first".into(),
            draft_cursor: 5,
            ..Default::default()
        };
        assert_eq!(app.handle_key(key), Action::None);
        assert_eq!(app.draft, "first\n");
        assert!(app.outbox.pending_send_attempt().is_none());
        app.paste("second");
        assert!(matches!(enter(&mut app), Action::SendMessage {body,..} if body=="first\nsecond"));
        let mut recipient = App {
            new_conversation: true,
            draft: "alice@example.invalid".into(),
            ..Default::default()
        };
        assert_eq!(recipient.handle_key(key), Action::None);
        assert!(recipient.pending_address.is_none());
    }
}

#[test]
fn paste_at_combining_grapheme_boundary_keeps_valid_cursor() {
    let mut app = App {
        draft: "ab".into(),
        draft_cursor: 1,
        ..Default::default()
    };
    app.paste("\u{301}");
    assert_eq!(app.draft, "a\u{301}b");
    assert_eq!(app.draft_cursor, 1);
    app.paste("界");
    assert_eq!(app.draft, "a\u{301}界b");
}

#[test]
fn overlays_ignore_paste_but_search_fields_accept_it() {
    let mut app = App {
        settings_open: true,
        draft: "safe".into(),
        ..Default::default()
    };
    app.paste("/new\nanything");
    assert_eq!(app.draft, "safe");
    app.settings_open = false;
    app.contacts_open = true;
    app.paste("alice\nsmith");
    assert_eq!(app.contacts_query, "alice smith");
    assert_eq!(app.draft, "safe");
    app.contacts_open = false;
    app.filter = Some(String::new());
    app.paste("person");
    assert_eq!(app.filter.as_deref(), Some("person"));
}

#[test]
fn pending_send_does_not_consume_a_new_pasted_draft() {
    let mut app = App {
        selected: Some(chat()),
        ..Default::default()
    };
    app.begin_send(1, Some(chat()));
    app.paste("  newer\nmessage  ");
    assert_eq!(enter(&mut app), Action::None);
    assert_eq!(app.draft, "  newer\nmessage  ");
}

#[test]
fn new_chat_body_preserves_whitespace_and_literal_slash() {
    let mut app = App {
        new_conversation: true,
        pending_address: Some("alice@example.invalid".into()),
        focus: Focus::Composer,
        ..Default::default()
    };
    app.paste("  /new\nbody  ");
    assert!(matches!(enter(&mut app),Action::StartConversation{body,..} if body=="  /new\nbody  "));
}

#[test]
fn startup_loading_consumes_all_input_and_preserves_the_draft() {
    let mut app = App {
        startup: StartupState::loading(),
        selected: Some(chat()),
        draft: "hello".into(),
        draft_cursor: 5,
        ..Default::default()
    };
    assert_eq!(enter(&mut app), Action::None);
    assert_eq!(app.draft, "hello");
    assert_eq!(app.draft_cursor, 5);
    assert!(app.outbox.pending_send_attempt().is_none());
    assert!(app.pending_attachment_send.is_none());

    app.paste(" world");
    assert_eq!(app.draft, "hello");
    app.handle_key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE));
    assert!(!app.new_conversation);
    assert_eq!(
        app.handle_key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE)),
        Action::Quit
    );
}

#[test]
fn startup_preserves_new_chat_recipient_body_and_cursor() {
    let mut app = App {
        startup: StartupState::loading(),
        new_conversation: true,
        pending_address: Some("alice@example.invalid".into()),
        draft: "body text".into(),
        draft_cursor: 4,
        pasted_body: true,
        ..Default::default()
    };
    assert_eq!(enter(&mut app), Action::None);
    app.paste("more");
    assert_eq!(app.draft, "body text");
    assert_eq!(app.draft_cursor, 4);
    assert!(app.pasted_body);
    assert_eq!(
        app.pending_address.as_deref(),
        Some("alice@example.invalid")
    );
    assert!(app.new_conversation);
}

#[test]
fn startup_failure_offers_retry_and_quit_without_skipping() {
    let mut app = App {
        startup: StartupState::loading(),
        selected: Some(chat()),
        draft: "keep me".into(),
        ..Default::default()
    };
    app.observe_startup_connection(bloom_tui::daemon::ConnectionState::Connected);
    app.observe_startup_readiness(ReadinessSnapshot {
        generation: 1,
        operation: 1,
        revision: 1,
        phase: ReadinessPhase::Failed,
        outcome: Some(ReadinessOutcome::Failed),
        observed_records: 0,
        can_send: false,
        engine_ready: true,
        bounded_error: Some(ReadinessError::Timeout),
        blocked_conversations: Vec::new(),
    });
    assert_eq!(enter(&mut app), Action::RetryStartup);
    assert_eq!(
        app.handle_key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::NONE)),
        Action::RetryStartup
    );
    assert_eq!(
        app.handle_key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE)),
        Action::Quit
    );
    assert_eq!(app.draft, "keep me");
}

#[test]
fn startup_confirmation_requires_all_five_checks_and_is_explicit() {
    let mut app = App {
        startup: StartupState::loading(),
        selected: Some(chat()),
        draft: "keep me".into(),
        ..Default::default()
    };
    app.observe_startup_connection(bloom_tui::daemon::ConnectionState::Connected);
    app.observe_startup_readiness(ReadinessSnapshot {
        generation: 1,
        operation: 1,
        revision: 1,
        phase: ReadinessPhase::Ready,
        outcome: Some(ReadinessOutcome::Complete),
        observed_records: 0,
        can_send: true,
        engine_ready: true,
        bounded_error: None,
        blocked_conversations: Vec::new(),
    });
    app.observe_startup_snapshot();
    assert_eq!(enter(&mut app), Action::None);
    app.observe_startup_draft_ready();
    assert_eq!(enter(&mut app), Action::OpenBloom);
    assert_eq!(app.draft, "keep me");
    assert!(app.open_bloom());
    assert!(app.startup.opened());
}

fn identity_conflict_readiness() -> ReadinessSnapshot {
    ReadinessSnapshot {
        generation: 1,
        operation: 1,
        revision: 1,
        phase: ReadinessPhase::Limited,
        outcome: Some(ReadinessOutcome::Limited),
        observed_records: 0,
        can_send: false,
        engine_ready: true,
        bounded_error: Some(ReadinessError::IdentityConflict),
        blocked_conversations: Vec::new(),
    }
}

fn startup_app_with_identity_conflict() -> App {
    let mut app = App {
        startup: StartupState::loading(),
        selected: Some(chat()),
        draft: "keep me".into(),
        draft_cursor: 7,
        ..Default::default()
    };
    app.observe_startup_connection(bloom_tui::daemon::ConnectionState::Connected);
    app.observe_startup_readiness(identity_conflict_readiness());
    app.observe_startup_snapshot();
    app.observe_startup_draft_ready();
    app
}

#[test]
fn identity_conflict_needs_explicit_read_only_confirmation_by_keyboard() {
    let mut app = startup_app_with_identity_conflict();
    assert!(app.startup.can_confirm_read_only());
    assert_eq!(enter(&mut app), Action::OpenReadOnly);
    assert_eq!(app.draft, "keep me");
    assert!(app.open_bloom_read_only());
    assert!(app.startup.read_only());
    assert!(!app.outbound_allowed());
}

#[test]
fn mouse_uses_the_painted_read_only_hitbox() {
    let mut app = startup_app_with_identity_conflict();
    let backend = TestBackend::new(100, 30);
    let mut terminal = Terminal::new(backend).unwrap();
    let mut hits = ui::HitMap::default();
    terminal
        .draw(|frame| hits = ui::render(frame, &app))
        .unwrap();
    let area = hits
        .startup_read_only
        .expect("read-only confirmation has a painted hitbox");
    let action = app.handle_mouse(
        MouseEventKind::Down(MouseButton::Left),
        area.x + area.width / 2,
        area.y,
        &hits,
    );
    assert_eq!(action, Action::OpenReadOnly);
    assert!(app.open_bloom_read_only());
    assert!(app.startup.read_only());
}

#[test]
fn read_only_stays_sticky_when_a_newer_ready_arrives() {
    let mut app = startup_app_with_identity_conflict();
    assert!(app.open_bloom_read_only());
    app.observe_startup_readiness(ReadinessSnapshot {
        generation: 1,
        operation: 2,
        revision: 2,
        phase: ReadinessPhase::Ready,
        outcome: Some(ReadinessOutcome::Complete),
        observed_records: 0,
        can_send: true,
        engine_ready: true,
        bounded_error: None,
        blocked_conversations: Vec::new(),
    });
    assert!(app.startup.opened());
    assert!(app.startup.read_only());
    assert!(!app.startup.can_send());
    assert!(!app.outbound_allowed());

    let before = app.draft.clone();
    assert_eq!(enter(&mut app), Action::None);
    assert_eq!(app.draft, before);
    assert!(app.outbox.pending_send_attempt().is_none());
    assert!(app.pending_attachment_send.is_none());

    app.draft = "/new".into();
    assert_eq!(enter(&mut app), Action::None);
    assert!(!app.new_conversation);
    app.draft = "/attach /tmp/report.txt".into();
    assert_eq!(enter(&mut app), Action::None);
    assert!(app.pending_attachment_send.is_none());
}

#[test]
fn ordinary_limited_and_hard_failures_do_not_offer_read_only() {
    for bounded in [ReadinessError::Limited, ReadinessError::Timeout] {
        let mut app = App {
            startup: StartupState::loading(),
            selected: Some(chat()),
            draft: "keep me".into(),
            ..Default::default()
        };
        app.observe_startup_connection(bloom_tui::daemon::ConnectionState::Connected);
        app.observe_startup_readiness(ReadinessSnapshot {
            generation: 1,
            operation: 1,
            revision: 1,
            phase: ReadinessPhase::Limited,
            outcome: Some(ReadinessOutcome::Limited),
            observed_records: 0,
            can_send: false,
            engine_ready: true,
            bounded_error: Some(bounded),
            blocked_conversations: Vec::new(),
        });
        app.observe_startup_snapshot();
        app.observe_startup_draft_ready();
        assert!(!app.startup.can_confirm_read_only());
        assert_eq!(enter(&mut app), Action::RetryStartup);
        assert_eq!(app.draft, "keep me");
    }
}

#[test]
fn manual_sync_closes_all_three_outbound_intents_without_mutating_them() {
    let mut app = App {
        selected: Some(chat()),
        draft: "hello".into(),
        sync_in_flight: true,
        ..Default::default()
    };
    assert_eq!(enter(&mut app), Action::None);
    assert_eq!(app.draft, "hello");
    assert!(app.outbox.pending_send_attempt().is_none());

    app.draft = "/new".into();
    assert_eq!(enter(&mut app), Action::None);
    assert!(!app.new_conversation);
    assert!(app.outbox.pending_send_attempt().is_none());

    app.draft = "/attach /tmp/report.txt".into();
    assert_eq!(enter(&mut app), Action::None);
    assert!(app.pending_attachment_send.is_none());
    assert!(app.attachment_send_in_flight.is_none());
}

fn other_chat() -> ConversationId {
    ConversationId::new(TransportId::new("test").unwrap(), "b").unwrap()
}

/// A daemon-scoped identity conflict: the gate is open and only `chat()` is
/// blocked.
fn scoped_conflict_app() -> App {
    let mut app = App {
        startup: StartupState::loading(),
        selected: Some(chat()),
        draft: "keep me".into(),
        draft_cursor: 7,
        ..Default::default()
    };
    app.observe_startup_connection(bloom_tui::daemon::ConnectionState::Connected);
    app.observe_startup_readiness(ReadinessSnapshot {
        generation: 1,
        operation: 1,
        revision: 1,
        phase: ReadinessPhase::Ready,
        outcome: Some(ReadinessOutcome::Complete),
        observed_records: 1,
        can_send: true,
        engine_ready: true,
        bounded_error: None,
        blocked_conversations: vec![chat()],
    });
    app.observe_startup_snapshot();
    app.observe_startup_draft_ready();
    app
}

#[test]
fn scoped_conflict_opens_normally_and_blocks_only_that_chat() {
    let mut app = scoped_conflict_app();
    assert!(!app.startup.can_confirm_read_only(), "no read-only detour");
    assert_eq!(enter(&mut app), Action::OpenBloom);
    assert!(app.open_bloom());
    assert!(!app.startup.read_only());
    assert!(app.outbound_allowed(), "the account stays sendable");

    // The blocked chat refuses without consuming or moving the draft.
    assert!(app.selected_blocked());
    assert_eq!(
        bloom_tui::app::status_text(&app).as_deref(),
        Some("Sending blocked")
    );
    assert_eq!(enter(&mut app), Action::None);
    assert_eq!(app.draft, "keep me");
    assert_eq!(app.draft_cursor, 7);
    assert!(app.outbox.pending_send_attempt().is_none());
    assert!(app
        .notice
        .as_deref()
        .is_some_and(|notice| notice.contains("blocked") && notice.contains("Nothing was sent")));

    // `/attach` is refused for the blocked chat as well.
    app.draft = "/attach /tmp/synthetic.txt".into();
    app.draft_cursor = app.draft.len();
    assert_eq!(enter(&mut app), Action::None);
    assert!(app.pending_attachment_send.is_none());
    assert!(app.attachment_send_in_flight.is_none());

    // Any other chat sends normally and shows no blocked status.
    app.selected = Some(other_chat());
    app.draft = "synthetic hello".into();
    app.draft_cursor = app.draft.len();
    assert!(!app.selected_blocked());
    assert_ne!(
        bloom_tui::app::status_text(&app).as_deref(),
        Some("Sending blocked")
    );
    assert!(matches!(
        enter(&mut app),
        Action::SendMessage { conversation, body, .. }
            if conversation == other_chat() && body == "synthetic hello"
    ));
}

#[test]
fn scoped_block_follows_an_alias_of_the_blocked_chat() {
    let mut app = scoped_conflict_app();
    assert!(app.open_bloom());
    let canonical = other_chat();
    app.conversations = vec![bloom_domain::Conversation {
        id: canonical.clone(),
        remote_id: "b".into(),
        kind: bloom_domain::ConversationKind::Direct,
        title: None,
        participants: Vec::new(),
        created_at: 0,
        last_message_at: None,
        aliases: vec![chat()],
        preview: None,
    }];
    assert!(
        app.conversation_blocked(&canonical),
        "canonical row of a blocked alias"
    );
    app.selected = Some(canonical);
    app.draft = "synthetic".into();
    app.draft_cursor = app.draft.len();
    assert_eq!(enter(&mut app), Action::None);
    assert_eq!(app.draft, "synthetic");
}
