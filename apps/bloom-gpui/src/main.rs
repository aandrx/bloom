//! Read-only GPUI client skeleton for Bloom.
//!
//! The window shows the conversation list and the selected transcript loaded
//! from a daemon socket named explicitly on the command line. It never sends,
//! saves drafts, opens attachments, or falls back to a default socket path.

use std::ops::Range;
use std::path::PathBuf;

use bloom_domain::ConversationId;
use bloom_gpui::args::{parse_args, usage, Launch};
use bloom_gpui::bridge::{Bridge, BridgeCommand};
use bloom_gpui::model::{ClientModel, ConversationItem, MessageItem};
use futures::channel::mpsc::UnboundedSender;
use gpui::{
    actions, div, prelude::*, px, rgb, size, uniform_list, App, Application, Bounds, ClickEvent,
    Context, KeyBinding, Render, SharedString, UniformListScrollHandle, Window, WindowBounds,
    WindowOptions,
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

actions!(bloom_gpui, [Quit]);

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
    model: ClientModel,
    theme: Theme,
    commands: UnboundedSender<BridgeCommand>,
    scroll_handle: UniformListScrollHandle,
}

impl BloomGpuiView {
    fn new(commands: UnboundedSender<BridgeCommand>) -> Self {
        Self {
            model: ClientModel::default(),
            theme: Theme::Dark,
            commands,
            scroll_handle: UniformListScrollHandle::new(),
        }
    }

    fn toggle_theme(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.theme = self.theme.toggled();
        cx.notify();
    }

    fn select_conversation(&mut self, id: ConversationId, cx: &mut Context<Self>) {
        if self.model.begin_select(id.clone()) {
            let _ = self.commands.unbounded_send(BridgeCommand::Select(id));
            self.scroll_handle = UniformListScrollHandle::new();
            cx.notify();
        }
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
        if self.model.conversations.is_empty() {
            list = list.child(
                div()
                    .px_3()
                    .py_2()
                    .text_xs()
                    .text_color(rgb(p.muted))
                    .child(if self.model.loading {
                        "Loading conversations..."
                    } else {
                        "No conversations"
                    }),
            );
        }
        for (index, conversation) in self.model.conversations.iter().enumerate() {
            let selected = self.model.selected.as_ref() == Some(&conversation.id);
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
                                "{} chats · read-only",
                                self.model.conversations.len()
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
                    .child("Explicit socket · no sending"),
            )
    }

    fn render_transcript(
        &self,
        p: &Palette,
        layout: LayoutMode,
        toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let message_count = self.model.transcript.len();
        let title = self
            .model
            .visible_title
            .clone()
            .unwrap_or_else(|| "Bloom".to_string());
        let status = match &self.model.error {
            Some(error) => error.clone(),
            None => format!(
                "{} · read-only · {} message{} · {} layout",
                self.model.connection.label(),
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
                        .text_color(rgb(if self.model.error.is_some() {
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
            let message = if self.model.error.is_some() {
                "No transcript loaded."
            } else if self.model.loading {
                "Loading conversation..."
            } else if self.model.selected.is_some() {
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
                        "bloom-read-only-transcript",
                        message_count,
                        cx.processor(
                            |this: &mut BloomGpuiView,
                             range: Range<usize>,
                             _window: &mut Window,
                             _cx: &mut Context<BloomGpuiView>| {
                                let p = palette(this.theme);
                                range
                                    .map(|index| {
                                        message_row(&this.model.transcript[index], index, &p)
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
            .child(disabled_composer(p))
    }

    fn render_details(&self, p: &Palette) -> impl IntoElement {
        let title = self
            .model
            .visible_title
            .clone()
            .unwrap_or_else(|| "No conversation selected".to_string());
        let participant_count = self
            .model
            .conversations
            .iter()
            .find(|conversation| self.model.selected.as_ref() == Some(&conversation.id))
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
                        "{participant_count} participant{} · synthetic read-only view",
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
                        "Read-only",
                        "Sending, drafts, attachments and actions are disabled.",
                        p,
                    ))
                    .child(section(
                        "Connection",
                        "Connected only to the socket named explicitly on the command line.",
                        p,
                    ))
                    .child(section(
                        "Transcript",
                        &format!(
                            "{} loaded messages rendered in a virtualized list.",
                            self.model.transcript.len()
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

fn disabled_composer(p: &Palette) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .px_4()
        .py_3()
        .border_t_1()
        .border_color(rgb(p.border))
        .bg(rgb(p.composer_bg))
        .child(
            div()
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
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .text_color(rgb(p.subtle))
                        .child("Read-only GPUI client - sending is not available"),
                )
                .child(
                    div()
                        .px_3()
                        .py_1()
                        .rounded_md()
                        .bg(rgb(p.button_bg))
                        .text_xs()
                        .text_color(rgb(p.muted))
                        .child("Send (disabled)"),
                ),
        )
        .child(
            div()
                .text_xs()
                .text_color(rgb(p.subtle))
                .child("No composer input, draft writes, attachment actions or daemon mutations."),
        )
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
                    title: Some(SharedString::from("Bloom GPUI (read-only)")),
                    ..Default::default()
                }),
                app_id: Some("dev.bloom.gpui".to_string()),
                ..Default::default()
            },
            move |_, cx| cx.new(|_| BloomGpuiView::new(commands)),
        )
        .expect("failed to open GPUI window");
    window
        .update(cx, |_view, window, _cx| {
            window.set_window_title("Bloom GPUI (read-only)");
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
                            if view.model.apply_update(update) {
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
