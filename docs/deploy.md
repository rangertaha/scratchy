# Containers and Kubernetes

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

### Metrics

`serviceMonitor.enabled=true` is for the Prometheus Operator. It asks one pod, which has the
metrics of all, and passes the token. Without the operator, point a scrape job at the
service, as in [architecture.md](architecture.md#metrics).

### Security

The pods run as a user without privileges, with a read-only root and no access to the
Kubernetes API. NATS is reachable inside the cluster and wants its own token;
`networkPolicy.enabled=true` closes it to other pods. Connections between the pods are not encrypted.
The API is plain HTTP, so put TLS in the ingress.
