//! Desktop dictionary choices persist when Settings is closed.
use au_contracts::error::ErrorCode;
use au_contracts::library::DictionaryAction as Action;
use au_contracts::rt::BoxFut;
use au_ui_kit::controls::{ButtonVariants as _, Disableable as _, Sizable as _, button};
use au_ui_kit::t;
use gpui_kit::{
    App, Context, Global, IntoElement, ParentElement as _, Render, SharedString, Styled as _, Window, div, px,
};

type Request = dyn Fn(usize, Action) -> BoxFut<'static, Result<(), ErrorCode>>;
struct Dictionaries {
    local_ipadic: bool,
    status: Box<dyn Fn() -> ([bool; 2], Option<usize>)>,
    request: Box<Request>,
    pending: Option<(usize, Action)>,
    error: Option<ErrorCode>,
    revision: u64,
}
impl Global for Dictionaries {}

pub fn init(
    local_ipadic: bool,
    status: impl Fn() -> ([bool; 2], Option<usize>) + 'static,
    request: impl Fn(usize, Action) -> BoxFut<'static, Result<(), ErrorCode>> + 'static,
    cx: &mut App,
) {
    cx.set_global(Dictionaries {
        local_ipadic,
        status: Box::new(status),
        request: Box::new(request),
        pending: None,
        error: None,
        revision: 0,
    });
}

pub(super) fn available(cx: &App) -> bool {
    cx.try_global::<Dictionaries>().is_some()
}

fn run(i: usize, action: Action, cx: &mut App) {
    let state = cx.global_mut::<Dictionaries>();
    state.error = None;
    state.revision += 1;
    let revision = state.revision;
    state.pending = Some((i, action));
    let future = (state.request)(i, action);
    cx.refresh_windows();
    cx.spawn(async move |cx| {
        let result = future.await;
        cx.update(|cx| {
            let state = cx.global_mut::<Dictionaries>();
            if state.revision == revision {
                state.pending = None;
                state.error = result.err();
                cx.refresh_windows();
            }
        });
    })
    .detach();
}

pub(super) struct Control;

impl Render for Control {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = cx.global::<Dictionaries>();
        let (installed, active) = (state.status)();
        let mut column = div().flex().flex_col().gap(px(6.0));
        for (i, (name, size)) in [("IPADIC", "10.5"), ("SudachiDict", "131.4")].into_iter().enumerate() {
            let action = |key: Action, label: SharedString| {
                button(SharedString::from(format!("dictionary-{i}-{key:?}")), label)
                    .small()
                    .ghost()
                    .disabled(state.pending.is_some() && key != Action::Cancel)
                    .on_click(move |_, _, cx| run(i, key, cx))
            };
            let mut row = div().flex().flex_wrap().items_center().gap(px(4.0)).child(name);
            if state.pending == Some((i, Action::Install)) {
                row = row.child(action(Action::Cancel, t!("settings.dictionary-cancel")));
            } else if installed[i] {
                if active == Some(i) {
                    row = row
                        .child(t!("settings.dictionary-active"))
                        .child(action(Action::TurnOff, t!("settings.dictionary-none")));
                } else {
                    row = row.child(action(Action::Use, t!("settings.dictionary-use")));
                }
                row = row.child(action(Action::Remove, t!("settings.dictionary-remove")));
            } else if i == 0 && state.local_ipadic {
                row = row.child(action(Action::Install, t!("settings.dictionary-local")));
            } else {
                row = row.child(action(Action::Install, t!("settings.dictionary-download", size = size)));
            }
            column = column.child(row);
        }
        if let Some(error) = &state.error {
            let error = match error {
                ErrorCode::Offline => t!("settings.dictionary-offline"),
                ErrorCode::NotFound => t!("settings.dictionary-missing"),
                ErrorCode::Timeout => t!("settings.dictionary-timeout"),
                ErrorCode::StorageFull => t!("settings.dictionary-disk"),
                ErrorCode::Corrupt => t!("settings.dictionary-invalid"),
                ErrorCode::Internal => t!("settings.dictionary-index"),
                _ => t!("settings.dictionary-failed"),
            };
            column = column.child(error).child(
                button("dictionary-dismiss", t!("settings.dictionary-dismiss"))
                    .small()
                    .ghost()
                    .on_click(|_, _, cx| {
                        cx.global_mut::<Dictionaries>().error = None;
                        cx.refresh_windows();
                    }),
            );
        }
        column
    }
}
