# Cloud-Computing-2026-Gruppe9

**DSGVO – Deployment Snapshot Generation and Versioning Operator.** See [PROPOSAL.MD](PROPOSAL.MD).

## Architecture

```
 Kubernetes API ──watch──▶ dsgvo-operator ──normalize + commit──▶ /data/repo (git)
       ▲                                                              │ shared volume
       └──────────── replace/create (rollback) ◀── dsgvo-ui ◀─────────┘ read-only
```

| Path | Content |
| --- | --- |
| `crates/core` | Normalization of API deployments (`normalize.rs`) and the git snapshot store (`store.rs`) |
| `crates/operator` | Watches Deployments in whitelisted namespaces (`WATCH_NAMESPACES`) and commits them as `<ns>/<name>.yaml` |
| `crates/ui` | axum + askama web UI: history, diffs, rollback |
| `deploy/` | Manifests: one pod with an operator container and a UI container sharing a PVC |
| `demo/` | Sample nginx app, prepared change and demo script |

Rollback re-applies a stored revision through the Kubernetes API. If the Deployment was deleted, rollback re-creates it. The operator records the result as a new commit, so the history is never rewritten.

## Usage (requires [just](https://github.com/casey/just), minikube, Rust)

```sh
minikube start
just test            # unit tests
just image           # build dsgvo:dev inside minikube
just deploy          # operator + UI into namespace dsgvo
just demo            # sample app + prepared change, prints UI URL
just ui-url
```

Local development against the current kube context: `just run-operator` and `just run-ui` (UI on http://127.0.0.1:8080, repo in `./tmp-repo`).
