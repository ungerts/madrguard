# Container image of the madrguard CLI: a static musl binary on an empty base.
#
#   docker build -t madrguard .
#   docker run --rm -v "$PWD:/work" madrguard check docs/decisions
#   docker run --rm -p 8080:8080 -v "$PWD/server.toml:/work/server.toml:ro" \
#     madrguard serve --config server.toml   # with listen = "0.0.0.0:8080"

FROM rust:1-alpine AS build
# aws-lc-sys (TLS for --check-links, tokens in serve) needs a C toolchain, CMake and Perl.
RUN apk add --no-cache build-base cmake perl ca-certificates
WORKDIR /src
COPY . .
RUN cargo build --locked --release -p madrguard-cli \
    && cp target/release/madrguard /madrguard \
    && /madrguard --version

FROM scratch
ARG VERSION=dev
LABEL org.opencontainers.image.title="madrguard" \
      org.opencontainers.image.description="Linter for Architectural Decision Records (MADR and YADR)" \
      org.opencontainers.image.licenses="MIT" \
      org.opencontainers.image.version="${VERSION}"
# Root certificates for the opt-in external link check and for fetching the
# keys of a token issuer.
COPY --from=build /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY --from=build /madrguard /usr/local/bin/madrguard
USER 65532:65532
WORKDIR /work
ENTRYPOINT ["/usr/local/bin/madrguard"]
CMD ["check", "."]
