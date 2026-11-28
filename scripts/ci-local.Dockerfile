# The image scripts/ci-local.sh runs the CI jobs in. Every value comes from .github/workflows/ci.yml
# as a build argument, so this file changes only when the way CI sets itself up changes.
ARG IMAGE
FROM ${IMAGE}
ARG MIRROR
ARG PACMAN_ARGS
# The dated archive is slow and rate-limited: let slow downloads finish, and retry.
RUN printf '%s\n' "$MIRROR" > /etc/pacman.d/mirrorlist \
 && for attempt in 1 2 3 4; do \
      if pacman -Syyuu $PACMAN_ARGS; then rm -rf /var/cache/pacman/pkg/*; exit 0; fi; \
      sleep $((attempt * 30)); \
    done; exit 1
ARG RUST
ENV RUSTUP_HOME=/opt/rustup PATH=/opt/cargo/bin:$PATH
RUN curl --proto '=https' --tlsv1.2 --retry 5 -sSf https://sh.rustup.rs \
  | CARGO_HOME=/opt/cargo sh -s -- -y --no-modify-path --profile minimal \
      --default-toolchain "$RUST" --component rustfmt,clippy
