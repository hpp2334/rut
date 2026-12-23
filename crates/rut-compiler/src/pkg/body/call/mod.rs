//! Calls — the dispatch and its lanes: the fn-value call, the bare-path ladder, the qualified and dep-module calls, the used-fn foreign lane, static calls on a named head, and the used-generic-fn lane.
mod builtin;
mod dispatch;
mod field;
mod foreign;
mod foreign_generic;
mod foreign_struct;
mod free;
mod inline;
mod method;
mod path;
mod placeholder;
mod qualified;
mod r#static;
mod trait_static;
pub(crate) use inline::Splice;
pub(crate) use r#static::ResolvedHead;
