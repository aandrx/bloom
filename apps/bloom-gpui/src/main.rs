//! GPUI client for Bloom.
//!
//! The window shows the conversation list and selected transcript from a daemon
//! socket named explicitly on the command line, and sends text to existing
//! conversations through the shared outbox with the terminal client's gate,
//! recipient-ownership and uncertainty rules. It never saves daemon drafts,
//! opens attachments, or falls back to a default socket path.

use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};

use bloom_client::outbox::SendPhase;
use bloom_domain::ConversationId;
use bloom_gpui::args::{parse_args, usage, Launch};
use bloom_gpui::bridge::{Bridge, BridgeCommand, BridgeUpdate};
use bloom_gpui::model::{ConversationCategory, ConversationItem, MessageItem};
use bloom_gpui::send::{NewChatPrompt, SendController, SendTarget, UNCERTAIN_NOTICE};
use bloom_gpui::state::ClientState;
use futures::channel::mpsc::UnboundedSender;
use gpui::{
    actions, div, fill, img, linear_color_stop, linear_gradient, list, point, prelude::*, px,
    relative, rgb, rgba, size, A11ySubtreeBuilder, AccessibleAction, App, Bounds, BoxShadow,
    ClickEvent, Context, CursorStyle, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, ExternalPaths, FocusHandle, Focusable, GlobalElementId, Img,
    InspectorElementId, KeyBinding, LayoutId, ListAlignment, ListState, MouseButton,
    MouseDownEvent, ObjectFit, PaintQuad, PathPromptOptions, Pixels, Point, Render, Role,
    ShapedLine, SharedString, Style, TextRun, Toggled, UTF16Selection, UnderlineStyle, Window,
    WindowBounds, WindowOptions,
};

const WINDOW_WIDTH: f32 = 1200.0;
const WINDOW_HEIGHT: f32 = 780.0;
const MIN_WIDTH: f32 = 360.0;
const MIN_HEIGHT: f32 = 480.0;
const DESKTOP_BREAKPOINT: f32 = 768.0;
const RAIL_WIDTH: f32 = 245.0;
const THREAD_MAX_WIDTH: f32 = 736.0;
const MOBILE_CARD_WIDTH: f32 = 158.0;
const TRANSCRIPT_LIST_OVERDRAW: f32 = 320.0;
const MAX_BACKGROUND_LABEL_CHARS: usize = 32;
const MAX_BACKGROUND_STATUS_CHARS: usize = 96;
const MONO_FONT_FAMILY: &str = "monospace";
const TYPE_EYEBROW_PX: f32 = 11.0;
const TYPE_LABEL_PX: f32 = 10.0;
const TYPE_FOLDER_PX: f32 = 11.0;
const TYPE_CONVERSATION_TITLE_PX: f32 = 12.0;
const TYPE_PREVIEW_PX: f32 = 10.0;
const TYPE_BYLINE_PX: f32 = 11.0;
const TYPE_MESSAGE_PX: f32 = 15.0;
const TYPE_MESSAGE_LINE_PX: f32 = 23.0;
const TYPE_HOME_HEADING_DESKTOP_PX: f32 = 43.0;
const TYPE_HOME_HEADING_MOBILE_PX: f32 = 30.0;
const TYPE_HOME_HEADING_DESKTOP_LINE_PX: f32 = 48.0;
const TYPE_HOME_HEADING_MOBILE_LINE_PX: f32 = 34.0;
const HOME_COPY_TOP_OFFSET_PX: f32 = 40.0;
const COMPOSER_RESERVE_DESKTOP_PX: f32 = 152.0;
const COMPOSER_RESERVE_MOBILE_PX: f32 = 176.0;

actions!(
    bloom_gpui,
    [
        Quit,
        SubmitMessage,
        RecoverDraft,
        Backspace,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        SelectAll,
        Home,
        End,
        ToggleHome,
        SearchSubmit,
        SearchEscape,
        SearchUp,
        SearchDown,
        CancelNewChat,
    ]
);

struct A11yState<E> {
    inner: E,
    disabled: bool,
    busy: bool,
}

impl<E> A11yState<E> {
    fn new(inner: E, disabled: bool, busy: bool) -> Self {
        Self {
            inner,
            disabled,
            busy,
        }
    }
}

impl<E: Element> Element for A11yState<E> {
    type RequestLayoutState = E::RequestLayoutState;
    type PrepaintState = E::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        self.inner.id()
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        self.inner.source_location()
    }

    fn a11y_role(&self) -> Option<Role> {
        self.inner.a11y_role()
    }

    fn write_a11y_info(&self, node: &mut gpui::accesskit::Node) {
        self.inner.write_a11y_info(node);
        if self.disabled {
            node.set_disabled();
            node.remove_action(AccessibleAction::Click);
        }
        if self.busy {
            node.set_busy();
        }
    }

    fn a11y_synthetic_children(
        &mut self,
        prepaint: &mut Self::PrepaintState,
        builder: &mut A11ySubtreeBuilder,
    ) {
        self.inner.a11y_synthetic_children(prepaint, builder);
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.inner.request_layout(id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.inner
            .prepaint(id, inspector_id, bounds, request_layout, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner.paint(
            id,
            inspector_id,
            bounds,
            request_layout,
            prepaint,
            window,
            cx,
        );
    }
}

fn a11y_click_handler<T: 'static>(
    cx: &Context<T>,
    mut handler: impl FnMut(&mut T, &mut Window, &mut Context<T>) + 'static,
) -> impl FnMut(Option<&gpui::accesskit::ActionData>, &mut Window, &mut App) + 'static {
    let entity = cx.entity().downgrade();
    move |_, window, cx| {
        entity.update(cx, |this, cx| handler(this, window, cx)).ok();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Theme {
    Dark,
    Light,
    HighContrast,
}

impl Theme {
    fn toggled(self) -> Self {
        match self {
            Theme::Dark => Theme::Light,
            Theme::Light => Theme::HighContrast,
            Theme::HighContrast => Theme::Dark,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Theme::Dark => "Dark",
            Theme::Light => "Light",
            Theme::HighContrast => "High contrast",
        }
    }
}

fn no_color_from(value: Option<std::ffi::OsString>) -> bool {
    value.is_some_and(|value| !value.is_empty())
}

fn startup_theme(no_color: Option<std::ffi::OsString>) -> Theme {
    if no_color_from(no_color) {
        Theme::HighContrast
    } else {
        Theme::Dark
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Palette {
    window_bg: u32,
    sidebar_bg: u32,
    raised_bg: u32,
    border: u32,
    text: u32,
    muted: u32,
    subtle: u32,
    accent: u32,
    accent_text: u32,
    blue: u32,
    cyan: u32,
    selected_bg: u32,
    outgoing_bg: u32,
    outgoing_border: u32,
    composer_bg: u32,
    input_bg: u32,
    button_bg: u32,
    avatar_bg: u32,
    avatar_text: u32,
    error: u32,
    selection: u32,
    sky_top: u32,
    sky_bottom: u32,
    moon: u32,
    ridge_far: u32,
    ridge_mid: u32,
    ridge_near: u32,
    arc: u32,
    background_overlay_top: u32,
    background_overlay_bottom: u32,
    hover_bg: u32,
    rail_alpha: u8,
    outgoing_alpha: u8,
    field_gradient_start: u32,
    field_gradient_end: u32,
    shadow: u32,
    focus_ring: u32,
}

fn palette(theme: Theme) -> Palette {
    match theme {
        Theme::Dark => Palette {
            window_bg: 0x11111b,
            sidebar_bg: 0x181825,
            raised_bg: 0x1e1e2e,
            border: 0x313244,
            text: 0xcdd6f4,
            muted: 0x9399b2,
            subtle: 0xa6adc8,
            accent: 0xb4befe,
            accent_text: 0x11111b,
            blue: 0x89b4fa,
            cyan: 0x89dceb,
            selected_bg: 0xb4befe18,
            outgoing_bg: 0x313244,
            outgoing_border: 0xb4befe35,
            composer_bg: 0x181825,
            input_bg: 0x1e1e2e,
            button_bg: 0x313244,
            avatar_bg: 0x45475a,
            avatar_text: 0xf4f4fa,
            error: 0xf38ba8,
            selection: 0xb4befe40,
            sky_top: 0x4b5773ff,
            sky_bottom: 0x2a3b4fff,
            moon: 0xf0d8c8ff,
            ridge_far: 0x4a5a70cc,
            ridge_mid: 0x34465fd6,
            ridge_near: 0x1d2a39ee,
            arc: 0xd8deea66,
            background_overlay_top: 0x10131a55,
            background_overlay_bottom: 0x11111bef,
            hover_bg: 0xb4befe12,
            rail_alpha: 0xf0,
            outgoing_alpha: 0xf5,
            field_gradient_start: 0x89b4fa99,
            field_gradient_end: 0x94e2d555,
            shadow: 0x08081099,
            focus_ring: 0x89dcebb3,
        },
        Theme::Light => Palette {
            window_bg: 0xf4f5fa,
            sidebar_bg: 0xebecf5,
            raised_bg: 0xffffff,
            border: 0xd5d8e3,
            text: 0x1e1e2e,
            muted: 0x6c7086,
            subtle: 0x7f849c,
            accent: 0x5b5fc7,
            accent_text: 0xffffff,
            blue: 0x1e66f5,
            cyan: 0x179299,
            selected_bg: 0x5b5fc718,
            outgoing_bg: 0xe6e8f7,
            outgoing_border: 0x5b5fc735,
            composer_bg: 0xffffff,
            input_bg: 0xffffff,
            button_bg: 0xe2e4f0,
            avatar_bg: 0xc7cbe0,
            avatar_text: 0x1e1e2e,
            error: 0xb42318,
            selection: 0x5b5fc740,
            sky_top: 0xdfe4f4ff,
            sky_bottom: 0xf7f8fcff,
            moon: 0xffffffff,
            ridge_far: 0xd4dcecb8,
            ridge_mid: 0xc4cee4cc,
            ridge_near: 0xb6c2dce6,
            arc: 0x7f849c40,
            background_overlay_top: 0xf7f8fcc8,
            background_overlay_bottom: 0xf7f8fcf7,
            hover_bg: 0x5b5fc714,
            rail_alpha: 0xf2,
            outgoing_alpha: 0xf2,
            field_gradient_start: 0x5b5fc799,
            field_gradient_end: 0x17929966,
            shadow: 0x1e1e2e26,
            focus_ring: 0x179299b3,
        },
        Theme::HighContrast => Palette {
            window_bg: 0x000000,
            sidebar_bg: 0x000000,
            raised_bg: 0x101010,
            border: 0xffffff,
            text: 0xffffff,
            muted: 0xd0d0d0,
            subtle: 0xe0e0e0,
            accent: 0xffff00,
            accent_text: 0x000000,
            blue: 0x66d9ff,
            cyan: 0x00ffff,
            selected_bg: 0xffff0033,
            outgoing_bg: 0x1a1a1a,
            outgoing_border: 0xffff00aa,
            composer_bg: 0x000000,
            input_bg: 0x000000,
            button_bg: 0x1f1f1f,
            avatar_bg: 0xffff00,
            avatar_text: 0x000000,
            error: 0xff8080,
            selection: 0xffff0080,
            sky_top: 0x000000ff,
            sky_bottom: 0x000000ff,
            moon: 0x000000ff,
            ridge_far: 0x000000ff,
            ridge_mid: 0x000000ff,
            ridge_near: 0x000000ff,
            arc: 0x33333360,
            background_overlay_top: 0x000000e6,
            background_overlay_bottom: 0x000000fa,
            hover_bg: 0xffff0033,
            rail_alpha: 0xff,
            outgoing_alpha: 0xff,
            field_gradient_start: 0xffff00cc,
            field_gradient_end: 0xffff00cc,
            shadow: 0x000000cc,
            focus_ring: 0x00ffffcc,
        },
    }
}

fn rgba_with_alpha(rgb_hex: u32, alpha: u8) -> u32 {
    ((rgb_hex & 0x00ff_ffff) << 8) | u32::from(alpha)
}

fn surface_shadow(p: &Palette, focused: bool) -> Vec<BoxShadow> {
    let mut shadows = vec![BoxShadow {
        color: rgba(p.shadow).into(),
        offset: point(px(0.), px(12.)),
        blur_radius: px(35.),
        spread_radius: px(0.),
        inset: false,
    }];
    if focused {
        shadows.push(BoxShadow {
            color: rgba(p.focus_ring).into(),
            offset: point(px(0.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(3.),
            inset: false,
        });
    }
    shadows
}

fn window_title(show_home: bool, in_new_chat: bool, active_title: Option<&str>) -> String {
    if show_home || in_new_chat {
        return "Bloom · New chat".to_string();
    }
    match active_title
        .map(str::trim)
        .filter(|title| !title.is_empty())
    {
        Some(title) => format!("Bloom · {title}"),
        None => "Bloom".to_string(),
    }
}

fn show_thread_metadata(mobile: bool) -> bool {
    !mobile
}

fn search_placeholder() -> &'static str {
    "Search chats or a message…"
}

fn composer_placeholder(prompt: Option<&NewChatPrompt>) -> &'static str {
    match prompt {
        Some(NewChatPrompt::Recipient) => "Recipient address…",
        Some(NewChatPrompt::Body(_)) => "Message…",
        None => "Write a message…",
    }
}

fn empty_search_copy() -> &'static str {
    "No conversations found. Try another name or message."
}

fn send_button_label(prompt: Option<&NewChatPrompt>, sending: bool) -> &'static str {
    if sending {
        "Sending..."
    } else if matches!(prompt, Some(NewChatPrompt::Recipient)) {
        "Next"
    } else {
        "Send"
    }
}

fn home_heading_metrics(mobile: bool) -> (f32, f32) {
    if mobile {
        (
            TYPE_HOME_HEADING_MOBILE_PX,
            TYPE_HOME_HEADING_MOBILE_LINE_PX,
        )
    } else {
        (
            TYPE_HOME_HEADING_DESKTOP_PX,
            TYPE_HOME_HEADING_DESKTOP_LINE_PX,
        )
    }
}

fn home_copy_top_offset(mobile: bool) -> f32 {
    if mobile {
        0.0
    } else {
        HOME_COPY_TOP_OFFSET_PX
    }
}

fn composer_status_lines(send: &SendController, p: &Palette) -> Vec<(String, u32)> {
    let mut status_lines = Vec::new();
    if let Some(error) = send.error() {
        status_lines.push((error.to_string(), p.error));
    }
    if let Some(notice) = send.notice() {
        status_lines.push((notice.to_string(), p.muted));
    }
    if send.error().is_none() && send.notice().is_none() {
        if let Some(feedback) = send.visible_feedback() {
            match feedback.phase {
                SendPhase::Sending => status_lines.push(("Sending...".into(), p.muted)),
                SendPhase::Sent => status_lines.push(("Message sent.".into(), p.accent)),
            }
        } else if send.active_draft_uncertain() {
            status_lines.push((UNCERTAIN_NOTICE.to_string(), p.error));
        } else {
            status_lines.push((send.readiness_status(), p.muted));
        }
    }
    if send.deferred_front().is_some() {
        status_lines.push((
            "Failed draft saved; Ctrl+R or Recover restores it in its original context.".into(),
            p.muted,
        ));
    }
    status_lines
}

fn composer_hint(prompt: Option<&NewChatPrompt>) -> &'static str {
    if prompt.is_some() {
        match prompt {
            Some(NewChatPrompt::Recipient) => {
                "Enter continues to the message · Esc cancels · no daemon draft writes"
            }
            _ => "Enter sends to this address · Esc cancels · no daemon draft writes · one send at a time",
        }
    } else {
        "Enter sends · Ctrl+R recovers · no daemon draft writes · one send at a time"
    }
}

fn input_a11y_role(show_home: bool) -> Role {
    if show_home {
        Role::SearchInput
    } else {
        Role::TextInput
    }
}

fn input_a11y_label(show_home: bool, prompt: Option<&NewChatPrompt>) -> &'static str {
    if show_home {
        "Search conversations"
    } else {
        match prompt {
            Some(NewChatPrompt::Recipient) => "Recipient address",
            Some(NewChatPrompt::Body(_)) => "Message",
            None => "Message",
        }
    }
}

fn input_placeholder(show_home: bool, prompt: Option<&NewChatPrompt>) -> &'static str {
    if show_home {
        search_placeholder()
    } else {
        composer_placeholder(prompt)
    }
}

fn text_field_display_text(content: &str, placeholder: &str) -> SharedString {
    if content.is_empty() {
        SharedString::from(placeholder)
    } else {
        SharedString::from(content)
    }
}

