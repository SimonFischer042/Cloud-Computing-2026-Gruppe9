//! DSGVO web UI: browses the snapshot repository written by the operator, shows
//! revision history and diffs, and rolls a Deployment back to a stored revision.

use anyhow::Context;
use askama::Template;
use axum::{
    Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
};
use dsgvo_core::{Entry, GitStore, Revision};
use k8s_openapi::api::apps::v1::Deployment;
use kube::{
    Api, Client,
    api::{PostParams, ResourceExt},
};
use serde::Deserialize;
use std::sync::Arc;
use tracing::{error, info};

struct AppState {
    store: GitStore,
    kube: Option<Client>,
}
type S = State<Arc<AppState>>;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info".into()),
        )
        .init();
    let repo = std::env::var("REPO_PATH").unwrap_or_else(|_| "/data/repo".into());
    let addr = std::env::var("LISTEN_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".into());

    let kube = match Client::try_default().await {
        Ok(c) => Some(c),
        Err(e) => {
            error!("no kubernetes client, rollback disabled: {e}");
            None
        }
    };
    let state = Arc::new(AppState { store: GitStore::open(&repo), kube });

    let app = Router::new()
        .route("/", get(index))
        .route("/d/{ns}/{name}", get(history))
        .route("/d/{ns}/{name}/rev/{commit}", get(revision))
        .route("/d/{ns}/{name}/rev/{commit}/rollback", post(rollback))
        .route("/d/{ns}/{name}/diff", get(diff))
        .route("/healthz", get(|| async { "ok" }))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(&addr).await?;
    info!(repo, addr, "dsgvo-ui listening");
    axum::serve(listener, app).await?;
    Ok(())
}

// ------------------------------------------------------------------------ errors

struct AppError(anyhow::Error);

impl<E: Into<anyhow::Error>> From<E> for AppError {
    fn from(e: E) -> Self {
        Self(e.into())
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let msg = format!("{:#}", self.0);
        error!("{msg}");
        let page = ErrorPage { message: msg }.render().unwrap_or_default();
        (StatusCode::BAD_REQUEST, Html(page)).into_response()
    }
}

type R<T> = Result<T, AppError>;

/// Like `anyhow::bail!`, but for handlers returning [`R`].
macro_rules! bail {
    ($($t:tt)*) => { return Err(anyhow::anyhow!($($t)*).into()) };
}

/// Display form of a commit id.
fn short(commit: &str) -> String {
    commit.get(..8).unwrap_or(commit).to_string()
}

fn page(t: impl Template) -> R<Html<String>> {
    Ok(Html(t.render()?))
}

// ------------------------------------------------------------------------ pages

#[derive(Template)]
#[template(path = "error.html")]
struct ErrorPage {
    message: String,
}

#[derive(Template)]
#[template(path = "index.html")]
struct IndexPage {
    groups: Vec<(String, Vec<Entry>)>,
}

async fn index(State(st): S) -> R<Html<String>> {
    let entries = st.store.entries()?;
    let groups = entries
        .chunk_by(|a, b| a.namespace == b.namespace)
        .map(|g| (g[0].namespace.clone(), g.to_vec()))
        .collect();
    page(IndexPage { groups })
}

struct Row {
    rev: Revision,
    /// Older, non-deleted revision to diff against.
    prev: Option<String>,
    /// True for the revision the cluster currently runs.
    is_current: bool,
}

#[derive(Template)]
#[template(path = "history.html")]
struct HistoryPage {
    ns: String,
    name: String,
    msg: Option<String>,
    rows: Vec<Row>,
    /// Newest revision if the deployment currently exists.
    current: Option<String>,
    can_rollback: bool,
    /// Label of the rollback action: "restore" re-creates a deleted deployment.
    verb: &'static str,
}

#[derive(Deserialize)]
struct MsgQuery {
    msg: Option<String>,
}

