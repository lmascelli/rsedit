//! The editor's state, in compartments: groups of fields under one lock each,
//! changed by operations rather than piece by piece. A compartment reaches no
//! other, hands out no guard, never evaluates Lisp, answers with a verdict
//! rather than acting elsewhere, and does nothing slow under its lock;
//! `EditorState` coordinates them.
//!
//! Design: `doc/architettura-editor.typ, <regole-compartimenti>`.
mod buffers;
mod commands;
mod connections;
mod findings;
mod history;
mod kept_values;
mod kill_yank;
mod loader;
mod log;
mod macros;
mod menus;
mod minor_policies;
mod modes;
mod runtime;
mod tabs;
mod visits;
mod windows;

pub use buffers::{BufferRemoved, BufferRenamed, Buffers};
pub use commands::Commands;
pub use connections::Connections;
pub use findings::{Finding, Findings, Found, LineColumn, Placed, Severity};
pub(crate) use commands::{prefix_from_raw, raw_prefix};
pub use history::{DEFAULT_HISTORY_LENGTH, History, Recalled};
pub use kept_values::KeptValues;
pub use kill_yank::KillYank;
pub use loader::{FeatureState, Loader, Plugin};
pub use log::Log;
pub use macros::Macros;
pub use menus::{MenuEntry, MenuOwner, MenuPathError, Menus, SEPARATOR_PREFIX};
pub use minor_policies::{Admission, PolicyOrigin, Refusal};
#[cfg(test)]
pub(crate) use minor_policies::{DecidedBy, MinorPolicies};
pub(crate) use modes::AutoMode;
pub use modes::{Binding, BindingSource, HookDeclaration, HookScope, Modes};
pub use runtime::Runtime;
pub use tabs::{TabRemoved, Tabs};
#[cfg(test)]
pub(crate) use visits::PLACES_LIMIT;
pub use visits::{DEFAULT_RECENT_FILES_LENGTH, Visits};
pub use windows::{ClickCount, Hit, MouseDrag, Scrolled, WindowRemoved, Windows};