fn status_lines_a11y_label(status_lines: &[(String, u32)]) -> String {
    status_lines
        .iter()
        .map(|(line, _)| line.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

fn composer_status_role(has_error: bool, uncertain: bool) -> Role {
    if has_error || uncertain {
        Role::Alert
    } else {
        Role::Status
    }
}

fn send_button_description(
    prompt: Option<&NewChatPrompt>,
    sending: bool,
    draft_empty: bool,
    uncertain: bool,
) -> String {
    if sending {
        "Sending in progress; wait for the current message to finish.".to_string()
    } else if draft_empty {
        match prompt {
            Some(NewChatPrompt::Recipient) => "Enter a recipient address to continue.".to_string(),
            _ => "Write a message before sending.".to_string(),
        }
    } else if uncertain {
        "This draft is marked uncertain; verify the conversation before sending again.".to_string()
    } else {
        match prompt {
            Some(NewChatPrompt::Recipient) => "Continue to the message step.".to_string(),
            _ => "Send this message.".to_string(),
        }
    }
}

fn recover_button_description(can_recover_now: bool) -> &'static str {
    if can_recover_now {
        "Restore the failed draft in its original context."
    } else {
        "Unavailable until the current send finishes and the original conversation is active with an empty draft."
    }
}

fn conversation_a11y_label(conversation: &ConversationItem) -> String {
    let kind = conversation.kind.short_label();
    let time = conversation.time.trim();
    if time.is_empty() {
        format!("{}, {kind}", conversation.title)
    } else {
        format!("{}, {kind}, {time}", conversation.title)
    }
}

fn conversation_a11y_description(conversation: &ConversationItem) -> String {
    let preview = conversation.preview.trim();
    if preview.is_empty() {
        format!(
            "{} participant{}",
            conversation.participant_count,
            if conversation.participant_count == 1 {
                ""
            } else {
                "s"
            }
        )
    } else {
        preview.to_string()
    }
}

fn section_a11y_label(category: ConversationCategory, mobile: bool, count: usize) -> String {
    let label = if mobile {
        category.short_label()
    } else {
        category.section_label()
    };
    format!(
        "{label}, {count} conversation{}",
        if count == 1 { "" } else { "s" }
    )
}

fn message_a11y_label(message: &MessageItem) -> String {
    let mut parts = Vec::new();
    if !message.sender.trim().is_empty() {
        parts.push(message.sender.clone());
    }
    if !message.time.trim().is_empty() {
        parts.push(message.time.clone());
    }
    if message.edited {
        parts.push("edited".to_string());
    }
    if message.unsent {
        parts.push("not sent".to_string());
    }
    if message.outgoing && !message.delivery.trim().is_empty() {
        parts.push(message.delivery.clone());
    }
    if !message.body.trim().is_empty() {
        parts.push(message.body.clone());
    }
    if !message.attachments.is_empty() {
        parts.push(format!("Attachment: {}", message.attachments.join(", ")));
    }
    if !message.reactions.is_empty() {
        parts.push(format!("Reactions: {}", message.reactions.join(" ")));
    }
    parts.join(". ")
}

fn wrapped_line_count(text: &str, characters_per_line: f32) -> usize {
    let characters = text.chars().count().max(1) as f32;
    let per_line = characters_per_line.max(1.0);
    (characters / per_line).ceil().max(1.0) as usize
}

fn composer_overlay_reserve(
    layout: LayoutMode,
    viewport_width: f32,
    status_lines: &[(String, u32)],
    hint: &str,
) -> f32 {
    let mobile = layout.is_mobile();
    let wrapper_width = if mobile {
        viewport_width - 32.0
    } else {
        (viewport_width - RAIL_WIDTH - 48.0).min(THREAD_MAX_WIDTH)
    };
    let content_width = (wrapper_width - 24.0).max(80.0);
    let status_per_line = (content_width / 7.0).floor().max(1.0);
    let hint_per_line = (content_width / 6.0).floor().max(1.0);
    let mut status_height = 0.0;
    for (index, (line, _)) in status_lines.iter().enumerate() {
        if index > 0 {
            status_height += 2.0;
        }
        status_height += wrapped_line_count(line, status_per_line) as f32 * 15.0;
    }
    let hint_height = wrapped_line_count(hint, hint_per_line) as f32 * 14.0;
    let bottom_pad = if mobile { 14.0 } else { 18.0 };
    let minimum = if mobile {
        COMPOSER_RESERVE_MOBILE_PX
    } else {
        COMPOSER_RESERVE_DESKTOP_PX
    };
    // Surface (44), gap (6), footer padding (14), status/hint (dynamic), hint
    // gap (4), outer top/bottom padding and a small safety margin (12).
    let total = 44.0 + 6.0 + 14.0 + status_height + 4.0 + hint_height + bottom_pad + 4.0 + 8.0;
    total.max(minimum).ceil()
}

fn section_selection_for_view(
    show_home: bool,
    selected: Option<ConversationCategory>,
) -> Option<ConversationCategory> {
    if show_home {
        None
    } else {
        selected
    }
}

fn selected_conversation_category(
    conversations: &[ConversationItem],
    selected: Option<&ConversationId>,
) -> Option<ConversationCategory> {
    let selected = selected?;
    conversations
        .iter()
        .find(|conversation| &conversation.id == selected)
        .map(|conversation| conversation.kind)
}

fn section_expanded_default(
    mobile: bool,
    category: ConversationCategory,
    selected: Option<ConversationCategory>,
) -> bool {
    if mobile {
        selected == Some(category)
    } else {
        true
    }
}

fn resolved_section_expanded(
    override_collapsed: Option<bool>,
    mobile: bool,
    category: ConversationCategory,
    selected: Option<ConversationCategory>,
) -> bool {
    match override_collapsed {
        Some(collapsed) => !collapsed,
        None => section_expanded_default(mobile, category, selected),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LayoutMode {
    Desktop,
    Mobile,
}

impl LayoutMode {
    fn for_width(width: f32) -> Self {
        if width >= DESKTOP_BREAKPOINT {
            LayoutMode::Desktop
        } else {
            LayoutMode::Mobile
        }
    }

    fn is_mobile(self) -> bool {
        matches!(self, LayoutMode::Mobile)
    }

    fn rail_width(self) -> f32 {
        match self {
            LayoutMode::Desktop => RAIL_WIDTH,
            LayoutMode::Mobile => 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct BackgroundStatus {
    message: String,
    is_error: bool,
}

impl BackgroundStatus {
    fn info(message: impl Into<String>) -> Self {
        Self {
            message: bounded_status_text(&message.into()),
            is_error: false,
        }
    }

    fn error(message: impl Into<String>) -> Self {
        Self {
            message: bounded_status_text(&message.into()),
            is_error: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BackgroundPathError {
    Missing,
    NotFile,
    UnsupportedFormat,
    Unreadable,
}

impl BackgroundPathError {
    fn message(self) -> &'static str {
        match self {
            BackgroundPathError::Missing => "Image file not found.",
            BackgroundPathError::NotFile => "Choose an image file, not a folder.",
            BackgroundPathError::UnsupportedFormat => "Unsupported image format.",
            BackgroundPathError::Unreadable => "Image file is not readable.",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum BackgroundChooserOutcome {
    Selected(PathBuf),
    Cancelled,
    Unavailable,
    Failed,
}

struct BloomGpuiView {
    state: ClientState,
    theme: Theme,
    commands: UnboundedSender<BridgeCommand>,
    list_state: ListState,
    transcript_fingerprint: u64,
    focus_handle: FocusHandle,
    editor: EditorState,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    show_home: bool,
    new_chat_from_home: bool,
    search_query: String,
    search_selected: usize,
    collapsed_sections: [Option<bool>; 2],
    custom_background: Option<PathBuf>,
    background_status: Option<BackgroundStatus>,
    background_chooser_pending: bool,
}

impl BloomGpuiView {
    fn new(commands: UnboundedSender<BridgeCommand>, theme: Theme, cx: &mut Context<Self>) -> Self {
        Self {
            state: ClientState::default(),
            theme,
            commands,
            list_state: ListState::new(0, ListAlignment::Bottom, px(TRANSCRIPT_LIST_OVERDRAW)),
            transcript_fingerprint: 0,
            focus_handle: cx.focus_handle(),
            editor: EditorState::default(),
            last_layout: None,
            last_bounds: None,
            show_home: false,
            new_chat_from_home: false,
            search_query: String::new(),
            search_selected: 0,
            collapsed_sections: [None; 2],
            custom_background: None,
            background_status: None,
            background_chooser_pending: false,
        }
    }

    fn section_expanded(&self, category: ConversationCategory, layout: LayoutMode) -> bool {
        let selected = section_selection_for_view(
            self.show_home,
            selected_conversation_category(
                &self.state.model.conversations,
                self.state.model.selected.as_ref(),
            ),
        );
        resolved_section_expanded(
            self.collapsed_sections[category.index()],
            layout.is_mobile(),
            category,
            selected,
        )
    }

    fn toggle_section(
        &mut self,
        category: ConversationCategory,
        layout: LayoutMode,
        cx: &mut Context<Self>,
    ) {
        let index = category.index();
        let expanded = self.section_expanded(category, layout);
        self.collapsed_sections[index] = Some(expanded);
        cx.notify();
    }

    fn toggle_theme(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.cycle_theme(cx);
    }

    fn cycle_theme(&mut self, cx: &mut Context<Self>) {
        self.theme = self.theme.toggled();
        cx.notify();
    }

    fn select_conversation(&mut self, id: ConversationId, cx: &mut Context<Self>) {
        if self.state.select(id.clone()) {
            self.show_home = false;
            self.new_chat_from_home = false;
            self.search_query.clear();
            self.search_selected = 0;
            self.sync_editor();
            let _ = self.commands.unbounded_send(BridgeCommand::Select(id));
            self.transcript_fingerprint = 0;
            self.list_state.reset(0);
            cx.notify();
        }
    }

    fn apply_update(&mut self, update: BridgeUpdate) -> bool {
        let was_new_chat = self.state.send.in_new_chat();
        let changed = self.state.apply_update(update);
        if was_new_chat && !self.state.send.in_new_chat() {
            self.show_home = false;
            self.new_chat_from_home = false;
            self.search_query.clear();
            self.search_selected = 0;
            self.transcript_fingerprint = 0;
            self.list_state.reset(self.state.model.transcript.len());
        }
        self.sync_editor();
        changed
    }

    /// Keep the editable entity content aligned with the selected conversation's
    /// draft. External restores or selection changes replace it; ordinary typing
    /// already updated both sides.
    fn sync_editor(&mut self) {
        let target = editor_target_text(
            self.show_home,
            &self.search_query,
            self.state.send.active_draft(),
        );
        if self.editor.content != target {
            let cursor = target.len();
            self.editor = EditorState {
                content: target,
                selected_range: cursor..cursor,
                selection_reversed: false,
                marked_range: None,
            };
        }
    }

    fn commit_editor_content(&mut self, cx: &mut Context<Self>) {
        if self.show_home {
            self.search_query = self.editor.content.clone();
            self.search_selected = 0;
        } else {
            self.state
                .send
                .set_active_draft(self.editor.content.clone());
        }
        cx.notify();
    }

    fn editor_changed(&mut self, cx: &mut Context<Self>) {
        self.commit_editor_content(cx);
    }

    fn open_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.show_home {
            return;
        }
        if self.editor.content != self.state.send.active_draft() {
            self.state
                .send
                .set_active_draft(self.editor.content.clone());
        }
        self.show_home = true;
        self.sync_editor();
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    fn close_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.show_home {
            return;
        }
        self.show_home = false;
        self.search_query.clear();
        self.search_selected = 0;
        self.sync_editor();
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    fn toggle_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.show_home {
            self.close_home(window, cx);
        } else {
            self.open_home(window, cx);
        }
    }

    fn toggle_home_action(&mut self, _: &ToggleHome, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_home(window, cx);
    }

    fn home_clicked(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_home(window, cx);
    }

    fn search_clicked(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.activate_search(window, cx);
    }

    fn activate_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.show_home {
            self.focus_handle.focus(window, cx);
            cx.notify();
        } else {
            self.open_home(window, cx);
        }
    }

    fn begin_new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.send.in_new_chat() {
            self.focus_handle.focus(window, cx);
            cx.notify();
            return;
        }
        self.new_chat_from_home = self.show_home;
        self.show_home = false;
        self.search_selected = 0;
        self.state.send.begin_new_chat();
        self.sync_editor();
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    fn new_chat_clicked(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.begin_new_chat(window, cx);
    }

    fn cancel_new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.send.cancel_new_chat() {
            self.show_home = self.new_chat_from_home;
            self.new_chat_from_home = false;
            self.search_selected = 0;
            self.sync_editor();
            self.focus_handle.focus(window, cx);
            cx.notify();
        }
    }

    fn cancel_new_chat_clicked(
        &mut self,
        _: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_new_chat(window, cx);
    }

    fn cancel_new_chat_action(
        &mut self,
        _: &CancelNewChat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_new_chat(window, cx);
    }

    fn apply_background_path(&mut self, path: &Path, cx: &mut Context<Self>) -> bool {
        match validate_background_path(path) {
            Ok(validated) => {
                let label = bounded_background_label(&validated, MAX_BACKGROUND_LABEL_CHARS);
                self.custom_background = Some(validated);
                self.background_status = Some(BackgroundStatus::info(format!(
                    "Background set from {label}."
                )));
                cx.notify();
                true
            }
            Err(error) => {
                self.background_status = Some(BackgroundStatus::error(error.message()));
                cx.notify();
                false
            }
        }
    }

    fn pick_background(&mut self, cx: &mut Context<Self>) {
        if self.background_chooser_pending {
            return;
        }
        self.background_chooser_pending = true;
        self.background_status = Some(BackgroundStatus::info("Opening image chooser..."));
        cx.notify();
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(SharedString::from("Choose background image")),
        });
        cx.spawn(async move |this, cx| {
            let outcome = match prompt.await {
                Ok(Ok(Some(paths))) if paths.len() == 1 => {
                    BackgroundChooserOutcome::Selected(paths.into_iter().next().unwrap())
                }
                Ok(Ok(Some(_))) => BackgroundChooserOutcome::Failed,
                Ok(Ok(None)) => BackgroundChooserOutcome::Cancelled,
                Ok(Err(_)) | Err(_) => {
                    cx.background_spawn(async move { run_background_chooser() })
                        .await
                }
            };
            this.update(cx, |view, cx| {
                view.background_chooser_pending = false;
                match outcome {
                    BackgroundChooserOutcome::Selected(path) => {
                        view.apply_background_path(&path, cx);
                    }
                    BackgroundChooserOutcome::Cancelled => {
                        view.background_status = None;
                        cx.notify();
                    }
                    BackgroundChooserOutcome::Unavailable => {
                        view.background_status = Some(BackgroundStatus::info(
                            "No chooser found. Drag an image file onto the window.",
                        ));
                        cx.notify();
                    }
                    BackgroundChooserOutcome::Failed => {
                        view.background_status = Some(BackgroundStatus::error(
                            "Could not open chooser. Drag an image file onto the window.",
                        ));
                        cx.notify();
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    fn background_clicked(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.pick_background(cx);
    }

    fn reset_background_clicked(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.reset_background(cx);
    }

    fn reset_background(&mut self, cx: &mut Context<Self>) {
        self.custom_background = None;
        self.background_status = Some(BackgroundStatus::info("Original background restored."));
        cx.notify();
    }

    fn background_dropped(
        &mut self,
        paths: &ExternalPaths,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match dropped_background_path(paths.paths()) {
            Ok(path) => {
                self.apply_background_path(path, cx);
            }
            Err(message) => {
                self.background_status = Some(BackgroundStatus::error(message));
                cx.notify();
            }
        }
    }

    fn search_submit(&mut self, _: &SearchSubmit, _: &mut Window, cx: &mut Context<Self>) {
        let matches = matching_conversations(&self.state.model.conversations, &self.search_query);
        if let Some(index) = selected_result_index(self.search_selected, matches.len()) {
            let id = matches[index].id.clone();
            self.select_conversation(id, cx);
        }
    }

    fn search_escape(&mut self, _: &SearchEscape, window: &mut Window, cx: &mut Context<Self>) {
        if self.search_query.is_empty() {
            self.close_home(window, cx);
        } else {
            self.search_query.clear();
            self.search_selected = 0;
            self.sync_editor();
            cx.notify();
        }
    }

    fn clear_search_clicked(
        &mut self,
        _: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_search(window, cx);
    }

    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_query.clear();
        self.search_selected = 0;
        self.sync_editor();
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    fn move_search_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let len = matching_conversations(&self.state.model.conversations, &self.search_query).len();
        self.search_selected = step_selection(self.search_selected, len, delta);
        cx.notify();
    }

    fn search_up(&mut self, _: &SearchUp, _: &mut Window, cx: &mut Context<Self>) {
        self.move_search_selection(-1, cx);
    }

    fn search_down(&mut self, _: &SearchDown, _: &mut Window, cx: &mut Context<Self>) {
        self.move_search_selection(1, cx);
    }

    fn submit_current(&mut self, cx: &mut Context<Self>) {
        let request = self.state.send.submit();
        self.sync_editor();
        if let Some(request) = request {
            match request.target {
                SendTarget::Conversation(conversation) => {
                    let _ = self.commands.unbounded_send(BridgeCommand::Send {
                        attempt: request.attempt,
                        conversation,
                        body: request.body,
                    });
                }
                SendTarget::NewChat(address) => {
                    let _ = self
                        .commands
                        .unbounded_send(BridgeCommand::StartConversation {
                            attempt: request.attempt,
                            address,
                            body: request.body,
                        });
                }
            }
        }
        cx.notify();
    }

    fn recover_current(&mut self, cx: &mut Context<Self>) {
        let recovered = self.state.send.recover_deferred();
        if recovered && self.state.send.in_new_chat() {
            self.show_home = false;
            self.new_chat_from_home = false;
            self.search_selected = 0;
        }
        self.sync_editor();
        cx.notify();
    }

    fn submit_clicked(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.submit_current(cx);
    }

    fn recover_clicked(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.recover_current(cx);
    }

    fn submit_action(&mut self, _: &SubmitMessage, _: &mut Window, cx: &mut Context<Self>) {
        self.submit_current(cx);
    }

    fn recover_action(&mut self, _: &RecoverDraft, _: &mut Window, cx: &mut Context<Self>) {
        self.recover_current(cx);
    }

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.backspace();
        self.editor_changed(cx);
    }

    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.delete();
        self.editor_changed(cx);
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.left();
        cx.notify();
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.right();
        cx.notify();
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.editor
            .select_to(self.editor.previous_boundary(self.editor.cursor_offset()));
        cx.notify();
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.editor
            .select_to(self.editor.next_boundary(self.editor.cursor_offset()));
        cx.notify();
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.select_all();
        cx.notify();
    }

    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.home();
        cx.notify();
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.end();
        cx.notify();
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_handle.focus(window, cx);
        let offset = self.index_for_mouse_position(event.position);
        if event.modifiers.shift {
            self.editor.select_to(offset);
        } else {
            self.editor.move_to(offset);
        }
        cx.notify();
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.editor.content.is_empty() {
            return 0;
        }
        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return self.editor.content.len();
        };
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.editor.content.len();
        }
        line.closest_index_for_x(position.x - bounds.left())
    }
}

impl Render for BloomGpuiView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = f32::from(window.viewport_size().width);
        let layout = LayoutMode::for_width(width);
        let p = palette(self.theme);
        let title = window_title(
            self.show_home,
            self.state.send.in_new_chat(),
            self.state.model.visible_title.as_deref(),
        );
        window.set_window_title(&title);
        let toggle = cx.listener(Self::toggle_theme);

        let rail = self.render_rail(&p, layout, toggle, cx);
        let pane = if self.show_home {
            self.render_home(&p, layout, window, cx).into_any_element()
        } else if self.state.send.in_new_chat() {
            self.render_new_chat(&p, layout, window, cx)
                .into_any_element()
        } else {
            self.render_transcript(&p, layout, window, cx)
                .into_any_element()
        };
        let root = div()
            .id("bloom-root")
            .accessibility_id("bloom.root")
            .role(Role::Application)
            .aria_label("Bloom")
            .relative()
            .flex()
            .size_full()
            .overflow_hidden()
            .bg(rgb(p.window_bg))
            .text_color(rgb(p.text))
            .child(render_thread_background(
                &p,
                self.custom_background.as_deref(),
            ))
            .on_action(cx.listener(Self::toggle_home_action))
            .on_action(cx.listener(Self::recover_action))
            .on_drop::<ExternalPaths>(cx.listener(Self::background_dropped));

        if layout.is_mobile() {
            root.flex_col().child(rail).child(pane)
        } else {
            root.flex_row().child(rail).child(pane)
        }
    }
}

fn render_thread_background(p: &Palette, custom_background: Option<&Path>) -> impl IntoElement {
    let overlay_top = if custom_background.is_some() {
        let alpha = (p.background_overlay_top & 0xff).max(0xa0) as u8;
        rgba(rgba_with_alpha(p.background_overlay_top, alpha))
    } else {
        rgba(p.background_overlay_top)
    };
    let mut background = div()
        .absolute()
        .inset_0()
        .overflow_hidden()
        .child(div().absolute().inset_0().bg(linear_gradient(
            155.0,
            linear_color_stop(rgba(p.sky_top), 0.0),
            linear_color_stop(rgba(p.sky_bottom), 1.0),
        )))
        .child(
            div()
                .absolute()
                .top(px(70.))
                .right(px(300.))
                .w(px(340.))
                .h(px(340.))
                .rounded_full()
                .bg(rgba(rgba_with_alpha(p.moon, 0x20))),
        )
        .child(
            div()
                .absolute()
                .top(px(175.))
                .right(px(425.))
                .size(px(96.))
                .rounded_full()
                .bg(rgba(rgba_with_alpha(p.moon, 0x8a))),
        )
        .child(
            div()
                .absolute()
                .top(px(235.))
                .right(px(40.))
                .w(px(640.))
                .h(px(230.))
                .rounded_full()
                .border_t_1()
                .border_color(rgba(p.arc)),
        )
        .child(
            div()
                .absolute()
                .top(px(265.))
                .right(px(90.))
                .w(px(540.))
                .h(px(210.))
                .rounded_full()
                .border_t_1()
                .border_color(rgba(p.arc)),
        )
        .child(
            div()
                .absolute()
                .bottom(px(-130.))
                .left(px(-220.))
                .right(px(-220.))
                .h(px(360.))
                .rounded_full()
                .bg(rgba(p.ridge_far)),
        )
        .child(
            div()
                .absolute()
                .bottom(px(-210.))
                .left(px(100.))
                .right(px(-120.))
                .h(px(380.))
                .rounded_full()
                .bg(rgba(p.ridge_mid)),
        )
        .child(
            div()
                .absolute()
                .bottom(px(-280.))
                .left(px(-160.))
                .right(px(150.))
                .h(px(400.))
                .rounded_full()
                .bg(rgba(p.ridge_near)),
        );
    if let Some(path) = custom_background {
        background = background.child(
            img(path.to_path_buf())
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(ObjectFit::Cover),
        );
    }
    background.child(div().absolute().inset_0().bg(linear_gradient(
        180.0,
        linear_color_stop(overlay_top, 0.0),
        linear_color_stop(rgba(p.background_overlay_bottom), 1.0),
    )))
}

fn normalize_background_extension(extension: &str) -> Option<&'static str> {
    Img::extensions()
        .iter()
        .copied()
        .find(|supported| supported.eq_ignore_ascii_case(extension))
}

fn supported_background_extension(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?;
    normalize_background_extension(extension)
}

fn dropped_background_path(paths: &[PathBuf]) -> Result<&Path, &'static str> {
    match paths {
        [path] => Ok(path.as_path()),
        _ => Err("Drop a single image file."),
    }
}

fn validate_background_path(path: &Path) -> Result<PathBuf, BackgroundPathError> {
    let metadata = fs::metadata(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            BackgroundPathError::Missing
        } else {
            BackgroundPathError::Unreadable
        }
    })?;
    if !metadata.is_file() {
        return Err(BackgroundPathError::NotFile);
    }
    if supported_background_extension(path).is_none() {
        return Err(BackgroundPathError::UnsupportedFormat);
    }
    fs::File::open(path).map_err(|_| BackgroundPathError::Unreadable)?;
    Ok(path.to_path_buf())
}

fn bounded_status_text(text: &str) -> String {
    bounded_text(text, MAX_BACKGROUND_STATUS_CHARS)
}

fn bounded_background_label(path: &Path, max_chars: usize) -> String {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy())
        .unwrap_or_default();
    let label = bounded_text(&name, max_chars);
    if label.is_empty() {
        "image".to_string()
    } else {
        label
    }
}

