FROM rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85 AS build
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY src/ src/
RUN cargo build --locked --release

FROM gcr.io/distroless/cc-debian12:nonroot@sha256:9dac0a79194e45a7da0158a9c6da57b217585af0786db3845d1f0ec1a0dd182f
LABEL org.opencontainers.image.title="cloudflare-r2-exporter" \
      org.opencontainers.image.description="Prometheus exporter for Cloudflare R2 GraphQL Analytics" \
      org.opencontainers.image.licenses="Apache-2.0" \
      org.opencontainers.image.source="https://github.com/exsules/cloudflare-r2-exporter"
COPY --from=build /build/target/release/cloudflare-r2-exporter /cloudflare-r2-exporter
USER 65532:65532
EXPOSE 10492
ENTRYPOINT ["/cloudflare-r2-exporter"]
