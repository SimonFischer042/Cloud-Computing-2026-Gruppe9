# List available recipes
default:
    @just --list

# Build all crates
build:
    cargo build

# Run unit tests
test:
    cargo test

# Build the container image inside minikube
image:
    minikube image build -t dsgvo:dev .

# Deploy operator + UI to the current cluster
deploy:
    kubectl apply -f deploy/
    kubectl -n dsgvo rollout restart deploy/dsgvo
    kubectl -n dsgvo rollout status deploy/dsgvo --timeout=120s

# Remove operator + UI from the cluster
undeploy:
    kubectl delete -f deploy/ --ignore-not-found

# Run the demo scenario
demo:
    demo/demo.sh

# Print the UI URL
ui-url:
    minikube service -n dsgvo dsgvo-ui --url

# Follow operator and UI logs
logs:
    kubectl -n dsgvo logs deploy/dsgvo --all-containers -f

# Run the operator locally against the current kube context
run-operator:
    REPO_PATH=./tmp-repo WATCH_NAMESPACES=demo cargo run -p dsgvo-operator

# Run the UI locally
run-ui:
    REPO_PATH=./tmp-repo LISTEN_ADDR=127.0.0.1:8080 cargo run -p dsgvo-ui
