//! GPUI client for Bloom.
//!
//! The window shows the conversation list and selected transcript from a daemon
//! socket named explicitly on the command line, and sends text to existing
//! conversations through the shared outbox with the terminal client's gate,
//! recipient-ownership and uncertainty rules. It never saves daemon drafts,
//! opens attachments, or falls back to a default socket path.

use std::ops::Range;
use std::path::PathBuf;

use bloom_client::outbox::SendPhase;
use bloom_domain::ConversationId;
use bloom_gpui::args::{parse_args, usage, Launch};
use bloom_gpui::bridge::{Bridge, BridgeCommand, BridgeUpdate};
use bloom_gpui::model::{ConversationItem, MessageItem};
use bloom_gpui::send::UNCERTAIN_NOTICE;
use bloom_gpui::state::ClientState;
use futures::channel::mpsc::UnboundedSender;
use gpui::{
    actions, div, fill, point, prelude::*, px, relative, rgb, rgba, size, uniform_list, App,
    Application, Bounds, ClickEvent, Context, CursorStyle, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, FocusHandle, Focusable, GlobalElementId, InspectorElementId,
    KeyBinding, LayoutId, MouseButton, MouseDownEvent, PaintQuad, Pixels, Point, Render,
    ShapedLine, SharedString, Style, TextRun, UTF16Selection, UnderlineStyle,
    UniformListScrollHandle, Window, WindowBounds, WindowOptions,
};

const WINDOW_WIDTH: f32 = 1200.0;
const WINDOW_HEIGHT: f32 = 780.0;
const MIN_WIDTH: f32 = 480.0;
const MIN_HEIGHT: f32 = 520.0;
const CONVERSATIONS_WIDTH: f32 = 220.0;
const NARROW_CONVERSATIONS_WIDTH: f32 = 160.0;
const DETAILS_WIDTH: f32 = 260.0;
// Fixed row height for the virtualized transcript, sized from the spike for
// metadata, three body lines, attachment and reaction rows.
const ROW_HEIGHT: f32 = 176.0;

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
    ]
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Theme {
    Dark,
    Light,
}

