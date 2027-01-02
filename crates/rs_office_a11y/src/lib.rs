// SPDX-License-Identifier: MIT OR Apache-2.0
//! Accessibility workflow for DOCX, PPTX and XLSX packages.
//!
//! ```text
//! package bytes ─► Package (entries kept as they are)
//!                    │
//!                    ├─► extract  ─► DocumentSnapshot   what the file natively says
//!                    ├─► check    ─► CheckReport        one rule profile per format
//!                    ├─► autotag  ─► ProposalSet        suggestions, never facts
//!                    └─► patch    ◄─ ChangeSet          typed native operations
//!                           │
//!                           └─► PatchResult + a new revision, read back and verified
//! ```
//!
//! [`Session`] owns the one current package of a document and its revision.
//! Every change goes through [`Session::apply`]; the bytes first opened are
//! kept and never altered. Nothing here converts to another format, and
//! saving never rebuilds a document from the snapshot: a save writes the
//! original entries with only the patched parts replaced.
//!
//! The module is plain Rust with no platform dependency, so it builds
//! natively and for `wasm32-unknown-unknown`; `crate::wasm` exposes it to
//! JavaScript as JSON in, JSON out.

pub mod autotag;
pub mod check;
pub mod error;
pub mod extract;
pub mod geometry;
pub mod host;
pub mod inspect;
pub mod model;
pub mod ns;
pub mod package;
pub mod patch;
pub mod session;
pub mod sourcemap;
pub mod style;
pub mod xml;

pub use error::{A11yError, Code, Result};
pub use model::*;
pub use package::{Limits, Package};
pub use session::Session;