fn bounded_text(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let sanitized: String = text
        .trim()
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect();
    if sanitized.chars().count() <= max_chars {
        return sanitized;
    }
    let mut shortened: String = sanitized.chars().take(max_chars).collect();
    shortened.push_str("...");
    shortened
}

fn chooser_outcome_from_output(
    success: bool,
    code: Option<i32>,
    stdout: &[u8],
) -> BackgroundChooserOutcome {
    if success {
        let selected = String::from_utf8_lossy(stdout).trim().to_string();
        if selected.is_empty() {
            BackgroundChooserOutcome::Cancelled
        } else {
            BackgroundChooserOutcome::Selected(PathBuf::from(selected))
        }
    } else if code == Some(1) {
        BackgroundChooserOutcome::Cancelled
    } else {
        BackgroundChooserOutcome::Failed
    }
}

#[cfg(target_os = "linux")]
fn run_chooser_command(program: &str, args: &[&str]) -> BackgroundChooserOutcome {
    match std::process::Command::new(program).args(args).output() {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            BackgroundChooserOutcome::Unavailable
        }
        Err(_) => BackgroundChooserOutcome::Failed,
        Ok(output) => chooser_outcome_from_output(
            output.status.success(),
            output.status.code(),
            &output.stdout,
        ),
    }
}

fn run_background_chooser_with(
    mut run: impl FnMut(&str, &[&str]) -> BackgroundChooserOutcome,
) -> BackgroundChooserOutcome {
    let zenity = run(
        "zenity",
        &["--file-selection", "--title=Choose a background image"],
    );
    match zenity {
        BackgroundChooserOutcome::Selected(_) | BackgroundChooserOutcome::Cancelled => {
            return zenity;
        }
        BackgroundChooserOutcome::Unavailable | BackgroundChooserOutcome::Failed => {}
    }
    match run("kdialog", &["--getopenfilename", "."]) {
        BackgroundChooserOutcome::Unavailable => zenity,
        outcome => outcome,
    }
}

#[cfg(target_os = "linux")]
fn run_background_chooser() -> BackgroundChooserOutcome {
    run_background_chooser_with(run_chooser_command)
}

#[cfg(not(target_os = "linux"))]
fn run_background_chooser() -> BackgroundChooserOutcome {
    BackgroundChooserOutcome::Unavailable
}