impl Theme {
    fn toggled(self) -> Self {
        match self {
            Theme::Dark => Theme::Light,
            Theme::Light => Theme::Dark,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Theme::Dark => "Dark",
            Theme::Light => "Light",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Palette {
    window_bg: u32,
    sidebar_bg: u32,
    chat_bg: u32,
    details_bg: u32,
    border: u32,
    text: u32,
    muted: u32,
    subtle: u32,
    bubble_incoming: u32,
    bubble_outgoing: u32,
    bubble_border_incoming: u32,
    bubble_border_outgoing: u32,
    composer_bg: u32,
    input_bg: u32,
    button_bg: u32,
    accent: u32,
    error: u32,
}

fn palette(theme: Theme) -> Palette {
    match theme {
        Theme::Dark => Palette {
            window_bg: 0x111318,
            sidebar_bg: 0x171a21,
            chat_bg: 0x14171d,
            details_bg: 0x171a21,
            border: 0x272c36,
            text: 0xdfe3ea,
            muted: 0x8992a3,
            subtle: 0x6f7887,
            bubble_incoming: 0x1d222b,
            bubble_outgoing: 0x2b3a63,
            bubble_border_incoming: 0x2b313d,
            bubble_border_outgoing: 0x3a4d7d,
            composer_bg: 0x14171d,
            input_bg: 0x1d222b,
            button_bg: 0x303a4f,
            accent: 0x6d8dff,
            error: 0xff9d9d,
        },
        Theme::Light => Palette {
            window_bg: 0xf3f5f8,
            sidebar_bg: 0xe9edf3,
            chat_bg: 0xf7f8fb,
            details_bg: 0xe9edf3,
            border: 0xd3d9e3,
            text: 0x1b2028,
            muted: 0x5b6473,
            subtle: 0x767f8d,
            bubble_incoming: 0xffffff,
            bubble_outgoing: 0xdbe4ff,
            bubble_border_incoming: 0xd8dee8,
            bubble_border_outgoing: 0xb9c8f2,
            composer_bg: 0xf7f8fb,
            input_bg: 0xffffff,
            button_bg: 0xdbe4ff,
            accent: 0x3b5bdb,
            error: 0xb42318,
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LayoutMode {
    Wide,
    Compact,
    Narrow,
}

impl LayoutMode {
    fn for_width(width: f32) -> Self {
        if width >= 1100.0 {
            LayoutMode::Wide
        } else if width >= 800.0 {
            LayoutMode::Compact
        } else {
            LayoutMode::Narrow
        }
    }

    fn shows_details(self) -> bool {
        matches!(self, LayoutMode::Wide)
    }

    fn sidebar_width(self) -> f32 {
        match self {
            LayoutMode::Narrow => NARROW_CONVERSATIONS_WIDTH,
            LayoutMode::Wide | LayoutMode::Compact => CONVERSATIONS_WIDTH,
        }
    }

    fn label(self) -> &'static str {
        match self {
            LayoutMode::Wide => "wide",
            LayoutMode::Compact => "compact",
            LayoutMode::Narrow => "narrow",
        }
    }
}

struct BloomGpuiView {
    state: ClientState,
    theme: Theme,
    commands: UnboundedSender<BridgeCommand>,
    scroll_handle: UniformListScrollHandle,
    focus_handle: FocusHandle,
    editor: EditorState,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
}

impl BloomGpuiView {
    fn new(commands: UnboundedSender<BridgeCommand>, cx: &mut Context<Self>) -> Self {
        Self {
            state: ClientState::default(),
            theme: Theme::Dark,
            commands,
            scroll_handle: UniformListScrollHandle::new(),
            focus_handle: cx.focus_handle(),
            editor: EditorState::default(),
            last_layout: None,
            last_bounds: None,
        }
    }

    fn toggle_theme(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.theme = self.theme.toggled();
        cx.notify();
    }

    fn select_conversation(&mut self, id: ConversationId, cx: &mut Context<Self>) {
        if self.state.select(id.clone()) {
            self.sync_editor();
            let _ = self.commands.unbounded_send(BridgeCommand::Select(id));
            self.scroll_handle = UniformListScrollHandle::new();
            cx.notify();
        }
    }

    fn apply_update(&mut self, update: BridgeUpdate) -> bool {
        let changed = self.state.apply_update(update);
        self.sync_editor();
        changed
    }

    /// Keep the editable entity content aligned with the selected conversation's
    /// draft. External restores or selection changes replace it; ordinary typing
    /// already updated both sides.
    fn sync_editor(&mut self) {
        let draft = self.state.send.active_draft().to_string();
        if self.editor.content != draft {
            let cursor = draft.len();
            self.editor = EditorState {
                content: draft,
                selected_range: cursor..cursor,
                selection_reversed: false,
                marked_range: None,
            };
        }
    }

    fn editor_changed(&mut self, cx: &mut Context<Self>) {
        self.state
            .send
            .set_active_draft(self.editor.content.clone());
        cx.notify();
    }

    fn submit_current(&mut self, cx: &mut Context<Self>) {
        if let Some(request) = self.state.send.submit() {
            self.sync_editor();
            let _ = self.commands.unbounded_send(BridgeCommand::Send {
                attempt: request.attempt,
                conversation: request.conversation,
                body: request.body,
            });
        }
        cx.notify();
    }

    fn recover_current(&mut self, cx: &mut Context<Self>) {
        self.state.send.recover_deferred();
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
        self.focus_handle.focus(window);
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
        let toggle = cx.listener(Self::toggle_theme);

        let sidebar = self.render_sidebar(&p, layout.sidebar_width(), cx);
        let transcript = self.render_transcript(&p, layout, toggle, cx);
        let mut root = div()
            .flex()
            .flex_row()
            .size_full()
            .bg(rgb(p.window_bg))
            .text_color(rgb(p.text))
            .on_action(cx.listener(Self::recover_action))
            .child(sidebar)
            .child(transcript);

        if layout.shows_details() {
            root = root.child(self.render_details(&p));
        }
        root
    }
}

impl BloomGpuiView {
    fn render_sidebar(&self, p: &Palette, width: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let mut list = div().flex().flex_col().gap_1().px_2().py_2();
        if self.state.model.conversations.is_empty() {
            list = list.child(
                div()
                    .px_3()
                    .py_2()
                    .text_xs()
                    .text_color(rgb(p.muted))
                    .child(if self.state.model.loading {
                        "Loading conversations..."
                    } else {
                        "No conversations"
                    }),
            );
        }
        for (index, conversation) in self.state.model.conversations.iter().enumerate() {
            let selected = self.state.model.selected.as_ref() == Some(&conversation.id);
            let id = conversation.id.clone();
            let on_click = cx.listener(
                move |this: &mut Self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
                    this.select_conversation(id.clone(), cx);
                },
            );
            list = list.child(conversation_row(conversation, index, selected, p, on_click));
        }

        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(width))
            .h_full()
            .bg(rgb(p.sidebar_bg))
            .border_r_1()
            .border_color(rgb(p.border))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .px_4()
                    .py_4()
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .child(
                        div()
                            .text_lg()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Bloom"),
                    )
                    .child(
                        div()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(rgb(p.input_bg))
                            .text_xs()
                            .text_color(rgb(p.subtle))
                            .child(format!(
                                "{} chats · {}",
                                self.state.model.conversations.len(),
                                if self.state.send.read_only() {
                                    "read-only"
                                } else {
                                    "synthetic safety"
                                }
                            )),
                    ),
            )
            .child(list)
            .child(
                div()
                    .px_4()
                    .py_3()
                    .text_xs()
                    .text_color(rgb(p.subtle))
                    .child("Explicit socket · send gated by readiness"),
            )
    }

    fn render_transcript(
        &self,
        p: &Palette,
        layout: LayoutMode,
        toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let message_count = self.state.model.transcript.len();
        let title = self
            .state
            .model
            .visible_title
            .clone()
            .unwrap_or_else(|| "Bloom".to_string());
        let status = match &self.state.model.error {
            Some(error) => error.clone(),
            None => format!(
                "{} · {} · {} message{} · {} layout",
                self.state.model.connection.label(),
                self.state.send.readiness_status(),
                message_count,
                if message_count == 1 { "" } else { "s" },
                layout.label()
            ),
        };

        let mut header = div()
            .flex()
            .flex_row()
            .gap_3()
            .items_center()
            .justify_between()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(rgb(p.border));
        header = header.child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(
                    div()
                        .text_base()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .truncate()
                        .child(title),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(if self.state.model.error.is_some() {
                            p.error
                        } else {
                            p.muted
                        }))
                        .truncate()
                        .child(status),
                ),
        );
        if layout != LayoutMode::Narrow {
            header = header.child(
                div()
                    .id("theme-toggle")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(rgb(p.button_bg))
                    .text_xs()
                    .text_color(rgb(p.text))
                    .cursor_pointer()
                    .on_click(toggle)
                    .child(format!("{} theme", self.theme.label())),
            );
        }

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
                .flex()
                .flex_1()
                .min_h_0()
                .items_center()
                .justify_center()
                .px_6()
                .text_sm()
                .text_color(rgb(p.muted))
                .child(message)
                .into_any_element()
        } else {
            div()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .child(
                    uniform_list(
                        "bloom-transcript",
                        message_count,
                        cx.processor(
                            |this: &mut BloomGpuiView,
                             range: Range<usize>,
                             _window: &mut Window,
                             _cx: &mut Context<BloomGpuiView>| {
                                let p = palette(this.theme);
                                range
                                    .map(|index| {
                                        message_row(&this.state.model.transcript[index], index, &p)
                                    })
                                    .collect::<Vec<_>>()
                            },
                        ),
                    )
                    .track_scroll(self.scroll_handle.clone())
                    .h_full(),
                )
                .into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(rgb(p.chat_bg))
            .child(header)
            .child(body)
            .child(self.render_composer(p, cx))
    }

