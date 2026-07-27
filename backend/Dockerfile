# One image, two entrypoints: `naksha-backend` (Cloud Run service) and
# `naksha-backend run-task` (Cloud Run job). Sharing an image is what stops the service and
# the job from ever disagreeing about SECTION_RULES, the section prompts or the phase
# catalogue — they are the same compilation unit.

FROM rust:1-trixie AS build
WORKDIR /src

# fastembed pulls in onnxruntime, which is C++: without g++/libstdc++ the link fails on
# undefined `__cxa_call_terminate`. The rust image ships gcc but not the C++ toolchain.
RUN apt-get update && apt-get install -y --no-install-recommends g++ libstdc++-14-dev \
 && rm -rf /var/lib/apt/lists/*

# rustc invokes `cc`, not `c++`, so libstdc++ is never linked in and onnxruntime's C++
# objects come up short on `__cxa_call_terminate`. Linking it explicitly is the fix; it
# must be set for the dependency pre-build too, or the two builds disagree and cargo
# rebuilds everything.
ENV RUSTFLAGS="-C link-arg=-lstdc++"

# Dependencies first so a source-only change doesn't rebuild the whole tree.
COPY Cargo.toml Cargo.lock ./
RUN mkdir src && echo 'fn main() {}' > src/main.rs && cargo build --release && rm -rf src

COPY migrations ./migrations
COPY src ./src
# cargo caches on mtime; the dummy main.rs above is newer than the real one would be.
RUN touch src/main.rs && cargo build --release


FROM debian:trixie-slim
WORKDIR /app

# ca-certificates for HTTPS to DeepSeek, Supabase and every page the collector fetches.
# python3 + ddgs because collector.rs shells out to the search sidecar: DuckDuckGo's HTML
# endpoints JS-challenge every plain HTTP client, and ddgs works only via primp browser
# impersonation. It is not optional.
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates python3 python3-pip libstdc++6 \
 && pip3 install --break-system-packages --no-cache-dir ddgs \
 && apt-get clean && rm -rf /var/lib/apt/lists/*

COPY --from=build /src/target/release/naksha-backend /app/naksha-backend
COPY scripts/search.py /app/scripts/search.py

# The sidecar runs under the system interpreter here, not `uv run` — ddgs is already
# installed, so there is nothing to resolve at request time.
ENV NAKSHA_SEARCH_SCRIPT=/app/scripts/search.py \
    NAKSHA_PYTHON=python3 \
    NAKSHA_MODEL_CACHE=/app/models

# Bake bge-small (~34MB) into the image. Downloading it on first use would mean every cold
# job execution pays for it before its first embedding.
RUN /app/naksha-backend warm-cache

# Cloud Run sets PORT and routes to it; the service binds 0.0.0.0. The job overrides the
# command with `run-task` and never listens.
ENV PORT=8080
EXPOSE 8080
CMD ["/app/naksha-backend"]
