#!/usr/bin/env bash
# Demo scenario: deploy the sample app, apply the prepared change, then roll back via the UI.
set -euo pipefail
cd "$(dirname "$0")"

echo "==> Deploying sample app (nginx:1.27, 2 replicas)"
kubectl apply -f app.yaml
kubectl -n demo rollout status deploy/nginx --timeout=120s

read -rp "Press enter to apply the prepared change (nginx:1.28, 3 replicas, env var)..."
kubectl apply -f change.yaml
kubectl -n demo rollout status deploy/nginx --timeout=120s

echo "==> Open the UI, inspect the diff and roll back:"
minikube service -n dsgvo dsgvo-ui --url