    fn render_composer(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let send = &self.state.send;
        let mut status_lines: Vec<(String, u32)> = Vec::new();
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
                "Failed draft saved; Ctrl+R or Recover restores it in the original chat.".into(),
                p.muted,
            ));
        }

        let draft_empty = send.active_draft().trim().is_empty();
        let sending = send.pending_send_attempt().is_some();
        let send_label = if sending { "Sending..." } else { "Send" };
        let send_color = if draft_empty || sending {
            p.muted
        } else {
            p.accent
        };
        let send_click = cx.listener(Self::submit_clicked);
        let recover_click = cx.listener(Self::recover_clicked);

        let mut status = div().flex().flex_col().gap_1();
        for (line, color) in status_lines {
            status = status.child(div().text_xs().text_color(rgb(color)).child(line));
        }

        let mut input_area = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_3()
            .px_3()
            .py_2()
            .rounded_lg()
            .bg(rgb(p.input_bg))
            .border_1()
            .border_color(rgb(p.border))
            .key_context("Composer")
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::submit_action))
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
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(24.))
                    .text_size(px(14.))
                    .line_height(px(22.))
                    .child(TextElement { input: cx.entity() }),
            );

        if send.deferred_front().is_some() {
            input_area = input_area.child(
                div()
                    .id("recover-button")
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .bg(rgb(p.button_bg))
                    .text_xs()
                    .text_color(rgb(if send.can_recover_deferred_now() {
                        p.accent
                    } else {
                        p.muted
                    }))
                    .cursor_pointer()
                    .on_click(recover_click)
                    .child("Recover draft"),
            );
        }
        input_area = input_area.child(
            div()
                .id("send-button")
                .px_3()
                .py_1()
                .rounded_md()
                .bg(rgb(p.button_bg))
                .text_xs()
                .text_color(rgb(send_color))
                .cursor_pointer()
                .on_click(send_click)
                .child(send_label),
        );

        div()
            .flex()
            .flex_col()
            .gap_2()
            .px_4()
            .py_3()
            .border_t_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.composer_bg))
            .child(input_area)
            .child(status)
            .child(div().text_xs().text_color(rgb(p.subtle)).child(
                "Enter sends · Ctrl+R recovers · no daemon draft writes · one send at a time",
            ))
    }

    fn render_details(&self, p: &Palette) -> impl IntoElement {
        let title = self
            .state
            .model
            .visible_title
            .clone()
            .unwrap_or_else(|| "No conversation selected".to_string());
        let participant_count = self
            .state
            .model
            .conversations
            .iter()
            .find(|conversation| self.state.model.selected.as_ref() == Some(&conversation.id))
            .map(|conversation| conversation.participant_count)
            .unwrap_or(0);
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(DETAILS_WIDTH))
            .h_full()
            .bg(rgb(p.details_bg))
            .border_l_1()
            .border_color(rgb(p.border))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .px_4()
                    .py_5()
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(div().text_xs().text_color(rgb(p.muted)).child(format!(
                        "{participant_count} participant{} · synthetic view",
                        if participant_count == 1 { "" } else { "s" }
                    ))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .px_4()
                    .py_4()
                    .text_xs()
                    .text_color(rgb(p.muted))
                    .child(section(
                        "Sending",
                        "Existing-conversation text sends use the shared outbox; attachments and new chats are not available.",
                        p,
                    ))
                    .child(section(
                        "Connection",
                        "Connected only to the socket named explicitly on the command line; readiness gates every send.",
                        p,
                    ))
                    .child(section(
                        "Transcript",
                        &format!(
                            "{} loaded messages rendered in a virtualized list.",
                            self.state.model.transcript.len()
                        ),
                        p,
                    )),
            )
    }
}

