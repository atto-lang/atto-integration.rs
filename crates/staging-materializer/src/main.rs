//! Local Git materializer. Creates local refs only; never pushes or changes remote refs.
use atto_integration_core::{changed_paths_overlap, valid_path_inventory};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    error::Error,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

#[derive(Debug, Deserialize, Serialize)]
struct Manifest {
    manifest_sha256: String,
    body: Body,
}
#[derive(Debug, Deserialize, Serialize)]
struct Body {
    schema_version: u32,
    source_snapshot_collected_at: String,
    strategy: String,
    dry_run: bool,
    batches: Vec<Batch>,
    blocked: Vec<Blocked>,
}
#[derive(Debug, Deserialize, Serialize)]
struct Batch {
    index: usize,
    repository: String,
    base_sha: String,
    candidates: Vec<Candidate>,
}
#[derive(Debug, Deserialize, Serialize)]
struct Candidate {
    repository: String,
    pull_request: u64,
    title: String,
    url: String,
    base_ref: String,
    base_sha: String,
    head_ref: String,
    head_sha: String,
    changed_paths: Vec<String>,
    depends_on: Vec<Dependency>,
    approved_reviewers: Vec<String>,
    required_workflows: Vec<String>,
}
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
struct Dependency {
    repository: String,
    pull_request: u64,
}
#[derive(Debug, Deserialize, Serialize)]
struct Blocked {
    repository: String,
    pull_request: u64,
    reasons: Vec<String>,
}
#[derive(Debug, Serialize)]
struct Receipt {
    schema_version: u32,
    manifest_sha256: String,
    repository: String,
    batch_index: usize,
    base_sha: String,
    candidate_ref: String,
    candidate_commit_sha: String,
    candidate_tree_sha: String,
    source_prs: Vec<SourcePr>,
    local_only: bool,
    pushed: bool,
}
#[derive(Debug, Serialize)]
struct SourcePr {
    repository: String,
    number: u64,
    head_sha: String,
    merge_commit_sha: String,
}

