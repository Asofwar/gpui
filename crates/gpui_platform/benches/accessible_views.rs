//! Frames of a window made of cached views, with and without assistive technology connected.
//! Run with `--features bench-support`.
//!
//! Every frame changes one view and leaves the others as they were, like a clock, a caret or
//! a new message in one pane of a window. `off` is the cost without assistive technology.
//! `on` includes building the accessibility tree in GPUI and updating the tree that AccessKit's
//! platform adapters keep, but not what they tell the system about the changes.

use std::{borrow::Cow, fmt, time::Duration};

use gpui::{
    App, AppContext as _, BenchAppContext, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, StyleRefinement,
    Styled as _, Window, accesskit::Role, div, px, rgb, size,
};

const WINDOW_WIDTH: f32 = 1280.;
const WINDOW_HEIGHT: f32 = 800.;
const PANES_PER_ROW: usize = 4;
const ROW_HEIGHT: f32 = 22.;
const STATUS_HEIGHT: f32 = 24.;

static FONTS: &[&[u8]] = &[
    include_bytes!("../../../assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf"),
    include_bytes!("../../../assets/fonts/ibm-plex-sans/IBMPlexSans-SemiBold.ttf"),
];

struct Row {
    title: SharedString,
    preview: SharedString,
    unread: bool,
}

/// A list of rows, each a list item that holds a button.
struct Pane {
    title: SharedString,
    rows: Vec<Row>,
}

impl Pane {
    fn new(index: usize, rows: usize) -> Self {
        Self {
            title: format!("Folder {index}").into(),
            rows: (0..rows)
                .map(|row| Row {
                    title: format!("Conversation {index}.{row}").into(),
                    preview: format!("Message {} of the conversation", row * 7 % 90).into(),
                    unread: row % 3 == 0,
                })
                .collect(),
        }
    }
}

impl Render for Pane {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("pane")
            .role(Role::List)
            .aria_label(self.title.clone())
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(0xffffff))
            .border_1()
            .border_color(rgb(0xe5e7eb))
            .children(self.rows.iter().enumerate().map(|(index, row)| {
                div()
                    .id(index)
                    .role(Role::ListItem)
                    .aria_label(row.title.clone())
                    .aria_description(row.preview.clone())
                    .aria_position_in_set(index + 1)
                    .aria_size_of_set(self.rows.len())
                    .flex()
                    .flex_row()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .h(px(ROW_HEIGHT))
                    .px(px(8.))
                    .child(div().flex_1().child(row.title.clone()))
                    .child(
                        div()
                            .id("read")
                            .role(Role::Button)
                            .aria_label(if row.unread {
                                "Mark as read"
                            } else {
                                "Mark as unread"
                            })
                            .on_click(|_, _, _| {})
                            .size(px(12.))
                            .rounded_full()
                            .bg(rgb(if row.unread { 0x6366f1 } else { 0xe5e7eb })),
                    )
            }))
    }
}

/// The view that changes in every frame.
struct Status {
    ticks: usize,
}

impl Render for Status {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let text: SharedString = format!("Synced {} messages", self.ticks).into();
        div()
            .id("status")
            .role(Role::Status)
            .aria_label(text.clone())
            .size_full()
            .child(text)
    }
}

struct Workspace {
    panes: Vec<Entity<Pane>>,
    status: Entity<Status>,
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let pane_width = WINDOW_WIDTH / PANES_PER_ROW as f32;
        let lines = self.panes.len().div_ceil(PANES_PER_ROW);
        let pane_height = (WINDOW_HEIGHT - STATUS_HEIGHT) / lines as f32;
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0xf8fafc))
            .font_family("IBM Plex Sans")
            .text_size(px(13.))
            .text_color(rgb(0x111827))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .children(self.panes.iter().map(|pane| {
                        pane.clone().cached(
                            StyleRefinement::default()
                                .w(px(pane_width))
                                .h(px(pane_height)),
                        )
                    })),
            )
            .child(
                self.status.clone().cached(
                    StyleRefinement::default()
                        .w(px(WINDOW_WIDTH))
                        .h(px(STATUS_HEIGHT)),
                ),
            )
    }
}

#[derive(Clone, Copy)]
struct Scenario {
    assistive_technology: bool,
    panes: usize,
    rows: usize,
}

impl fmt::Display for Scenario {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let state = if self.assistive_technology {
            "on"
        } else {
            "off"
        };
        write!(formatter, "{state}-{}x{}", self.panes, self.rows)
    }
}

fn scenarios() -> Vec<Scenario> {
    [(4, 15), (16, 15), (16, 30)]
        .into_iter()
        .flat_map(|(panes, rows)| {
            [false, true].map(|assistive_technology| Scenario {
                assistive_technology,
                panes,
                rows,
            })
        })
        .collect()
}

/// The accessibility tree without the frame's time and number.
fn accessibility_tree(window: &Window) -> Option<String> {
    let json = window.debug_a11y_tree_json()?;
    let nodes = json.find("\"nodes\"").expect("the dump has nodes");
    Some(json[nodes..].to_owned())
}

#[gpui::bench(inputs = scenarios(), input_name = "accessibility", group = "AccessibleViews")]
fn unchanged_views(scenario: &Scenario, cx: &mut BenchAppContext) {
    let scenario = *scenario;
    cx.update(|cx: &mut App| {
        cx.text_system()
            .add_fonts(FONTS.iter().map(|font| Cow::Borrowed(*font)).collect())
    })
    .expect("failed to load fonts");

    let mut window = cx.add_empty_window();
    window.simulate_resize(size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)));
    let status = window.update(|window, cx| {
        let status = cx.new(|_| Status { ticks: 0 });
        window.replace_root(cx, |_, cx| Workspace {
            panes: (0..scenario.panes)
                .map(|index| cx.new(|_| Pane::new(index, scenario.rows)))
                .collect(),
            status: status.clone(),
        });
        status
    });
    cx.run_until_idle();
    if scenario.assistive_technology {
        window.simulate_accessibility_activation();
    }
    window.update(|window, _| {
        assert_eq!(window.is_a11y_active(), scenario.assistive_technology);
        window.refresh();
    });
    cx.run_until_idle();

    cx.bench_renderer(status.clone(), |status, _, cx| {
        status.ticks += 1;
        cx.notify();
    });

    // Assistive technology must see what a full render reports.
    let mut accessibility_tree = |refresh: bool| {
        window.update(|window, cx| {
            window.set_a11y_debug_capture(true);
            status.update(cx, |_, cx| cx.notify());
            if refresh {
                window.refresh();
            }
        });
        cx.run_until_idle();
        window.update(|window, _| accessibility_tree(window))
    };
    let reported = accessibility_tree(false);
    assert_eq!(reported.is_some(), scenario.assistive_technology);
    let rendered = accessibility_tree(true);
    assert!(
        reported == rendered,
        "{scenario}: a frame's accessibility tree differs from a full render's"
    );
    if let Some(tree) = rendered {
        let expected = scenario.panes * scenario.rows;
        assert_eq!(tree.matches("\"ListItem\"").count(), expected);
        assert_eq!(tree.matches("\"Button\"").count(), expected);
        let ticks = window.update(|_, cx| status.read(cx).ticks);
        assert!(tree.contains(&format!("Synced {ticks} messages")));
    }
}

gpui::bench_group! {
    name = benches;
    config = criterion::Criterion::default()
        .sample_size(20)
        .warm_up_time(Duration::from_millis(500))
        .measurement_time(Duration::from_secs(3))
        .without_plots();
    targets = unchanged_views
}
gpui::bench_main!(benches);