fn conversation_row(
    conversation: &ConversationItem,
    index: usize,
    selected: bool,
    p: &Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(("conversation", index))
        .flex()
        .flex_col()
        .gap_1()
        .px_3()
        .py_2()
        .rounded_lg()
        .bg(if selected {
            rgb(p.bubble_incoming)
        } else {
            rgb(p.sidebar_bg)
        })
        .cursor_pointer()
        .on_click(on_click)
        .child(
            div()
                .flex()
                .flex_row()
                .justify_between()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(if selected { rgb(p.accent) } else { rgb(p.text) })
                        .child(conversation.title.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(rgb(p.muted))
                        .child(conversation.time.clone()),
                ),
        )
        .child(
            div()
                .w_full()
                .truncate()
                .text_xs()
                .text_color(rgb(p.muted))
                .child(conversation.preview.clone()),
        )
}

fn message_row(message: &MessageItem, index: usize, p: &Palette) -> impl IntoElement {
    let mut meta = div()
        .flex()
        .flex_row()
        .gap_2()
        .items_center()
        .text_xs()
        .text_color(rgb(p.muted))
        .child(
            div()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(if message.outgoing {
                    rgb(p.accent)
                } else {
                    rgb(p.text)
                })
                .child(message.sender.clone()),
        )
        .child(div().child(message.time.clone()));

    if message.edited {
        meta = meta.child(div().text_color(rgb(p.subtle)).child("edited"));
    }
    if message.unsent {
        meta = meta.child(
            div()
                .px_1()
                .rounded_sm()
                .bg(rgb(0x3a2529))
                .text_color(rgb(0xff9d9d))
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

    let bubble_bg = if message.outgoing {
        rgb(p.bubble_outgoing)
    } else {
        rgb(p.bubble_incoming)
    };
    let bubble_border = if message.outgoing {
        rgb(p.bubble_border_outgoing)
    } else {
        rgb(p.bubble_border_incoming)
    };

    let mut bubble = div()
        .max_w(px(560.))
        .flex()
        .flex_col()
        .gap_1()
        .px_3()
        .py_2()
        .rounded_lg()
        .border_1()
        .border_color(bubble_border)
        .bg(bubble_bg);
    if !message.body.is_empty() {
        bubble = bubble.child(
            div()
                .text_sm()
                .line_height(px(20.))
                .line_clamp(3)
                .child(message.body.clone()),
        );
    }
    for attachment in &message.attachments {
        bubble = bubble.child(
            div()
                .flex()
                .flex_row()
                .gap_2()
                .items_center()
                .px_2()
                .py_1()
                .rounded_md()
                .bg(rgb(p.input_bg))
                .text_xs()
                .text_color(rgb(p.muted))
                .child(div().text_color(rgb(p.accent)).child("Attachment"))
                .child(div().truncate().child(attachment.clone())),
        );
    }
    if !message.reactions.is_empty() {
        let mut reactions = div().flex().flex_row().gap_1();
        for reaction in &message.reactions {
            reactions = reactions.child(
                div()
                    .px_2()
                    .py_1()
                    .rounded_full()
                    .bg(rgb(p.input_bg))
                    .text_xs()
                    .child(reaction.clone()),
            );
        }
        bubble = bubble.child(reactions);
    }

    let mut row = div()
        .id(("message", index))
        .flex()
        .flex_col()
        .justify_center()
        .gap_1()
        .w_full()
        .h(px(ROW_HEIGHT))
        .px_4()
        .overflow_hidden();
    row = if message.outgoing {
        row.items_end().child(meta)
    } else {
        row.items_start().child(meta)
    };
    row.child(bubble)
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

struct TextElement {
    input: Entity<BloomGpuiView>,
}

struct PrepaintState {
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
}

impl IntoElement for TextElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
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
            (
                SharedString::from("Type a message to the selected chat..."),
                rgb(p.subtle).into(),
            )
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
                    rgba(0x3311ff30),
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
        line.paint(bounds.origin, window.line_height(), window, cx)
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
        self.state
            .send
            .set_active_draft(self.editor.content.clone());
        cx.notify();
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
        self.state
            .send
            .set_active_draft(self.editor.content.clone());
        cx.notify();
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

fn section(title: &'static str, body: &str, p: &Palette) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(p.text))
                .child(title),
        )
        .child(div().line_height(px(18.)).child(body.to_string()))
}

fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("ctrl-q", Quit, None),
        KeyBinding::new("enter", SubmitMessage, Some("Composer")),
        KeyBinding::new("ctrl-r", RecoverDraft, None),
    ]);
    cx.on_action(|_: &Quit, cx| cx.quit());
}

