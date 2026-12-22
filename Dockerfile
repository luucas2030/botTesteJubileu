FROM rust:1.100.1-bookworm AS build
WORKDIR /app
RUN apt-get update \
    && apt-get install -y --no-install-recommends pkg-config libfontconfig1-dev \
    && rm -rf /var/lib/apt/lists/*
COPY Cargo.toml Cargo.lock ./
COPY src/ src/
COPY migrations/ migrations/
RUN cargo build --locked --release --bin gastos-bot

FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates fonts-dejavu-core libfontconfig1 \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /app/target/release/gastos-bot /usr/local/bin/gastos-bot
USER 65532:65532
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/gastos-bot"]
