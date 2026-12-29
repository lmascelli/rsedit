//! What a front end can do: kept by the editor as it was declared, and
//! sent by a session's client in a frame of its own, whose entries a reader
//! that does not know them skips; and what is asked only of one that can.
//!
//! Design: `doc/architettura-editor.typ, <capacita>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::create_global_env;
    use crate::screen::{FromClient, Message};
    use crate::ui::Capabilities;
    use crate::wire::{Frame, Writer, write_frame};
    use risp::{Parser, eval};

    fn sent_and_read(message: &FromClient) -> Option<FromClient> {
        let mut bytes = Vec::new();
        message.write_to(&mut bytes).expect("write");
        FromClient::read_from(&mut bytes.as_slice()).expect("read")
    }

    #[test]
    fn an_editor_composes_for_a_grid_of_cells_until_told_otherwise() {
        let (ctx, _env) = create_global_env::<GapBuffer>().expect("global env");
        assert_eq!(ctx.capabilities(), Capabilities::default());
        ctx.set_capabilities(Capabilities::default());
        assert_eq!(ctx.capabilities(), Capabilities::default());
    }

    #[test]
    fn capabilities_cross_the_wire_unchanged() {
        let sent = FromClient::Capabilities(Capabilities::default());
        assert_eq!(sent_and_read(&sent), Some(sent));
    }

    #[test]
    fn a_window_to_maximize_crosses_the_wire_and_is_what_all_have() {
        let window = Capabilities::default().with_maximize(true);
        let sent = FromClient::Capabilities(window);
        assert_eq!(sent_and_read(&sent), Some(sent));
        assert!(window.common(window).maximize);
        assert!(!window.common(Capabilities::default()).maximize);
    }

    #[test]
    fn maximizing_is_asked_on_one_snapshot_of_a_front_end_that_can() {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        let toggle = || {
            let form = Parser::new("(toggle-frame-maximized)").next().unwrap();
            eval(&form, env.clone(), &ctx).unwrap().is_truthy()
        };
        let asked = || ctx.snapshot(&env, 80, 24).toggle_maximized;

        // One that cannot is not asked, and the user is told.
        assert!(!toggle());
        assert!(!asked());
        assert_eq!(
            ctx.visible_message(&env).as_deref(),
            Some("This front end has no window it can maximize")
        );

        ctx.set_capabilities(Capabilities::default().with_maximize(true));
        assert!(!asked(), "nothing was left over");
        assert!(toggle());
        assert!(asked());
        assert!(!asked(), "asked once");

        // Twice before a snapshot is as it was.
        toggle();
        toggle();
        assert!(!asked());
    }

    #[test]
    fn a_capability_the_reader_does_not_know_is_skipped() {
        // What a newer client sends: entries with codes no capability of
        // this version has, each with a value of its own length.
        let mut w = Writer::new();
        w.count(2);
        w.u16(0xfff0).bytes(&[1, 2, 3]);
        w.u16(0xfff1).bytes(&[]);
        let mut bytes = Vec::new();
        write_frame(
            &mut bytes,
            &Frame {
                kind: Message::Capabilities,
                number: 0,
                body: w.into_bytes(),
            },
        )
        .expect("write");
        let read = FromClient::read_from(&mut bytes.as_slice()).expect("read");
        assert_eq!(
            read,
            Some(FromClient::Capabilities(Capabilities::default()))
        );
    }
}
