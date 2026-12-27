//! In-app centered modal sheets and confirmation dialog host.
use super::controls::{Kind, action, caption};
use crate::theme;
use nsh_core::{element::Accessible, prelude::*};

pub fn modal(
    title: impl Into<SharedString>,
    body: View,
    actions: View,
    on_cancel: impl Fn() + 'static,
) -> AnyElement {
    let title = title.into();
    nsh_base::dialog()
        .label(title.clone())
        .close_on_escape(true)
        .on_cancel(on_cancel)
        .child(
            view()
                .flex_1()
                .w_full()
                .h_full()
                .items_center()
                .justify_center()
                .bg(theme::scrim())
                .child(
                    view()
                        .w(px(400.))
                        .max_w(px(440.))
                        .rounded(px(14.))
                        .bg(theme::modal_bg())
                        .border_1()
                        .border_color(theme::card_border())
                        .shadow_lg()
                        .flex_col()
                        .gap(px(14.))
                        .p(px(20.))
                        .child(
                            text(title)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::ink())
                                .text_size(px(14.5)),
                        )
                        .child(scroll().max_h(px(380.)).child(body))
                        .child(
                            actions
                                .w_full()
                                .flex_row()
                                .gap(px(8.))
                                .items_center()
                                .justify_end(),
                        ),
                ),
        )
        .into_element()
}

#[allow(dead_code)]
#[derive(Default)]
struct OneshotState {
    result: Option<bool>,
    waker: Option<std::task::Waker>,
}

#[allow(dead_code)]
struct Oneshot(std::rc::Rc<std::cell::RefCell<OneshotState>>);

impl Drop for Oneshot {
    fn drop(&mut self) {
        if self.0.borrow().result.is_none() {
            let slot = nsh_core::element::global::<ModalSlot>();
            if slot
                .get_untracked()
                .0
                .as_ref()
                .is_some_and(|p| std::rc::Rc::ptr_eq(&p.answer, &self.0))
            {
                slot.set(ModalSlot(None));
            }
        }
    }
}

impl std::future::Future for Oneshot {
    type Output = bool;
    fn poll(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<bool> {
        let mut s = self.0.borrow_mut();
        if let Some(v) = s.result.take() {
            std::task::Poll::Ready(v)
        } else {
            s.waker = Some(cx.waker().clone());
            std::task::Poll::Pending
        }
    }
}

#[derive(Clone)]
struct ModalPrompt {
    title: String,
    body: std::rc::Rc<dyn Fn() -> View>,
    confirm_label: &'static str,
    cancel_label: Option<&'static str>,
    confirm_kind: Kind,
    answer: std::rc::Rc<std::cell::RefCell<OneshotState>>,
}

#[derive(Clone, Default)]
struct ModalSlot(Option<ModalPrompt>);

fn resolve_modal(answer: &std::rc::Rc<std::cell::RefCell<OneshotState>>, value: bool) {
    nsh_core::element::global::<ModalSlot>().set(ModalSlot(None));
    let mut s = answer.borrow_mut();
    if s.result.is_none() {
        s.result = Some(value);
        if let Some(w) = s.waker.take() {
            w.wake();
        }
    }
}

/// Present a centered in-app confirmation modal and await the user's choice.
#[allow(dead_code)]
pub async fn confirm_dialog(
    title: String,
    message: String,
    confirm_label: &'static str,
    cancel_label: Option<&'static str>,
    confirm_kind: Kind,
) -> bool {
    confirm_body(
        title,
        move || view().child(caption(message.clone())),
        confirm_label,
        cancel_label,
        confirm_kind,
    )
    .await
}

pub async fn confirm_body(
    title: String,
    body: impl Fn() -> View + 'static,
    confirm_label: &'static str,
    cancel_label: Option<&'static str>,
    confirm_kind: Kind,
) -> bool {
    let slot = nsh_core::element::global::<ModalSlot>();
    if let Some(prev) = slot.get_untracked().0 {
        resolve_modal(&prev.answer, false);
    }
    let answer = std::rc::Rc::new(std::cell::RefCell::new(OneshotState::default()));
    slot.set(ModalSlot(Some(ModalPrompt {
        title,
        body: std::rc::Rc::new(body),
        confirm_label,
        cancel_label,
        confirm_kind,
        answer: answer.clone(),
    })));
    Oneshot(answer).await
}

/// Global in-app modal host mounted at the top of the main window.
pub fn modal_host() -> impl IntoElement {
    dynamic(|| {
        let Some(prompt) = nsh_core::element::global::<ModalSlot>().get().0 else {
            return view().into_element();
        };
        let mut actions = view();
        if let Some(cancel) = prompt.cancel_label {
            let answer = prompt.answer.clone();
            actions = actions.child(action(cancel, Kind::Quiet, move || {
                resolve_modal(&answer, false);
            }));
        }
        let answer = prompt.answer.clone();
        actions = actions.child(action(
            prompt.confirm_label,
            prompt.confirm_kind,
            move || {
                resolve_modal(&answer, true);
            },
        ));
        let on_cancel_answer = prompt.answer.clone();
        modal(prompt.title, (prompt.body)(), actions, move || {
            resolve_modal(&on_cancel_answer, false)
        })
    })
}
