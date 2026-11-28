//! Windows over any page for a person's allocations and for hours, which have no address.

// modules {{{
use leptos::prelude::*;
use uuid::Uuid;

use crate::{
    allocations::AllocationsWindow, availability::AvailabilityWindow, nav::Availability,
    ui::use_sync,
};
// }}}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Popup {
    Allocations(Uuid),
    Hours(Availability),
}

#[derive(Clone, Copy)]
struct PopupWindow(RwSignal<Option<Popup>>);

pub fn provide_popup() -> RwSignal<Option<Popup>> {
    let open = RwSignal::new(None);
    provide_context(PopupWindow(open));
    open
}

/// Made while a page is being built, so a click can use it later
pub fn use_open_popup() -> Callback<Popup> {
    let open = expect_context::<PopupWindow>().0;
    Callback::new(move |popup| open.set(Some(popup)))
}

// PopupView {{{
#[component]
pub fn PopupView() -> impl IntoView {
    let open = expect_context::<PopupWindow>().0;
    let close = Callback::new(move |()| open.set(None));
    let sync = use_sync();
    // only an admin changes other people's hours and the defaults
    let allowed = move |popup: Popup| {
        let (me, admin) = sync
            .me
            .with(|m| m.as_ref().map_or((None, false), |m| (Some(m.id), m.admin)));
        match popup {
            Popup::Hours(Availability::Default) => admin,
            Popup::Hours(Availability::User(user)) => admin || Some(user) == me,
            _ => true,
        }
    };
    move || {
        open.get().filter(|p| allowed(*p)).map(|popup| match popup {
            Popup::Allocations(of) => {
                view! { <AllocationsWindow of=of on_close=close /> }.into_any()
            }
            Popup::Hours(of) => view! { <AvailabilityWindow of=of on_close=close /> }.into_any(),
        })
    }
}
// }}}
