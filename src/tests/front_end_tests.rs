//! The front end's trait: the calls that start the editor on a front end,
//! in the order the editor needs them, and what a frame asks of it. From
//! outside the core, as any front end sees it.
//!
//! Design: `doc/architettura-editor.typ, <front-end>`.
use rsedit_core::{
    Capabilities, ELispExp, FrameSnapshot, FrontEnd, GapBuffer, Local, create_global_env,
    isolate_config_for_tests,
};
use std::cell::Cell;

/// A front end of a fixed size, which declares nothing.
struct Fixed;

impl FrontEnd for Fixed {
    fn first_size(&self) -> (usize, usize) {
        (77, 21)
    }

    fn waker(&self) -> Box<dyn Fn() + Send + Sync + 'static> {
        Box::new(|| {})
    }
}

#[test]
fn starting_a_front_end_declares_it_and_gives_the_frame_its_first_size() {
    isolate_config_for_tests();
    let (state, env) = create_global_env::<GapBuffer>().expect("global env");
    Fixed.start(&Local::new(&state, env.clone()));
    assert_eq!(state.capabilities(), Capabilities::default());
    let number = |name: &str| match env.get_variable(name) {
        Some(ELispExp::Number(n)) => n,
        other => panic!("{name} is {other:?}"),
    };
    assert_eq!((number("frame-width"), number("frame-height")), (77., 21.));
}

/// A front end with a window, which counts the times it was maximized and
/// the times it filled the screen, or was given back its size.
#[derive(Default)]
struct Windowed {
    maximized: Cell<usize>,
    fullscreen: Cell<usize>,
}

impl FrontEnd for Windowed {
    fn first_size(&self) -> (usize, usize) {
        (80, 24)
    }

    fn waker(&self) -> Box<dyn Fn() + Send + Sync + 'static> {
        Box::new(|| {})
    }

    fn toggle_maximized(&self) {
        self.maximized.set(self.maximized.get() + 1);
    }

    fn toggle_fullscreen(&self) {
        self.fullscreen.set(self.fullscreen.get() + 1);
    }
}

#[test]
fn a_frame_that_asks_toggles_the_window_and_another_does_not() {
    let front = Windowed::default();
    let toggled = || (front.maximized.get(), front.fullscreen.get());
    front.carry_out(&FrameSnapshot::default());
    assert_eq!(toggled(), (0, 0));
    let maximize = FrameSnapshot {
        toggle_maximized: true,
        ..FrameSnapshot::default()
    };
    front.carry_out(&maximize);
    assert_eq!(toggled(), (1, 0));
    let fullscreen = FrameSnapshot {
        toggle_fullscreen: true,
        ..FrameSnapshot::default()
    };
    front.carry_out(&fullscreen);
    assert_eq!(toggled(), (1, 1));
    // One that says nothing of them does nothing.
    Fixed.carry_out(&maximize);
    Fixed.carry_out(&fullscreen);
}
