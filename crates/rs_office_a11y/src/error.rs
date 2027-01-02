// SPDX-License-Identifier: MIT OR Apache-2.0
//! The error every accessibility call fails with: a stable code a host can
//! branch on, a sentence for a person, and optional detail.

use serde::{Deserialize, Serialize};

/// Why a call was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Code {
    /// The bytes are not a readable ZIP package.
    InvalidPackage,
    /// The package is not DOCX, PPTX or XLSX.
    UnsupportedFormat,
    /// A part is not well-formed XML.
    InvalidXml,
    /// A part is XML in an encoding other than UTF-8; it is preserved but not read.
    UnsupportedEncoding,
    /// A size or count limit was passed.
    LimitExceeded,
    /// The request is not valid JSON for its schema.
    InvalidArgument,
    /// The schema version of a request is not one this build reads.
    SchemaMismatch,
    /// The change set names another document.
    DocumentMismatch,
    /// The change set was made against an earlier revision or package hash.
    RevisionStale,
    /// The target is not in the current revision.
    TargetNotFound,
    /// The target is there but its content differs from what the request recorded.
    TargetStale,
    /// More than one native object answers to the target.
    TargetAmbiguous,
    /// The current value differs from the value the request expected.
    PreconditionFailed,
    /// The operation kind has no native writer for this format or target.
    OperationUnsupported,
    /// Applying the operation would change something it must not.
    OperationBlocked,
    /// Two edits in one transaction change the same text of a part.
    PatchConflict,
    /// The edited package failed validation and was discarded.
    PatchInvalid,
    /// There is nothing to undo or redo.
    NothingToUndo,
    /// A later change touched the same target, so the earlier one cannot be reversed alone.
    UndoBlocked,
}

/// An error with a stable code.
#[derive(Debug, Clone, Serialize)]
pub struct A11yError {
    /// Stable code.
    pub code: Code,
    /// One sentence saying what happened.
    pub message: String,
    /// Structured detail, when there is any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

impl A11yError {
    /// An error with no detail.
    pub fn new(code: Code, message: impl Into<String>) -> Self {
        A11yError {
            code,
            message: message.into(),
            detail: None,
        }
    }

    /// Attach structured detail.
    pub fn with_detail(mut self, detail: serde_json::Value) -> Self {
        self.detail = Some(detail);
        self
    }

    /// The error as the JSON text hosts receive: `{code, message, detail?}`.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self)
            .unwrap_or_else(|_| "{\"code\":\"INVALID_ARGUMENT\"}".to_string())
    }
}

impl std::fmt::Display for A11yError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.code, self.message)
    }
}

impl std::error::Error for A11yError {}

/// Result of an accessibility call.
pub type Result<T> = std::result::Result<T, A11yError>;
