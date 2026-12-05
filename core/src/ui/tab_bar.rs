//! What names a tab outside the compartment that holds it: [`TabId`], the
//! number the windows file a hidden tree under and Lisp is given.
//!
//! Design: `doc/architettura-editor.typ, <le-tab>`.
use crate::ELispExp;
use crate::buffer::BufferTrait;

/// A tab's identity: a number never given again, as a window's is, so that a
/// number a module keeps cannot come to name a tab made after.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TabId(pub usize);

impl std::fmt::Display for TabId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl<B: BufferTrait> From<TabId> for ELispExp<B> {
    fn from(id: TabId) -> Self {
        ELispExp::number(id.0 as f64)
    }
}
