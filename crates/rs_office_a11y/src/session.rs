// SPDX-License-Identifier: MIT OR Apache-2.0
//! The revision coordinator: one document, one authoritative package, one
//! revision counter.
//!
//! The bytes first opened are kept and never changed. Every mutation — a
//! change set, an undo, a redo — is staged on a copy that shares the
//! untouched parts, validated, read back, and only then becomes the current
//! revision. A change set made against an earlier revision or another
//! package hash is refused whole.

use std::collections::BTreeSet;
use std::sync::Arc;

use serde_json::json;

use super::autotag;
use super::check;
use super::error::{A11yError, Code, Result};
use super::extract;
use super::model::*;
use super::package::{Limits, Package, sha256_hex};
use super::patch::{self, Restore, Staged};
use super::sourcemap;

struct Entry {
    seq: u64,
    revision: u64,
    label: String,
    applied: bool,
    operations: Vec<Operation>,
    parts: Vec<String>,
    changes_rendering: bool,
    restores: Vec<Restore>,
}

/// An open document.
pub struct Session {
    document_id: String,
    format: Format,
    original_bytes: Arc<Vec<u8>>,
    original_hash: String,
    current: Package,
    revision: u64,
    snapshot: DocumentSnapshot,
    entries: Vec<Entry>,
    redo: Vec<u64>,
    seq: u64,
}

impl Session {
    /// Open a document from the bytes of a file. `document_id` names it in
    /// every contract; when absent an id is derived from the file's hash.
    pub fn open(bytes: &[u8], document_id: Option<&str>) -> Result<Self> {
        Self::open_with(bytes, document_id, &Limits::default())
    }

    /// Open a document under the given package limits.
    pub fn open_with(bytes: &[u8], document_id: Option<&str>, limits: &Limits) -> Result<Self> {
        let package = Package::read_with(bytes, limits)?;
        let format = package.format()?;
        let document_id = match document_id {
            Some(id) if !id.is_empty() => id.to_string(),
            _ => format!("doc-{}", &sha256_hex(bytes)[..16]),
        };
        let snapshot = extract::snapshot(&package, &document_id, 0)?;
        Ok(Session {
            document_id,
            format,
            original_bytes: Arc::new(bytes.to_vec()),
            original_hash: snapshot.package_hash.clone(),
            current: package,
            revision: 0,
            snapshot,
            entries: Vec::new(),
            redo: Vec::new(),
            seq: 0,
        })
    }

    /// The package as it was opened. Read again from the kept bytes.
    pub fn original_package(&self) -> Result<Package> {
        Package::read_with(
            &self.original_bytes,
            &Limits {
                max_input_bytes: u64::MAX,
                ..Limits::default()
            },
        )
    }

    /// Document id.
    pub fn document_id(&self) -> &str {
        &self.document_id
    }

    /// Package format.
    pub fn format(&self) -> Format {
        self.format
    }

    /// Current revision; zero for the document as opened.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Content hash of the current package.
    pub fn package_hash(&self) -> &str {
        &self.snapshot.package_hash
    }

    /// The current package.
    pub fn package(&self) -> &Package {
        &self.current
    }

    /// The snapshot of the current revision.
    pub fn snapshot(&self) -> &DocumentSnapshot {
        &self.snapshot
    }

    /// The bytes first opened.
    pub fn original_bytes(&self) -> &[u8] {
        &self.original_bytes
    }

    /// The current revision as a file. Revision zero returns the bytes first
    /// opened, exactly.
    pub fn bytes(&self) -> Result<Vec<u8>> {
        if self.revision == 0
            || self.snapshot.package_hash == self.original_hash
                && self.entries.iter().all(|e| !e.applied)
        {
            return Ok(self.original_bytes.to_vec());
        }
        self.current.write()
    }

    /// Session state and revision history.
    pub fn state(&self) -> SessionState {
        SessionState {
            schema_version: SCHEMA_VERSION,
            document_id: self.document_id.clone(),
            format: self.format,
            revision: self.revision,
            package_hash: self.snapshot.package_hash.clone(),
            original_package_hash: self.original_hash.clone(),
            can_undo: self.entries.iter().any(|e| e.applied),
            can_redo: !self.redo.is_empty(),
            ledger: self
                .entries
                .iter()
                .map(|e| LedgerEntry {
                    seq: e.seq,
                    revision: e.revision,
                    label: e.label.clone(),
                    state: if e.applied { "applied" } else { "undone" }.to_string(),
                    operations: e.operations.iter().map(|o| o.kind.clone()).collect(),
                    targets: e
                        .operations
                        .iter()
                        .filter_map(|o| o.target_id.clone())
                        .collect(),
                    parts: e.parts.clone(),
                    changes_rendering: e.changes_rendering,
                })
                .collect(),
        }
    }