impl BloomGpuiView {
    fn render_rail(
        &self,
        p: &Palette,
        layout: LayoutMode,
        toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mobile = layout.is_mobile();
        let conversation_count = self.state.model.conversations.len();
        let status_line = format!(
            "{} chats · {} · {}",
            conversation_count,
            self.state.model.connection.label(),
            if self.state.send.read_only() {
                "read-only"
            } else {
                "synthetic safety"
            }
        );

        let empty_label = if self.state.model.loading {
            "Loading conversations..."
        } else {
            "No conversations"
        };
        let rows = if mobile {
            let mut sections = div()
                .id("conversation-sections")
                .role(Role::Group)
                .aria_label("Conversation sections")
                .flex()
                .flex_col()
                .w_full();
            if conversation_count == 0 {
                sections = sections.child(
                    div()
                        .id("conversation-empty")
                        .role(Role::Label)
                        .aria_label(empty_label)
                        .px_3()
                        .py_2()
                        .text_size(px(12.))
                        .text_color(rgb(p.muted))
                        .child(empty_label),
                );
            } else {
                for category in ConversationCategory::ALL {
                    let entries = section_entries(&self.state.model.conversations, category);
                    let expanded = self.section_expanded(category, layout);
                    let on_toggle = cx.listener(
                        move |this: &mut Self,
                              _: &ClickEvent,
                              _: &mut Window,
                              cx: &mut Context<Self>| {
                            this.toggle_section(category, layout, cx);
                        },
                    );
                    let on_a11y_toggle = a11y_click_handler(cx, move |this, _window, cx| {
                        this.toggle_section(category, layout, cx);
                    });
                    sections = sections.child(section_header(
                        category,
                        entries.len(),
                        expanded,
                        p,
                        true,
                        on_toggle,
                        on_a11y_toggle,
                    ));
                    if expanded {
                        let mut strip = div()
                            .id(("conversation-strip", category.index()))
                            .role(Role::List)
                            .aria_label(category.short_label())
                            .flex()
                            .flex_row()
                            .items_start()
                            .gap_2()
                            .px(px(12.))
                            .pb(px(8.))
                            .overflow_x_scroll();
                        if entries.is_empty() {
                            strip = strip.child(
                                div()
                                    .id(("section-empty", category.index() * 2 + 1))
                                    .role(Role::Label)
                                    .aria_label("No conversations")
                                    .flex_none()
                                    .py_1()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.muted))
                                    .child("No conversations"),
                            );
                        }
                        for (index, conversation) in entries {
                            let selected =
                                self.state.model.selected.as_ref() == Some(&conversation.id);
                            let id = conversation.id.clone();
                            let on_click = cx.listener(
                                move |this: &mut Self,
                                      _: &ClickEvent,
                                      _: &mut Window,
                                      cx: &mut Context<Self>| {
                                    this.select_conversation(id.clone(), cx);
                                },
                            );
                            let a11y_id = conversation.id.clone();
                            let on_a11y_click = a11y_click_handler(cx, move |this, _window, cx| {
                                this.select_conversation(a11y_id.clone(), cx);
                            });
                            strip = strip.child(conversation_row(
                                conversation,
                                index,
                                selected,
                                p,
                                true,
                                on_click,
                                on_a11y_click,
                            ));
                        }
                        sections = sections.child(strip);
                    }
                }
            }
            sections
        } else {
            let mut list = div()
                .id("conversation-list")
                .role(Role::List)
                .aria_label("Conversation list")
                .flex()
                .flex_col()
                .gap_1()
                .px(px(12.))
                .pb_2()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll();
            if conversation_count == 0 {
                list = list.child(
                    div()
                        .id("conversation-empty")
                        .role(Role::Label)
                        .aria_label(empty_label)
                        .px_3()
                        .py_2()
                        .text_size(px(12.))
                        .text_color(rgb(p.muted))
                        .child(empty_label),
                );
            } else {
                // Once conversations load, both honest domain sections are always
                // present, including empty ones with a zero count. Collapsing only
                // hides rows here: model order and selection never change.
                for category in ConversationCategory::ALL {
                    let entries = section_entries(&self.state.model.conversations, category);
                    let expanded = self.section_expanded(category, layout);
                    let on_toggle = cx.listener(
                        move |this: &mut Self,
                              _: &ClickEvent,
                              _: &mut Window,
                              cx: &mut Context<Self>| {
                            this.toggle_section(category, layout, cx);
                        },
                    );
                    let on_a11y_toggle = a11y_click_handler(cx, move |this, _window, cx| {
                        this.toggle_section(category, layout, cx);
                    });
                    list = list.child(section_header(
                        category,
                        entries.len(),
                        expanded,
                        p,
                        false,
                        on_toggle,
                        on_a11y_toggle,
                    ));
                    if expanded {
                        if entries.is_empty() {
                            list = list.child(
                                div()
                                    .id(("section-empty", category.index() * 2))
                                    .role(Role::Label)
                                    .aria_label("No conversations")
                                    .flex_none()
                                    .px_3()
                                    .py_1()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.muted))
                                    .child("No conversations"),
                            );
                        }
                        for (index, conversation) in entries {
                            let selected =
                                self.state.model.selected.as_ref() == Some(&conversation.id);
                            let id = conversation.id.clone();
                            let on_click = cx.listener(
                                move |this: &mut Self,
                                      _: &ClickEvent,
                                      _: &mut Window,
                                      cx: &mut Context<Self>| {
                                    this.select_conversation(id.clone(), cx);
                                },
                            );
                            let a11y_id = conversation.id.clone();
                            let on_a11y_click = a11y_click_handler(cx, move |this, _window, cx| {
                                this.select_conversation(a11y_id.clone(), cx);
                            });
                            list = list.child(conversation_row(
                                conversation,
                                index,
                                selected,
                                p,
                                false,
                                on_click,
                                on_a11y_click,
                            ));
                        }
                    }
                }
            }
            list
        };

        let theme_toggle = div()
            .id("theme-toggle")
            .accessibility_id("bloom.theme-toggle")
            .role(Role::Button)
            .aria_label(format!("Theme: {}. Switch theme", self.theme.label()))
            .aria_description("Cycles dark, light, and high contrast themes.")
            .px(px(8.))
            .py(px(5.))
            .rounded_md()
            .bg(rgb(p.button_bg))
            .border_1()
            .border_color(rgb(p.border))
            .text_size(px(11.))
            .line_height(px(14.))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(rgb(p.text))
            .cursor_pointer()
            .hover(|style| style.bg(rgba(p.hover_bg)))
            .on_click(toggle)
            .on_a11y_action(
                AccessibleAction::Click,
                a11y_click_handler(cx, |this, _window, cx| this.cycle_theme(cx)),
            )
            .child(self.theme.label());

        let home_control = div()
            .id("home-toggle")
            .accessibility_id("bloom.home")
            .role(Role::Button)
            .aria_label("Home")
            .aria_description("Show or hide the home and search view.")
            .aria_toggled(if self.show_home {
                Toggled::True
            } else {
                Toggled::False
            })
            .px(px(8.))
            .py(px(5.))
            .rounded_md()
            .bg(if self.show_home {
                rgba(p.selected_bg)
            } else {
                rgb(p.button_bg)
            })
            .border_1()
            .border_color(rgb(if self.show_home { p.accent } else { p.border }))
            .text_size(px(11.))
            .line_height(px(14.))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(rgb(if self.show_home { p.accent } else { p.text }))
            .cursor_pointer()
            .hover(|style| style.bg(rgba(p.hover_bg)))
            .on_click(cx.listener(Self::home_clicked))
            .on_a11y_action(
                AccessibleAction::Click,
                a11y_click_handler(cx, |this, window, cx| this.toggle_home(window, cx)),
            )
            .child("Home");

        let new_chat_active = self.state.send.in_new_chat();
        let new_chat_control = div()
            .id("new-chat")
            .accessibility_id("bloom.new-chat")
            .role(Role::Button)
            .aria_label("New chat")
            .aria_description("Start a new conversation from a recipient address.")
            .aria_toggled(if new_chat_active {
                Toggled::True
            } else {
                Toggled::False
            })
            .flex()
            .items_center()
            .justify_center()
            .px(px(8.))
            .py(px(4.))
            .rounded_md()
            .bg(if new_chat_active {
                rgba(p.selected_bg)
            } else {
                rgb(p.button_bg)
            })
            .border_1()
            .border_color(rgb(if new_chat_active { p.accent } else { p.border }))
            .text_size(px(14.))
            .line_height(px(16.))
            .text_color(rgb(if new_chat_active { p.accent } else { p.text }))
            .cursor_pointer()
            .hover(|style| style.bg(rgba(p.hover_bg)))
            .on_click(cx.listener(Self::new_chat_clicked))
            .on_a11y_action(
                AccessibleAction::Click,
                a11y_click_handler(cx, |this, window, cx| this.begin_new_chat(window, cx)),
            )
            .child("+");

        let search_control = div()
            .id("rail-search")
            .accessibility_id("bloom.search")
            .role(Role::Button)
            .aria_label("Search")
            .aria_description("Open home search. Shortcut Ctrl K.")
            .aria_keyshortcuts("Ctrl+K")
            .aria_toggled(if self.show_home {
                Toggled::True
            } else {
                Toggled::False
            })
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .w_full()
            .px(px(10.))
            .py(px(7.))
            .rounded_lg()
            .bg(rgb(p.input_bg))
            .border_1()
            .border_color(rgb(p.border))
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(rgb(p.muted))
            .cursor_pointer()
            .hover(|style| style.bg(rgba(p.hover_bg)))
            .on_click(cx.listener(Self::search_clicked))
            .on_a11y_action(
                AccessibleAction::Click,
                a11y_click_handler(cx, |this, window, cx| this.activate_search(window, cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .child("⌕")
                    .child("Search"),
            )
            .child(
                div()
                    .font_family(MONO_FONT_FAMILY)
                    .text_size(px(10.))
                    .line_height(px(14.))
                    .text_color(rgb(p.subtle))
                    .child("Ctrl K"),
            );

        let background_label = if self.background_chooser_pending {
            "Choosing..."
        } else {
            "Background"
        };
        let background_control = div()
            .id("background-picker")
            .accessibility_id("bloom.background")
            .role(Role::Button)
            .aria_label(background_label)
            .aria_description(
                "Choose a background image. You can also drop one image file onto this window.",
            )
            .px(px(8.))
            .py(px(5.))
            .rounded_md()
            .bg(rgb(p.button_bg))
            .border_1()
            .border_color(rgb(p.border))
            .text_size(px(11.))
            .line_height(px(14.))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(rgb(if self.background_chooser_pending {
                p.muted
            } else {
                p.text
            }))
            .cursor_pointer()
            .hover(|style| style.bg(rgba(p.hover_bg)))
            .on_click(cx.listener(Self::background_clicked))
            .on_a11y_action(
                AccessibleAction::Click,
                a11y_click_handler(cx, |this, _window, cx| this.pick_background(cx)),
            )
            .child(background_label);
        let background_control = A11yState::new(
            background_control,
            self.background_chooser_pending,
            self.background_chooser_pending,
        );
        let mut background_controls = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .child(background_control);
        if self.custom_background.is_some() {
            background_controls = background_controls.child(
                div()
                    .id("background-reset")
                    .accessibility_id("bloom.background-reset")
                    .role(Role::Button)
                    .aria_label("Reset background")
                    .aria_description("Restore the original background.")
                    .px(px(8.))
                    .py(px(5.))
                    .rounded_md()
                    .bg(rgb(p.button_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .text_size(px(11.))
                    .line_height(px(14.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(p.text))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgba(p.hover_bg)))
                    .on_click(cx.listener(Self::reset_background_clicked))
                    .on_a11y_action(
                        AccessibleAction::Click,
                        a11y_click_handler(cx, |this, _window, cx| this.reset_background(cx)),
                    )
                    .child("Reset"),
            );
        }
        let mut background_section = div()
            .id("background-section")
            .role(Role::Group)
            .aria_label("Background")
            .flex()
            .flex_col()
            .gap_1()
            .child(background_controls);
        if let Some(status) = &self.background_status {
            background_section = background_section.child(
                div()
                    .id("background-status")
                    .role(if status.is_error {
                        Role::Alert
                    } else {
                        Role::Status
                    })
                    .aria_label(status.message.clone())
                    .font_family(MONO_FONT_FAMILY)
                    .text_size(px(10.))
                    .line_height(px(14.))
                    .line_clamp(2)
                    .text_color(rgb(if status.is_error { p.error } else { p.subtle }))
                    .child(status.message.clone()),
            );
        }

        let mut rail = div()
            .id("rail")
            .accessibility_id("bloom.rail")
            .role(Role::Navigation)
            .aria_label("Conversation sidebar")
            .flex()
            .flex_col()
            .flex_none()
            .bg(rgba(rgba_with_alpha(p.sidebar_bg, p.rail_alpha)));
        if mobile {
            rail = rail
                .w_full()
                .max_h(px(340.))
                .overflow_y_scroll()
                .border_b_1()
                .border_color(rgb(p.border))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px(px(12.))
                        .pt(px(10.))
                        .pb(px(4.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .min_w_0()
                                .child(
                                    div()
                                        .id("brand")
                                        .role(Role::Heading)
                                        .aria_level(1)
                                        .aria_label("Bloom")
                                        .text_size(px(13.))
                                        .line_height(px(16.))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .child("Bloom"),
                                )
                                .child(
                                    div()
                                        .id("rail-status")
                                        .role(Role::Status)
                                        .aria_label(status_line.clone())
                                        .font_family(MONO_FONT_FAMILY)
                                        .text_size(px(10.))
                                        .line_height(px(14.))
                                        .text_color(rgb(p.subtle))
                                        .truncate()
                                        .child(status_line),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .flex_none()
                                .child(home_control)
                                .child(new_chat_control)
                                .child(theme_toggle),
                        ),
                )
                .child(div().px(px(12.)).pb_2().child(search_control))
                .child(div().px(px(12.)).pb_2().child(background_section))
                .child(
                    div()
                        .id("chats-heading")
                        .role(Role::Label)
                        .aria_label("Your chats")
                        .px(px(18.))
                        .pb(px(4.))
                        .font_family(MONO_FONT_FAMILY)
                        .text_size(px(10.))
                        .line_height(px(14.))
                        .text_color(rgb(p.muted))
                        .child("YOUR CHATS"),
                );
        } else {
            rail = rail
                .w(px(layout.rail_width()))
                .h_full()
                .border_r_1()
                .border_color(rgb(p.border))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .px(px(12.))
                        .pt(px(17.))
                        .pb(px(12.))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .px(px(6.))
                                .child(
                                    div()
                                        .id("brand")
                                        .role(Role::Heading)
                                        .aria_level(1)
                                        .aria_label("Bloom")
                                        .text_size(px(13.))
                                        .line_height(px(16.))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .child("Bloom"),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_1()
                                        .flex_none()
                                        .child(home_control)
                                        .child(new_chat_control)
                                        .child(theme_toggle),
                                ),
                        )
                        .child(
                            div()
                                .id("rail-status")
                                .role(Role::Status)
                                .aria_label(status_line.clone())
                                .px(px(6.))
                                .font_family(MONO_FONT_FAMILY)
                                .text_size(px(10.))
                                .line_height(px(14.))
                                .text_color(rgb(p.subtle))
                                .truncate()
                                .child(status_line),
                        )
                        .child(search_control)
                        .child(background_section),
                )
                .child(
                    div()
                        .id("chats-heading")
                        .role(Role::Label)
                        .aria_label("Your chats")
                        .px(px(20.))
                        .pb_1()
                        .font_family(MONO_FONT_FAMILY)
                        .text_size(px(10.))
                        .line_height(px(14.))
                        .text_color(rgb(p.muted))
                        .child("YOUR CHATS"),
                );
        }
        rail = rail.child(rows);
        if !mobile {
            rail = rail.child(
                div()
                    .id("rail-footer")
                    .role(Role::Label)
                    .aria_label("Explicit socket. Send gated by readiness.")
                    .px(px(16.))
                    .py(px(12.))
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .font_family(MONO_FONT_FAMILY)
                    .text_size(px(10.))
                    .line_height(px(14.))
                    .text_color(rgb(p.subtle))
                    .child("Explicit socket · send gated by readiness"),
            );
        }
        rail
    }

    fn render_transcript(
        &mut self,
        p: &Palette,
        layout: LayoutMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let message_count = self.state.model.transcript.len();
        let fingerprint = transcript_fingerprint(&self.state.model.transcript);
        if fingerprint != self.transcript_fingerprint {
            self.transcript_fingerprint = fingerprint;
            self.list_state.reset(message_count);
        }

        let mobile = layout.is_mobile();
        let title = self
            .state
            .model
            .visible_title
            .clone()
            .unwrap_or_else(|| "Bloom".to_string());
        let participant_count = self
            .state
            .model
            .selected
            .as_ref()
            .and_then(|selected| {
                self.state
                    .model
                    .conversations
                    .iter()
                    .find(|conversation| &conversation.id == selected)
            })
            .map(|conversation| conversation.participant_count)
            .unwrap_or(0);
        let participant_label = format!(
            "{} participant{}",
            participant_count,
            if participant_count == 1 { "" } else { "s" }
        );
        let message_label = format!(
            "{} message{}",
            message_count,
            if message_count == 1 { "" } else { "s" }
        );
        let horizontal_pad = if mobile { px(16.) } else { px(24.) };
        let status_lines = composer_status_lines(&self.state.send, p);
        let hint = composer_hint(self.state.send.new_chat_prompt().as_ref());
        let composer_reserve = px(composer_overlay_reserve(
            layout,
            f32::from(window.viewport_size().width),
            &status_lines,
            hint,
        ));

        let mut header_text = div().flex().flex_col().gap_0p5().min_w_0().flex_1().child(
            div()
                .id("thread-title")
                .role(Role::Heading)
                .aria_level(1)
                .aria_label(title.clone())
                .text_size(px(14.))
                .line_height(px(18.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .truncate()
                .child(title.clone()),
        );
        if let Some(error) = &self.state.model.error {
            header_text = header_text.child(
                div()
                    .id("thread-error")
                    .role(Role::Alert)
                    .aria_label(error.clone())
                    .text_size(px(11.))
                    .line_height(px(15.))
                    .text_color(rgb(p.error))
                    .truncate()
                    .child(error.clone()),
            );
        }
        let mut header_row = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .w_full()
            .max_w(px(THREAD_MAX_WIDTH))
            .child(header_text);
        if show_thread_metadata(mobile) {
            header_row = header_row.child(
                div()
                    .id("thread-meta")
                    .role(Role::Label)
                    .aria_label(format!("{participant_label} · {message_label}"))
                    .flex_none()
                    .font_family(MONO_FONT_FAMILY)
                    .text_size(px(11.))
                    .line_height(px(15.))
                    .text_color(rgb(p.muted))
                    .child(format!("{participant_label} · {message_label}")),
            );
        }
        let header = div()
            .id("thread-header")
            .role(Role::Region)
            .aria_label("Conversation header")
            .flex()
            .flex_none()
            .justify_center()
            .w_full()
            .px(horizontal_pad)
            .pt(if mobile { px(12.) } else { px(18.) })
            .pb_2()
            .child(header_row);

        let body = if message_count == 0 {
            let message = if self.state.model.error.is_some() {
                "No transcript loaded."
            } else if self.state.model.loading {
                "Loading conversation..."
            } else if self.state.model.selected.is_some() {
                "No messages in this conversation."
            } else {
                "Select a conversation to read its transcript."
            };
            div()
                .id("transcript-empty")
                .role(Role::Status)
                .aria_label(message)
                .flex()
                .flex_1()
                .min_h_0()
                .items_center()
                .justify_center()
                .px(horizontal_pad)
                .pb(composer_reserve)
                .text_size(px(13.))
                .line_height(px(18.))
                .text_color(rgb(p.muted))
                .child(message)
                .into_any_element()
        } else {
            let entity = cx.entity();
            let item_palette = *p;
            let transcript_list = list(self.list_state.clone(), move |index, _window, app| {
                let message = entity.read(app).state.model.transcript[index].clone();
                message_row(&message, index, message_count, &item_palette).into_any_element()
            })
            .size_full();
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .justify_center()
                .w_full()
                .px(horizontal_pad)
                .pb(composer_reserve)
                .child(
                    div()
                        .id("transcript-list")
                        .role(Role::List)
                        .aria_label(format!("Transcript, {message_label}"))
                        .w_full()
                        .max_w(px(THREAD_MAX_WIDTH))
                        .h_full()
                        .child(transcript_list),
                )
                .into_any_element()
        };

        div()
            .id("thread-pane")
            .role(Role::Main)
            .aria_label(format!("Conversation: {title}"))
            .relative()
            .overflow_hidden()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .child(header)
            .child(body)
            .child(self.render_composer(p, layout, window, cx))
    }

    fn render_home(
        &self,
        p: &Palette,
        layout: LayoutMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mobile = layout.is_mobile();
        let trimmed = self.search_query.trim();
        let has_query = !trimmed.is_empty();
        let matches: Vec<(ConversationId, String, String)> =
            matching_conversations(&self.state.model.conversations, &self.search_query)
                .into_iter()
                .map(|conversation| {
                    (
                        conversation.id.clone(),
                        conversation.title.clone(),
                        search_result_subtitle(conversation),
                    )
                })
                .collect();
        let match_count = matches.len();
        let selected_index = selected_result_index(self.search_selected, match_count).unwrap_or(0);
        let focused = self.focus_handle.is_focused(window);
        let horizontal_pad = if mobile { px(16.) } else { px(30.) };
        let vertical_pad = if mobile { px(12.) } else { px(30.) };

        let search_display_text =
            text_field_display_text(&self.editor.content, search_placeholder());
        let search_empty = self.editor.content.is_empty();
        let search_field = div()
            .id("home-search")
            .accessibility_id("bloom.home-search")
            .role(input_a11y_role(true))
            .aria_label(input_a11y_label(true, None))
            .aria_description(
                "Search loaded conversation titles and previews. Enter opens the selected result; Escape clears the query.",
            )
            .aria_value(self.editor.content.clone())
            .aria_placeholder(input_placeholder(true, None))
            .aria_keyshortcuts("Ctrl+K")
            .tab_stop(true)
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .w_full()
            .px(px(14.))
            .py(px(10.))
            .rounded_2xl()
            .bg(rgb(p.composer_bg))
            .key_context("Search")
            .track_focus(&self.focus_handle)
            .on_a11y_action(
                AccessibleAction::Focus,
                a11y_click_handler(cx, |this, window, cx| {
                    this.focus_handle.focus(window, cx);
                    cx.notify();
                }),
            )
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::search_submit))
            .on_action(cx.listener(Self::search_escape))
            .on_action(cx.listener(Self::search_up))
            .on_action(cx.listener(Self::search_down))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .child(div().text_color(rgb(p.muted)).child("⌕"))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(24.))
                    .text_size(px(14.))
                    .line_height(px(22.))
                    .child(TextElement {
                        input: cx.entity(),
                        field: TextField::Search,
                        display_text: search_display_text,
                        empty: search_empty,
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .font_family(MONO_FONT_FAMILY)
                    .text_size(px(11.))
                    .line_height(px(15.))
                    .text_color(rgb(p.subtle))
                    .child("↵"),
            );

        let search = div().w_full().max_w(px(THREAD_MAX_WIDTH)).child(
            div()
                .w_full()
                .rounded_2xl()
                .p(px(1.))
                .bg(linear_gradient(
                    120.0,
                    linear_color_stop(rgba(p.field_gradient_start), 0.0),
                    linear_color_stop(rgba(p.field_gradient_end), 1.0),
                ))
                .shadow(surface_shadow(p, focused))
                .child(search_field),
        );

        let mut results_area = div().w_full();
        if has_query {
            let results_label = format!(
                "Search results, {match_count} match{}",
                if match_count == 1 { "" } else { "es" }
            );
            let container = div()
                .id("search-results")
                .role(Role::List)
                .aria_label(results_label)
                .w_full()
                .mt_2()
                .p(px(5.))
                .rounded_xl()
                .bg(rgb(p.composer_bg))
                .border_1()
                .border_color(rgb(p.border))
                .shadow(surface_shadow(p, false));
            if match_count == 0 {
                let clear_click = cx.listener(Self::clear_search_clicked);
                results_area = results_area.child(
                    container
                        .flex()
                        .flex_col()
                        .gap_1()
                        .p_3()
                        .child(
                            div()
                                .id("search-empty")
                                .role(Role::Status)
                                .aria_label(empty_search_copy())
                                .text_size(px(12.))
                                .line_height(px(17.))
                                .text_color(rgb(p.subtle))
                                .child(empty_search_copy()),
                        )
                        .child(
                            div()
                                .id("clear-search")
                                .accessibility_id("bloom.clear-search")
                                .role(Role::Button)
                                .aria_label("Clear search")
                                .aria_description("Clear the current search query.")
                                .mt_1()
                                .px(px(6.))
                                .py(px(3.))
                                .rounded_md()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .text_color(rgb(p.accent))
                                .cursor_pointer()
                                .hover(|style| style.bg(rgba(p.hover_bg)))
                                .on_click(clear_click)
                                .on_a11y_action(
                                    AccessibleAction::Click,
                                    a11y_click_handler(cx, |this, window, cx| {
                                        this.clear_search(window, cx);
                                    }),
                                )
                                .child("Clear search"),
                        ),
                );
            } else {
                let mut list = container.flex().flex_col().gap_1();
                for (index, (id, title, subtitle)) in matches.into_iter().enumerate() {
                    let selected = index == selected_index;
                    let a11y_element_id = format!("bloom.search-result.{}", id.value());
                    let click_id = id.clone();
                    let on_click = cx.listener(
                        move |this: &mut Self,
                              _: &ClickEvent,
                              _: &mut Window,
                              cx: &mut Context<Self>| {
                            this.select_conversation(click_id.clone(), cx);
                        },
                    );
                    let a11y_id = id.clone();
                    let on_a11y_click = a11y_click_handler(cx, move |this, _window, cx| {
                        this.select_conversation(a11y_id.clone(), cx);
                    });
                    list = list.child(
                        div()
                            .id(("search-result", index))
                            .accessibility_id(a11y_element_id)
                            .role(Role::ListItem)
                            .aria_label(format!("{title}, {subtitle}"))
                            .aria_selected(selected)
                            .aria_position_in_set(index + 1)
                            .aria_size_of_set(match_count)
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .w_full()
                            .px_3()
                            .py_2()
                            .rounded_lg()
                            .border_l_2()
                            .border_color(if selected {
                                rgb(p.accent)
                            } else {
                                rgba(0x00000000)
                            })
                            .bg(if selected {
                                rgba(p.selected_bg)
                            } else {
                                rgba(0x00000000)
                            })
                            .cursor_pointer()
                            .hover(move |style| {
                                style.bg(rgba(if selected { p.selected_bg } else { p.hover_bg }))
                            })
                            .on_click(on_click)
                            .on_a11y_action(AccessibleAction::Click, on_a11y_click)
                            .child(
                                div()
                                    .w_full()
                                    .truncate()
                                    .text_size(px(14.))
                                    .line_height(px(18.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.text))
                                    .child(title),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .truncate()
                                    .text_size(px(11.))
                                    .line_height(px(15.))
                                    .text_color(rgb(p.muted))
                                    .child(subtitle),
                            ),
                    );
                }
                results_area = results_area.child(list);
            }
        }

        let hint = if !has_query {
            "Search titles and recent previews · Ctrl+K toggles home".to_string()
        } else if match_count == 0 {
            "Esc clears the query".to_string()
        } else {
            "Enter opens the selected result · Up/Down moves · Esc clears the query".to_string()
        };

        let (heading_size, heading_line) = home_heading_metrics(mobile);
        let copy = div()
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(THREAD_MAX_WIDTH))
            .mt(px(home_copy_top_offset(mobile)))
            .gap_2()
            .child(
                div()
                    .id("home-eyebrow")
                    .role(Role::Label)
                    .aria_label("A QUIETER PLACE TO CATCH UP")
                    .font_family(MONO_FONT_FAMILY)
                    .text_size(px(TYPE_EYEBROW_PX))
                    .line_height(px(15.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(p.accent))
                    .child("A QUIETER PLACE TO CATCH UP"),
            )
            .child(
                div()
                    .id("home-heading")
                    .role(Role::Heading)
                    .aria_level(1)
                    .aria_label("Where would you like to pick up?")
                    .flex()
                    .flex_col()
                    .text_size(px(heading_size))
                    .line_height(px(heading_line))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text))
                    .child("Where would you like")
                    .child("to pick up?"),
            )
            .child(
                div()
                    .id("home-subtitle")
                    .role(Role::Label)
                    .aria_label("Search across your conversations.")
                    .text_size(px(15.))
                    .line_height(px(22.))
                    .text_color(rgb(p.subtle))
                    .child("Search across your conversations."),
            )
            .child(
                div()
                    .id("home-search-scope")
                    .role(Role::Label)
                    .aria_label("Search is local to loaded titles and previews. New chat starts from a recipient address.")
                    .text_size(px(11.))
                    .line_height(px(16.))
                    .text_color(rgb(p.muted))
                    .child("Search is local to loaded titles and previews. New chat starts from a recipient address."),
            )
            .child(div().pt_2().child(search))
            .child(results_area)
            .child(
                div()
                    .id("home-hint")
                    .role(Role::Label)
                    .aria_label(hint.clone())
                    .font_family(MONO_FONT_FAMILY)
                    .text_size(px(11.))
                    .line_height(px(15.))
                    .text_color(rgb(p.subtle))
                    .child(hint),
            );

        div()
            .id("home-pane")
            .role(Role::Main)
            .aria_label("Home and search")
            .relative()
            .overflow_hidden()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .items_center()
                    .justify_center()
                    .w_full()
                    .px(horizontal_pad)
                    .py(vertical_pad)
                    .child(copy),
            )
    }

    fn render_new_chat(
        &self,
        p: &Palette,
        layout: LayoutMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mobile = layout.is_mobile();
        let horizontal_pad = if mobile { px(16.) } else { px(24.) };
        let vertical_pad = if mobile { px(12.) } else { px(24.) };
        let status_lines = composer_status_lines(&self.state.send, p);
        let hint = composer_hint(self.state.send.new_chat_prompt().as_ref());
        let composer_reserve = px(composer_overlay_reserve(
            layout,
            f32::from(window.viewport_size().width),
            &status_lines,
            hint,
        ));
        let (step, copy) = match self.state.send.new_chat_prompt() {
            Some(NewChatPrompt::Recipient) => (
                "STEP 1 OF 2 · RECIPIENT",
                "Enter a recipient address. Nothing is created or sent until you add a message."
                    .to_string(),
            ),
            Some(NewChatPrompt::Body(address)) => (
                "STEP 2 OF 2 · MESSAGE",
                format!("Write the first message to {address}. Enter sends; Esc cancels."),
            ),
            None => (
                "NEW CONVERSATION",
                "Enter a recipient address, then a message.".to_string(),
            ),
        };
        let cancel_click = cx.listener(Self::cancel_new_chat_clicked);
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .w_full()
            .px(horizontal_pad)
            .pt(if mobile { px(12.) } else { px(18.) })
            .pb_2()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .id("new-chat-title")
                            .role(Role::Heading)
                            .aria_level(1)
                            .aria_label("New conversation")
                            .text_size(px(14.))
                            .line_height(px(18.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("New conversation"),
                    )
                    .child(
                        div()
                            .id("new-chat-step")
                            .role(Role::Label)
                            .aria_label(step)
                            .font_family(MONO_FONT_FAMILY)
                            .text_size(px(11.))
                            .line_height(px(15.))
                            .text_color(rgb(p.muted))
                            .truncate()
                            .child(step),
                    ),
            )
            .child(
                div()
                    .id("cancel-new-chat")
                    .accessibility_id("bloom.cancel-new-chat")
                    .role(Role::Button)
                    .aria_label("Cancel new conversation")
                    .aria_description("Cancel the new conversation and discard its scratch drafts.")
                    .flex_none()
                    .px(px(8.))
                    .py(px(5.))
                    .rounded_md()
                    .bg(rgb(p.button_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .text_size(px(11.))
                    .line_height(px(14.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(p.text))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgba(p.hover_bg)))
                    .on_click(cancel_click)
                    .on_a11y_action(
                        AccessibleAction::Click,
                        a11y_click_handler(cx, |this, window, cx| {
                            this.cancel_new_chat(window, cx);
                        }),
                    )
                    .child("Cancel"),
            );
        let body = div()
            .flex()
            .flex_1()
            .min_h_0()
            .items_center()
            .justify_center()
            .px(horizontal_pad)
            .pt(vertical_pad)
            .pb(composer_reserve)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .w_full()
                    .max_w(px(THREAD_MAX_WIDTH))
                    .child(
                        div()
                            .id("new-chat-body-step")
                            .role(Role::Label)
                            .aria_label(step)
                            .font_family(MONO_FONT_FAMILY)
                            .text_size(px(TYPE_EYEBROW_PX))
                            .line_height(px(15.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(p.accent))
                            .child(step),
                    )
                    .child(
                        div()
                            .id("new-chat-heading")
                            .role(Role::Heading)
                            .aria_level(2)
                            .aria_label("Who are you writing to?")
                            .text_size(px(if mobile { 24. } else { 32. }))
                            .line_height(px(if mobile { 28. } else { 38. }))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Who are you writing to?"),
                    )
                    .child(
                        div()
                            .id("new-chat-copy")
                            .role(Role::Label)
                            .aria_label(copy.clone())
                            .text_size(px(15.))
                            .line_height(px(22.))
                            .text_color(rgb(p.subtle))
                            .child(copy),
                    ),
            );
        div()
            .id("new-chat-pane")
            .role(Role::Main)
            .aria_label("New conversation")
            .relative()
            .overflow_hidden()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .child(header)
            .child(body)
            .child(self.render_composer(p, layout, window, cx))
    }

    fn render_composer(
        &self,
        p: &Palette,
        layout: LayoutMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let send = &self.state.send;
        let status_lines = composer_status_lines(send, p);
        let status_a11y = status_lines_a11y_label(&status_lines);
        let status_role =
            composer_status_role(send.error().is_some(), send.active_draft_uncertain());
        let prompt = send.new_chat_prompt();
        let draft_empty = send.active_draft().trim().is_empty();
        let sending = send.pending_send_attempt().is_some();
        let send_enabled = !draft_empty && !sending;
        let send_uncertain = send.active_draft_uncertain();
        let send_label = send_button_label(prompt.as_ref(), sending);
        let send_description =
            send_button_description(prompt.as_ref(), sending, draft_empty, send_uncertain);
        let send_icon = if sending {
            ""
        } else if matches!(prompt, Some(NewChatPrompt::Recipient)) {
            "›"
        } else {
            "↵"
        };
        let send_click = cx.listener(Self::submit_clicked);
        let recover_click = cx.listener(Self::recover_clicked);
        let focused = self.focus_handle.is_focused(window);
        let composer_placeholder_text = input_placeholder(false, prompt.as_ref());
        let composer_display_text =
            text_field_display_text(&self.editor.content, composer_placeholder_text);
        let composer_empty = self.editor.content.is_empty();
        let can_recover_now = send.can_recover_deferred_now();

        let mut status = div()
            .id("composer-status")
            .role(status_role)
            .aria_label(status_a11y)
            .flex()
            .flex_col()
            .gap_0p5()
            .w_full();
        for (line, color) in status_lines {
            status = status.child(
                div()
                    .font_family(MONO_FONT_FAMILY)
                    .text_size(px(11.))
                    .line_height(px(15.))
                    .text_color(rgb(color))
                    .child(line),
            );
        }

        let mut composer = div()
            .id("composer")
            .accessibility_id("bloom.composer")
            .role(Role::Group)
            .aria_label("Message composer")
            .flex()
            .flex_row()
            .items_end()
            .gap_2()
            .px(if layout.is_mobile() { px(12.) } else { px(15.) })
            .py(px(9.))
            .rounded_2xl()
            .bg(rgb(p.composer_bg))
            .key_context("Composer")
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::submit_action))
            .on_action(cx.listener(Self::cancel_new_chat_action))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down));
        if let Some(prompt) = &prompt {
            let label = match prompt {
                NewChatPrompt::Recipient => "To".to_string(),
                NewChatPrompt::Body(address) => format!("To: {address}"),
            };
            composer = composer.child(
                div()
                    .id("composer-recipient")
                    .role(Role::Label)
                    .aria_label(label.clone())
                    .flex_none()
                    .max_w(px(if layout.is_mobile() { 96. } else { 180. }))
                    .truncate()
                    .font_family(MONO_FONT_FAMILY)
                    .text_size(px(11.))
                    .line_height(px(15.))
                    .text_color(rgb(p.muted))
                    .child(label),
            );
        }
        composer = composer.child(
            div()
                .id("composer-input")
                .accessibility_id("bloom.composer-input")
                .role(input_a11y_role(false))
                .aria_label(input_a11y_label(false, prompt.as_ref()))
                .aria_description(composer_hint(prompt.as_ref()))
                .aria_value(self.editor.content.clone())
                .aria_placeholder(composer_placeholder_text)
                .tab_stop(true)
                .track_focus(&self.focus_handle)
                .on_a11y_action(
                    AccessibleAction::Focus,
                    a11y_click_handler(cx, |this, window, cx| {
                        this.focus_handle.focus(window, cx);
                        cx.notify();
                    }),
                )
                .flex_1()
                .min_w_0()
                .h(px(24.))
                .text_size(px(TYPE_MESSAGE_PX))
                .line_height(px(22.))
                .child(TextElement {
                    input: cx.entity(),
                    field: TextField::Composer,
                    display_text: composer_display_text,
                    empty: composer_empty,
                }),
        );

        if send.deferred_front().is_some() {
            let recover_button = div()
                .id("recover-button")
                .accessibility_id("bloom.recover-draft")
                .role(Role::Button)
                .aria_label("Recover draft")
                .aria_description(recover_button_description(can_recover_now))
                .flex_none()
                .px(px(10.))
                .py(px(5.))
                .rounded_full()
                .bg(rgb(p.button_bg))
                .border_1()
                .border_color(rgb(p.border))
                .text_size(px(11.))
                .line_height(px(14.))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(rgb(if can_recover_now { p.accent } else { p.muted }))
                .cursor_pointer()
                .hover(|style| style.bg(rgba(p.hover_bg)))
                .on_click(recover_click)
                .on_a11y_action(
                    AccessibleAction::Click,
                    a11y_click_handler(cx, move |this, _window, cx| {
                        if can_recover_now {
                            this.recover_current(cx);
                        }
                    }),
                )
                .child("Recover draft");
            composer = composer.child(A11yState::new(recover_button, !can_recover_now, false));
        }
        let mut send_button = div()
            .id("send-button")
            .accessibility_id("bloom.send")
            .role(Role::Button)
            .aria_label(send_label)
            .aria_description(send_description)
            .aria_keyshortcuts("Enter")
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .flex_none()
            .gap_1()
            .px(px(10.))
            .py(px(5.))
            .rounded_full()
            .bg(rgb(if send_enabled { p.accent } else { p.button_bg }))
            .border_1()
            .border_color(rgb(if send_enabled { p.accent } else { p.border }))
            .text_size(px(11.))
            .line_height(px(14.))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(rgb(if send_enabled { p.accent_text } else { p.muted }))
            .cursor_pointer()
            .on_click(send_click)
            .on_a11y_action(
                AccessibleAction::Click,
                a11y_click_handler(cx, move |this, _window, cx| {
                    if send_enabled {
                        this.submit_current(cx);
                    }
                }),
            );
        if !send_icon.is_empty() {
            send_button = send_button.child(
                div()
                    .text_size(px(12.))
                    .line_height(px(14.))
                    .child(send_icon),
            );
        }
        send_button = send_button.child(div().child(send_label));
        composer = composer.child(A11yState::new(send_button, !send_enabled, sending));

        let composer_surface = div()
            .w_full()
            .rounded_2xl()
            .p(px(1.))
            .bg(linear_gradient(
                115.0,
                linear_color_stop(rgba(p.field_gradient_start), 0.0),
                linear_color_stop(rgba(p.field_gradient_end), 1.0),
            ))
            .shadow(surface_shadow(p, focused))
            .child(composer);

        let hint = composer_hint(prompt.as_ref());
        let footer = div()
            .flex()
            .flex_col()
            .gap_1()
            .w_full()
            .px(px(12.))
            .py(px(7.))
            .rounded_xl()
            .bg(rgba(rgba_with_alpha(p.composer_bg, p.rail_alpha)))
            .child(status)
            .child(
                div()
                    .id("composer-hint")
                    .role(Role::Label)
                    .aria_label(hint)
                    .font_family(MONO_FONT_FAMILY)
                    .text_size(px(10.))
                    .line_height(px(14.))
                    .text_color(rgb(p.subtle))
                    .child(hint),
            );

        let horizontal_pad = if layout.is_mobile() { px(16.) } else { px(24.) };
        let bottom_pad = if layout.is_mobile() { px(14.) } else { px(18.) };

        div()
            .absolute()
            .left(px(0.))
            .right(px(0.))
            .bottom(px(0.))
            .flex()
            .justify_center()
            .w_full()
            .px(horizontal_pad)
            .pt(px(4.))
            .pb(bottom_pad)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .w_full()
                    .max_w(px(THREAD_MAX_WIDTH))
                    .child(composer_surface)
                    .child(footer),
            )
    }
}

