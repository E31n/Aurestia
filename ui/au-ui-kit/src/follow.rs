use std::sync::Arc;

use gpui_kit::Context;
use tokio::sync::watch;

/// After every change of a slice, runs `take` with the new value and draws the view again. Ends with the view.
///
/// Call it when the view is made, and take the value that is there already from `slice.borrow()`. A view that reads the
/// slice while it draws needs nothing in `take`.
///
/// ```ignore
/// follow(&ui.engine.slices().queue, cx, |view: &mut Self, queue, _| view.rows = rows_of(&queue));
/// ```
pub fn follow<V: 'static, T: 'static>(
    slice: &watch::Receiver<Arc<T>>,
    cx: &mut Context<V>,
    take: impl Fn(&mut V, Arc<T>, &mut Context<V>) + 'static,
) {
    observe(slice, cx, move |view, new, cx| {
        take(view, new, cx);
        cx.notify();
    });
}

/// Like [`follow`], but only update and redraw when the fields the view displays change.
pub fn follow_when<V: 'static, T: 'static>(
    slice: &watch::Receiver<Arc<T>>,
    cx: &mut Context<V>,
    changed: impl Fn(&T, &T) -> bool + 'static,
    take: impl Fn(&mut V, Arc<T>, &mut Context<V>) + 'static,
) {
    let mut previous = slice.borrow().clone();
    observe(slice, cx, move |view, new, cx| {
        if changed(&previous, &new) {
            previous = new.clone();
            take(view, new, cx);
            cx.notify();
        }
    });
}

fn observe<V: 'static, T: 'static>(
    slice: &watch::Receiver<Arc<T>>,
    cx: &mut Context<V>,
    mut take: impl FnMut(&mut V, Arc<T>, &mut Context<V>) + 'static,
) {
    let mut slice = slice.clone();
    cx.spawn(async move |view, cx| {
        while slice.changed().await.is_ok() {
            let new = slice.borrow_and_update().clone();
            let there = view.update(cx, |view, cx| {
                take(view, new, cx);
            });
            if there.is_err() {
                break;
            }
        }
    })
    .detach();
}