fn err(s: impl Into<String>) -> Box<dyn Error> {
    s.into().into()
}
fn command(repo: &Path) -> Command {
    let mut c = Command::new("git");
    // Object identity must not be redirected by replace refs or inherited
    // Git environment overrides. Preserve ordinary transport credentials.
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") {
            c.env_remove(key);
        }
    }
    c.env("GIT_NO_REPLACE_OBJECTS", "1");
    c.arg("--no-replace-objects")
        .arg("-C")
        .arg(repo)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .arg("-c")
        .arg("core.hooksPath=/dev/null");
    c
}
fn git<I, S>(repo: &Path, args: I) -> Result<Output, Box<dyn Error>>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let out = command(repo).args(args).output()?;
    if !out.status.success() {
        return Err(err(format!(
            "git failed ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(out)
}
fn txt<I, S>(repo: &Path, args: I) -> Result<String, Box<dyn Error>>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    Ok(String::from_utf8(git(repo, args)?.stdout)?
        .trim()
        .to_owned())
}
fn valid_sha(s: &str) -> bool {
    atto_integration_core::validate_sha(s).is_ok()
}
fn digest(m: &Manifest) -> Result<(), Box<dyn Error>> {
    let actual = format!("{:x}", Sha256::digest(serde_json::to_vec(&m.body)?));
    if actual != m.manifest_sha256 {
        return Err(err("manifest digest mismatch"));
    }
    Ok(())
}
fn batch_for(m: &Manifest, index: usize) -> Result<&Batch, Box<dyn Error>> {
    if m.body.schema_version != 1 || !m.body.dry_run {
        return Err(err("unsupported or non-dry-run manifest"));
    }
    digest(m)?;
    let b = m
        .body
        .batches
        .iter()
        .find(|b| b.index == index)
        .ok_or_else(|| err("batch index not found"))?;
    if b.candidates.is_empty() || b.candidates.len() > 15 || !valid_sha(&b.base_sha) {
        return Err(err("invalid batch size or base SHA"));
    }
    let mut ids = BTreeSet::new();
    let mut paths = BTreeSet::new();
    for c in &b.candidates {
        if c.repository != b.repository
            || c.base_sha != b.base_sha
            || !valid_sha(&c.head_sha)
            || c.pull_request == 0
            || !ids.insert(c.pull_request)
        {
            return Err(err(
                "candidate repository/base/SHA/identity invariant failed",
            ));
        }
        if !valid_path_inventory(&c.changed_paths) {
            return Err(err("invalid or empty changed-path inventory"));
        }
        // Compare against prior candidates only. A single PR can replace
        // a file with a directory and thus legitimately contain both paths.
        if changed_paths_overlap(&paths, &c.changed_paths) {
            return Err(err("overlapping candidate paths (equal or ancestor)"));
        }
        paths.extend(c.changed_paths.iter().cloned());
    }
    for (i, c) in b.candidates.iter().enumerate() {
        for d in &c.depends_on {
            if d.repository == b.repository {
                if let Some(j) = b
                    .candidates
                    .iter()
                    .position(|x| x.pull_request == d.pull_request)
                {
                    if j >= i {
                        return Err(err("dependency order is invalid"));
                    }
                }
            }
        }
    }
    Ok(b)
}
fn validate_dependency_order(
    m: &Manifest,
    repository: &str,
    through: usize,
) -> Result<(), Box<dyn Error>> {
    let mut positions = BTreeMap::<(String, u64), (usize, usize)>::new();
    for batch in &m.body.batches {
        for (position, c) in batch.candidates.iter().enumerate() {
            if positions
                .insert(
                    (c.repository.clone(), c.pull_request),
                    (batch.index, position),
                )
                .is_some()
            {
                return Err(err("manifest repeats a PR across batches"));
            }
        }
    }
    for batch in m
        .body
        .batches
        .iter()
        .filter(|b| b.repository == repository && b.index <= through)
    {
        for (position, c) in batch.candidates.iter().enumerate() {
            for dep in &c.depends_on {
                let dependency = positions
                    .get(&(dep.repository.clone(), dep.pull_request))
                    .ok_or_else(|| {
                        err(format!(
                            "dependency absent from manifest: {}#{}",
                            dep.repository, dep.pull_request
                        ))
                    })?;
                if *dependency >= (batch.index, position) {
                    return Err(err(format!(
                        "dependency is not ordered before {}#{}",
                        c.repository, c.pull_request
                    )));
                }
            }
        }
    }
    Ok(())
}
fn normalize_origin(s: &str) -> Option<String> {
    let trimmed = s.trim();
    let mut value = trimmed
        .strip_prefix("https://github.com/")
        .or_else(|| trimmed.strip_prefix("git@github.com:"))
        .or_else(|| trimmed.strip_prefix("ssh://git@github.com/"))?
        .to_owned();
    if let Some(rest) = value.strip_suffix(".git") {
        value = rest.to_owned();
    }
    let value = value.trim_end_matches('/').to_ascii_lowercase();
    if value.split('/').count() != 2
        || value.split('/').any(|part| {
            part.is_empty()
                || !part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        })
    {
        return None;
    }
    Some(value)
}

fn ensure_checkout_root(repo: &Path) -> Result<(), Box<dyn Error>> {
    let actual = txt(repo, ["rev-parse", "--show-toplevel"])?;
    let bare = txt(repo, ["rev-parse", "--is-bare-repository"])?;
    let expected = repo.canonicalize()?.to_string_lossy().into_owned();
    if bare != "false" || Path::new(&actual).canonicalize()?.to_string_lossy() != expected {
        return Err(err(
            "repository path is not the checkout root or repository is bare",
        ));
    }
    Ok(())
}
fn ensure_clean(repo: &Path) -> Result<(), Box<dyn Error>> {
    if !txt(repo, ["status", "--porcelain", "--untracked-files=all"])?.is_empty() {
        return Err(err("working tree is dirty"));
    }
    Ok(())
}
fn ensure_safe_git_config(repo: &Path) -> Result<(), Box<dyn Error>> {
    let pattern="^(merge\\..*\\.driver|filter\\..*\\.(clean|smudge|process)|credential\\.helper|credential\\..*\\.helper|core\\.(sshCommand|askPass|fsmonitor|worktree))$";
    let output = command(repo)
        .args(["config", "--local", "--get-regexp", pattern])
        .output()?;
    match output.status.code() {
        Some(1) => Ok(()),
        Some(0) => Err(err(format!(
            "repository config contains executable Git settings; refusing: {}",
            String::from_utf8_lossy(&output.stdout).trim()
        ))),
        _ => Err(err(format!(
            "unable to audit repository Git config: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))),
    }
}
fn ensure_common_history(repo: &Path, base: &str, head: &str) -> Result<(), Box<dyn Error>> {
    unique_merge_base(repo, base, head).map(|_| ())
}
fn unique_merge_base(repo: &Path, base: &str, head: &str) -> Result<String, Box<dyn Error>> {
    if !valid_sha(base) || !valid_sha(head) {
        return Err(err("invalid pinned Git identity"));
    }
    let raw = txt(repo, ["merge-base", "--all", base, head])?;
    if !valid_sha(&raw) {
        return Err(err("missing or ambiguous merge base"));
    }
    Ok(raw)
}

// Derive the PR's three-dot footprint from immutable objects. Disable rename
// heuristics: a rename is a delete plus an add, so both paths are represented.
// A reported copy source can conservatively fail equality until copy provenance
// is independently verified. Never silently weaken the declared inventory.
fn verify_changed_paths(
    repo: &Path,
    base: &str,
    head: &str,
    declared: &[String],
) -> Result<(), Box<dyn Error>> {
    if !valid_path_inventory(declared) {
        return Err(err("invalid declared path inventory"));
    }
    let ancestor = unique_merge_base(repo, base, head)?;
    let raw = git(
        repo,
        [
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--ignore-submodules=none",
            "--name-only",
            "-z",
            ancestor.as_str(),
            head,
            "--",
        ],
    )?
    .stdout;
    if raw.is_empty() || raw.last() != Some(&0) {
        return Err(err("empty or malformed Git path inventory"));
    }
    let actual = raw[..raw.len() - 1]
        .split(|b| *b == 0)
        .map(|p| std::str::from_utf8(p).map(str::to_owned))
        .collect::<Result<Vec<_>, _>>()?;
    if !valid_path_inventory(&actual) {
        return Err(err("invalid Git-derived path inventory"));
    }
    let actual: BTreeSet<_> = actual.into_iter().collect();
    let declared: BTreeSet<_> = declared.iter().cloned().collect();
    if actual != declared {
        return Err(err(
            "manifest path inventory differs from pinned Git objects",
        ));
    }
    Ok(())
}
fn fetch_pr(repo: &Path, n: u64, digest: &str) -> Result<String, Box<dyn Error>> {
    let reference = format!("refs/atto-integration/fetched/{digest}/pr-{n}");
    let spec = format!("+refs/pull/{n}/head:{reference}");
    git(
        repo,
        [
            "fetch",
            "--no-tags",
            "--no-write-fetch-head",
            "origin",
            spec.as_str(),
        ],
    )?;
    Ok(reference)
}
fn create_worktree(
    repo: &Path,
    base: &str,
    digest: &str,
    index: usize,
) -> Result<PathBuf, Box<dyn Error>> {
    let root = env::temp_dir().join("atto-integration");
    fs::create_dir_all(&root)?;
    let path = root.join(format!("{}-{}-{index}", &digest[..16], std::process::id()));
    if path.exists() {
        return Err(err(format!(
            "temporary worktree already exists: {}",
            path.display()
        )));
    }
    git(
        repo,
        [
            "worktree",
            "add",
            "--detach",
            path.to_str().ok_or("invalid worktree path")?,
            base,
        ],
    )?;
    Ok(path)
}
fn abort_merge(worktree: &Path) {
    let _ = command(worktree).args(["merge", "--abort"]).status();
}
fn safe_subject(title: &str) -> String {
    let normalized = title
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect::<String>();
    normalized.split_whitespace().collect::<Vec<_>>().join(" ")
}
// Explicit operator-supplied resolution. This is not reviewer authentication,
// an automatic semantic proof, or remote promotion authority.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviewedResolution {
    manifest_sha256: String,
    repository: String,
    pull_request: u64,
    prior_tree: String,
    incoming_head: String,
    files: Vec<ReviewedFile>,
    #[serde(default)]
    rename: Option<ReviewedRename>,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviewedRename {
    original_path: String,
    prior_path: String,
    incoming_path: String,
    selected_path: String,
    mode: String,
    blob: String,
    #[serde(default)]
    edited: Option<EditedRename>,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EditedRename {
    prior_blob: String,
    incoming_blob: String,
    merged_stage_blob: String,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviewedFile {
    path: String,
    mode: String,
    #[serde(deserialize_with = "explicit_optional_oid")]
    base: Option<String>,
    #[serde(deserialize_with = "explicit_optional_oid")]
    ours: Option<String>,
    #[serde(deserialize_with = "explicit_optional_oid")]
    theirs: Option<String>,
    #[serde(deserialize_with = "explicit_optional_oid")]
    resolved: Option<String>,
}

// An omitted field is malformed, not an intentional deletion.
fn explicit_optional_oid<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<String>, D::Error> {
    Option::<String>::deserialize(d)
}

type StageMap = BTreeMap<String, BTreeMap<u8, (String, String)>>;

fn index_stages(worktree: &Path) -> Result<StageMap, Box<dyn Error>> {
    let raw = git(worktree, ["ls-files", "--stage", "-z"])?.stdout;
    let mut actual = StageMap::new();
    if raw.is_empty() {
        return Ok(actual);
    }
    if raw.last() != Some(&0) {
        return Err(err("malformed index inventory"));
    }
    for row in raw[..raw.len() - 1].split(|b| *b == 0) {
        let row = std::str::from_utf8(row)?;
        let (meta, path) = row.split_once('\t').ok_or("malformed index stage")?;
        let fields: Vec<_> = meta.split(' ').collect();
        if fields.len() != 3 || !valid_sha(fields[1]) {
            return Err(err("invalid index entry"));
        }
        let stage = fields[2].parse::<u8>()?;
        if stage > 3
            || actual
                .entry(path.to_owned())
                .or_default()
                .insert(stage, (fields[0].into(), fields[1].into()))
                .is_some()
        {
            return Err(err("duplicate or invalid index stage"));
        }
    }
    Ok(actual)
}

// Exact tree path lookup, with no pathspec expansion. For modify/delete
// admission, prove that the missing stage really is absent at that path.
fn tree_entry(
    repo: &Path,
    commit: &str,
    path: &str,
) -> Result<Option<(String, String)>, Box<dyn Error>> {
    let raw = git(
        repo,
        [
            "--literal-pathspecs",
            "ls-tree",
            "-z",
            "--full-tree",
            commit,
            "--",
            path,
        ],
    )?
    .stdout;
    if raw.is_empty() {
        return Ok(None);
    }
    if raw.last() != Some(&0) || raw[..raw.len() - 1].contains(&0) {
        return Err(err("ambiguous tree entry"));
    }
    let row = std::str::from_utf8(&raw[..raw.len() - 1])?;
    let (meta, name) = row.split_once('\t').ok_or("invalid tree entry")?;
    let fields: Vec<_> = meta.split(' ').collect();
    if name != path || fields.len() != 3 || fields[1] != "blob" || !valid_sha(fields[2]) {
        return Err(err("unsupported tree entry"));
    }
    Ok(Some((fields[0].into(), fields[2].into())))
}

// One divergent rename; edited mode accepts only identical synthesized stage 2/3 blobs.
fn apply_reviewed_rename(
    worktree: &Path,
    reference: &str,
    rename: &ReviewedRename,
) -> Result<(), Box<dyn Error>> {
    let paths = vec![
        rename.original_path.clone(),
        rename.prior_path.clone(),
        rename.incoming_path.clone(),
    ];
    if !valid_path_inventory(&paths)
        || !matches!(rename.mode.as_str(), "100644" | "100755")
        || !valid_sha(&rename.blob)
        || rename.blob.len() != reference.len()
        || (rename.selected_path != rename.prior_path
            && rename.selected_path != rename.incoming_path)
    {
        return Err(err("invalid reviewed rename identity"));
    }
    for path in &paths {
        let singleton = BTreeSet::from([path.clone()]);
        let others: Vec<_> = paths.iter().filter(|p| *p != path).cloned().collect();
        if changed_paths_overlap(&singleton, &others) {
            return Err(err("overlapping rename paths"));
        }
    }
    let prior = txt(worktree, ["rev-parse", "HEAD"])?;
    let ancestor = unique_merge_base(worktree, &prior, reference)?;
    let value = (rename.mode.clone(), rename.blob.clone());
    let mut original_values = [value.clone(), value.clone(), value.clone()];
    let mut stage_values = original_values.clone();
    let mut selected_value = value.clone();
    if let Some(edited) = &rename.edited {
        for oid in [
            &edited.prior_blob,
            &edited.incoming_blob,
            &edited.merged_stage_blob,
        ] {
            if !valid_sha(oid)
                || oid.len() != reference.len()
                || txt(worktree, ["cat-file", "-t", oid.as_str()])? != "blob"
            {
                return Err(err("invalid edited rename blob"));
            }
        }
        if edited.prior_blob == rename.blob && edited.incoming_blob == rename.blob {
            return Err(err("edited rename requires a changed original blob"));
        }
        // Identical stage 2/3 blobs alone are insufficient: both may contain
        // synthesized conflict markers. Independently require a clean
        // content merge of the pinned original blobs and exact output bytes.
        // Git without --object-id support fails closed.
        let merged = git(
            worktree,
            [
                "merge-file",
                "--object-id",
                "-p",
                "--diff-algorithm=histogram",
                edited.prior_blob.as_str(),
                rename.blob.as_str(),
                edited.incoming_blob.as_str(),
            ],
        )?
        .stdout;
        let staged = git(
            worktree,
            ["cat-file", "blob", edited.merged_stage_blob.as_str()],
        )?
        .stdout;
        if merged != staged {
            return Err(err("edited rename clean merge differs from reviewed stage"));
        }
        original_values[1].1 = edited.prior_blob.clone();
        original_values[2].1 = edited.incoming_blob.clone();
        stage_values[1].1 = edited.merged_stage_blob.clone();
        stage_values[2].1 = edited.merged_stage_blob.clone();
        selected_value = stage_values[1].clone();
    }
    let mut expected = index_stages(worktree)?;
    let conflicts: StageMap = expected
        .iter()
        .filter(|(_, stages)| !stages.contains_key(&0))
        .map(|(p, s)| (p.clone(), s.clone()))
        .collect();
    let clean: BTreeSet<_> = expected
        .iter()
        .filter(|(_, stages)| stages.contains_key(&0))
        .map(|(p, _)| p.clone())
        .collect();
    if conflicts.len() != 3 || changed_paths_overlap(&clean, &paths) {
        return Err(err("unsupported rename conflict roster"));
    }
    for (i, path) in paths.iter().enumerate() {
        if conflicts.get(path) != Some(&BTreeMap::from([((i + 1) as u8, stage_values[i].clone())]))
        {
            return Err(err("reviewed rename stage mismatch"));
        }
        for (j, commit) in [ancestor.as_str(), prior.as_str(), reference]
            .iter()
            .enumerate()
        {
            let wanted = if i == j {
                Some(original_values[i].clone())
            } else {
                None
            };
            if tree_entry(worktree, commit, path)? != wanted {
                return Err(err("reviewed rename source tree mismatch"));
            }
        }
    }
    if txt(worktree, ["cat-file", "-t", rename.blob.as_str()])? != "blob" {
        return Err(err("invalid rename blob"));
    }
    for path in &paths {
        expected.remove(path);
        if path != &rename.selected_path {
            git(
                worktree,
                ["--literal-pathspecs", "rm", "-f", "--", path.as_str()],
            )?;
        }
    }
    expected.insert(
        rename.selected_path.clone(),
        BTreeMap::from([(0, selected_value.clone())]),
    );
    git(
        worktree,
        [
            "update-index",
            "--add",
            "--cacheinfo",
            rename.mode.as_str(),
            selected_value.1.as_str(),
            rename.selected_path.as_str(),
        ],
    )?;
    git(
        worktree,
        [
            "checkout-index",
            "--force",
            "--",
            rename.selected_path.as_str(),
        ],
    )?;
    if index_stages(worktree)? != expected {
        return Err(err("rename changed unexpected index entries"));
    }
    Ok(())
}

fn apply_reviewed_content(
    worktree: &Path,
    candidate: &Candidate,
    reference: &str,
    digest: &str,
    plan: &ReviewedResolution,
) -> Result<(), Box<dyn Error>> {
    if plan.manifest_sha256 != digest
        || plan.repository != candidate.repository
        || plan.pull_request != candidate.pull_request
        || plan.incoming_head != candidate.head_sha
        || reference != candidate.head_sha
        || !valid_sha(reference)
        || txt(worktree, ["rev-parse", "HEAD^{tree}"])? != plan.prior_tree
        || txt(worktree, ["rev-parse", "--verify", "MERGE_HEAD"])? != reference
    {
        return Err(err("reviewed resolution identity mismatch"));
    }
    if let Some(rename) = &plan.rename {
        if !plan.files.is_empty() {
            return Err(err("mixed rename/content plans unsupported"));
        }
        return apply_reviewed_rename(worktree, reference, rename);
    }
    let paths: Vec<_> = plan.files.iter().map(|f| f.path.clone()).collect();
    if !valid_path_inventory(&paths) {
        return Err(err("invalid resolution paths"));
    }
    let mut expected = index_stages(worktree)?;
    let actual: StageMap = expected
        .iter()
        .filter(|(_, stages)| !stages.contains_key(&0))
        .map(|(path, stages)| (path.clone(), stages.clone()))
        .collect();
    if actual.len() != plan.files.len() {
        return Err(err("incomplete conflict roster"));
    }
    let clean: BTreeSet<String> = expected
        .iter()
        .filter(|(_, stages)| stages.contains_key(&0))
        .map(|(path, _)| path.clone())
        .collect();
    if changed_paths_overlap(&clean, &paths) {
        return Err(err("directory/file conflict unsupported"));
    }
    let prior = txt(worktree, ["rev-parse", "HEAD"])?;
    let ancestor = unique_merge_base(worktree, &prior, reference)?;
    // Validate all stages and result objects before any index mutation.
    for file in &plan.files {
        let stages = actual
            .get(&file.path)
            .ok_or("resolution path not conflicted")?;
        // The three-stage content, two-stage modify/delete and two-stage
        // add/add shapes are disjoint. An add/add decision must retain a blob;
        // silently deleting both new additions is not supported.
        let supported = match (
            file.base.is_some(),
            file.ours.is_some(),
            file.theirs.is_some(),
            file.resolved.is_some(),
        ) {
            (true, true, true, true) => stages.len() == 3,
            (true, true, false, _) | (true, false, true, _) => stages.len() == 2,
            (false, true, true, true) => stages.len() == 2,
            _ => false,
        };
        if !matches!(file.mode.as_str(), "100644" | "100755") || !supported {
            return Err(err("unsupported conflict shape"));
        }
        for (stage, commit, oid) in [
            (1, ancestor.as_str(), file.base.as_deref()),
            (2, prior.as_str(), file.ours.as_deref()),
            (3, reference, file.theirs.as_deref()),
        ] {
            let wanted = oid.map(|id| (file.mode.clone(), id.to_owned()));
            if stages.get(&stage) != wanted.as_ref()
                || tree_entry(worktree, commit, &file.path)? != wanted
            {
                return Err(err("reviewed conflict stage or original tree mismatch"));
            }
        }
        // Reject collisions between resolution paths too.
        let singleton = BTreeSet::from([file.path.clone()]);
        let others: Vec<_> = paths.iter().filter(|p| *p != &file.path).cloned().collect();
        if changed_paths_overlap(&singleton, &others) {
            return Err(err("overlapping resolution paths"));
        }
        if let Some(blob) = &file.resolved {
            if !valid_sha(blob)
                || blob.len() != reference.len()
                || txt(worktree, ["cat-file", "-t", blob.as_str()])? != "blob"
            {
                return Err(err("invalid resolution blob"));
            }
            expected.insert(
                file.path.clone(),
                BTreeMap::from([(0, (file.mode.clone(), blob.clone()))]),
            );
        } else {
            expected.remove(&file.path);
        }
    }
    for file in &plan.files {
        if let Some(blob) = &file.resolved {
            git(
                worktree,
                [
                    "update-index",
                    "--add",
                    "--cacheinfo",
                    file.mode.as_str(),
                    blob.as_str(),
                    file.path.as_str(),
                ],
            )?;
            git(
                worktree,
                ["checkout-index", "--force", "--", file.path.as_str()],
            )?;
        } else {
            git(
                worktree,
                ["--literal-pathspecs", "rm", "-f", "--", file.path.as_str()],
            )?;
        }
    }
    if index_stages(worktree)? != expected {
        return Err(err("resolution changed unexpected index entries"));
    }
    Ok(())
}

fn merge_one(
    worktree: &Path,
    candidate: &Candidate,
    reference: &str,
    digest: &str,
    resolution: Option<&ReviewedResolution>,
) -> Result<String, Box<dyn Error>> {
    let before = txt(worktree, ["rev-parse", "HEAD"])?;
    let subject = safe_subject(&candidate.title);
    let mut message=format!("Integrate {}#{}: {}\n\nAtto-Source-Repository: {}\nAtto-Source-PR: #{}\nAtto-Source-Head: {}\nAtto-Integration-Manifest: {}\n",candidate.repository,candidate.pull_request,subject,candidate.repository,candidate.pull_request,candidate.head_sha,digest);
    let output = command(worktree)
        .args(["merge", "--no-commit", "--no-ff", "--no-edit", reference])
        .output()?;
    if !output.status.success() {
        if let Some(plan) = resolution {
            if let Err(error) = apply_reviewed_content(worktree, candidate, reference, digest, plan)
            {
                abort_merge(worktree);
                return Err(error);
            }
            if let Some(rename) = &plan.rename {
                if let Some(edited) = &rename.edited {
                    message.push_str("Atto-Resolution-Adapter: reviewed-rename-v2\n");
                    message.push_str(&format!(
                        "Atto-Resolution-Edited-Blobs: {} {} {}\n",
                        edited.prior_blob, edited.incoming_blob, edited.merged_stage_blob
                    ));
                } else {
                    message.push_str("Atto-Resolution-Adapter: reviewed-rename-v1\n");
                }
                message.push_str(&format!(
                    "Atto-Resolution-Rename: {:x} {:x} {:x} {:x} {} {}\n",
                    Sha256::digest(rename.original_path.as_bytes()),
                    Sha256::digest(rename.prior_path.as_bytes()),
                    Sha256::digest(rename.incoming_path.as_bytes()),
                    Sha256::digest(rename.selected_path.as_bytes()),
                    rename.mode,
                    rename.blob
                ));
            } else {
                message.push_str("Atto-Resolution-Adapter: reviewed-content-v3\n");
            }
            for file in &plan.files {
                // Avoid newline injection in commit metadata; bind path bytes by hash.
                message.push_str(&format!(
                    "Atto-Resolution-Blob: {:x} {} {} {} {}\n",
                    Sha256::digest(file.path.as_bytes()),
                    file.base.as_deref().unwrap_or("-"),
                    file.ours.as_deref().unwrap_or("-"),
                    file.theirs.as_deref().unwrap_or("-"),
                    file.resolved.as_deref().unwrap_or("-")
                ));
            }
        } else {
            let conflicts = command(worktree)
                .args(["diff", "--name-only", "--diff-filter=U"])
                .output()?;
            let paths = String::from_utf8_lossy(&conflicts.stdout).trim().to_owned();
            abort_merge(worktree);
            return Err(err(format!(
                "merge failed for {}#{}: {}; unmerged paths: {}",
                candidate.repository,
                candidate.pull_request,
                String::from_utf8_lossy(&output.stderr).trim(),
                if paths.is_empty() {
                    "(none reported)"
                } else {
                    &paths
                }
            )));
        }
    } else if resolution.is_some() {
        abort_merge(worktree);
        return Err(err("reviewed resolution supplied for a clean merge"));
    }
    // A successful --no-commit merge leaves HEAD unchanged. MERGE_HEAD distinguishes it from a no-op.
    let merge_head = command(worktree)
        .args(["rev-parse", "--quiet", "--verify", "MERGE_HEAD"])
        .output()?;
    match merge_head.status.code() {
        Some(0) => {}
        Some(1) => return Ok(before),
        _ => {
            abort_merge(worktree);
            return Err(err(format!(
                "unable to inspect Git merge state: {}",
                String::from_utf8_lossy(&merge_head.stderr).trim()
            )));
        }
    }
    git(
        worktree,
        [
            "-c",
            "user.name=Atto Integration Train",
            "-c",
            "user.email=atto-integration@users.noreply.github.com",
            "-c",
            "commit.gpgSign=false",
            "commit",
            "--no-edit",
            "-m",
            message.as_str(),
        ],
    )?;
    txt(worktree, ["rev-parse", "HEAD"])
}
fn remove_worktree(repo: &Path, path: &Path) -> Result<(), Box<dyn Error>> {
    git(
        repo,
        [
            "worktree",
            "remove",
            "--force",
            path.to_str().ok_or("invalid worktree path")?,
        ],
    )?;
    Ok(())
}
fn materialize(
    repo: &Path,
    manifest: &Manifest,
    index: usize,
    resolution: Option<&ReviewedResolution>,
) -> Result<Receipt, Box<dyn Error>> {
    let batch = batch_for(manifest, index)?;
    validate_dependency_order(manifest, &batch.repository, index)?;
    ensure_safe_git_config(repo)?;
    ensure_checkout_root(repo)?;
    // Legacy grafts alter parent traversal even with replacements disabled.
    let grafts = txt(
        repo,
        [
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "info/grafts",
        ],
    )?;
    if Path::new(&grafts).exists() {
        return Err(err("legacy Git grafts are unsupported for exact ancestry"));
    }
    if txt(repo, ["rev-parse", "--is-shallow-repository"])? != "false" {
        return Err(err("shallow repository cannot establish exact ancestry"));
    }
    ensure_clean(repo)?;
    let origin = txt(repo, ["remote", "get-url", "origin"])?;
    let expected_origin = batch.repository.to_ascii_lowercase();
    if normalize_origin(&origin).as_deref() != Some(expected_origin.as_str()) {
        return Err(err(format!(
            "origin {} is not the expected GitHub repository {}",
            origin, batch.repository
        )));
    }
    let checkout = txt(repo, ["rev-parse", "HEAD"])?;
    if checkout != batch.base_sha {
        return Err(err("checkout HEAD differs from manifest base SHA"));
    }
    let batches = manifest
        .body
        .batches
        .iter()
        .filter(|b| b.repository == batch.repository && b.index <= index)
        .collect::<Vec<_>>();
    if batches.last().map(|b| b.index) != Some(index) {
        return Err(err("selected batch missing from cumulative plan"));
    }
    let mut seen = BTreeSet::new();
    let mut refs = Vec::new();
    let mut batch_indices = BTreeSet::new();
    for entry in &manifest.body.batches {
        if !batch_indices.insert(entry.index) {
            return Err(err("duplicate manifest batch index"));
        }
    }
    for earlier in &batches {
        // Every cumulative batch must satisfy the same structural guards.
        batch_for(manifest, earlier.index)?;
        if earlier.base_sha != batch.base_sha {
            return Err(err("repository batches do not share a common base"));
        }
        for candidate in &earlier.candidates {
            if candidate.repository != batch.repository
                || candidate.base_sha != batch.base_sha
                || !seen.insert(candidate.pull_request)
            {
                return Err(err("invalid or duplicate candidate across batches"));
            }
            let reference = fetch_pr(repo, candidate.pull_request, &manifest.manifest_sha256)?;
            let fetched = txt(
                repo,
                ["rev-parse", format!("{reference}^{{commit}}").as_str()],
            )?;
            if fetched != candidate.head_sha {
                return Err(err(format!(
                    "PR #{} fetched head differs from manifest",
                    candidate.pull_request
                )));
            }
            ensure_common_history(repo, &batch.base_sha, &fetched)?;
            verify_changed_paths(repo, &batch.base_sha, &fetched, &candidate.changed_paths)?;
            // Merge the immutable verified commit, not a mutable fetched ref.
            refs.push(fetched);
        }
    }
    let worktree = create_worktree(repo, &batch.base_sha, &manifest.manifest_sha256, index)?;
    let result = (|| -> Result<(String, String, Vec<SourcePr>), Box<dyn Error>> {
        let mut sources = Vec::new();
        let mut cursor = 0usize;
        let mut used_resolution = false;
        for earlier in &batches {
            for candidate in &earlier.candidates {
                let selected = resolution.filter(|r| {
                    r.repository == candidate.repository && r.pull_request == candidate.pull_request
                });
                if selected.is_some() {
                    used_resolution = true;
                }
                let merge_commit = merge_one(
                    &worktree,
                    candidate,
                    &refs[cursor],
                    &manifest.manifest_sha256,
                    selected,
                )?;
                sources.push(SourcePr {
                    repository: candidate.repository.clone(),
                    number: candidate.pull_request,
                    head_sha: candidate.head_sha.clone(),
                    merge_commit_sha: merge_commit,
                });
                cursor += 1;
            }
        }
        if resolution.is_some() && !used_resolution {
            return Err(err("reviewed resolution did not match a candidate"));
        }
        Ok((
            txt(&worktree, ["rev-parse", "HEAD"])?,
            txt(&worktree, ["rev-parse", "HEAD^{tree}"])?,
            sources,
        ))
    })();
    let (commit, tree, sources) = match result {
        Ok(v) => v,
        Err(e) => {
            let _ = remove_worktree(repo, &worktree);
            return Err(e);
        }
    };
    let candidate_ref = format!(
        "refs/atto-integration/candidates/{}/batch-{index}",
        manifest.manifest_sha256
    );
    let zero = if batch.base_sha.len() == 64 {
        "0000000000000000000000000000000000000000000000000000000000000000"
    } else {
        "0000000000000000000000000000000000000000"
    };
    let update = match command(repo)
        .args(["update-ref", candidate_ref.as_str(), commit.as_str(), zero])
        .output()
    {
        Ok(output) => output,
        Err(error) => {
            let _ = remove_worktree(repo, &worktree);
            return Err(Box::new(error));
        }
    };
    if !update.status.success() {
        let _ = remove_worktree(repo, &worktree);
        return Err(err(format!(
            "candidate ref creation failed (expected absent): {}",
            String::from_utf8_lossy(&update.stderr).trim()
        )));
    }
    remove_worktree(repo, &worktree)?;
    Ok(Receipt {
        schema_version: 1,
        manifest_sha256: manifest.manifest_sha256.clone(),
        repository: batch.repository.clone(),
        batch_index: index,
        base_sha: batch.base_sha.clone(),
        candidate_ref,
        candidate_commit_sha: commit,
        candidate_tree_sha: tree,
        source_prs: sources,
        local_only: true,
        pushed: false,
    })
}
fn main() -> Result<(), Box<dyn Error>> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    if args.len() != 3 && args.len() != 4 {
        return Err(err(
            "usage: atto-staging-materialize <repo-dir> <manifest.json> <batch-index> [reviewed-resolution.json]",
        ));
    }
    let repo = Path::new(&args[0]).canonicalize()?;
    let manifest: Manifest = serde_json::from_slice(&fs::read(&args[1])?)?;
    let index = args[2].parse::<usize>()?;
    let resolution: Option<ReviewedResolution> = args
        .get(3)
        .map(|path| -> Result<_, Box<dyn Error>> { Ok(serde_json::from_slice(&fs::read(path)?)?) })
        .transpose()?;
    let receipt = materialize(&repo, &manifest, index, resolution.as_ref())?;
    println!("{}", serde_json::to_string_pretty(&receipt)?);
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    fn git_test(path: &Path, args: &[&str]) -> String {
        let o = Command::new("git")
            .arg("-C")
            .arg(path)
            .args(args)
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "git {:?}: {}",
            args,
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8(o.stdout).unwrap().trim().to_owned()
    }
    fn init_repo() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        Command::new("git")
            .args(["init", "-q"])
            .arg(&path)
            .status()
            .unwrap();
        git_test(&path, &["config", "user.name", "Test"]);
        git_test(&path, &["config", "user.email", "test@example.invalid"]);
        fs::write(path.join("base.txt"), "base\n").unwrap();
        git_test(&path, &["add", "."]);
        git_test(&path, &["commit", "-qm", "base"]);
        (dir, path)
    }
    fn candidate(sha: String) -> Candidate {
        Candidate {
            repository: "atto-lang/test".into(),
            pull_request: 1,
            title: "test PR".into(),
            url: "https://github.com/atto-lang/test/pull/1".into(),
            base_ref: "main".into(),
            base_sha: "a".repeat(40),
            head_ref: "feature".into(),
            head_sha: sha,
            changed_paths: vec!["feature.txt".into()],
            depends_on: vec![],
            approved_reviewers: vec![],
            required_workflows: vec![],
        }
    }
    #[test]
    fn successful_no_commit_merge_creates_merge_commit_and_provenance() {
        let (_dir, repo) = init_repo();
        let base = git_test(&repo, &["rev-parse", "HEAD"]);
        git_test(&repo, &["checkout", "-qb", "feature"]);
        fs::write(repo.join("feature.txt"), "feature\n").unwrap();
        git_test(&repo, &["add", "."]);
        git_test(&repo, &["commit", "-qm", "feature"]);
        let head = git_test(&repo, &["rev-parse", "HEAD"]);
        git_test(&repo, &["checkout", "-q", "-"]);
        let work = repo.join("worktree");
        git_test(
            &repo,
            &["worktree", "add", "--detach", work.to_str().unwrap(), &base],
        );
        let c = candidate(head);
        let merge = merge_one(&work, &c, "feature", "digest-abc", None).unwrap();
        assert_ne!(merge, base);
        assert_eq!(
            fs::read_to_string(work.join("feature.txt")).unwrap(),
            "feature\n"
        );
        let body = git_test(&work, &["show", "-s", "--format=%B", "HEAD"]);
        assert!(body.contains("Atto-Source-PR: #1"));
        assert!(body.contains("Atto-Integration-Manifest: digest-abc"));
        git_test(
            &repo,
            &["worktree", "remove", "--force", work.to_str().unwrap()],
        );
    }
    #[test]
    fn already_integrated_change_is_noop() {
        let (_dir, repo) = init_repo();
        let base = git_test(&repo, &["rev-parse", "HEAD"]);
        let work = repo.join("worktree");
        git_test(
            &repo,
            &["worktree", "add", "--detach", work.to_str().unwrap(), &base],
        );
        let c = candidate(base.clone());
        assert_eq!(merge_one(&work, &c, &base, "digest", None).unwrap(), base);
        git_test(
            &repo,
            &["worktree", "remove", "--force", work.to_str().unwrap()],
        );
    }
    #[test]
    fn reviewed_content_preserves_clean_paths_and_pins_stages() {
        let (_dir, repo) = init_repo();
        let base = git_test(&repo, &["rev-parse", "HEAD:base.txt"]);
        git_test(&repo, &["checkout", "-qb", "feature"]);
        fs::write(repo.join("base.txt"), "feature edit\n").unwrap();
        fs::write(repo.join("feature.txt"), "independent\n").unwrap();
        git_test(&repo, &["add", "."]);
        git_test(&repo, &["commit", "-qm", "feature"]);
        let head = git_test(&repo, &["rev-parse", "HEAD"]);
        let theirs = git_test(&repo, &["rev-parse", "HEAD:base.txt"]);
        git_test(&repo, &["checkout", "-q", "-"]);
        fs::write(repo.join("base.txt"), "main edit\n").unwrap();
        git_test(&repo, &["add", "."]);
        git_test(&repo, &["commit", "-qm", "main"]);
        let main = git_test(&repo, &["rev-parse", "HEAD"]);
        let prior_tree = git_test(&repo, &["rev-parse", "HEAD^{tree}"]);
        let ours = git_test(&repo, &["rev-parse", "HEAD:base.txt"]);
        let resolution_path = repo.join("reviewed.tmp");
        fs::write(&resolution_path, "main edit\nfeature edit\n").unwrap();
        let resolved = git_test(&repo, &["hash-object", "-w", "reviewed.tmp"]);
        fs::remove_file(resolution_path).unwrap();
        let work = repo.join("worktree");
        git_test(
            &repo,
            &["worktree", "add", "--detach", work.to_str().unwrap(), &main],
        );
        let c = candidate(head.clone());
        let mut plan = ReviewedResolution {
            manifest_sha256: "digest".into(),
            repository: c.repository.clone(),
            pull_request: c.pull_request,
            prior_tree,
            incoming_head: head.clone(),
            rename: None,
            files: vec![ReviewedFile {
                path: "base.txt".into(),
                mode: "100644".into(),
                base: Some(base),
                ours: Some(ours),
                theirs: Some(theirs),
                resolved: Some(resolved),
            }],
        };
        let original = plan.files[0].base.clone();
        plan.files[0].base = Some("a".repeat(40));
        assert!(merge_one(&work, &c, &head, "digest", Some(&plan)).is_err());
        assert_eq!(git_test(&work, &["rev-parse", "HEAD"]), main);
        plan.files[0].base = original;
        let merged = merge_one(&work, &c, &head, "digest", Some(&plan)).unwrap();
        assert_ne!(merged, main);
        assert_eq!(
            fs::read_to_string(work.join("base.txt")).unwrap(),
            "main edit\nfeature edit\n"
        );
        assert_eq!(
            fs::read_to_string(work.join("feature.txt")).unwrap(),
            "independent\n"
        );
        assert!(git_test(&work, &["show", "-s", "--format=%B", "HEAD"])
            .contains("Atto-Resolution-Adapter: reviewed-content-v3"));
        git_test(
            &repo,
            &["worktree", "remove", "--force", work.to_str().unwrap()],
        );
    }
    #[test]
    fn omission_is_not_an_explicit_delete_decision() {
        let mut v = serde_json::json!({"path":"a","mode":"100644","base":"a".repeat(40),
            "ours":"b".repeat(40),"theirs":null,"resolved":null});
        assert!(serde_json::from_value::<ReviewedFile>(v.clone()).is_ok());
        for key in ["base", "ours", "theirs", "resolved"] {
            let saved = v.as_object_mut().unwrap().remove(key).unwrap();
            assert!(serde_json::from_value::<ReviewedFile>(v.clone()).is_err());
            v.as_object_mut().unwrap().insert(key.into(), saved);
        }
    }
    #[test]
    fn reviewed_pure_divergent_rename_preserves_exact_content_and_clean_paths() {
        for select_incoming in [false, true] {
            let (_dir, repo) = init_repo();
            let blob = git_test(&repo, &["rev-parse", "HEAD:base.txt"]);
            git_test(&repo, &["checkout", "-qb", "feature"]);
            git_test(&repo, &["mv", "base.txt", "incoming.txt"]);
            fs::write(repo.join("independent.txt"), "preserve\n").unwrap();
            git_test(&repo, &["add", "."]);
            git_test(&repo, &["commit", "-qm", "incoming rename"]);
            let head = git_test(&repo, &["rev-parse", "HEAD"]);
            git_test(&repo, &["checkout", "-q", "-"]);
            git_test(&repo, &["mv", "base.txt", "prior.txt"]);
            git_test(&repo, &["commit", "-qm", "prior rename"]);
            let main = git_test(&repo, &["rev-parse", "HEAD"]);
            let prior_tree = git_test(&repo, &["rev-parse", "HEAD^{tree}"]);
            let work = repo.join("worktree");
            git_test(
                &repo,
                &["worktree", "add", "--detach", work.to_str().unwrap(), &main],
            );
            let c = candidate(head.clone());
            let selected = if select_incoming {
                "incoming.txt"
            } else {
                "prior.txt"
            };
            let mut plan = ReviewedResolution {
                manifest_sha256: "digest".into(),
                repository: c.repository.clone(),
                pull_request: c.pull_request,
                prior_tree,
                incoming_head: head.clone(),
                files: vec![],
                rename: Some(ReviewedRename {
                    original_path: "base.txt".into(),
                    prior_path: "prior.txt".into(),
                    incoming_path: "incoming.txt".into(),
                    selected_path: "base.txt".into(),
                    mode: "100644".into(),
                    blob,
                    edited: None,
                }),
            };
            assert!(merge_one(&work, &c, &head, "digest", Some(&plan)).is_err());
            assert!(git_test(&work, &["status", "--porcelain"]).is_empty());
            plan.rename.as_mut().unwrap().selected_path = selected.into();
            merge_one(&work, &c, &head, "digest", Some(&plan)).unwrap();
            assert_eq!(fs::read_to_string(work.join(selected)).unwrap(), "base\n");
            assert!(!work.join("base.txt").exists());
            assert!(!work
                .join(if select_incoming {
                    "prior.txt"
                } else {
                    "incoming.txt"
                })
                .exists());
            assert_eq!(
                fs::read_to_string(work.join("independent.txt")).unwrap(),
                "preserve\n"
            );
            assert!(git_test(&work, &["status", "--porcelain"]).is_empty());
            git_test(
                &repo,
                &["worktree", "remove", "--force", work.to_str().unwrap()],
            );
        }
    }
    #[test]
    fn reviewed_edited_rename_distinguishes_original_and_synthesized_blobs() {
        let (_dir, repo) = init_repo();
        let source = (0..100).map(|i| format!("line {i}\n")).collect::<String>();
        fs::write(repo.join("base.txt"), &source).unwrap();
        git_test(&repo, &["add", "."]);
        git_test(&repo, &["commit", "-qm", "long base"]);
        let blob = git_test(&repo, &["rev-parse", "HEAD:base.txt"]);
        git_test(&repo, &["checkout", "-qb", "feature"]);
        git_test(&repo, &["mv", "base.txt", "incoming.txt"]);
        fs::write(
            repo.join("incoming.txt"),
            source.replace("line 80\n", "incoming 80\n"),
        )
        .unwrap();
        fs::write(repo.join("independent.txt"), "preserve\n").unwrap();
        git_test(&repo, &["add", "."]);
        git_test(&repo, &["commit", "-qm", "incoming edited rename"]);
        let head = git_test(&repo, &["rev-parse", "HEAD"]);
        let incoming_blob = git_test(&repo, &["rev-parse", "HEAD:incoming.txt"]);
        git_test(&repo, &["checkout", "-q", "-"]);
        git_test(&repo, &["mv", "base.txt", "prior.txt"]);
        fs::write(
            repo.join("prior.txt"),
            source.replace("line 20\n", "prior 20\n"),
        )
        .unwrap();
        git_test(&repo, &["add", "."]);
        git_test(&repo, &["commit", "-qm", "prior edited rename"]);
        let main = git_test(&repo, &["rev-parse", "HEAD"]);
        let prior_blob = git_test(&repo, &["rev-parse", "HEAD:prior.txt"]);
        let prior_tree = git_test(&repo, &["rev-parse", "HEAD^{tree}"]);
        let tmp = repo.join("reviewed.tmp");
        let combined = source
            .replace("line 20\n", "prior 20\n")
            .replace("line 80\n", "incoming 80\n");
        fs::write(&tmp, &combined).unwrap();
        let merged_stage_blob = git_test(&repo, &["hash-object", "-w", "reviewed.tmp"]);
        fs::remove_file(tmp).unwrap();
        let work = repo.join("worktree");
        git_test(
            &repo,
            &["worktree", "add", "--detach", work.to_str().unwrap(), &main],
        );
        let c = candidate(head.clone());
        let mut plan = ReviewedResolution {
            manifest_sha256: "digest".into(),
            repository: c.repository.clone(),
            pull_request: c.pull_request,
            prior_tree,
            incoming_head: head.clone(),
            files: vec![],
            rename: Some(ReviewedRename {
                original_path: "base.txt".into(),
                prior_path: "prior.txt".into(),
                incoming_path: "incoming.txt".into(),
                selected_path: "incoming.txt".into(),
                mode: "100644".into(),
                blob,
                edited: Some(EditedRename {
                    prior_blob: prior_blob.clone(),
                    incoming_blob,
                    merged_stage_blob: prior_blob,
                }),
            }),
        };
        assert!(merge_one(&work, &c, &head, "digest", Some(&plan)).is_err());
        assert!(git_test(&work, &["status", "--porcelain"]).is_empty());
        plan.rename
            .as_mut()
            .unwrap()
            .edited
            .as_mut()
            .unwrap()
            .merged_stage_blob = merged_stage_blob;
        merge_one(&work, &c, &head, "digest", Some(&plan)).unwrap();
        assert_eq!(
            fs::read_to_string(work.join("incoming.txt")).unwrap(),
            combined
        );
        assert_eq!(
            fs::read_to_string(work.join("independent.txt")).unwrap(),
            "preserve\n"
        );
        assert!(!work.join("prior.txt").exists());
        assert!(git_test(&work, &["status", "--porcelain"]).is_empty());
        git_test(
            &repo,
            &["worktree", "remove", "--force", work.to_str().unwrap()],
        );
    }
    #[test]
    fn reviewed_add_add_requires_absent_base_and_retained_blob() {
        let (_dir, repo) = init_repo();
        git_test(&repo, &["checkout", "-qb", "feature"]);
        fs::write(repo.join("new.txt"), "theirs\n").unwrap();
        fs::write(repo.join("independent.txt"), "preserve\n").unwrap();
        git_test(&repo, &["add", "."]);
        git_test(&repo, &["commit", "-qm", "feature"]);
        let head = git_test(&repo, &["rev-parse", "HEAD"]);
        let theirs = git_test(&repo, &["rev-parse", "HEAD:new.txt"]);
        git_test(&repo, &["checkout", "-q", "-"]);
        fs::write(repo.join("new.txt"), "ours\n").unwrap();
        git_test(&repo, &["add", "."]);
        git_test(&repo, &["commit", "-qm", "main"]);
        let main = git_test(&repo, &["rev-parse", "HEAD"]);
        let prior_tree = git_test(&repo, &["rev-parse", "HEAD^{tree}"]);
        let ours = git_test(&repo, &["rev-parse", "HEAD:new.txt"]);
        let tmp = repo.join("resolution.tmp");
        fs::write(&tmp, "ours\ntheirs\n").unwrap();
        let resolved = git_test(&repo, &["hash-object", "-w", "resolution.tmp"]);
        fs::remove_file(tmp).unwrap();
        let c = candidate(head.clone());
        let work = repo.join("worktree");
        git_test(
            &repo,
            &["worktree", "add", "--detach", work.to_str().unwrap(), &main],
        );
        let mut plan = ReviewedResolution {
            manifest_sha256: "digest".into(),
            repository: c.repository.clone(),
            pull_request: c.pull_request,
            prior_tree,
            incoming_head: head.clone(),
            rename: None,
            files: vec![ReviewedFile {
                path: "new.txt".into(),
                mode: "100644".into(),
                base: None,
                ours: Some(ours.clone()),
                theirs: Some(theirs),
                resolved: None,
            }],
        };
        assert!(merge_one(&work, &c, &head, "digest", Some(&plan)).is_err());
        assert_eq!(git_test(&work, &["rev-parse", "HEAD"]), main);
        assert!(git_test(&work, &["status", "--porcelain"]).is_empty());
        plan.files[0].resolved = Some(resolved);
        plan.files[0].base = Some(ours);
        assert!(merge_one(&work, &c, &head, "digest", Some(&plan)).is_err());
        plan.files[0].base = None;
        merge_one(&work, &c, &head, "digest", Some(&plan)).unwrap();
        assert_eq!(
            fs::read_to_string(work.join("new.txt")).unwrap(),
            "ours\ntheirs\n"
        );
        assert_eq!(
            fs::read_to_string(work.join("independent.txt")).unwrap(),
            "preserve\n"
        );
        assert!(git_test(&work, &["status", "--porcelain"]).is_empty());
        git_test(
            &repo,
            &["worktree", "remove", "--force", work.to_str().unwrap()],
        );
    }
    #[test]
    fn explicit_modify_delete_preserves_independent_addition() {
        for delete_on_incoming in [true, false] {
            for keep in [true, false] {
                let (_dir, repo) = init_repo();
                let base = git_test(&repo, &["rev-parse", "HEAD:base.txt"]);
                git_test(&repo, &["checkout", "-qb", "feature"]);
                if delete_on_incoming {
                    git_test(&repo, &["rm", "base.txt"]);
                } else {
                    fs::write(repo.join("base.txt"), "modified\n").unwrap();
                }
                fs::write(repo.join("independent.txt"), "preserve\n").unwrap();
                git_test(&repo, &["add", "."]);
                git_test(&repo, &["commit", "-qm", "feature"]);
                let head = git_test(&repo, &["rev-parse", "HEAD"]);
                let theirs = if delete_on_incoming {
                    None
                } else {
                    Some(git_test(&repo, &["rev-parse", "HEAD:base.txt"]))
                };
                git_test(&repo, &["checkout", "-q", "-"]);
                if delete_on_incoming {
                    fs::write(repo.join("base.txt"), "modified\n").unwrap();
                } else {
                    git_test(&repo, &["rm", "base.txt"]);
                }
                git_test(&repo, &["add", "."]);
                git_test(&repo, &["commit", "-qm", "main"]);
                let main = git_test(&repo, &["rev-parse", "HEAD"]);
                let prior_tree = git_test(&repo, &["rev-parse", "HEAD^{tree}"]);
                let ours = if delete_on_incoming {
                    Some(git_test(&repo, &["rev-parse", "HEAD:base.txt"]))
                } else {
                    None
                };
                let resolved = if keep {
                    ours.clone().or(theirs.clone())
                } else {
                    None
                };
                let c = candidate(head.clone());
                let plan = ReviewedResolution {
                    manifest_sha256: "digest".into(),
                    repository: c.repository.clone(),
                    pull_request: c.pull_request,
                    prior_tree,
                    incoming_head: head.clone(),
                    rename: None,
                    files: vec![ReviewedFile {
                        path: "base.txt".into(),
                        mode: "100644".into(),
                        base: Some(base),
                        ours,
                        theirs,
                        resolved,
                    }],
                };
                let work = repo.join("worktree");
                git_test(
                    &repo,
                    &["worktree", "add", "--detach", work.to_str().unwrap(), &main],
                );
                merge_one(&work, &c, &head, "digest", Some(&plan)).unwrap();
                assert_eq!(work.join("base.txt").exists(), keep);
                assert_eq!(
                    fs::read_to_string(work.join("independent.txt")).unwrap(),
                    "preserve\n"
                );
                assert!(git_test(&work, &["status", "--porcelain"]).is_empty());
                git_test(
                    &repo,
                    &["worktree", "remove", "--force", work.to_str().unwrap()],
                );
            }
        }
    }
    #[test]
    fn conflict_aborts_and_leaves_worktree_clean() {
        let (_dir, repo) = init_repo();
        git_test(&repo, &["checkout", "-qb", "feature"]);
        fs::write(repo.join("base.txt"), "feature edit\n").unwrap();
        git_test(&repo, &["add", "."]);
        git_test(&repo, &["commit", "-qm", "feature"]);
        let head = git_test(&repo, &["rev-parse", "HEAD"]);
        git_test(&repo, &["checkout", "-q", "-"]);
        fs::write(repo.join("base.txt"), "main edit\n").unwrap();
        git_test(&repo, &["add", "."]);
        git_test(&repo, &["commit", "-qm", "main"]);
        let main = git_test(&repo, &["rev-parse", "HEAD"]);
        let work = repo.join("worktree");
        git_test(
            &repo,
            &["worktree", "add", "--detach", work.to_str().unwrap(), &main],
        );
        let mut c = candidate(head);
        c.changed_paths = vec!["base.txt".into()];
        assert!(merge_one(&work, &c, "feature", "digest", None).is_err());
        assert_eq!(git_test(&work, &["rev-parse", "HEAD"]), main);
        assert!(git_test(&work, &["status", "--porcelain"]).is_empty());
        git_test(
            &repo,
            &["worktree", "remove", "--force", work.to_str().unwrap()],
        );
    }
    #[test]
    fn pinned_tree_ignores_replacement_objects() {
        let (_dir, repo) = init_repo();
        let original = git_test(&repo, &["rev-parse", "HEAD"]);
        let tree = git_test(&repo, &["rev-parse", "HEAD^{tree}"]);
        fs::write(repo.join("base.txt"), "replacement\n").unwrap();
        git_test(&repo, &["add", "."]);
        git_test(&repo, &["commit", "-qm", "replacement"]);
        let replacement = git_test(&repo, &["rev-parse", "HEAD"]);
        git_test(&repo, &["replace", &original, &replacement]);
        assert_eq!(
            txt(&repo, ["rev-parse", &format!("{original}^{{tree}}")]).unwrap(),
            tree
        );
    }
    #[test]
    fn rejects_executable_local_git_settings() {
        let (_dir, repo) = init_repo();
        for (key, value) in [
            ("merge.custom.driver", "/bin/false %O %A %B"),
            ("filter.custom.smudge", "/bin/false"),
            ("credential.helper", "/bin/false"),
            ("credential.https://github.com.helper", "/bin/false"),
            ("core.fsmonitor", "/bin/false"),
            ("core.sshCommand", "/bin/false"),
            ("core.worktree", "/tmp/elsewhere"),
        ] {
            git_test(&repo, &["config", "--local", key, value]);
            assert!(
                ensure_safe_git_config(&repo).is_err(),
                "accepted unsafe setting {key}"
            );
            git_test(&repo, &["config", "--local", "--unset-all", key]);
        }
        assert!(ensure_safe_git_config(&repo).is_ok());
    }
    #[test]
    fn sanitizes_multiline_commit_subjects() {
        assert_eq!(
            safe_subject("PR title\nAtto-Source-PR: #999\tcontinued"),
            "PR title Atto-Source-PR: #999 continued"
        );
    }
    #[test]
    fn requires_repository_checkout_root() {
        let (_dir, repo) = init_repo();
        assert!(ensure_checkout_root(&repo).is_ok());
        let nested = repo.join("nested");
        std::fs::create_dir_all(&nested).unwrap();
        assert!(ensure_checkout_root(&nested).is_err());
    }
    #[test]
    fn git_footprint_uses_unique_merge_base_and_exact_rename_paths() {
        let (_dir, repo) = init_repo();
        let base = git_test(&repo, &["rev-parse", "HEAD"]);
        git_test(&repo, &["checkout", "-qb", "feature"]);
        git_test(&repo, &["mv", "base.txt", "new.txt"]);
        fs::write(repo.join("with space.txt"), "new").unwrap();
        git_test(&repo, &["add", "."]);
        git_test(&repo, &["commit", "-qm", "rename"]);
        let head = git_test(&repo, &["rev-parse", "HEAD"]);
        git_test(&repo, &["checkout", "-q", "-"]);
        fs::write(repo.join("base-only.txt"), "base update").unwrap();
        git_test(&repo, &["add", "."]);
        git_test(&repo, &["commit", "-qm", "advance base"]);
        let advanced = git_test(&repo, &["rev-parse", "HEAD"]);
        let paths = vec!["base.txt".into(), "new.txt".into(), "with space.txt".into()];
        assert!(verify_changed_paths(&repo, &base, &head, &paths).is_ok());
        assert!(verify_changed_paths(&repo, &advanced, &head, &paths).is_ok());
        assert!(verify_changed_paths(&repo, &advanced, &head, &paths[1..]).is_err());
        let mut extra = paths.clone();
        extra.push("base-only.txt".into());
        assert!(verify_changed_paths(&repo, &advanced, &head, &extra).is_err());
        assert!(verify_changed_paths(&repo, &advanced, &head, &[]).is_err());
    }
    #[test]
    fn batch_rechecks_component_overlap_even_with_valid_digest() {
        fn manifest(a: &[&str], b: Option<&[&str]>) -> Manifest {
            let mut first = candidate("b".repeat(40));
            first.changed_paths = a.iter().map(|p| (*p).to_owned()).collect();
            let mut candidates = vec![first];
            if let Some(paths) = b {
                let mut second = candidate("c".repeat(40));
                second.pull_request = 2;
                second.changed_paths = paths.iter().map(|p| (*p).to_owned()).collect();
                candidates.push(second);
            }
            let body = Body {
                schema_version: 1,
                source_snapshot_collected_at: "test".into(),
                strategy: "dry-run".into(),
                dry_run: true,
                batches: vec![Batch {
                    index: 0,
                    repository: "atto-lang/test".into(),
                    base_sha: "a".repeat(40),
                    candidates,
                }],
                blocked: vec![],
            };
            Manifest {
                manifest_sha256: format!(
                    "{:x}",
                    Sha256::digest(serde_json::to_vec(&body).unwrap())
                ),
                body,
            }
        }
        assert!(batch_for(&manifest(&["src"], Some(&["src/lib.rs"])), 0).is_err());
        assert!(batch_for(&manifest(&["src/lib.rs"], Some(&["src"])), 0).is_err());
        assert!(batch_for(&manifest(&["src/a.rs"], Some(&["src/b.rs"])), 0).is_ok());
        assert!(batch_for(&manifest(&["src", "src/lib.rs"], None), 0).is_ok());
        assert!(batch_for(&manifest(&[], None), 0).is_err());
        assert!(batch_for(&manifest(&["a/../b"], None), 0).is_err());
        assert!(batch_for(&manifest(&["a", "a"], None), 0).is_err());
    }
    #[test]
    fn manifest_digest_rejects_mutation() {
        let body = Body {
            schema_version: 1,
            source_snapshot_collected_at: "test".into(),
            strategy: "dry-run".into(),
            dry_run: true,
            batches: vec![],
            blocked: vec![],
        };
        let manifest = Manifest {
            manifest_sha256: format!("{:x}", Sha256::digest(serde_json::to_vec(&body).unwrap())),
            body,
        };
        assert!(digest(&manifest).is_ok());
        let tampered = Manifest {
            manifest_sha256: manifest.manifest_sha256.clone(),
            body: Body {
                schema_version: 1,
                source_snapshot_collected_at: "changed".into(),
                strategy: "dry-run".into(),
                dry_run: true,
                batches: vec![],
                blocked: vec![],
            },
        };
        assert!(digest(&tampered).is_err());
    }
    #[test]
    fn rejects_bare_repository_root() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bare.git");
        std::fs::create_dir_all(&path).unwrap();
        let o = Command::new("git")
            .args(["init", "--bare", "-q"])
            .arg(&path)
            .status()
            .unwrap();
        assert!(o.success());
        assert!(ensure_checkout_root(&path).is_err());
    }
    #[test]
    fn validates_full_shas_and_github_origins() {
        assert!(valid_sha(&"a".repeat(40)));
        assert!(valid_sha(&"b".repeat(64)));
        assert!(!valid_sha("abc"));
        assert_eq!(
            normalize_origin("https://github.com/atto-lang/test.git").as_deref(),
            Some("atto-lang/test")
        );
        assert_eq!(
            normalize_origin("git@github.com:atto-lang/test.git").as_deref(),
            Some("atto-lang/test")
        );
        assert!(normalize_origin("https://evil.example/atto-lang/test.git").is_none());
        assert!(normalize_origin("atto-lang/test").is_none());
    }
}