    /// Run the format's checker profile on the current revision.
    pub fn check(&self) -> CheckReport {
        check::run(&self.snapshot)
    }

    /// Suggest roles and properties for the current revision.
    pub fn proposals(&self) -> ProposalSet {
        autotag::propose(&self.snapshot)
    }

    /// [`Session::proposals`] with layout regions as further evidence.
    pub fn proposals_with_layout(&self, hints: &LayoutHints) -> ProposalSet {
        autotag::propose_with_layout(&self.snapshot, Some(hints))
    }

    /// Tie renderer fragments to nodes of the current revision.
    pub fn map_layout(&self, evidence: &LayoutEvidence) -> SourceMap {
        sourcemap::map(&self.snapshot, evidence)
    }

    /// A single cell as a node, whether or not the snapshot lists it.
    pub fn cell(&self, sheet: u32, reference: &str) -> Option<Node> {
        extract::xlsx::cell_node(&self.current, sheet, reference)
    }

    /// A change set for the current revision holding these operations.
    pub fn change_set(&self, operations: Vec<Operation>) -> ChangeSet {
        ChangeSet {
            schema_version: SCHEMA_VERSION,
            document_id: self.document_id.clone(),
            base_revision: self.revision,
            base_package_hash: self.snapshot.package_hash.clone(),
            transaction: TransactionPolicy::Atomic,
            operations,
            label: None,
        }
    }

    fn admit(&self, set: &ChangeSet) -> Result<()> {
        if set.schema_version != SCHEMA_VERSION {
            return Err(A11yError::new(
                Code::SchemaMismatch,
                format!("change set schema {} is not {SCHEMA_VERSION}", set.schema_version),
            ));
        }
        if set.document_id != self.document_id {
            return Err(A11yError::new(
                Code::DocumentMismatch,
                "the change set is for another document",
            )
            .with_detail(json!({"documentId": self.document_id, "requested": set.document_id})));
        }
        if set.base_revision != self.revision || set.base_package_hash != self.snapshot.package_hash
        {
            return Err(A11yError::new(Code::RevisionStale, "the change set was made against an earlier state of the document; read the current revision and make it again").with_detail(json!({
                "currentRevision": self.revision, "currentPackageHash": self.snapshot.package_hash,
                "baseRevision": set.base_revision, "basePackageHash": set.base_package_hash,
            })));
        }
        if set.operations.is_empty() {
            return Err(A11yError::new(Code::InvalidArgument, "the change set has no operations"));
        }
        let mut seen = BTreeSet::new();
        for op in &set.operations {
            if op.operation_id.is_empty() || !seen.insert(op.operation_id.as_str()) {
                return Err(A11yError::new(
                    Code::InvalidArgument,
                    format!("operation id '{}' is empty or used twice", op.operation_id),
                ));
            }
        }
        Ok(())
    }

    /// Where the look of one node comes from: see [`crate::style::trace`].
    pub fn style_trace(&self, node_id: &str) -> Result<crate::style::StyleTrace> {
        crate::style::trace(&self.current, &self.snapshot, node_id)
    }

    /// The style chain of one cell, which need not be a node of the
    /// snapshot: a sheet's cells are read on request.
    pub fn style_trace_cell(
        &self,
        sheet: u32,
        reference: &str,
    ) -> Result<crate::style::StyleTrace> {
        let cell = self.cell(sheet, reference).ok_or_else(|| {
            A11yError::new(
                Code::TargetNotFound,
                format!("sheet {sheet} has no cell {reference} with content or a format"),
            )
        })?;
        let mut with_cell = self.snapshot.clone();
        with_cell.nodes.retain(|n| n.id != cell.id);
        let id = cell.id.clone();
        with_cell.nodes.push(cell);
        crate::style::trace(&self.current, &with_cell, &id)
    }

    /// The document's reusable styles and theme.
    pub fn style_sheet(&self) -> Result<crate::style::StyleSheet> {
        crate::style::sheet(&self.current)
    }

    /// The positions the file states: see [`crate::geometry::report`].
    pub fn geometry(&self) -> crate::geometry::GeometryReport {
        crate::geometry::report(&self.snapshot)
    }

