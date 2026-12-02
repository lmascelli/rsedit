//! Which machine a name is on: `EditorState::host_of`, for now always this
//! one, with the name whole, whatever the name.
//!
//! Design: `doc/architettura-editor.typ, <smistamento>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::create_global_env;
    use crate::host::Host;

    #[test]
    fn a_local_name_is_on_this_machine_whole() {
        let (ctx, _env) = create_global_env::<GapBuffer>().expect("global env");
        assert_eq!(
            ctx.host_of("/etc/hosts"),
            (Host::Local, "/etc/hosts".to_string())
        );
    }

    #[test]
    fn a_remote_name_is_on_this_machine_whole_until_there_are_connections() {
        let (ctx, _env) = create_global_env::<GapBuffer>().expect("global env");
        assert_eq!(
            ctx.host_of("/ssh:dev:/etc/hosts"),
            (Host::Local, "/ssh:dev:/etc/hosts".to_string())
        );
    }
}
