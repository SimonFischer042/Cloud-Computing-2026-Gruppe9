//! Git-backed snapshot store. Each Deployment is stored as `<namespace>/<name>.yaml`
//! inside a plain local git repository; every change is one commit.
//!
//! All git interaction goes through the `git` CLI, which keeps the dependency footprint small
//! and makes the repository trivially inspectable by hand.

use anyhow::{Context, Result, bail};
use regex::Regex;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

const AUTHOR_NAME: &str = "dsgvo-operator";
const AUTHOR_EMAIL: &str = "dsgvo@localhost";

static DNS1123: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9]([-a-z0-9.]{0,251}[a-z0-9])?$").unwrap());
static COMMIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9a-f]{7,40}$").unwrap());

/// One entry in the history of a single deployment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revision {
    pub commit: String,
    /// Abbreviated commit id for display.
    pub short: String,
    pub author: String,
    /// ISO-8601 commit date.
    pub date: String,
    pub message: String,
    /// True if this commit removed the deployment (no content to show / roll back to).
    pub deleted: bool,
}

/// A deployment known to the store, possibly already deleted from the cluster.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub namespace: String,
    pub name: String,
    /// False if the deployment was deleted (only history remains).
    pub active: bool,
}

#[derive(Debug, Clone)]
pub struct GitStore {
    root: PathBuf,
}

/// Validates a Kubernetes namespace / object name (prevents path traversal & option injection).
pub fn validate_name(s: &str) -> Result<()> {
    if !DNS1123.is_match(s) || s.contains("..") {
        bail!("invalid kubernetes name: {s:?}");
    }
    Ok(())
}

/// Validates an abbreviated or full commit hash.
pub fn validate_commit(s: &str) -> Result<()> {
    if !COMMIT.is_match(s) {
        bail!("invalid commit id: {s:?}");
    }
    Ok(())
}

fn rel_path(ns: &str, name: &str) -> Result<String> {
    validate_name(ns)?;
    validate_name(name)?;
    Ok(format!("{ns}/{name}.yaml"))
}