fn editor_target_text(show_home: bool, search_query: &str, draft: &str) -> String {
    if show_home {
        search_query.to_string()
    } else {
        draft.to_string()
    }
}

fn matching_conversations<'a>(
    conversations: &'a [ConversationItem],
    query: &str,
) -> Vec<&'a ConversationItem> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    conversations
        .iter()
        .filter(|conversation| {
            conversation.title.to_lowercase().contains(&query)
                || conversation.preview.to_lowercase().contains(&query)
        })
        .collect()
}

fn search_result_subtitle(conversation: &ConversationItem) -> String {
    if conversation.preview.trim().is_empty() {
        conversation.kind.short_label().to_string()
    } else {
        format!(
            "{} · {}",
            conversation.kind.short_label(),
            conversation.preview
        )
    }
}

fn section_entries(
    conversations: &[ConversationItem],
    category: ConversationCategory,
) -> Vec<(usize, &ConversationItem)> {
    conversations
        .iter()
        .enumerate()
        .filter(|(_, conversation)| conversation.kind == category)
        .collect()
}

fn section_header(
    category: ConversationCategory,
    count: usize,
    expanded: bool,
    p: &Palette,
    mobile: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_a11y_click: impl FnMut(Option<&gpui::accesskit::ActionData>, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let label = if mobile {
        category.short_label().to_uppercase()
    } else {
        category.section_label().to_uppercase()
    };
    let chevron = if expanded { "⌄" } else { "›" };
    let count_badge = div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .when(mobile, |this| {
            this.px(px(5.))
                .rounded_full()
                .border_1()
                .border_color(rgb(p.border))
        })
        .font_family(MONO_FONT_FAMILY)
        .text_size(px(TYPE_LABEL_PX))
        .line_height(px(14.))
        .text_color(rgb(p.subtle))
        .child(count.to_string());
    div()
        .id(("section-toggle", category.index() * 2 + usize::from(mobile)))
        .accessibility_id(format!("bloom.section.{}", category.index()))
        .role(Role::Button)
        .aria_label(section_a11y_label(category, mobile, count))
        .aria_expanded(expanded)
        .aria_description(format!("{label} section"))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .w_full()
        .px(if mobile { px(10.) } else { px(8.) })
        .py(px(5.))
        .rounded_md()
        .cursor_pointer()
        .hover(|style| style.bg(rgba(p.hover_bg)))
        .on_click(on_click)
        .on_a11y_action(AccessibleAction::Click, on_a11y_click)
        .child(
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .font_family(MONO_FONT_FAMILY)
                .text_size(px(TYPE_FOLDER_PX))
                .line_height(px(14.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(p.text))
                .child(label),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .flex_none()
                .child(count_badge)
                .child(
                    div()
                        .flex_none()
                        .text_size(px(TYPE_LABEL_PX))
                        .line_height(px(14.))
                        .text_color(rgb(p.subtle))
                        .child(chevron),
                ),
        )
}

fn selected_result_index(selected: usize, len: usize) -> Option<usize> {
    if len == 0 {
        None
    } else {
        Some(selected.min(len - 1))
    }
}

fn step_selection(current: usize, len: usize, delta: isize) -> usize {
    if len == 0 {
        return 0;
    }
    let current = current.min(len - 1) as isize;
    (current + delta).rem_euclid(len as isize) as usize
}

fn initials(title: &str) -> String {
    let words: Vec<&str> = title
        .split_whitespace()
        .filter(|word| word.chars().any(|ch| ch.is_alphanumeric()))
        .collect();
    let picked: Vec<char> = if words.len() >= 2 {
        words
            .iter()
            .filter_map(|word| word.chars().find(|ch| ch.is_alphanumeric()))
            .take(2)
            .collect()
    } else if let Some(word) = words.first() {
        word.chars()
            .filter(|ch| ch.is_alphanumeric())
            .take(2)
            .collect()
    } else {
        Vec::new()
    };
    if picked.is_empty() {
        "?".to_string()
    } else {
        picked
            .into_iter()
            .flat_map(|ch| ch.to_uppercase())
            .collect()
    }
}

fn conversation_row(
    conversation: &ConversationItem,
    index: usize,
    selected: bool,
    p: &Palette,
    mobile: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_a11y_click: impl FnMut(Option<&gpui::accesskit::ActionData>, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let mut row = div()
        .id(("conversation", index))
        .accessibility_id(format!("bloom.conversation.{}", conversation.id.value()))
        .role(Role::ListItem)
        .aria_label(conversation_a11y_label(conversation))
        .aria_description(conversation_a11y_description(conversation))
        .aria_selected(selected)
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .px(if mobile { px(7.) } else { px(9.) })
        .py(if mobile { px(7.) } else { px(9.) })
        .rounded_lg()
        .border_l_2()
        .border_color(if selected {
            rgb(p.accent)
        } else {
            rgba(0x00000000)
        })
        .bg(if selected {
            rgba(p.selected_bg)
        } else {
            rgba(0x00000000)
        })
        .cursor_pointer()
        .hover(move |style| style.bg(rgba(if selected { p.selected_bg } else { p.hover_bg })))
        .on_click(on_click)
        .on_a11y_action(AccessibleAction::Click, on_a11y_click);
    if mobile {
        row = row.flex_none().w(px(MOBILE_CARD_WIDTH));
    } else {
        row = row.w_full();
    }
    row.child(
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(29.))
            .rounded_full()
            .bg(rgb(p.avatar_bg))
            .text_color(rgb(p.avatar_text))
            .font_family(MONO_FONT_FAMILY)
            .text_size(px(TYPE_LABEL_PX))
            .line_height(px(14.))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .child(initials(&conversation.title)),
    )
    .child(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap_0p5()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(TYPE_CONVERSATION_TITLE_PX))
                            .line_height(px(16.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text))
                            .child(conversation.title.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .font_family(MONO_FONT_FAMILY)
                            .text_size(px(TYPE_PREVIEW_PX))
                            .line_height(px(13.))
                            .text_color(rgb(p.subtle))
                            .child(conversation.time.clone()),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .truncate()
                    .text_size(px(TYPE_PREVIEW_PX))
                    .line_height(px(13.))
                    .text_color(rgb(p.muted))
                    .child(conversation.preview.clone()),
            ),
    )
}

fn message_row(message: &MessageItem, index: usize, total: usize, p: &Palette) -> impl IntoElement {
    let a11y_label = message_a11y_label(message);
    let mut meta = div()
        .flex()
        .flex_row()
        .flex_nowrap()
        .gap_2()
        .items_center()
        .min_w_0()
        .text_size(px(TYPE_BYLINE_PX))
        .line_height(px(15.))
        .text_color(rgb(p.subtle))
        .child(
            div()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(p.accent))
                .child(message.sender.clone()),
        )
        .child(
            div()
                .font_family(MONO_FONT_FAMILY)
                .text_color(rgb(p.subtle))
                .child(message.time.clone()),
        );

    if message.edited {
        meta = meta.child(div().text_color(rgb(p.subtle)).child("edited"));
    }
    if message.unsent {
        meta = meta.child(
            div()
                .px_1()
                .rounded_sm()
                .border_1()
                .border_color(rgb(p.error))
                .text_color(rgb(p.error))
                .child("not sent"),
        );
    }
    if message.outgoing && !message.delivery.is_empty() {
        meta = meta.child(
            div()
                .text_color(rgb(p.subtle))
                .child(message.delivery.clone()),
        );
    }

    let mut content = div().flex().flex_col().gap_1();
    if !message.body.is_empty() {
        content = content.child(
            div()
                .text_size(px(TYPE_MESSAGE_PX))
                .line_height(px(TYPE_MESSAGE_LINE_PX))
                .child(message.body.clone()),
        );
    }
    for attachment in &message.attachments {
        content = content.child(
            div()
                .flex()
                .flex_row()
                .gap_2()
                .items_center()
                .px_2()
                .py_1()
                .rounded_md()
                .bg(rgb(p.input_bg))
                .border_1()
                .border_color(rgb(p.border))
                .text_xs()
                .text_color(rgb(p.muted))
                .child(div().text_color(rgb(p.accent)).child("Attachment"))
                .child(div().truncate().child(attachment.clone())),
        );
    }
    if !message.reactions.is_empty() {
        let mut reactions = div().flex().flex_row().flex_wrap().gap_1();
        for reaction in &message.reactions {
            reactions = reactions.child(
                div()
                    .px_2()
                    .py_1()
                    .rounded_full()
                    .bg(rgb(p.input_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .text_xs()
                    .child(reaction.clone()),
            );
        }
        content = content.child(reactions);
    }

    if message.outgoing {
        div()
            .id(("message", index))
            .accessibility_id(format!("bloom.message.{}", message.id.value()))
            .role(Role::ListItem)
            .aria_label(a11y_label)
            .aria_position_in_set(index + 1)
            .aria_size_of_set(total)
            .flex()
            .flex_row()
            .justify_end()
            .w_full()
            .pb(px(12.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .max_w(relative(0.9))
                    .px(px(14.))
                    .py(px(10.))
                    .rounded_2xl()
                    .bg(rgba(rgba_with_alpha(p.outgoing_bg, p.outgoing_alpha)))
                    .border_1()
                    .border_color(rgba(p.outgoing_border))
                    .child(meta)
                    .child(content),
            )
    } else {
        div()
            .id(("message", index))
            .accessibility_id(format!("bloom.message.{}", message.id.value()))
            .role(Role::ListItem)
            .aria_label(a11y_label)
            .aria_position_in_set(index + 1)
            .aria_size_of_set(total)
            .flex()
            .flex_col()
            .items_start()
            .gap_1()
            .w_full()
            .pb(px(12.))
            .child(meta.w_full())
            .child(content)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct EditorState {
    content: String,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
}

impl EditorState {
    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn move_to(&mut self, offset: usize) {
        let offset = self.clamp_boundary(offset);
        self.selected_range = offset..offset;
        self.selection_reversed = false;
    }

    fn select_to(&mut self, offset: usize) {
        let offset = self.clamp_boundary(offset);
        if self.selection_reversed {
            self.selected_range.start = offset;
        } else {
            self.selected_range.end = offset;
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
    }

    fn select_all(&mut self) {
        self.selected_range = 0..self.content.len();
        self.selection_reversed = false;
    }

    fn left(&mut self) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()));
        } else {
            self.move_to(self.selected_range.start);
        }
    }

    fn right(&mut self) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.cursor_offset()));
        } else {
            self.move_to(self.selected_range.end);
        }
    }

    fn home(&mut self) {
        self.move_to(0);
    }

    fn end(&mut self) {
        self.move_to(self.content.len());
    }

    fn backspace(&mut self) {
        if self.selected_range.is_empty() {
            self.select_to(self.previous_boundary(self.cursor_offset()));
        }
        self.replace_text(None, "");
    }

    fn delete(&mut self) {
        if self.selected_range.is_empty() {
            self.select_to(self.next_boundary(self.cursor_offset()));
        }
        self.replace_text(None, "");
    }

    fn replace_text(&mut self, range: Option<Range<usize>>, new_text: &str) {
        let range = range
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());
        let start = self.clamp_boundary(range.start.min(self.content.len()));
        let end = self
            .clamp_boundary(range.end.min(self.content.len()))
            .max(start);
        self.content.replace_range(start..end, new_text);
        self.selected_range = start + new_text.len()..start + new_text.len();
        self.selection_reversed = false;
        self.marked_range = None;
    }

    fn replace_and_mark(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());
        let start = self.clamp_boundary(range.start.min(self.content.len()));
        let end = self
            .clamp_boundary(range.end.min(self.content.len()))
            .max(start);
        self.content.replace_range(start..end, new_text);
        if new_text.is_empty() {
            self.marked_range = None;
        } else {
            self.marked_range = Some(start..start + new_text.len());
        }
        self.selected_range = new_selected_range_utf16
            .as_ref()
            .map(|selected| {
                let sel_start = start + offset_from_utf16(new_text, selected.start);
                let sel_end = start + offset_from_utf16(new_text, selected.end);
                sel_start..sel_end
            })
            .unwrap_or_else(|| start + new_text.len()..start + new_text.len());
        self.selection_reversed = false;
    }

    fn unmark(&mut self) {
        self.marked_range = None;
    }

    fn clamp_boundary(&self, offset: usize) -> usize {
        let mut offset = offset.min(self.content.len());
        while offset > 0 && !self.content.is_char_boundary(offset) {
            offset -= 1;
        }
        offset
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        let offset = self.clamp_boundary(offset);
        self.content[..offset]
            .char_indices()
            .next_back()
            .map(|(index, _)| index)
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        let offset = self.clamp_boundary(offset);
        if offset >= self.content.len() {
            return self.content.len();
        }
        offset
            + self.content[offset..]
                .chars()
                .next()
                .map(char::len_utf8)
                .unwrap_or(0)
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        offset_from_utf16(&self.content, offset)
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        offset_to_utf16(&self.content, offset)
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range_utf16.start)..self.offset_from_utf16(range_utf16.end)
    }
}

