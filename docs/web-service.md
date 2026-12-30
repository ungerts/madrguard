# Operating the web service

`madrguard-server` offers the analysis over HTTP. This guide is for people who
run it for others. The [README](../README.md#web-service) shows how to start
it and lists the operations; the
[configuration reference](configuration.md#web-service) describes every
setting.

The service stores nothing and needs no database or volume. Several instances
can run side by side; each has its own limits and its own cache of keys. It
reads its configuration once at the start, so restart it after a change.

## Checklist

* Authentication is configured (`[auth]`), and `--insecure-no-auth` is not used.
* Clients can reach the service only through a reverse proxy that terminates
  TLS.
* The proxy limits the rate of requests.
* Somebody follows the releases and installs updates.

## Authentication

Configure the issuer of the tokens and the audience:

```toml
# server.toml
[server]
listen = "0.0.0.0:8080"
public_url = "https://madrguard.example.com"

[auth]
issuer = "https://idp.example.com/realms/main"
audience = "madrguard"
```

Clients send a JWT of this issuer as bearer token. It needs the scope of the
operation, see the [list of scopes](configuration.md#auth). The specification
and the health checks need no token.

The service must reach the issuer over HTTPS to fetch its keys. This is its
only outgoing connection, so a firewall can block all others. Until keys are
available, `/health/ready` answers with status 503. Use it for readiness, and
`/health/live` for liveness.

A key that the issuer withdraws is accepted until the cache expires: 15 minutes
by default, and up to an hour longer while the issuer cannot be reached. Restart
the service to drop a compromised key at once.

### Meaning of `--insecure-no-auth`

Without `[auth]`, the service only listens on a loopback address and otherwise
refuses to start (exit code 2). `--insecure-no-auth` removes this protection:
everyone who can reach the port can use the service and its processor time. Use
it only if something else controls access, such as a proxy that authenticates
clients on a network nobody else can reach.

In a container, the loopback address belongs to the container itself. A
published port therefore needs `listen = "0.0.0.0:8080"`, and with it `[auth]`
or `--insecure-no-auth`.

## TLS through a reverse proxy

The service speaks plain HTTP. Tokens and documents are readable on the way
unless a reverse proxy terminates TLS in front of it. Run the proxy on the same
machine and keep `listen` on a loopback address, or use a network that only the
proxy can reach. An example for nginx:

```nginx
# in the http block
limit_req_zone $binary_remote_addr zone=madrguard:10m rate=5r/s;

server {
    listen 443 ssl;
    server_name madrguard.example.com;
    ssl_certificate     /etc/nginx/tls/madrguard.crt;
    ssl_certificate_key /etc/nginx/tls/madrguard.key;

    location / {
        limit_req zone=madrguard burst=20 nodelay;
        client_max_body_size 1m;
        proxy_read_timeout 35s;
        proxy_pass http://127.0.0.1:8080;
    }
}
```

Set `public_url` to the address that clients use; the service does not evaluate
`Forwarded` or `X-Forwarded-*` headers. Keep the proxy's body size limit in
line with `max_body_bytes`, and its timeout above `request_timeout_seconds`.

## Limits

The service has no rate limiting. A single client can use all of its capacity,
so limit the rate per client in the proxy, as above. The service limits only
what one instance does at the same time:

| Setting | Default | Beyond the limit |
|---|---|---|
| `max_body_bytes` | 1 MiB | status 413 |
| `request_timeout_seconds` | 30 | status 503 |
| `max_concurrent_requests` | 64 | status 503 |
| `max_concurrent_analyses` | number of processors | analyses wait, up to the timeout |

The cost of patterns and globs in the configuration of a request is limited as
well (status 400); see [Configuration](configuration.md#server). Other lists in
the configuration and the size of the report are not limited yet
([#112](https://github.com/ungerts/madrguard/issues/112)): a constructed request
of 42 KB leads to a response of 141 MB. Do not open the service to untrusted
callers.

A constructed request can also end the process, and with it all other requests:

* An extremely long path in a link of a document
  ([#155](https://github.com/ungerts/madrguard/issues/155)). It is enough that a
  trusted client forwards the document of a stranger.
* An extremely nested glob in the configuration
  ([#156](https://github.com/ungerts/madrguard/issues/156)).

Until this is corrected, let the service restart automatically, and do not pass
it documents or configurations from strangers.

An analysis that has started cannot be interrupted and uses a processor until
it ends, even after a timeout. Therefore, also limit processors and memory of
the process or container.

## Container

The image `ghcr.io/ungerts/madrguard-server` contains only the static binary
and root certificates, and runs as the user `65532`. The service writes no
files, so the container needs neither a writable file system nor capabilities:

```shell
docker run --rm --read-only --cap-drop ALL --security-opt no-new-privileges \
  -p 127.0.0.1:8080:8080 -v "$PWD/server.toml:/work/server.toml:ro" \
  ghcr.io/ungerts/madrguard-server:latest --config server.toml
```

The file must be readable for that user. Instead of a file, environment
variables such as `MADRGUARD_SERVER_AUTH_ISSUER` can be used. The image has no
shell; health checks have to come from outside over HTTP.

## Logs and stopping

Logs go to standard error, one line for each request, without tokens or
documents. After Ctrl+C or SIGTERM, the service finishes the requests in
progress, for at most `request_timeout_seconds`. Give the container that much
time before it is killed (`docker stop -t 35`).

## Updates

The service processes documents and tokens from other systems, and it contains
its own HTTP, TLS and JWT libraries, which updates of the operating system do
not reach. Fixes arrive only with a new version of madrguard:

* Watch the [releases](https://github.com/ungerts/madrguard/releases) and read
  the [changelog](../CHANGELOG.md) before an update.
* Pin a version or digest of the image rather than `latest`, so that updates
  are deliberate.
* A new version may contain new rules, which can change reports.

The service is stateless, so an update or a rollback only replaces the program.