async fn history(
    State(st): S,
    Path((ns, name)): Path<(String, String)>,
    Query(q): Query<MsgQuery>,
) -> R<Html<String>> {
    let revs = st.store.history(&ns, &name)?;
    if revs.is_empty() {
        bail!("no history for {ns}/{name}");
    }
    let current = revs.first().filter(|r| !r.deleted).map(|r| r.commit.clone());
    let rows = revs
        .iter()
        .enumerate()
        .map(|(i, r)| Row {
            rev: r.clone(),
            prev: revs.get(i + 1).filter(|p| !p.deleted).map(|p| p.commit.clone()),
            is_current: current.as_deref() == Some(r.commit.as_str()),
        })
        .collect();
    page(HistoryPage {
        ns,
        name,
        msg: q.msg,
        rows,
        verb: if current.is_some() { "rollback" } else { "restore" },
        current,
        can_rollback: st.kube.is_some(),
    })
}

#[derive(Template)]
#[template(path = "revision.html")]
struct RevisionPage {
    ns: String,
    name: String,
    short: String,
    yaml: String,
}

async fn revision(
    State(st): S,
    Path((ns, name, commit)): Path<(String, String, String)>,
) -> R<Html<String>> {
    let yaml = st.store.show(&commit, &ns, &name)?;
    page(RevisionPage { ns, name, short: short(&commit), yaml })
}

#[derive(Deserialize)]
struct DiffQuery {
    from: String,
    to: String,
}

struct DiffLine {
    class: &'static str,
    text: String,
}

#[derive(Template)]
#[template(path = "diff.html")]
struct DiffPage {
    ns: String,
    name: String,
    from: String,
    to: String,
    lines: Vec<DiffLine>,
}

async fn diff(
    State(st): S,
    Path((ns, name)): Path<(String, String)>,
    Query(q): Query<DiffQuery>,
) -> R<Html<String>> {
    let raw = st.store.diff(&q.from, &q.to, &ns, &name)?;
    let lines = raw
        .lines()
        .skip_while(|l| !l.starts_with("@@"))
        .filter(|l| !l.starts_with("@@") && !l.starts_with('\\'))
        .map(|l| DiffLine {
            class: match l.as_bytes().first() {
                Some(b'+') => "add",
                Some(b'-') => "del",
                _ => "ctx",
            },
            text: l.to_string(),
        })
        .collect();
    page(DiffPage { ns, name, from: short(&q.from), to: short(&q.to), lines })
}

// ------------------------------------------------------------------------ rollback

/// Re-applies the stored revision. The Deployment is replaced (or re-created if it was
/// deleted) so the spec matches the revision exactly; the operator then records the
/// rollback as a new commit, keeping the history append-only.
async fn rollback(
    State(st): S,
    Path((ns, name, commit)): Path<(String, String, String)>,
) -> R<Redirect> {
    let client = st.kube.clone().context("rollback unavailable: no kubernetes client")?;
    let yaml = st.store.show(&commit, &ns, &name)?;
    let mut target: Deployment = serde_yaml::from_str(&yaml).context("parsing stored revision")?;
    if target.namespace().as_deref() != Some(ns.as_str()) || target.name_any() != name {
        bail!("stored revision does not match {ns}/{name}");
    }

    let api: Api<Deployment> = Api::namespaced(client, &ns);
    let short = short(&commit);
    let msg = match api.get_opt(&name).await? {
        Some(current) => {
            target.metadata.resource_version = current.resource_version();
            api.replace(&name, &PostParams::default(), &target).await?;
            format!("Rolled back {ns}/{name} to {short}")
        }
        None => {
            api.create(&PostParams::default(), &target).await?;
            format!("Re-created {ns}/{name} from {short}")
        }
    };
    info!("{msg}");
    let query = serde_urlencoded::to_string([("msg", &msg)])?;
    Ok(Redirect::to(&format!("/d/{ns}/{name}?{query}")))
}
