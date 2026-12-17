//! Ask before leaving an active Web Serial session. Browsers can suppress
//! this prompt, so the workspace also shows a persistent warning.
use std::cell::RefCell;
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use web_sys::Event;

type Listener = Closure<dyn FnMut(Event)>;
thread_local! {
    static GUARD: RefCell<Option<Listener>> = const { RefCell::new(None) };
}

pub fn set(running: bool) {
    let Some(window) = web_sys::window() else {
        return;
    };
    GUARD.with_borrow_mut(|guard| match (running, guard.as_ref()) {
        (true, None) => {
            let listener: Listener = Closure::new(|event: Event| {
                event.prevent_default();
                let _ = js_sys::Reflect::set(event.as_ref(), &"returnValue".into(), &JsValue::TRUE);
            });
            if window
                .add_event_listener_with_callback("beforeunload", listener.as_ref().unchecked_ref())
                .is_ok()
            {
                *guard = Some(listener);
            }
        }
        (false, Some(listener)) => {
            if window
                .remove_event_listener_with_callback(
                    "beforeunload",
                    listener.as_ref().unchecked_ref(),
                )
                .is_ok()
            {
                *guard = None;
            }
        }
        _ => {}
    });
}
