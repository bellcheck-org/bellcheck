//! Shared helpers for reading `syn` syntax trees.
//!
//! Helpers are added here as the rules need them: finding `#[contractimpl]`
//! blocks, resolving the last segment of a type with simple `use` aliases, and
//! checking whether an expression mentions a tracked local.
