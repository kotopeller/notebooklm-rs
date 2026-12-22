use crate::browser::internet_explorer_model::{
  decode_cookie_record, CookieColumnLayout, InternetExplorerFailure, InternetExplorerFailureStage,
  RawCookieRecord,
};
use crate::browser::report_core::{CookieSourceFormatId, CookieSourceRoleId};
use crate::browser::source::{
  AcquisitionPolicy, Source, SourceAcquisition, SourceCandidate, SourceStats,
};
use crate::common::enums::Cookie;
use crate::common::{
  deadline::{BoundaryRuntime, BoundaryStop, SystemClock},
  diagnostic::REDACTED_PATH,
};
use crate::windows::restart_manager::FileLockStatus;
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};

/// Returns cookies from IE based browsers.
///
/// Deprecated for removal, not just for a newer call shape: its ESE-format
/// cookie database is read through an unmodified native C library with no
/// process isolation, and this crate is not planning to keep investing in
/// containing it. See [`crate::internet_explorer`] for the full rationale.
/// `direct_path::extract_from_path` with `PathExtractRequest` remains
/// available for the rest of the deprecation window.
#[deprecated(
  since = "0.6.0",
  note = "Internet Explorer support is deprecated for removal; the Internet Explorer browser app was discontinued in 2022. Use direct_path::extract_from_path with PathExtractRequest for the rest of the deprecation window"
)]
pub fn internet_explorer_based(
  db_path: PathBuf,
  domains: Option<Vec<String>>,
  force_kill: bool,
) -> Result<Vec<Cookie>> {
  let clock = SystemClock;
  let runtime = BoundaryRuntime::standard(&clock);
  internet_explorer_based_with_runtime(db_path, domains, force_kill, &runtime)
}

pub(crate) fn internet_explorer_based_with_runtime(
  db_path: PathBuf,
  domains: Option<Vec<String>>,
  force_kill: bool,
  runtime: &BoundaryRuntime<'_>,
) -> Result<Vec<Cookie>> {
  let source = internet_explorer_outcome_with_runtime(
    direct_path_candidate(&db_path),
    domains,
    force_kill,
    runtime,
  )?;
  crate::browser::legacy::project_canonical_outcome_with_runtime(
    "internet_explorer",
    crate::browser::report_build::finalize_singleton_source(
      "internet_explorer",
      db_path.parent().unwrap_or(&db_path).to_path_buf(),
      vec![source],
      None,
      Some(runtime),
    )?,
    runtime,
  )
}

/// Detailed twin of [`internet_explorer_based_with_runtime`].
///
/// The WebCache ESE store has no partition or container columns, so every
/// record projects an empty [`crate::enums::CookieContext`].
pub(crate) fn internet_explorer_based_detailed_with_runtime(
  db_path: PathBuf,
  domains: Option<Vec<String>>,
  force_kill: bool,
  runtime: &BoundaryRuntime<'_>,
) -> Result<Vec<crate::enums::DetailedCookie>> {
  let source = internet_explorer_outcome_with_runtime(
    direct_path_candidate(&db_path),
    domains,
    force_kill,
    runtime,
  )?;
  crate::browser::legacy::project_canonical_detailed_outcome_with_runtime(
    "internet_explorer",
    crate::browser::report_build::finalize_singleton_source(
      "internet_explorer",
      db_path.parent().unwrap_or(&db_path).to_path_buf(),
      vec![source],
      None,
      Some(runtime),
    )?,
    runtime,
  )
}

/// Record accounting while the WebCache walk is in progress.
///
/// File-private scratch: it is copied onto [`SourceStats`] before the walk
/// returns, so no caller ever sees this shape.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct InternetExplorerDraftStats {
  records_seen: usize,
  records_skipped: usize,
  records_rejected: usize,
}

#[derive(Debug)]
struct InternetExplorerDraft {
  records: Vec<crate::browser::cookie_record::CookieRecord>,
  stats: InternetExplorerDraftStats,
  row_error: Option<String>,
}

/// The candidate a direct-path Internet Explorer read is aimed at.
///
/// The values the direct-path report has always emitted for such a source. The
/// `EseDatabase` acquisition is the effective one: unlike Safari, IE's listing
/// candidates stay `NotAttempted` and the adapter overlays this only once a
/// WebCache query has been attempted.
pub(crate) fn direct_path_candidate(db_path: &Path) -> SourceCandidate {
  SourceCandidate {
    path: db_path.to_path_buf(),
    role: CookieSourceRoleId::persistent(),
    format: CookieSourceFormatId::known("internet_explorer_ese"),
    precedence: crate::browser::registry::PERSISTENT_SOURCE_PRECEDENCE,
    exists: true,
    selected: true,
    acquisition: SourceAcquisition::EseDatabase,
    policy: AcquisitionPolicy::Fixed,
  }
}

/// Reads one WebCache database and returns it as a [`Source`].
///
/// `Err` still means no source came back at all; the adapter turns that into a
/// typed `Source.failure` using the stage tag `staged_failure` attached, which
/// this function must not flatten.
pub(crate) fn internet_explorer_outcome_with_runtime(
  _origin: SourceCandidate,
  _domains: Option<Vec<String>>,
  _force_kill: bool,
  _runtime: &BoundaryRuntime<'_>,
) -> Result<Source> {
  // Local patch: the ESE (WebCache) reader was removed to avoid building libesedb.
  staged_failure(
    InternetExplorerFailureStage::Acquisition,
    Err(anyhow::anyhow!("Internet Explorer/Edge legacy cookies are not supported in this build")),
  )
}

fn staged_failure<T>(stage: InternetExplorerFailureStage, result: Result<T>) -> Result<T> {
  result.map_err(|error| anyhow::Error::new(InternetExplorerFailure::new(stage, error)))
}

