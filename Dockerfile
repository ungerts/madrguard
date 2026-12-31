# Container images of the madrguard CLI and of the web service: one static musl
# binary each, on an empty base. The CLI is the default target.
#
#   docker build -t madrguard .
#   docker run --rm -v "$PWD:/work" madrguard check docs/decisions
#
#   docker build --target madrguard-server -t madrguard-server .
#   docker run --rm -p 8080:8080 -v "$PWD/server.toml:/work/server.toml:ro" \
#     madrguard-server --config server.toml   # with listen = "0.0.0.0:8080"

FROM rust:1-alpine AS source
# aws-lc-sys (TLS for --check-links and for fetching keys, tokens in the web
# service) needs a C toolchain, CMake and Perl.
RUN apk add --no-cache build-base cmake perl ca-certificates
WORKDIR /src
COPY . .

# LICENSE and the license texts of the software in the programs. The file is the
# same for every platform, so it is generated without emulation.
FROM --platform=$BUILDPLATFORM rust:1-alpine AS licenses
# The awk of BusyBox would take minutes for the sources of aws-lc-sys.
RUN apk add --no-cache bash gawk jq
WORKDIR /src
COPY . .
RUN mkdir /licenses \
    && cp LICENSE /licenses/ \
    && bash licenses/collect.sh /licenses/THIRD-PARTY-LICENSES.txt \
    && chmod 644 /licenses/*

FROM source AS build-server
RUN cargo build --locked --release -p madrguard-server \
    && cp target/release/madrguard-server /madrguard-server \
    && /madrguard-server --version

FROM source AS build-cli
RUN cargo build --locked --release -p madrguard-cli \
    && cp target/release/madrguard /madrguard \
    && /madrguard --version

FROM scratch AS madrguard-server
ARG VERSION=dev
LABEL org.opencontainers.image.title="madrguard-server" \
      org.opencontainers.image.description="Web service that checks Architectural Decision Records (MADR and YADR)" \
      org.opencontainers.image.licenses="MIT" \
      org.opencontainers.image.version="${VERSION}"
# Root certificates for fetching the keys of a token issuer.
COPY --from=build-server /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY --from=licenses /licenses/ /licenses/
COPY --from=build-server /madrguard-server /usr/local/bin/madrguard-server
USER 65532:65532
WORKDIR /work
ENTRYPOINT ["/usr/local/bin/madrguard-server"]

# The last stage is the default target; keep the CLI here.
FROM scratch AS madrguard
ARG VERSION=dev
LABEL org.opencontainers.image.title="madrguard" \
      org.opencontainers.image.description="Linter for Architectural Decision Records (MADR and YADR)" \
      org.opencontainers.image.licenses="MIT" \
      org.opencontainers.image.version="${VERSION}"
# Root certificates for the opt-in external link check.
COPY --from=build-cli /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY --from=licenses /licenses/ /licenses/
COPY --from=build-cli /madrguard /usr/local/bin/madrguard
USER 65532:65532
WORKDIR /work
ENTRYPOINT ["/usr/local/bin/madrguard"]
CMD ["check", "."]
