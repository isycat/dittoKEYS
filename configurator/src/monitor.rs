//! Opt-in Windows debug check. Move only this test instance and compare
//! the active display, winit and Compost after real DPI change events.
use compost_ui::{PluginContext, dp, launch, time::delay, winit::dpi::PhysicalPosition};
use std::time::Duration;

pub(super) fn check() {
    if std::env::args_os().nth(1).as_deref() != Some(std::ffi::OsStr::new("--check-monitors")) {
        return;
    }
    launch((), async {
        delay(Duration::from_millis(300)).await;
        let context = PluginContext::current().expect("desktop session");
        let window = context.window_handle();
        let original = window.current_monitor().expect("initial display");
        let mut displays: Vec<_> = window.available_monitors().collect();
        displays.sort_by_key(|m| (m.position().y, m.position().x));
        displays.push(original);
        let mut failures = 0;
        for display in displays {
            let pos = display.position();
            let size = display.size();
            let expected = display.scale_factor();
            let outer = window.outer_size();
            // Centre the window even on a portrait screen narrower than it.
            window.set_outer_position(PhysicalPosition::new(
                pos.x + (size.width as i32 - outer.width as i32) / 2,
                pos.y + (size.height as i32 - outer.height as i32) / 2,
            ));
            delay(Duration::from_millis(450)).await;
            let current = window.current_monitor();
            let matched = current.as_ref() == Some(&display)
                && (window.scale_factor() - expected).abs() < 0.001
                && (dp::scale_factor() - expected).abs() < 0.001;
            failures += usize::from(!matched);
            println!(
                "Display {expected:.2}, winit {:.2}, Compost {:.2}, client {:?}, match {matched}",
                window.scale_factor(),
                dp::scale_factor(),
                window.inner_size()
            );
        }
        println!("Monitor check finished with {failures} failures");
        context.desktop().request_close();
        assert_eq!(failures, 0);
    });
}