impl GitStore {
    /// Opens a store at `root` without touching the filesystem.
    pub fn open(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Opens a store and initializes the repository if it does not exist yet.
    pub fn init(root: impl Into<PathBuf>) -> Result<Self> {
        let s = Self::open(root);
        std::fs::create_dir_all(&s.root)
            .with_context(|| format!("creating {}", s.root.display()))?;
        if !s.root.join(".git").exists() {
            s.git(&["init", "-q", "-b", "main"])?;
            s.git(&["commit", "-q", "--allow-empty", "-m", "initialize dsgvo snapshot repository"])?;
        }
        Ok(s)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn git(&self, args: &[&str]) -> Result<String> {
        let (ok, stdout, stderr) = self.git_raw(args)?;
        if !ok {
            bail!("git {} failed: {}", args.join(" "), stderr.trim());
        }
        Ok(stdout)
    }

    fn git_raw(&self, args: &[&str]) -> Result<(bool, String, String)> {
        let out = Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .args(["-c", &format!("user.name={AUTHOR_NAME}")])
            .args(["-c", &format!("user.email={AUTHOR_EMAIL}")])
            .args(["-c", "core.quotepath=off"])
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .context("running git (is it installed?)")?;
        Ok((
            out.status.success(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ))
    }

    // ---------------------------------------------------------------- write side (operator)

    /// Writes the manifest and commits it if it differs from the stored version.
    /// Returns `true` if a commit was created.
    pub fn upsert(&self, ns: &str, name: &str, yaml: &str) -> Result<bool> {
        let rel = rel_path(ns, name)?;
        let abs = self.root.join(&rel);
        // The operator is the only writer, so the working tree mirrors HEAD and a plain
        // content comparison avoids spawning git for the (very common) no-op case.
        let existing = std::fs::read_to_string(&abs).ok();
        if existing.as_deref() == Some(yaml) {
            return Ok(false);
        }
        std::fs::create_dir_all(abs.parent().unwrap())?;
        std::fs::write(&abs, yaml)?;
        self.git(&["add", "--", &rel])?;
        let verb = if existing.is_some() { "update" } else { "create" };
        self.git(&["commit", "-q", "-m", &format!("{verb} {ns}/{name}"), "--", &rel])?;
        Ok(true)
    }

    /// Removes a deployment from the store. Returns `true` if a commit was created.
    pub fn delete(&self, ns: &str, name: &str) -> Result<bool> {
        let rel = rel_path(ns, name)?;
        if !self.is_tracked(&rel)? {
            return Ok(false);
        }
        self.git(&["rm", "-q", "--", &rel])?;
        self.git(&["commit", "-q", "-m", &format!("delete {ns}/{name}"), "--", &rel])?;
        Ok(true)
    }

    fn is_tracked(&self, rel: &str) -> Result<bool> {
        Ok(!self.git(&["ls-files", "--", rel])?.trim().is_empty())
    }

    /// Currently tracked (active) deployments as `(namespace, name)`.
    pub fn list(&self) -> Result<Vec<(String, String)>> {
        Ok(self
            .git(&["ls-files"])?
            .lines()
            .filter_map(parse_path)
            .collect())
    }

    // ---------------------------------------------------------------- read side (UI)

    /// All deployments that ever existed in the store, including deleted ones.
    pub fn entries(&self) -> Result<Vec<Entry>> {
        let mut all: BTreeMap<(String, String), bool> = BTreeMap::new();
        for line in self.git(&["log", "--diff-filter=A", "--format=", "--name-only"])?.lines() {
            if let Some(k) = parse_path(line) {
                all.insert(k, false);
            }
        }
        for k in self.list()? {
            all.insert(k, true);
        }
        Ok(all
            .into_iter()
            .map(|((namespace, name), active)| Entry { namespace, name, active })
            .collect())
    }

    /// History of a single deployment, newest first.
    pub fn history(&self, ns: &str, name: &str) -> Result<Vec<Revision>> {
        let rel = rel_path(ns, name)?;
        let out = self.git(&[
            "log",
            "--format=%x1e%H%x1f%h%x1f%an%x1f%aI%x1f%s",
            "--name-status",
            "--",
            &rel,
        ])?;
        let mut revs = Vec::new();
        for rec in out.split('\x1e').filter(|r| !r.trim().is_empty()) {
            let mut lines = rec.lines();
            let header: Vec<&str> = lines.next().unwrap_or_default().split('\x1f').collect();
            if header.len() != 5 {
                continue;
            }
            let deleted = lines.any(|l| l.starts_with('D'));
            revs.push(Revision {
                commit: header[0].into(),
                short: header[1].into(),
                author: header[2].into(),
                date: header[3].into(),
                message: header[4].into(),
                deleted,
            });
        }
        Ok(revs)
    }

    /// Content of the deployment at the given commit.
    pub fn show(&self, commit: &str, ns: &str, name: &str) -> Result<String> {
        validate_commit(commit)?;
        let rel = rel_path(ns, name)?;
        self.git(&["show", &format!("{commit}:{rel}")])
    }

    /// Unified diff of the deployment between two commits (`from` → `to`).
    pub fn diff(&self, from: &str, to: &str, ns: &str, name: &str) -> Result<String> {
        validate_commit(from)?;
        validate_commit(to)?;
        let rel = rel_path(ns, name)?;
        self.git(&["diff", "--no-color", "-U1000", from, to, "--", &rel])
    }
}

fn parse_path(p: &str) -> Option<(String, String)> {
    let (ns, file) = p.split_once('/')?;
    let name = file.strip_suffix(".yaml")?;
    (validate_name(ns).is_ok() && validate_name(name).is_ok()).then(|| (ns.into(), name.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, GitStore) {
        let dir = tempfile::tempdir().unwrap();
        let s = GitStore::init(dir.path().join("repo")).unwrap();
        (dir, s)
    }

    #[test]
    fn upsert_commits_only_on_change() {
        let (_d, s) = store();
        assert!(s.upsert("demo", "nginx", "a: 1\n").unwrap());
        assert!(!s.upsert("demo", "nginx", "a: 1\n").unwrap());
        assert!(s.upsert("demo", "nginx", "a: 2\n").unwrap());

        let h = s.history("demo", "nginx").unwrap();
        assert_eq!(h.len(), 2);
        assert_eq!(h[0].message, "update demo/nginx");
        assert_eq!(h[1].message, "create demo/nginx");
        assert_eq!(s.show(&h[1].commit, "demo", "nginx").unwrap(), "a: 1\n");

        let d = s.diff(&h[1].commit, &h[0].commit, "demo", "nginx").unwrap();
        assert!(d.contains("-a: 1") && d.contains("+a: 2"), "{d}");
    }

    #[test]
    fn delete_and_entries() {
        let (_d, s) = store();
        s.upsert("demo", "a", "x: 1\n").unwrap();
        s.upsert("demo", "b", "x: 1\n").unwrap();
        assert!(s.delete("demo", "a").unwrap());
        assert!(!s.delete("demo", "a").unwrap());

        assert_eq!(s.list().unwrap(), vec![("demo".into(), "b".into())]);
        let e = s.entries().unwrap();
        assert_eq!(e.len(), 2);
        assert!(!e[0].active && e[1].active);

        let h = s.history("demo", "a").unwrap();
        assert!(h[0].deleted && !h[1].deleted);
    }

    #[test]
    fn rejects_bad_input() {
        let (_d, s) = store();
        assert!(s.upsert("../etc", "x", "").is_err());
        assert!(s.upsert("demo", "-rf", "").is_err());
        assert!(s.show("--output=/tmp/x", "demo", "x").is_err());
        assert!(s.show("HEAD", "demo", "x").is_err());
    }

    #[test]
    fn init_is_idempotent() {
        let (d, s) = store();
        s.upsert("demo", "a", "x: 1\n").unwrap();
        let s2 = GitStore::init(d.path().join("repo")).unwrap();
        assert_eq!(s2.list().unwrap().len(), 1);
    }
}