    /// Why this document is never rewritten, when it is not. Checking is
    /// unaffected.
    pub fn write_block(&self) -> Option<(Code, &'static str)> {
        if self.current.is_signed() {
            Some((
                Code::OperationBlocked,
                "the document is digitally signed; any change would invalidate the signature, so none is made",
            ))
        } else if self.current.is_strict() {
            Some((
                Code::OperationUnsupported,
                "the document is in the strict conformance class (ISO/IEC 29500 Strict); it is read and checked, but corrected copies are not written for it",
            ))
        } else {
            None
        }
    }

    /// Find where a source reference recorded against another snapshot (an
    /// earlier revision, or the file a live editor exported) is in this one.
    /// A unique native id decides first; then content, and only when exactly
    /// one node has it. Position decides between objects with the same
    /// content only when `recorded_package_hash` is the hash of this very
    /// package: in any other file the same place may hold the other twin.
    pub fn relocate(&self, source: &SourceRef, recorded_package_hash: Option<&str>) -> Relocation {
        relocate(&self.snapshot, source, recorded_package_hash)
    }

    /// Apply a change set. The call fails when the set as a whole is not
    /// admissible: wrong schema, another document, a stale base. Otherwise it
    /// returns a result that says, per operation, whether it was applied or
    /// why not, and whether anything was committed.
    pub fn apply(&mut self, set: &ChangeSet) -> Result<PatchResult> {
        self.admit(set)?;
        if let Some((code, reason)) = self.write_block() {
            let results = set
                .operations
                .iter()
                .map(|op| OperationResult {
                    operation_id: op.operation_id.clone(),
                    kind: op.kind.clone(),
                    target_id: op.target_id.clone(),
                    status: "rejected".to_string(),
                    code: Some(code),
                    reason: Some(reason.to_string()),
                    parts: Vec::new(),
                    changes_rendering: false,
                    before: None,
                    observed: None,
                    verified: None,
                })
                .collect();
            let base = self.current.clone();
            return Ok(self.result(&base, false, self.revision, results, Invalidation::default()));
        }
        let base = self.current.clone();
        let mut staged = Staged::new(&self.current, &self.snapshot);
        let mut results: Vec<OperationResult> = Vec::new();
        let mut applied: Vec<(usize, patch::Applied)> = Vec::new();
        let mut failed = false;
        for (index, op) in set.operations.iter().enumerate() {
            let mut result = OperationResult {
                operation_id: op.operation_id.clone(),
                kind: op.kind.clone(),
                target_id: op.target_id.clone(),
                status: "applied".to_string(),
                code: None,
                reason: None,
                parts: Vec::new(),
                changes_rendering: false,
                before: None,
                observed: None,
                verified: None,
            };
            if failed && set.transaction == TransactionPolicy::Atomic {
                result.status = "not_committed".to_string();
                result.reason =
                    Some("another operation of this atomic change set was rejected".to_string());
                results.push(result);
                continue;
            }
            let checkpoint = staged.package.clone();
            match patch::apply(&mut staged, op) {
                Ok(done) => {
                    result.parts = restore_parts(&done.restores);
                    result.changes_rendering = done.changes_rendering;
                    result.before = Some(done.before.clone());
                    result.reason = done.note.clone();
                    applied.push((index, done));
                },
                Err(e) => {
                    staged.package = checkpoint;
                    result.status = "rejected".to_string();
                    result.code = Some(e.code);
                    result.reason = Some(e.message);
                    failed = true;
                },
            }
            results.push(result);
        }
        let aborted = failed && set.transaction == TransactionPolicy::Atomic;
        if applied.is_empty() || aborted {
            for r in results.iter_mut().filter(|r| r.status == "applied") {
                r.status = "not_committed".to_string();
                r.before = None;
            }
            return Ok(self.result(&base, false, self.revision, results, Invalidation::default()));
        }
        let staged_package = staged.package;
        let next_revision = self.revision + 1;
        // Damage the file arrived with is not this change's doing and does
        // not stop it; damage the change would add does.
        let verdict = staged_package
            .validate_against(&base)
            .and_then(|()| extract::snapshot(&staged_package, &self.document_id, next_revision));
        let snapshot = match verdict {
            Ok(snapshot) => snapshot,
            Err(e) => {
                for r in results.iter_mut().filter(|r| r.status == "applied") {
                    r.status = "rejected".to_string();
                    r.code = Some(Code::PatchInvalid);
                    r.reason = Some(format!(
                        "the edited package failed validation and was discarded: {}",
                        e.message
                    ));
                    r.before = None;
                }
                return Ok(self.result(
                    &base,
                    false,
                    self.revision,
                    results,
                    Invalidation::default(),
                ));
            },
        };
        let mut restores = Vec::new();
        let mut changes_rendering = false;
        for (index, done) in applied {
            let op = &set.operations[index];
            if let Some((observed, ok)) = patch::observe(op, &snapshot) {
                results[index].observed = Some(observed);
                results[index].verified = Some(ok);
            }
            changes_rendering |= done.changes_rendering;
            restores.extend(done.restores);
        }
        let committed_ops: Vec<Operation> = results
            .iter()
            .zip(&set.operations)
            .filter(|(r, _)| r.status == "applied")
            .map(|(_, o)| o.clone())
            .collect();
        self.seq += 1;
        let parts = restore_parts(&restores);
        self.entries.push(Entry {
            seq: self.seq,
            revision: next_revision,
            label: set.label.clone().unwrap_or_else(|| {
                committed_ops
                    .iter()
                    .map(|o| o.kind.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            }),
            applied: true,
            operations: committed_ops.clone(),
            parts: parts.clone(),
            changes_rendering,
            restores,
        });
        self.redo.clear();
        self.current = staged_package;
        self.revision = next_revision;
        self.snapshot = snapshot;
        let invalidation = Invalidation {
            layout: changes_rendering,
            snapshot: true,
            findings: true,
            proposals: true,
            parts,
            nodes: committed_ops
                .iter()
                .filter_map(|o| o.target_id.clone())
                .collect(),
        };
        Ok(self.result(&base, true, next_revision - 1, results, invalidation))
    }

    fn result(
        &self,
        base: &Package,
        committed: bool,
        base_revision: u64,
        operations: Vec<OperationResult>,
        invalidation: Invalidation,
    ) -> PatchResult {
        let changed = if committed {
            base.changed_parts(&self.current)
        } else {
            Vec::new()
        };
        let total = self.current.names().count() as u32;
        PatchResult {
            schema_version: SCHEMA_VERSION,
            engine_version: ENGINE_VERSION.to_string(),
            document_id: self.document_id.clone(),
            committed,
            base_revision,
            revision: self.revision,
            base_package_hash: if committed {
                base.hash()
            } else {
                self.snapshot.package_hash.clone()
            },
            package_hash: self.snapshot.package_hash.clone(),
            operations,
            unchanged_parts: total.saturating_sub(changed.len() as u32),
            changed_parts: changed,
            invalidation,
        }
    }

    /// Take a whole file saved by an editor as the next revision.
    ///
    /// `bytes` must be a package of the same format, made from the revision
    /// and package hash given: a file edited from an earlier state is
    /// refused, since taking it would drop every change made since. The
    /// package is validated and read before it replaces anything. Parts
    /// whose bytes did not change are kept as they are; each part that
    /// changed, appeared or disappeared is recorded, so the step can be
    /// undone and redone like any other.
    ///
    /// Nothing checks what the editor did to the document: this is the way
    /// in for edits that have no typed operation.
    pub fn adopt(
        &mut self,
        bytes: &[u8],
        base_revision: u64,
        base_package_hash: &str,
        label: Option<&str>,
    ) -> Result<PatchResult> {
        if base_revision != self.revision || base_package_hash != self.snapshot.package_hash {
            return Err(A11yError::new(Code::RevisionStale, "the file was edited from an earlier state of the document; open the current revision in the editor and make the edit again").with_detail(json!({
                "currentRevision": self.revision, "currentPackageHash": self.snapshot.package_hash,
                "baseRevision": base_revision, "basePackageHash": base_package_hash,
            })));
        }
        let incoming = Package::read(bytes)?;
        if incoming.format()? != self.format {
            return Err(A11yError::new(
                Code::UnsupportedFormat,
                "the edited file is not of the same format as the open document",
            ));
        }
        incoming.validate()?;
        let base = self.current.clone();
        let mut next = self.current.clone();
        let mut restores = Vec::new();
        let names: Vec<String> = incoming.names().map(str::to_string).collect();
        for name in &names {
            let after = incoming.share(name);
            let before = next.share(name);
            if before.as_deref() == after.as_deref() {
                continue;
            }
            if let Some(data) = &after {
                next.restore(name, data.clone());
            }
            restores.push(Restore::Part {
                part: name.clone(),
                before,
                after,
            });
        }
        let gone: Vec<String> = next
            .names()
            .filter(|n| !incoming.has(n))
            .map(str::to_string)
            .collect();
        for name in gone {
            let before = next.share(&name);
            next.remove(&name);
            restores.push(Restore::Part {
                part: name,
                before,
                after: None,
            });
        }
        let op = Operation::new("editor_save", None, None, json!({}));
        let mut result = OperationResult {
            operation_id: op.operation_id.clone(),
            kind: op.kind.clone(),
            target_id: None,
            status: "applied".to_string(),
            code: None,
            reason: None,
            parts: restore_parts(&restores),
            changes_rendering: true,
            before: None,
            observed: None,
            verified: None,
        };
        if restores.is_empty() {
            result.status = "not_committed".to_string();
            result.reason = Some("the edited file is the same as the current revision".to_string());
            return Ok(self.result(
                &base,
                false,
                self.revision,
                vec![result],
                Invalidation::default(),
            ));
        }
        next.validate()?;
        let next_revision = self.revision + 1;
        let snapshot = extract::snapshot(&next, &self.document_id, next_revision)?;
        let parts = restore_parts(&restores);
        self.seq += 1;
        self.entries.push(Entry {
            seq: self.seq,
            revision: next_revision,
            label: label.unwrap_or("Editor save").to_string(),
            applied: true,
            operations: vec![op],
            parts: parts.clone(),
            changes_rendering: true,
            restores,
        });
        self.redo.clear();
        self.current = next;
        self.revision = next_revision;
        self.snapshot = snapshot;
        let invalidation = Invalidation {
            layout: true,
            snapshot: true,
            findings: true,
            proposals: true,
            parts,
            nodes: Vec::new(),
        };
        Ok(self.result(&base, true, next_revision - 1, vec![result], invalidation))
    }

    /// Apply a change set given as JSON, returning the result as JSON.
    pub fn apply_json(&mut self, change_set: &str) -> Result<String> {
        let set: ChangeSet = serde_json::from_str(change_set).map_err(|e| {
            A11yError::new(Code::InvalidArgument, format!("the change set is not valid: {e}"))
        })?;
        let result = self.apply(&set)?;
        Ok(serde_json::to_string(&result).unwrap_or_default())
    }

    fn step(&mut self, seq: u64, forward: bool) -> Result<PatchResult> {
        let at = self
            .entries
            .iter()
            .position(|e| e.seq == seq)
            .ok_or_else(|| A11yError::new(Code::NothingToUndo, "no such change"))?;
        if self.entries[at].applied == forward {
            return Err(A11yError::new(
                Code::NothingToUndo,
                if forward {
                    "the change is already applied"
                } else {
                    "the change is already undone"
                },
            ));
        }
        let base = self.current.clone();
        let next = patch::revert(&self.current, &self.entries[at].restores, forward)?;
        next.validate()?;
        let next_revision = self.revision + 1;
        let snapshot = extract::snapshot(&next, &self.document_id, next_revision)?;
        let entry = &mut self.entries[at];
        entry.applied = forward;
        let operations = entry
            .operations
            .iter()
            .map(|op| {
                let observed = if forward {
                    patch::observe(op, &snapshot)
                } else {
                    None
                };
                OperationResult {
                    operation_id: op.operation_id.clone(),
                    kind: op.kind.clone(),
                    target_id: op.target_id.clone(),
                    status: if forward { "reapplied" } else { "undone" }.to_string(),
                    code: None,
                    reason: None,
                    parts: Vec::new(),
                    changes_rendering: entry.changes_rendering,
                    before: None,
                    verified: observed.as_ref().map(|o| o.1),
                    observed: observed.map(|o| o.0),
                }
            })
            .collect();
        let invalidation = Invalidation {
            layout: entry.changes_rendering,
            snapshot: true,
            findings: true,
            proposals: true,
            parts: entry.parts.clone(),
            nodes: entry
                .operations
                .iter()
                .filter_map(|o| o.target_id.clone())
                .collect(),
        };
        self.current = next;
        self.revision = next_revision;
        self.snapshot = snapshot;
        Ok(self.result(&base, true, next_revision - 1, operations, invalidation))
    }

    /// Undo the most recent applied change.
    pub fn undo(&mut self) -> Result<PatchResult> {
        let seq = self
            .entries
            .iter()
            .rev()
            .find(|e| e.applied)
            .map(|e| e.seq)
            .ok_or_else(|| A11yError::new(Code::NothingToUndo, "there is nothing to undo"))?;
        let result = self.step(seq, false)?;
        self.redo.push(seq);
        Ok(result)
    }

    /// Undo one earlier change by its ledger sequence number. Refused when a
    /// later change touched the same target.
    pub fn undo_entry(&mut self, seq: u64) -> Result<PatchResult> {
        let result = self.step(seq, false)?;
        self.redo.push(seq);
        Ok(result)
    }

    /// Redo the most recently undone change.
    pub fn redo(&mut self) -> Result<PatchResult> {
        let seq = *self
            .redo
            .last()
            .ok_or_else(|| A11yError::new(Code::NothingToUndo, "there is nothing to redo"))?;
        let result = self.step(seq, true)?;
        self.redo.pop();
        Ok(result)
    }

    /// Check again after a commit and mark, for each finding of an earlier
    /// report, whether it is now fixed. A finding counts as fixed only when
    /// the rule ran on the new revision and no longer fails on the target.
    pub fn verify_against(&self, earlier: &CheckReport) -> CheckReport {
        let mut report = self.check();
        let was_failing: BTreeSet<&str> = earlier
            .findings
            .iter()
            .filter(|f| matches!(f.outcome, Outcome::Fail | Outcome::NeedsReview))
            .map(|f| f.id.as_str())
            .collect();
        for finding in &mut report.findings {
            if was_failing.contains(finding.id.as_str()) {
                finding.verification = match finding.outcome {
                    Outcome::Pass => VerificationStatus::VerifiedFixed,
                    Outcome::Fail | Outcome::NeedsReview => VerificationStatus::StillFailing,
                    _ => VerificationStatus::Unverified,
                };
            }
        }
        report
    }
}

fn restore_parts(restores: &[Restore]) -> Vec<String> {
    let mut parts: Vec<String> = restores
        .iter()
        .map(|r| match r {
            Restore::Element { part, .. } | Restore::Part { part, .. } => part.clone(),
        })
        .collect();
    parts.sort();
    parts.dedup();
    parts
}

/// See [`Session::relocate`].
pub fn relocate(
    snapshot: &DocumentSnapshot,
    source: &SourceRef,
    recorded_package_hash: Option<&str>,
) -> Relocation {
    let same_package = recorded_package_hash == Some(snapshot.package_hash.as_str());
    let hit = |status: &str, node: &Node, by: &str| Relocation {
        status: status.to_string(),
        node_id: Some(node.id.clone()),
        candidates: Vec::new(),
        matched_by: Some(by.to_string()),
    };
    let in_part: Vec<&Node> = snapshot
        .nodes
        .iter()
        .filter(|n| n.source.part == source.part)
        .collect();
    if let (Some(id), true) = (source.native_id.as_deref(), source.native_id_unique) {
        let same: Vec<&Node> = in_part
            .iter()
            .copied()
            .filter(|n| {
                n.source.native_id.as_deref() == Some(id)
                    && n.source.native_id_kind == source.native_id_kind
                    && n.source.native_id_unique
            })
            .collect();
        if let [node] = same[..] {
            let status = if node.source.fingerprint != source.fingerprint {
                "changed"
            } else if node.source.locator == source.locator {
                "exact"
            } else {
                "moved"
            };
            return hit(status, node, "nativeId");
        }
    }
    let at_place = in_part
        .iter()
        .find(|n| n.source.locator == source.locator && n.source.fingerprint == source.fingerprint);
    if let (true, Some(node)) = (same_package, at_place) {
        return hit("exact", node, "locator+fingerprint");
    }
    let alike: Vec<&Node> = in_part
        .iter()
        .copied()
        .filter(|n| n.source.fingerprint == source.fingerprint)
        .collect();
    match alike[..] {
        [] => Relocation {
            status: "missing".to_string(),
            node_id: None,
            candidates: Vec::new(),
            matched_by: None,
        },
        [node] if node.source.locator == source.locator => {
            hit("exact", node, "locator+fingerprint")
        },
        [node] => hit("moved", node, "fingerprint"),
        _ => Relocation {
            status: "ambiguous".to_string(),
            node_id: None,
            candidates: alike.iter().map(|n| n.id.clone()).collect(),
            matched_by: Some("fingerprint".to_string()),
        },
    }
}