fn offset_from_utf16(text: &str, offset: usize) -> usize {
    let mut utf8_offset = 0;
    let mut utf16_count = 0;
    for ch in text.chars() {
        if utf16_count >= offset {
            break;
        }
        utf16_count += ch.len_utf16();
        utf8_offset += ch.len_utf8();
    }
    utf8_offset
}

fn offset_to_utf16(text: &str, offset: usize) -> usize {
    let mut utf16_offset = 0;
    let mut utf8_count = 0;
    for ch in text.chars() {
        if utf8_count >= offset {
            break;
        }
        utf8_count += ch.len_utf8();
        utf16_offset += ch.len_utf16();
    }
    utf16_offset
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TextField {
    Search,
    Composer,
}

impl TextField {
    fn element_id(self) -> ElementId {
        match self {
            TextField::Search => ElementId::Name("home-search-text".into()),
            TextField::Composer => ElementId::Name("composer-input-text".into()),
        }
    }
}

struct TextElement {
    input: Entity<BloomGpuiView>,
    field: TextField,
    display_text: SharedString,
    empty: bool,
}

struct PrepaintState {
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        Some(self.field.element_id())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn a11y_role(&self) -> Option<Role> {
        if self.empty {
            None
        } else {
            Some(Role::Label)
        }
    }

    fn write_a11y_info(&self, node: &mut gpui::accesskit::Node) {
        if !self.empty {
            node.set_value(self.display_text.to_string());
        }
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let state = &input.editor;
        let p = palette(input.theme);
        let content = state.content.clone();
        let selected_range = state.selected_range.clone();
        let cursor = state.cursor_offset();
        let style = window.text_style();

        let (display_text, text_color) = if content.is_empty() {
            let prompt = input.state.send.new_chat_prompt();
            let placeholder = if input.show_home {
                search_placeholder()
            } else {
                composer_placeholder(prompt.as_ref())
            };
            (SharedString::from(placeholder), rgb(p.muted).into())
        } else {
            (SharedString::from(content), rgb(p.text).into())
        };

        let run = TextRun {
            len: display_text.len(),
            font: style.font(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = if let Some(marked_range) = state.marked_range.as_ref() {
            vec![
                TextRun {
                    len: marked_range.start,
                    ..run.clone()
                },
                TextRun {
                    len: marked_range.end - marked_range.start,
                    underline: Some(UnderlineStyle {
                        color: Some(run.color),
                        thickness: px(1.0),
                        wavy: false,
                    }),
                    ..run.clone()
                },
                TextRun {
                    len: display_text.len() - marked_range.end,
                    ..run
                },
            ]
            .into_iter()
            .filter(|run| run.len > 0)
            .collect()
        } else {
            vec![run]
        };

        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(display_text, font_size, &runs, None);

        let cursor_pos = line.x_for_index(cursor);
        let (selection, cursor) = if selected_range.is_empty() {
            (
                None,
                Some(fill(
                    Bounds::new(
                        point(bounds.left() + cursor_pos, bounds.top()),
                        size(px(2.), bounds.bottom() - bounds.top()),
                    ),
                    rgb(p.accent),
                )),
            )
        } else {
            (
                Some(fill(
                    Bounds::from_corners(
                        point(
                            bounds.left() + line.x_for_index(selected_range.start),
                            bounds.top(),
                        ),
                        point(
                            bounds.left() + line.x_for_index(selected_range.end),
                            bounds.bottom(),
                        ),
                    ),
                    rgba(p.selection),
                )),
                None,
            )
        };
        PrepaintState {
            line: Some(line),
            cursor,
            selection,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        if let Some(selection) = prepaint.selection.take() {
            window.paint_quad(selection);
        }
        let line = prepaint.line.take().unwrap();
        line.paint(
            bounds.origin,
            window.line_height(),
            gpui::TextAlign::Left,
            None,
            window,
            cx,
        )
        .unwrap();

        if focus_handle.is_focused(window) {
            if let Some(cursor) = prepaint.cursor.take() {
                window.paint_quad(cursor);
            }
        }

        self.input.update(cx, |input, _cx| {
            input.last_layout = Some(line);
            input.last_bounds = Some(bounds);
        });
    }
}

impl EntityInputHandler for BloomGpuiView {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.editor.range_from_utf16(&range_utf16);
        actual_range.replace(self.editor.range_to_utf16(&range));
        Some(self.editor.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.editor.range_to_utf16(&self.editor.selected_range),
            reversed: self.editor.selection_reversed,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.editor
            .marked_range
            .as_ref()
            .map(|range| self.editor.range_to_utf16(range))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.editor.unmark();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.editor.range_from_utf16(range_utf16));
        self.editor.replace_text(range, new_text);
        self.commit_editor_content(cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor
            .replace_and_mark(range_utf16, new_text, new_selected_range_utf16);
        self.commit_editor_content(cx);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let last_layout = self.last_layout.as_ref()?;
        let range = self.editor.range_from_utf16(&range_utf16);
        Some(Bounds::from_corners(
            point(
                bounds.left() + last_layout.x_for_index(range.start),
                bounds.top(),
            ),
            point(
                bounds.left() + last_layout.x_for_index(range.end),
                bounds.bottom(),
            ),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let line_point = self.last_bounds?.localize(&point)?;
        let last_layout = self.last_layout.as_ref()?;
        let utf8_index = last_layout.index_for_x(line_point.x)?;
        Some(self.editor.offset_to_utf16(utf8_index))
    }
}

impl Focusable for BloomGpuiView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

fn transcript_fingerprint(messages: &[MessageItem]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    messages.len().hash(&mut hasher);
    for message in messages {
        message.sender.hash(&mut hasher);
        message.time.hash(&mut hasher);
        message.body.hash(&mut hasher);
        message.outgoing.hash(&mut hasher);
        message.edited.hash(&mut hasher);
        message.unsent.hash(&mut hasher);
        message.delivery.hash(&mut hasher);
        message.attachments.hash(&mut hasher);
        message.reactions.hash(&mut hasher);
    }
    hasher.finish()
}

fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("ctrl-q", Quit, None),
        KeyBinding::new("ctrl-k", ToggleHome, None),
        KeyBinding::new("cmd-k", ToggleHome, None),
        KeyBinding::new("enter", SubmitMessage, Some("Composer")),
        KeyBinding::new("escape", CancelNewChat, Some("Composer")),
        KeyBinding::new("ctrl-r", RecoverDraft, None),
        KeyBinding::new("enter", SearchSubmit, Some("Search")),
        KeyBinding::new("escape", SearchEscape, Some("Search")),
        KeyBinding::new("up", SearchUp, Some("Search")),
        KeyBinding::new("down", SearchDown, Some("Search")),
        KeyBinding::new("backspace", Backspace, Some("Search")),
        KeyBinding::new("delete", Delete, Some("Search")),
        KeyBinding::new("left", Left, Some("Search")),
        KeyBinding::new("right", Right, Some("Search")),
        KeyBinding::new("home", Home, Some("Search")),
        KeyBinding::new("end", End, Some("Search")),
        KeyBinding::new("shift-left", SelectLeft, Some("Search")),
        KeyBinding::new("shift-right", SelectRight, Some("Search")),
        KeyBinding::new("ctrl-a", SelectAll, Some("Search")),
    ]);
    cx.on_action(|_: &Quit, cx| cx.quit());
}

fn open_view_window(
    cx: &mut App,
    commands: UnboundedSender<BridgeCommand>,
    theme: Theme,
) -> gpui::Task<gpui::Result<gpui::WindowHandle<BloomGpuiView>>> {
    let bounds = Bounds::centered(None, size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(MIN_WIDTH), px(MIN_HEIGHT))),
            titlebar: Some(gpui::TitlebarOptions {
                title: Some(SharedString::from("Bloom")),
                ..Default::default()
            }),
            app_id: Some("dev.bloom.gpui".to_string()),
            ..Default::default()
        },
        move |_, cx| cx.new(|cx| BloomGpuiView::new(commands, theme, cx)),
    )
}

fn run_window(socket: PathBuf) {
    let bridge = Bridge::spawn(socket);
    let commands = bridge.command_sender();
    let theme = startup_theme(std::env::var_os("NO_COLOR"));
    gpui_platform::application().run(move |cx: &mut App| {
        bind_keys(cx);
        let opening = open_view_window(cx, commands, theme);
        let mut bridge = bridge;
        cx.spawn(async move |cx| -> gpui::Result<()> {
            let window = match opening.await {
                Ok(window) => window,
                Err(error) => {
                    eprintln!("bloom-gpui: could not open window: {error}");
                    cx.update(|cx| cx.quit());
                    return Ok(());
                }
            };
            window.update(cx, |_view, window, _cx| {
                window.set_window_title("Bloom");
                window.set_app_id("dev.bloom.gpui");
            })?;
            window.update(cx, |_view, _window, cx| {
                cx.spawn(async move |this, cx| {
                    while let Some(update) = bridge.next_update().await {
                        let result = this.update(cx, |view, cx| {
                            if view.apply_update(update) {
                                cx.notify();
                            }
                        });
                        if result.is_err() {
                            break;
                        }
                    }
                })
                .detach();
            })?;
            cx.update(|cx| cx.activate(true));
            Ok(())
        })
        .detach_and_log_err(cx);
    });
}

