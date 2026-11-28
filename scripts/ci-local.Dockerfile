# The images scripts/ci-local.sh runs the CI jobs in. Every value comes from .github/workflows/ci.yml
# as a build argument, so this file changes only when the way CI sets itself up changes.
ARG IMAGE
FROM ${IMAGE}
# The job's system packages: pacman from the dated snapshot, or apt on the runner's Ubuntu.
ARG SETUP
RUN bash -c "$SETUP"
ARG RUST
ENV RUSTUP_HOME=/opt/rustup PATH=/cargo-home/bin:/opt/cargo/bin:$PATH
RUN curl --proto '=https' --tlsv1.2 --retry 5 -sSf https://sh.rustup.rs \
  | CARGO_HOME=/opt/cargo sh -s -- -y --no-modify-path --profile minimal \
      --default-toolchain "$RUST" --component rustfmt,clippy
