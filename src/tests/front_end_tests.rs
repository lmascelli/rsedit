//! The front end's trait: the calls that start the editor on a front end,
//! in the order the editor needs them.
//!
//! Design: `doc/architettura-editor.typ, <front-end>`.
use crate::backend::Local;
use crate::front_end::FrontEnd;
use rsedit_core::{Capabilities, ELispExp, GapBuffer, create_global_env, isolate_config_for_tests};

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
