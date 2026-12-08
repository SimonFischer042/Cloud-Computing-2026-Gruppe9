# One image containing both binaries; the pod spec selects which one to run.
FROM rust:1.99-trixie AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked \
 && cp target/release/dsgvo-operator target/release/dsgvo-ui /usr/local/bin/

FROM debian:trixie-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends git ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && git config --system safe.directory '*'
COPY --from=build /usr/local/bin/dsgvo-operator /usr/local/bin/dsgvo-ui /usr/local/bin/
ENV REPO_PATH=/data/repo
CMD ["dsgvo-operator"]
