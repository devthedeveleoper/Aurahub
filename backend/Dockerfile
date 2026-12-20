# Stage 1: Build release binary (bookworm matches runtime glibc)
FROM rust:1.100-slim-bookworm AS builder

RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential cmake pkg-config ca-certificates && \
    rm -rf /var/lib/apt/lists/*

ENV CARGO_TERM_COLOR=never
WORKDIR /app
COPY Cargo.toml Cargo.lock schema.sql ./
COPY src ./src

RUN cargo build --release --locked

# Stage 2: Minimal runtime image
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl && \
    rm -rf /var/lib/apt/lists/*

WORKDIR /app
COPY --from=builder /app/target/release/aurahub-backend /usr/local/bin/aurahub-backend

ENV PORT=8080
EXPOSE 8080
CMD ["aurahub-backend"]