fn main() {
    let launch = match parse_args(std::env::args().skip(1)) {
        Ok(launch) => launch,
        Err(message) => {
            eprintln!("bloom-gpui: {message}");
            eprintln!("{}", usage());
            std::process::exit(2);
        }
    };
    match launch {
        Launch::Help => println!("{}", usage()),
        Launch::Window { socket } => run_window(socket),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgba_with_alpha_keeps_rgb_and_replaces_alpha() {
        assert_eq!(rgba_with_alpha(0x313244, 0xf5), 0x313244f5);
        assert_eq!(rgba_with_alpha(0x12ab34, 0x00), 0x12ab3400);
        assert_eq!(rgba_with_alpha(0xff000000, 0x80), 0x00000080);
    }

    #[test]
    fn polish_palette_tokens_tune_surfaces_without_breaking_high_contrast() {
        let dark = palette(Theme::Dark);
        let light = palette(Theme::Light);
        let high_contrast = palette(Theme::HighContrast);
        assert!(dark.rail_alpha < 0xff);
        assert!(light.rail_alpha < 0xff);
        assert_eq!(high_contrast.rail_alpha, 0xff);
        assert_eq!(dark.outgoing_alpha, 0xf5);
        assert_eq!(high_contrast.outgoing_alpha, 0xff);
        assert_ne!(dark.hover_bg & 0xff, 0);
        assert_ne!(high_contrast.hover_bg & 0xff, 0);
        assert_ne!(dark.field_gradient_start & 0xff, 0);
        assert_ne!(dark.field_gradient_end & 0xff, 0);
        assert_eq!(
            high_contrast.field_gradient_start,
            high_contrast.field_gradient_end
        );
        assert_ne!(dark.shadow & 0xff, 0);
        assert_ne!(dark.focus_ring & 0xff, 0);
        assert!((dark.background_overlay_top & 0xff) < (dark.background_overlay_bottom & 0xff));
        assert!((high_contrast.background_overlay_top & 0xff) >= 0xd0);
        assert!((high_contrast.background_overlay_bottom & 0xff) >= 0xf0);
    }

    #[test]
    fn surface_shadow_adds_focus_ring_only_when_focused() {
        let dark = palette(Theme::Dark);
        let unfocused = surface_shadow(&dark, false);
        let focused = surface_shadow(&dark, true);
        assert_eq!(unfocused.len(), 1);
        assert_eq!(focused.len(), 2);
        assert_eq!(unfocused[0].blur_radius, px(35.));
        assert_eq!(focused[1].spread_radius, px(3.));
        assert_eq!(focused[1].blur_radius, px(0.));
    }

    #[test]
    fn window_title_tracks_home_new_chat_and_active_thread() {
        assert_eq!(
            window_title(true, false, Some("Weekend crew")),
            "Bloom · New chat"
        );
        assert_eq!(
            window_title(false, true, Some("Weekend crew")),
            "Bloom · New chat"
        );
        assert_eq!(window_title(true, true, None), "Bloom · New chat");
        assert_eq!(
            window_title(false, false, Some(" Weekend crew ")),
            "Bloom · Weekend crew"
        );
        assert_eq!(window_title(false, false, Some("   ")), "Bloom");
        assert_eq!(window_title(false, false, None), "Bloom");
    }

    #[test]
    fn mobile_section_defaults_expand_only_the_selected_section() {
        let groups = conversation_with_kind(
            "weekend@example.invalid",
            "Weekend crew",
            "preview",
            ConversationCategory::Group,
        );
        let direct = conversation(
            "jules@example.invalid",
            "Jules Lee",
            "A quiet table by the window",
        );
        let conversations = vec![groups.clone(), direct.clone()];
        assert_eq!(
            selected_conversation_category(&conversations, Some(&groups.id)),
            Some(ConversationCategory::Group)
        );
        assert_eq!(
            selected_conversation_category(&conversations, Some(&direct.id)),
            Some(ConversationCategory::Direct)
        );
        assert_eq!(selected_conversation_category(&conversations, None), None);
        assert!(section_expanded_default(
            false,
            ConversationCategory::Group,
            Some(ConversationCategory::Direct)
        ));
        assert!(section_expanded_default(
            false,
            ConversationCategory::Direct,
            None
        ));
        assert!(!section_expanded_default(
            true,
            ConversationCategory::Group,
            None
        ));
        assert!(section_expanded_default(
            true,
            ConversationCategory::Group,
            Some(ConversationCategory::Group)
        ));
        assert!(!section_expanded_default(
            true,
            ConversationCategory::Direct,
            Some(ConversationCategory::Group)
        ));
    }

    #[test]
    fn section_toggle_overrides_layout_default() {
        let selected = Some(ConversationCategory::Group);
        assert!(!resolved_section_expanded(
            None,
            true,
            ConversationCategory::Direct,
            selected
        ));
        assert!(resolved_section_expanded(
            Some(false),
            true,
            ConversationCategory::Direct,
            selected
        ));
        assert!(!resolved_section_expanded(
            Some(true),
            false,
            ConversationCategory::Group,
            selected
        ));
        assert!(resolved_section_expanded(
            None,
            false,
            ConversationCategory::Direct,
            selected
        ));
    }

    #[test]
    fn mobile_layout_helpers_hide_thread_metadata_and_reserve_composer_space() {
        assert!(show_thread_metadata(false));
        assert!(!show_thread_metadata(true));
        assert_eq!(home_copy_top_offset(true), 0.0);
        assert_eq!(home_copy_top_offset(false), 40.0);
        let desktop = home_heading_metrics(false);
        let mobile = home_heading_metrics(true);
        assert!(desktop.0 > mobile.0);
        assert!(desktop.1 > mobile.1);
        let short_status = [("Ready to send".to_string(), 0)];
        let hint = "Enter sends · Ctrl+R recovers · no daemon draft writes · one send at a time";
        let mobile_reserve =
            composer_overlay_reserve(LayoutMode::Mobile, 600.0, &short_status, hint);
        let desktop_reserve =
            composer_overlay_reserve(LayoutMode::Desktop, 1200.0, &short_status, hint);
        assert!(mobile_reserve > 160.0);
        assert!(desktop_reserve > 140.0);
        assert!(mobile_reserve > desktop_reserve);
        let long_status = [
            (
                "Sending to this chat is blocked: its identity conflicts with Bloom's records. Nothing was sent."
                    .to_string(),
                0,
            ),
            (
                "Failed draft saved; Ctrl+R or Recover restores it in its original context."
                    .to_string(),
                0,
            ),
        ];
        let narrow_reserve =
            composer_overlay_reserve(LayoutMode::Mobile, 360.0, &short_status, hint);
        let wrapped_mobile =
            composer_overlay_reserve(LayoutMode::Mobile, 360.0, &long_status, hint);
        assert!(
            wrapped_mobile > narrow_reserve,
            "long wrapped status text must grow the reserved composer space"
        );
    }

    #[test]
    fn home_hides_mobile_selected_section_default() {
        assert_eq!(
            section_selection_for_view(true, Some(ConversationCategory::Group)),
            None
        );
        assert_eq!(
            section_selection_for_view(false, Some(ConversationCategory::Group)),
            Some(ConversationCategory::Group)
        );
        assert!(!section_expanded_default(
            true,
            ConversationCategory::Group,
            section_selection_for_view(true, Some(ConversationCategory::Group))
        ));
    }

    #[test]
    fn preview_copy_and_send_labels_preserve_behavior_wording() {
        assert_eq!(search_placeholder(), "Search chats or a message…");
        assert_eq!(
            composer_placeholder(Some(&NewChatPrompt::Recipient)),
            "Recipient address…"
        );
        assert_eq!(
            composer_placeholder(Some(&NewChatPrompt::Body("alice@example.invalid".into()))),
            "Message…"
        );
        assert_eq!(composer_placeholder(None), "Write a message…");
        assert!(empty_search_copy().contains("No conversations found"));
        assert!(empty_search_copy().contains("Try another name or message"));
        assert_eq!(send_button_label(None, false), "Send");
        assert_eq!(
            send_button_label(Some(&NewChatPrompt::Recipient), false),
            "Next"
        );
        assert_eq!(
            send_button_label(Some(&NewChatPrompt::Body("a".into())), false),
            "Send"
        );
        assert_eq!(
            send_button_label(Some(&NewChatPrompt::Recipient), true),
            "Sending..."
        );
    }

    #[test]
    fn mono_and_typography_tokens_use_explicit_pixel_values() {
        assert_eq!(MONO_FONT_FAMILY, "monospace");
        assert_eq!(TYPE_EYEBROW_PX, 11.0);
        assert_eq!(TYPE_FOLDER_PX, 11.0);
        assert_eq!(TYPE_LABEL_PX, 10.0);
        assert_eq!(TYPE_CONVERSATION_TITLE_PX, 12.0);
        assert_eq!(TYPE_BYLINE_PX, 11.0);
        assert_eq!(TYPE_MESSAGE_PX, 15.0);
        assert_eq!(TYPE_MESSAGE_LINE_PX, 23.0);
        assert_eq!(TYPE_HOME_HEADING_DESKTOP_PX, 43.0);
        assert_eq!(TYPE_HOME_HEADING_MOBILE_PX, 30.0);
    }

    #[test]
    fn layout_modes_match_preview_breakpoint() {
        assert_eq!(LayoutMode::for_width(1200.0), LayoutMode::Desktop);
        assert_eq!(LayoutMode::for_width(768.0), LayoutMode::Desktop);
        assert_eq!(LayoutMode::for_width(767.0), LayoutMode::Mobile);
        assert_eq!(LayoutMode::for_width(600.0), LayoutMode::Mobile);
        assert!(!LayoutMode::Desktop.is_mobile());
        assert!(LayoutMode::Mobile.is_mobile());
        assert_eq!(LayoutMode::Desktop.rail_width(), 245.0);
        assert_eq!(LayoutMode::Mobile.rail_width(), 0.0);
    }

    #[test]
    fn palettes_are_distinct_and_theme_toggles() {
        assert_eq!(Theme::Dark.toggled(), Theme::Light);
        assert_eq!(Theme::Light.toggled(), Theme::HighContrast);
        assert_eq!(Theme::HighContrast.toggled(), Theme::Dark);
        let dark = palette(Theme::Dark);
        let light = palette(Theme::Light);
        let high_contrast = palette(Theme::HighContrast);
        assert_eq!(dark.window_bg, 0x11111b);
        assert_eq!(dark.sidebar_bg, 0x181825);
        assert_eq!(dark.raised_bg, 0x1e1e2e);
        assert_eq!(dark.border, 0x313244);
        assert_eq!(dark.text, 0xcdd6f4);
        assert_eq!(dark.muted, 0x9399b2);
        assert_eq!(dark.accent, 0xb4befe);
        assert_eq!(dark.blue, 0x89b4fa);
        assert_eq!(dark.cyan, 0x89dceb);
        assert_eq!(light.window_bg, 0xf4f5fa);
        assert_eq!(light.text, 0x1e1e2e);
        assert_eq!(high_contrast.window_bg, 0x000000);
        assert_eq!(high_contrast.text, 0xffffff);
        assert_ne!(dark.window_bg, light.window_bg);
        assert_ne!(dark.text, light.text);
        assert_ne!(dark.background_overlay_top, light.background_overlay_top);
        assert_ne!(
            high_contrast.background_overlay_top,
            dark.background_overlay_top
        );
        assert_ne!(
            high_contrast.background_overlay_top,
            light.background_overlay_top
        );
    }

    #[test]
    fn theme_toggle_cycles_all_three_themes_with_honest_labels() {
        let mut theme = Theme::Dark;
        let mut labels = Vec::new();
        for _ in 0..3 {
            labels.push(theme.label());
            theme = theme.toggled();
        }
        assert_eq!(theme, Theme::Dark);
        assert_eq!(labels, ["Dark", "Light", "High contrast"]);
        assert_eq!(Theme::HighContrast.label(), "High contrast");
    }

    #[test]
    fn no_color_startup_uses_high_contrast_only_when_nonempty() {
        use std::ffi::OsString;

        assert!(!no_color_from(None));
        assert!(!no_color_from(Some(OsString::new())));
        assert!(no_color_from(Some(OsString::from("1"))));
        assert!(no_color_from(Some(OsString::from("0"))));
        assert_eq!(startup_theme(None), Theme::Dark);
        assert_eq!(startup_theme(Some(OsString::new())), Theme::Dark);
        assert_eq!(
            startup_theme(Some(OsString::from("1"))),
            Theme::HighContrast
        );
    }

    fn relative_luminance(hex: u32) -> f64 {
        let channels = [(hex >> 16) & 0xff, (hex >> 8) & 0xff, hex & 0xff];
        let linear = |channel: u32| {
            let value = channel as f64 / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(channels[0]) + 0.7152 * linear(channels[1]) + 0.0722 * linear(channels[2])
    }

    fn contrast_ratio(foreground: u32, background: u32) -> f64 {
        let first = relative_luminance(foreground);
        let second = relative_luminance(background);
        let (lighter, darker) = if first >= second {
            (first, second)
        } else {
            (second, first)
        };
        (lighter + 0.05) / (darker + 0.05)
    }

    #[test]
    fn theme_contrast_ratios_meet_wcag_thresholds() {
        assert!((contrast_ratio(0xffffff, 0x000000) - 21.0).abs() < 0.001);
        for theme in [Theme::Dark, Theme::Light, Theme::HighContrast] {
            let p = palette(theme);
            for background in [p.window_bg, p.sidebar_bg, p.raised_bg] {
                assert!(
                    contrast_ratio(p.text, background) >= 4.5,
                    "{theme:?} primary text contrast on {background:#08x}"
                );
                assert!(
                    contrast_ratio(p.muted, background) >= 3.0,
                    "{theme:?} muted text contrast on {background:#08x}"
                );
                assert!(
                    contrast_ratio(p.error, background) >= 4.5,
                    "{theme:?} error text contrast on {background:#08x}"
                );
            }
            for surface in [p.composer_bg, p.input_bg, p.button_bg, p.outgoing_bg] {
                assert!(
                    contrast_ratio(p.text, surface) >= 4.5,
                    "{theme:?} text contrast on surface {surface:#08x}"
                );
            }
            assert!(contrast_ratio(p.accent_text, p.accent) >= 4.5);
            assert!(contrast_ratio(p.avatar_text, p.avatar_bg) >= 4.5);
        }
        let high_contrast = palette(Theme::HighContrast);
        assert!(contrast_ratio(high_contrast.text, high_contrast.window_bg) >= 7.0);
        assert!((high_contrast.background_overlay_top & 0xff) >= 0xd0);
        assert!((high_contrast.background_overlay_bottom & 0xff) >= 0xf0);
    }

    #[test]
    fn background_extensions_follow_img_support_case_insensitively() {
        assert_eq!(normalize_background_extension("png"), Some("png"));
        assert_eq!(normalize_background_extension("PNG"), Some("png"));
        assert_eq!(normalize_background_extension("JpEg"), Some("jpeg"));
        assert_eq!(normalize_background_extension("svg"), Some("svg"));
        assert_eq!(normalize_background_extension("txt"), None);
        assert_eq!(normalize_background_extension(""), None);
        assert_eq!(
            supported_background_extension(Path::new("photo.PNG")),
            Some("png")
        );
        assert_eq!(
            supported_background_extension(Path::new("archive.tar.png")),
            Some("png")
        );
        assert_eq!(supported_background_extension(Path::new("photo.exe")), None);
        assert_eq!(supported_background_extension(Path::new("photo")), None);
        for extension in Img::extensions() {
            assert_eq!(normalize_background_extension(extension), Some(*extension));
        }
    }

    #[test]
    fn background_path_validation_accepts_only_existing_supported_files() {
        let dir = tempfile::tempdir().unwrap();
        let valid = dir.path().join("weekend.PNG");
        std::fs::write(&valid, b"synthetic fixture bytes").unwrap();
        assert_eq!(validate_background_path(&valid), Ok(valid.clone()));

        let missing = dir.path().join("missing.png");
        assert_eq!(
            validate_background_path(&missing),
            Err(BackgroundPathError::Missing)
        );

        let unsupported = dir.path().join("notes.txt");
        std::fs::write(&unsupported, b"synthetic fixture bytes").unwrap();
        assert_eq!(
            validate_background_path(&unsupported),
            Err(BackgroundPathError::UnsupportedFormat)
        );

        let folder = dir.path().join("folder.png");
        std::fs::create_dir(&folder).unwrap();
        assert_eq!(
            validate_background_path(&folder),
            Err(BackgroundPathError::NotFile)
        );
    }

    #[test]
    fn chooser_output_maps_selection_cancel_and_failure() {
        assert_eq!(
            chooser_outcome_from_output(true, Some(0), b"  /tmp/synthetic.png\n"),
            BackgroundChooserOutcome::Selected(PathBuf::from("/tmp/synthetic.png"))
        );
        assert_eq!(
            chooser_outcome_from_output(true, Some(0), b"  \n"),
            BackgroundChooserOutcome::Cancelled
        );
        assert_eq!(
            chooser_outcome_from_output(false, Some(1), b""),
            BackgroundChooserOutcome::Cancelled
        );
        assert_eq!(
            chooser_outcome_from_output(false, Some(2), b""),
            BackgroundChooserOutcome::Failed
        );
        assert_eq!(
            chooser_outcome_from_output(false, None, b""),
            BackgroundChooserOutcome::Failed
        );
    }

    #[test]
    fn chooser_falls_back_to_kdialog_and_preserves_unavailable() {
        let mut calls = Vec::new();
        let selected = run_background_chooser_with(|program, _| {
            calls.push(program.to_string());
            match program {
                "zenity" => BackgroundChooserOutcome::Selected(PathBuf::from("/tmp/zenity.png")),
                _ => panic!("kdialog must not run after a zenity selection"),
            }
        });
        assert_eq!(
            selected,
            BackgroundChooserOutcome::Selected(PathBuf::from("/tmp/zenity.png"))
        );
        assert_eq!(calls, ["zenity"]);

        let mut calls: Vec<(String, Vec<String>)> = Vec::new();
        let fallback = run_background_chooser_with(|program, args| {
            calls.push((
                program.to_string(),
                args.iter().map(|arg| (*arg).to_string()).collect(),
            ));
            match program {
                "zenity" => BackgroundChooserOutcome::Unavailable,
                "kdialog" => BackgroundChooserOutcome::Selected(PathBuf::from("/tmp/kdialog.png")),
                other => panic!("unexpected chooser {other}"),
            }
        });
        assert_eq!(
            fallback,
            BackgroundChooserOutcome::Selected(PathBuf::from("/tmp/kdialog.png"))
        );
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].0, "zenity");
        assert_eq!(calls[1].0, "kdialog");
        assert!(calls[0].1.iter().any(|arg| arg == "--file-selection"));
        assert!(calls[1].1.iter().any(|arg| arg == "--getopenfilename"));

        let unavailable =
            run_background_chooser_with(|_program, _| BackgroundChooserOutcome::Unavailable);
        assert_eq!(unavailable, BackgroundChooserOutcome::Unavailable);

        let failed = run_background_chooser_with(|program, _| match program {
            "zenity" => BackgroundChooserOutcome::Failed,
            _ => BackgroundChooserOutcome::Failed,
        });
        assert_eq!(failed, BackgroundChooserOutcome::Failed);
    }

    #[test]
    fn background_drop_requires_exactly_one_path() {
        let single = vec![PathBuf::from("/tmp/synthetic.png")];
        assert_eq!(
            dropped_background_path(&single),
            Ok(Path::new("/tmp/synthetic.png"))
        );
        assert_eq!(
            dropped_background_path(&[]),
            Err("Drop a single image file.")
        );
        let two = vec![PathBuf::from("a.png"), PathBuf::from("b.png")];
        assert_eq!(
            dropped_background_path(&two),
            Err("Drop a single image file.")
        );
    }

    #[test]
    fn background_status_labels_use_bounded_file_names_without_paths() {
        let label = bounded_background_label(
            Path::new("/synthetic/private/album/Weekend photo.png"),
            MAX_BACKGROUND_LABEL_CHARS,
        );
        assert_eq!(label, "Weekend photo.png");
        assert!(!label.contains("synthetic"));
        assert!(!label.contains("private"));

        let long_name = format!("{}.png", "a".repeat(80));
        let shortened = bounded_background_label(Path::new(&long_name), 12);
        assert!(shortened.ends_with("..."));
        assert!(shortened.chars().count() <= 15);

        let unicode = bounded_background_label(Path::new("画像😀背景.png"), 3);
        assert_eq!(unicode, "画像😀...");

        assert_eq!(bounded_text("", 8), "");
        assert_eq!(bounded_text("a\nb", 8), "a b");
        assert!(
            bounded_status_text(&"x".repeat(200)).chars().count()
                <= MAX_BACKGROUND_STATUS_CHARS + 3
        );
    }

    #[test]
    fn initials_are_deterministic_and_bounded() {
        assert_eq!(initials("Weekend crew"), "WC");
        assert_eq!(initials("Jules Lee"), "JL");
        assert_eq!(initials("Design systems"), "DS");
        assert_eq!(initials("Alex"), "AL");
        assert_eq!(initials("  "), "?");
    }

    fn conversation_with_kind(
        value: &str,
        title: &str,
        preview: &str,
        kind: ConversationCategory,
    ) -> ConversationItem {
        ConversationItem {
            id: ConversationId::new(bloom_domain::TransportId::new("test").unwrap(), value)
                .unwrap(),
            kind,
            title: title.to_string(),
            preview: preview.to_string(),
            time: "10:18".to_string(),
            participant_count: 2,
        }
    }

    fn conversation(value: &str, title: &str, preview: &str) -> ConversationItem {
        conversation_with_kind(value, title, preview, ConversationCategory::Direct)
    }

    #[test]
    fn search_matches_title_and_preview_case_insensitively_with_trimmed_query() {
        let conversations = vec![
            conversation(
                "weekend@example.invalid",
                "Weekend crew",
                "Maya: I'll check the tide times tonight",
            ),
            conversation(
                "design@example.invalid",
                "Design systems",
                "Spacing tokens are ready",
            ),
            conversation(
                "field@example.invalid",
                "Field notes",
                "Colors from the harbor walk",
            ),
        ];
        let ids = |matches: Vec<&ConversationItem>| {
            matches
                .into_iter()
                .map(|item| item.id.value().to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ids(matching_conversations(&conversations, "  TIDE  ")),
            vec!["weekend@example.invalid"]
        );
        assert_eq!(
            ids(matching_conversations(&conversations, "WEEKEND")),
            vec!["weekend@example.invalid"]
        );
        assert_eq!(
            ids(matching_conversations(&conversations, "tokens")),
            vec!["design@example.invalid"]
        );
        assert!(matching_conversations(&conversations, "missing").is_empty());
    }

    #[test]
    fn search_empty_and_whitespace_queries_show_no_results() {
        let conversations = vec![conversation(
            "weekend@example.invalid",
            "Weekend crew",
            "Maya: I'll check the tide times tonight",
        )];
        assert!(matching_conversations(&conversations, "").is_empty());
        assert!(matching_conversations(&conversations, "   ").is_empty());
        assert_eq!(selected_result_index(0, 0), None);
        assert_eq!(selected_result_index(4, 2), Some(1));
    }

    #[test]
    fn search_selection_steps_and_wraps_without_underflow() {
        assert_eq!(step_selection(0, 3, 1), 1);
        assert_eq!(step_selection(2, 3, 1), 0);
        assert_eq!(step_selection(0, 3, -1), 2);
        assert_eq!(step_selection(9, 3, 0), 2);
        assert_eq!(step_selection(0, 0, 1), 0);
    }

    #[test]
    fn home_editor_handoff_uses_search_query_only_while_home_is_active() {
        assert_eq!(
            editor_target_text(false, "tide", "draft for alice"),
            "draft for alice"
        );
        assert_eq!(editor_target_text(true, "tide", "draft for alice"), "tide");
        assert_eq!(editor_target_text(true, "", "draft for alice"), "");
        assert_eq!(editor_target_text(false, "", ""), "");
    }

    #[test]
    fn section_entries_keep_model_order_and_domain_grouping() {
        let mixed = vec![
            conversation_with_kind(
                "weekend@example.invalid",
                "Weekend crew",
                "preview",
                ConversationCategory::Group,
            ),
            conversation_with_kind(
                "jules@example.invalid",
                "Jules Lee",
                "preview",
                ConversationCategory::Direct,
            ),
            conversation_with_kind(
                "sunday@example.invalid",
                "Sunday table",
                "preview",
                ConversationCategory::Group,
            ),
        ];
        let groups = section_entries(&mixed, ConversationCategory::Group);
        assert_eq!(
            groups
                .iter()
                .map(|(index, conversation)| (*index, conversation.title.as_str()))
                .collect::<Vec<_>>(),
            vec![(0, "Weekend crew"), (2, "Sunday table")]
        );
        let directs = section_entries(&mixed, ConversationCategory::Direct);
        assert_eq!(
            directs
                .iter()
                .map(|(index, conversation)| (*index, conversation.title.as_str()))
                .collect::<Vec<_>>(),
            vec![(1, "Jules Lee")]
        );
        let empty: Vec<ConversationItem> = Vec::new();
        assert!(section_entries(&empty, ConversationCategory::Group).is_empty());
        assert!(section_entries(&empty, ConversationCategory::Direct).is_empty());
    }

    #[test]
    fn search_result_subtitles_show_domain_kind_without_folders() {
        let group = conversation_with_kind(
            "weekend@example.invalid",
            "Weekend crew",
            "Maya: I'll check the tide times tonight",
            ConversationCategory::Group,
        );
        let direct = conversation(
            "jules@example.invalid",
            "Jules Lee",
            "A quiet table by the window",
        );
        let no_preview = conversation("empty@example.invalid", "Empty", "   ");
        assert_eq!(
            search_result_subtitle(&group),
            "Groups · Maya: I'll check the tide times tonight"
        );
        assert_eq!(
            search_result_subtitle(&direct),
            "Direct · A quiet table by the window"
        );
        assert_eq!(search_result_subtitle(&no_preview), "Direct");
    }

    fn editor_state(content: &str) -> EditorState {
        let cursor = content.len();
        EditorState {
            content: content.to_string(),
            selected_range: cursor..cursor,
            selection_reversed: false,
            marked_range: None,
        }
    }

    #[test]
    fn editor_cursor_movement_respects_char_boundaries() {
        let mut state = editor_state("aé😀b");
        assert_eq!(state.cursor_offset(), 8);
        state.home();
        assert_eq!(state.cursor_offset(), 0);
        state.right();
        assert_eq!(state.cursor_offset(), 1);
        state.right();
        assert_eq!(state.cursor_offset(), 3);
        state.right();
        assert_eq!(state.cursor_offset(), 7);
        state.left();
        assert_eq!(state.cursor_offset(), 3);
        state.end();
        assert_eq!(state.cursor_offset(), 8);
        state.left();
        assert_eq!(state.cursor_offset(), 7);
    }

    #[test]
    fn editor_selection_extends_and_reverses() {
        let mut state = editor_state("abcdef");
        state.move_to(2);
        state.select_to(state.next_boundary(state.cursor_offset()));
        assert_eq!(state.selected_range, 2..3);
        assert_eq!(state.cursor_offset(), 3);
        assert!(!state.selection_reversed);
        state.select_to(state.next_boundary(state.cursor_offset()));
        assert_eq!(state.selected_range, 2..4);
        state.left();
        assert_eq!(state.selected_range, 2..2);
        assert_eq!(state.cursor_offset(), 2);

        state.move_to(4);
        state.select_to(state.previous_boundary(state.cursor_offset()));
        assert_eq!(state.selected_range, 3..4);
        assert!(state.selection_reversed);
        assert_eq!(state.cursor_offset(), 3);
        state.select_to(state.previous_boundary(state.cursor_offset()));
        assert_eq!(state.selected_range, 2..4);
        assert!(state.selection_reversed);
        state.select_to(5);
        assert_eq!(state.selected_range, 4..5);
        assert!(!state.selection_reversed);
        assert_eq!(state.cursor_offset(), 5);
    }

    #[test]
    fn editor_select_all_and_replace_selected_range() {
        let mut state = editor_state("aé😀b");
        state.select_all();
        assert_eq!(state.selected_range, 0..8);
        assert_eq!(state.cursor_offset(), 8);
        assert!(!state.selection_reversed);
        state.replace_text(None, "X");
        assert_eq!(state.content, "X");
        assert_eq!(state.selected_range, 1..1);
        assert_eq!(state.marked_range, None);

        let mut state = editor_state("hello world");
        state.move_to(0);
        state.select_to(5);
        assert_eq!(state.selected_range, 0..5);
        state.replace_text(None, "hi");
        assert_eq!(state.content, "hi world");
        assert_eq!(state.cursor_offset(), 2);
        state.replace_text(Some(3..8), "there");
        assert_eq!(state.content, "hi there");
        assert_eq!(state.cursor_offset(), 8);
        assert_eq!(state.marked_range, None);
    }

    #[test]
    fn editor_marked_text_replacement_and_unmark() {
        let mut state = editor_state("ab");
        state.move_to(1);
        state.replace_and_mark(None, "é", Some(1..1));
        assert_eq!(state.content, "aéb");
        assert_eq!(state.marked_range, Some(1..3));
        assert_eq!(state.selected_range, 3..3);

        state.replace_and_mark(None, "è", Some(1..1));
        assert_eq!(state.content, "aèb");
        assert_eq!(state.marked_range, Some(1..3));
        assert_eq!(state.selected_range, 3..3);

        state.replace_text(None, "è");
        assert_eq!(state.content, "aèb");
        assert_eq!(state.marked_range, None);
        assert_eq!(state.selected_range, 3..3);

        state.replace_and_mark(Some(0..1), "😀", Some(2..2));
        assert_eq!(state.content, "😀èb");
        assert_eq!(state.marked_range, Some(0..4));
        assert_eq!(state.selected_range, 4..4);
        state.unmark();
        assert_eq!(state.marked_range, None);
        assert_eq!(state.content, "😀èb");
        assert_eq!(state.selected_range, 4..4);

        let mut cleared = editor_state("");
        cleared.replace_and_mark(None, "あ", Some(0..1));
        assert!(cleared.marked_range.is_some());
        cleared.replace_and_mark(None, "", None);
        assert_eq!(cleared.content, "");
        assert_eq!(cleared.marked_range, None);
        assert_eq!(cleared.selected_range, 0..0);
    }

    #[test]
    fn editor_utf16_offset_and_range_conversion_handles_multibyte_and_astral() {
        let state = editor_state("aé😀b");
        assert_eq!(state.content.len(), 8);
        assert_eq!(state.offset_to_utf16(0), 0);
        assert_eq!(state.offset_to_utf16(1), 1);
        assert_eq!(state.offset_to_utf16(3), 2);
        assert_eq!(state.offset_to_utf16(7), 4);
        assert_eq!(state.offset_to_utf16(8), 5);
        assert_eq!(state.offset_to_utf16(99), 5);
        assert_eq!(state.offset_from_utf16(0), 0);
        assert_eq!(state.offset_from_utf16(1), 1);
        assert_eq!(state.offset_from_utf16(2), 3);
        assert_eq!(state.offset_from_utf16(3), 7);
        assert_eq!(state.offset_from_utf16(4), 7);
        assert_eq!(state.offset_from_utf16(5), 8);
        assert_eq!(state.offset_from_utf16(99), 8);
        assert_eq!(state.range_to_utf16(&(3..7)), 2..4);
        assert_eq!(state.range_from_utf16(&(2..4)), 3..7);
    }

    #[test]
    fn editor_mutators_clamp_to_char_boundaries() {
        let mut state = editor_state("aé😀b");
        state.move_to(2);
        assert_eq!(state.cursor_offset(), 1);
        state.select_to(5);
        assert_eq!(state.selected_range, 1..3);
        state.move_to(usize::MAX);
        assert_eq!(state.cursor_offset(), 8);
        state.replace_text(Some(2..999), "X");
        assert_eq!(state.content, "aX");
        assert_eq!(state.selected_range, 2..2);
        assert_eq!(state.previous_boundary(usize::MAX), 1);
        assert_eq!(state.next_boundary(usize::MAX), 2);

        let deep = editor_state("é");
        assert_eq!(deep.previous_boundary(1), 0);
        assert_eq!(deep.next_boundary(0), 2);
        assert_eq!(deep.next_boundary(usize::MAX), 2);
        assert_eq!(deep.previous_boundary(0), 0);
    }

    #[test]
    fn editor_backspace_and_delete_remove_whole_scalar_values() {
        let mut state = editor_state("a😀b");
        state.move_to(5);
        state.backspace();
        assert_eq!(state.content, "ab");
        assert_eq!(state.selected_range, 1..1);
        state.delete();
        assert_eq!(state.content, "a");
        assert_eq!(state.selected_range, 1..1);
    }

    #[test]
    fn accessible_input_helpers_expose_role_name_value_and_placeholder() {
        assert_eq!(input_a11y_role(true), Role::SearchInput);
        assert_eq!(input_a11y_role(false), Role::TextInput);
        assert_eq!(
            input_a11y_label(true, Some(&NewChatPrompt::Recipient)),
            "Search conversations"
        );
        assert_eq!(input_a11y_label(false, None), "Message");
        assert_eq!(
            input_a11y_label(false, Some(&NewChatPrompt::Recipient)),
            "Recipient address"
        );
        assert_eq!(
            input_a11y_label(
                false,
                Some(&NewChatPrompt::Body("a@example.invalid".into()))
            ),
            "Message"
        );
        assert_eq!(input_placeholder(true, None), search_placeholder());
        assert_eq!(
            input_placeholder(false, Some(&NewChatPrompt::Recipient)),
            composer_placeholder(Some(&NewChatPrompt::Recipient))
        );
        assert_eq!(
            text_field_display_text("", "Placeholder"),
            SharedString::from("Placeholder")
        );
        assert_eq!(
            text_field_display_text("typed", "Placeholder"),
            SharedString::from("typed")
        );
        assert_eq!(
            TextField::Search.element_id(),
            ElementId::Name("home-search-text".into())
        );
        assert_eq!(
            TextField::Composer.element_id(),
            ElementId::Name("composer-input-text".into())
        );
    }

    #[test]
    fn accessible_labels_preserve_conversation_section_and_message_content() {
        let group = conversation_with_kind(
            "weekend@example.invalid",
            "Weekend crew",
            "Maya: tide times",
            ConversationCategory::Group,
        );
        assert_eq!(
            conversation_a11y_label(&group),
            "Weekend crew, Groups, 10:18"
        );
        assert_eq!(conversation_a11y_description(&group), "Maya: tide times");
        let empty = conversation("empty@example.invalid", "Empty", "   ");
        assert_eq!(conversation_a11y_description(&empty), "2 participants");
        assert_eq!(
            section_a11y_label(ConversationCategory::Group, false, 1),
            "Groups, 1 conversation"
        );
        assert_eq!(
            section_a11y_label(ConversationCategory::Direct, true, 2),
            "Direct, 2 conversations"
        );

        let message = MessageItem {
            id: bloom_domain::MessageId::new(
                bloom_domain::TransportId::new("test").unwrap(),
                "message-1",
            )
            .unwrap(),
            sender: "You".to_string(),
            time: "10:20".to_string(),
            body: "Hello synthetic thread".to_string(),
            outgoing: true,
            edited: true,
            unsent: false,
            delivery: "Sent".to_string(),
            attachments: vec!["photo.png".to_string()],
            reactions: vec!["ok".to_string()],
        };
        let label = message_a11y_label(&message);
        for expected in [
            "You",
            "10:20",
            "edited",
            "Sent",
            "Hello synthetic thread",
            "Attachment: photo.png",
            "Reactions: ok",
        ] {
            assert!(
                label.contains(expected),
                "message label missed {expected}: {label}"
            );
        }
        let unsent = MessageItem {
            body: String::new(),
            edited: false,
            unsent: true,
            delivery: String::new(),
            attachments: Vec::new(),
            reactions: Vec::new(),
            ..message
        };
        let unsent_label = message_a11y_label(&unsent);
        assert!(unsent_label.contains("not sent"));
        assert!(!unsent_label.contains("Attachment"));
    }

    #[test]
    fn composer_accessibility_status_and_send_helpers_reflect_errors_and_uncertainty() {
        let lines = vec![
            (
                "Outcome uncertain; verify the conversation before retrying.".to_string(),
                0,
            ),
            (
                "Failed draft saved; Ctrl+R or Recover restores it in its original context."
                    .to_string(),
                0,
            ),
        ];
        assert_eq!(
            status_lines_a11y_label(&lines),
            "Outcome uncertain; verify the conversation before retrying. Failed draft saved; Ctrl+R or Recover restores it in its original context."
        );
        assert_eq!(status_lines_a11y_label(&[]), "");
        assert_eq!(composer_status_role(true, false), Role::Alert);
        assert_eq!(composer_status_role(false, true), Role::Alert);
        assert_eq!(composer_status_role(false, false), Role::Status);

        let recipient = NewChatPrompt::Recipient;
        assert!(
            send_button_description(Some(&recipient), true, false, false)
                .contains("Sending in progress")
        );
        assert!(
            send_button_description(Some(&recipient), false, true, false)
                .contains("recipient address")
        );
        assert!(send_button_description(None, false, true, false).contains("Write a message"));
        assert!(send_button_description(None, false, false, true).contains("uncertain"));
        assert!(
            send_button_description(Some(&recipient), false, false, false)
                .contains("Continue to the message step")
        );
        assert!(send_button_description(None, false, false, false).contains("Send this message"));
        assert!(recover_button_description(true).contains("Restore the failed draft"));
        assert!(recover_button_description(false).contains("Unavailable"));
    }
}
