//! DSGVO operator: watches Deployments in whitelisted namespaces and records every
//! meaningful change as a commit in a local git repository.

use anyhow::{Context, Result, bail};
use dsgvo_core::{GitStore, normalize, to_yaml};
use futures::{StreamExt, stream::select_all};
use k8s_openapi::api::apps::v1::Deployment;
use kube::{
    Api, Client, ResourceExt,
    runtime::{WatchStreamExt, watcher},
};
use std::collections::{HashMap, HashSet};
use tracing::{error, info, warn};

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info".into()),
        )
        .init();

    let namespaces = parse_namespaces(&std::env::var("WATCH_NAMESPACES").unwrap_or_default())?;
    let repo = std::env::var("REPO_PATH").unwrap_or_else(|_| "/data/repo".into());
    let store = GitStore::init(&repo).with_context(|| format!("initializing repo at {repo}"))?;
    info!(?namespaces, repo, "starting dsgvo-operator");

    let client = Client::try_default().await.context("creating kubernetes client")?;

    let streams = namespaces.iter().map(|ns| {
        let api: Api<Deployment> = Api::namespaced(client.clone(), ns);
        let ns = ns.clone();
        watcher(api, watcher::Config::default())
            .default_backoff()
            .map(move |ev| (ns.clone(), ev))
            .boxed()
    });
    let mut events = select_all(streams);

    // Objects seen during the current (re-)list per namespace, to detect deletions
    // that happened while we were not watching.
    let mut seen: HashMap<String, HashSet<String>> = HashMap::new();

    while let Some((ns, ev)) = events.next().await {
        let ev = match ev {
            Ok(ev) => ev,
            Err(e) => {
                warn!(ns, error = %e, "watch error (retrying with backoff)");
                continue;
            }
        };
        let res = match ev {
            watcher::Event::Init => {
                seen.insert(ns.clone(), HashSet::new());
                Ok(())
            }
            watcher::Event::InitApply(d) => {
                seen.entry(ns.clone()).or_default().insert(d.name_any());
                snapshot(&store, &d)
            }
            watcher::Event::Apply(d) => snapshot(&store, &d),
            watcher::Event::Delete(d) => remove(&store, &ns, &d.name_any()),
            watcher::Event::InitDone => prune(&store, &ns, &seen.remove(&ns).unwrap_or_default()),
        };
        if let Err(e) = res {
            error!(ns, error = format!("{e:#}"), "failed to process event");
        }
    }
    Ok(())
}

fn parse_namespaces(s: &str) -> Result<Vec<String>> {
    let ns: Vec<String> = s
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect();
    if ns.is_empty() {
        bail!("WATCH_NAMESPACES must contain at least one namespace (comma-separated whitelist)");
    }
    for n in &ns {
        dsgvo_core::store::validate_name(n)?;
    }
    Ok(ns)
}

fn snapshot(store: &GitStore, d: &Deployment) -> Result<()> {
    let ns = d.namespace().unwrap_or_default();
    let name = d.name_any();
    let yaml = to_yaml(&normalize(serde_json::to_value(d)?))?;
    if store.upsert(&ns, &name, &yaml)? {
        info!("committed {ns}/{name}");
    }
    Ok(())
}

fn remove(store: &GitStore, ns: &str, name: &str) -> Result<()> {
    if store.delete(ns, name)? {
        info!("committed deletion of {ns}/{name}");
    }
    Ok(())
}

/// After a full re-list, removes stored deployments of `ns` that no longer exist.
fn prune(store: &GitStore, ns: &str, seen: &HashSet<String>) -> Result<()> {
    for (n, name) in store.list()? {
        if n == ns && !seen.contains(&name) {
            remove(store, ns, &name)?;
        }
    }
    Ok(())
}