fn open_view_window(
    cx: &mut App,
    commands: UnboundedSender<BridgeCommand>,
) -> gpui::WindowHandle<BloomGpuiView> {
    let bounds = Bounds::centered(None, size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)), cx);
    let window = cx
        .open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(MIN_WIDTH), px(MIN_HEIGHT))),
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some(SharedString::from("Bloom GPUI")),
                    ..Default::default()
                }),
                app_id: Some("dev.bloom.gpui".to_string()),
                ..Default::default()
            },
            move |_, cx| cx.new(|cx| BloomGpuiView::new(commands, cx)),
        )
        .expect("failed to open GPUI window");
    window
        .update(cx, |_view, window, _cx| {
            window.set_window_title("Bloom GPUI");
            window.set_app_id("dev.bloom.gpui");
        })
        .expect("failed to set GPUI window title");
    window
}

fn run_window(socket: PathBuf) {
    let bridge = Bridge::spawn(socket);
    let commands = bridge.command_sender();
    Application::new().run(move |cx: &mut App| {
        bind_keys(cx);
        let window = open_view_window(cx, commands);
        let mut bridge = bridge;
        window
            .update(cx, |_view, _window, cx| {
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
            })
            .expect("failed to start GPUI update bridge");
        cx.activate(true);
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
    fn layout_modes_match_spike_breakpoints() {
        assert_eq!(LayoutMode::for_width(1200.0), LayoutMode::Wide);
        assert_eq!(LayoutMode::for_width(900.0), LayoutMode::Compact);
        assert_eq!(LayoutMode::for_width(600.0), LayoutMode::Narrow);
        assert!(LayoutMode::Wide.shows_details());
        assert!(!LayoutMode::Compact.shows_details());
        assert_eq!(LayoutMode::Narrow.sidebar_width(), 160.0);
        assert_eq!(LayoutMode::Compact.sidebar_width(), 220.0);
    }

    #[test]
    fn palettes_are_distinct_and_theme_toggles() {
        assert_eq!(Theme::Dark.toggled(), Theme::Light);
        assert_eq!(Theme::Light.toggled(), Theme::Dark);
        assert_ne!(palette(Theme::Dark).chat_bg, palette(Theme::Light).chat_bg);
    }
}
