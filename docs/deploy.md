# Running a server

Start with one process. Add PostgreSQL and more servers when one is not enough.

```mermaid
flowchart TB
  one["One process<br/>all services, NATS and SQLite in it"]
  one -- "more pages at once" --> workers["More of one service<br/>downloaders, spiders"]
  one -- "must survive a lost server" --> three["Three servers<br/>NATS cluster, PostgreSQL, shared cache"]
  three --> workers
  how{{"Runs as"}} -.- sysd["systemd<br/>make install"] & cont["container<br/>make image"] & helm["Kubernetes<br/>charts/scratchy"]
```

- [One server](#one-server), with [a browser](#the-browser) for pages that need it
- [More than one server](#more-than-one-server)
- [The image](#the-image) and [Kubernetes](#kubernetes)
- [Metrics](#metrics)

## One server

```sh
make build
sudo make install
sudo systemctl enable --now scratchy
```

The settings are in `/etc/scratchy/scratchy.hcl`, which explains each of them.
The [README](../README.md#install) lists the other files.

### The browser

The webdriver service needs `chromium` with `chromedriver`, or `firefox` with
`geckodriver`. It speaks the WebDriver protocol to them. Without either it takes no
work, and pages are read as they were sent. In a cluster it can run on a few servers
only: leave `webdriver` out of `services` on the others.

A page is always fetched over HTTP first, for its status, its type and robots.txt, so a
page that needs the browser is asked for twice. All that a browser loads goes through a
proxy in the service, which refuses private addresses as the downloader does and
counts the bytes. A page's cookies and storage are deleted after it. Browsers are kept
for a minute without work, and replaced after 100 pages.

The systemd units forbid what a browser needs. To allow it, for that server alone:

```sh
sudo install -Dm644 /usr/share/doc/scratchy/browser.conf \
  /etc/systemd/system/scratchy.service.d/browser.conf
sudo systemctl daemon-reload && sudo systemctl restart scratchy
```

## More than one server

```mermaid
flowchart TB
  one["server 1<br/>all services, NATS"] <--> two["server 2<br/>all services, NATS"] <--> three["server 3<br/>all services, NATS"]
  one <--> three
  more["server 4<br/>only a downloader"] -- "nats.url" --> one
  one & two & three --> pg[("PostgreSQL")]
  one & two & three & more --> files[("cache and files<br/>S3, GCS or Azure")]
```

Give every process the same file store, cache and NATS, and those that run
`store` the same database. Any NATS 2.11 server
with JetStream will do:

```hcl
services = ["downloader"]

nats {
  url = "nats://nats.internal:4222"
}
```

Settings can use environment variables, as in `server_name = env.HOSTNAME`, so all servers
can have the same file. A process waits up to two minutes for NATS when it starts. 

`systemctl enable --now scratchy@downloader` runs a single service. The built-in
NATS servers can also form a cluster; `configs/scratchy.hcl` shows how. With
`replicas = 3` a crawl survives the loss of one of three nodes.

With PostgreSQL several stores share the work. With SQLite one `store` runs across
the cluster, on the server that has the file. The cluster remembers which file it
uses, so a store with another one stays idle rather than take over with an empty
database. If that server is lost, nothing is saved until it is back. To move to
another file, delete the key `sqlite` of the bucket `scratchy_database` and restart.

NATS connections are not encrypted by scratchy itself. Keep them on a private
network, or use a `tls://` URL to a server set up for it.

## The image

```sh
make image           # scratchy:<version>, the program and nothing else
make image-browser   # scratchy:<version>-browser, on Debian with Chromium
```

`DOCKER=podman` builds with Podman. For a registry, set `IMAGE=registry.example.com/scratchy`
and push the result.

```sh
docker run -d --name scratchy -p 7410:7410 -v scratchy:/var/lib/scratchy \
  -e SCRATCHY_TOKEN="$(openssl rand -hex 20)" scratchy:<version>

docker exec scratchy scratchy services
docker exec -i scratchy scratchy submit - < job.hcl
```

| | |
|-|-|
| Data | the volume `/var/lib/scratchy` |
| Settings | `/etc/scratchy/scratchy.hcl`; [configs/container.hcl](../configs/container.hcl) is what the image has |
| Jobs, types, topics | mounted at `/etc/scratchy/jobs.d`, `types.d` and `topics.d` |
| Secrets | `SCRATCHY_TOKEN`, `SCRATCHY_NATS_TOKEN`, `SCRATCHY_DB_PASSWORD`, `SCRATCHY_EMBEDDING_KEY` |
| User | 65532, with a root filesystem that can be read-only and a writable `/tmp` |
| Ports | 7410 the API, 7411 NATS, 6222 between NATS servers |

Any setting can use an environment variable, as in `server_name = env.HOSTNAME`. It is an
error if the variable is not set.

`GET /livez` says that this process answers, and `GET /healthz` that every service of the
cluster has an instance. Neither needs the token.

## Kubernetes

```mermaid
flowchart TB
  ing([Ingress]) --> svc[Service] --> pods
  subgraph release["release scratchy"]
    pods["StatefulSet<br/>1, 3 or 5 pods with every service"] --- vol[("volume of each pod<br/>NATS, SQLite")]
    workers["workers<br/>more of one service"] --> pods
    browser["browser<br/>Chromium"] --> pods
  end
  pods -- "3 or 5 pods" --> pg[("PostgreSQL<br/>your own")]
```

The chart in [charts/scratchy](../charts/scratchy) starts one pod with every service, SQLite and
NATS, and a volume:

```sh
helm install scratchy charts/scratchy \
  --set image.repository=registry.example.com/scratchy --set image.tag=<version>
```

It makes a token, which stays the same through upgrades; the notes that Helm prints say how to
read it. [values.yaml](../charts/scratchy/values.yaml) explains every value.

### Several pods

Three pods form a NATS cluster, and a crawl goes on when one is lost. They need a PostgreSQL
server, which the chart does not bring:

```yaml
replicas: 3

database:
  type: postgres
  postgres:
    host: postgres.db.svc
    secret: scratchy-db # with the key "password"

config: |
  cache "s3" {
    bucket = "my-cache"
  }
  storage "s3" {
    bucket = "my-files"
  }
```

The pods do not share a local cache or local files, so give them a bucket. Without one, a page
may be downloaded again by another pod, and a review may not find its page.

Changing `replicas` from 1 to 3 does not move a SQLite database to PostgreSQL. Volumes stay when
the release is removed.

### More of one service

```yaml
workers:
  downloader:
    replicas: 4
  spiders:
    services: [htmlspider, xmlspider]
    replicas: 2

browser:
  enabled: true # needs the -browser image
```

These pods keep nothing and can come and go, by a HorizontalPodAutoscaler too. Chromium has a sandbox of
its own that needs more system calls than the default seccomp profile allows, so the browser's
pods run without that profile. A namespace that enforces the `baseline` or `restricted` Pod Security Standard refuses
them.

### Security

The pods run as a user without privileges, with a read-only root and no access to the
Kubernetes API. NATS is reachable inside the cluster and wants its own token;
`networkPolicy.enabled=true` closes it to other pods. Connections between the pods are not encrypted.
The API is plain HTTP, so put TLS in the ingress.

## Metrics

```mermaid
flowchart LR
  i1[every instance] -- "every few seconds" --> ins[instrumentation] --> api["API /metrics"] --> prom([Prometheus])
```

Each service adds its metrics to a set (`env.Metrics`). Every instance sends its
set to the instrumentation service every few seconds, and the API asks that
service for them:

| | |
|-|-|
| `GET /metrics` | All of them, for Prometheus. |
| `GET /v1/metrics?service=downloader` | One service's, as JSON. |
| `scratchy metrics` | Those of all services, with `scratchy_job_queue`: how much work of each kind waits. |
| `scratchy metrics -s downloader` | The same as a table. |

A metric is named after its service, as in `scratchy_downloader_responses_total`.
Any server that runs `api` answers for all of them, so Prometheus should ask one, with the
token if there is one:

```yaml
scrape_configs:
  - job_name: scratchy
    honor_labels: true
    authorization:
      credentials_file: /etc/prometheus/scratchy-token
    static_configs:
      - targets: ["127.0.0.1:7410"]
```

Every service also has `scratchy_messages_total`, `scratchy_errors_total`,
`scratchy_busy` and `scratchy_uptime_seconds`. An instance that stops drops out
after 15 seconds.

### On Kubernetes

`serviceMonitor.enabled=true` is for the Prometheus Operator. It asks one pod, which has the
metrics of all, and passes the token. Without the operator, point a scrape job at the
service, as above.
