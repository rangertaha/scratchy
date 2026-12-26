FROM --platform=$BUILDPLATFORM golang:1.27 AS build
WORKDIR /src
COPY go.mod go.sum ./
RUN go mod download
COPY . .
ARG TARGETOS TARGETARCH VERSION=dev COMMIT=none
RUN CGO_ENABLED=0 GOOS=$TARGETOS GOARCH=$TARGETARCH go build -trimpath \
      -ldflags "-s -w -X github.com/rangertaha/scratchy/internal/version.Version=$VERSION -X github.com/rangertaha/scratchy/internal/version.Commit=$COMMIT" \
      -o /out/usr/bin/scratchy ./cmd/scratchy
# A new volume takes over the owner of the directory it is mounted on.
RUN install -d -m 0750 /out/var/lib/scratchy && \
    install -Dm 0644 configs/container.hcl /out/etc/scratchy/scratchy.hcl && \
    install -Dm 0644 LICENSE /out/usr/share/doc/scratchy/LICENSE

# With Chromium, for pages that are empty without JavaScript.
FROM debian:trixie-slim AS browser
RUN apt-get update && \
    apt-get install -y --no-install-recommends ca-certificates chromium chromium-driver fonts-liberation && \
    rm -rf /var/lib/apt/lists/*
COPY --from=build --chown=65532:65532 /out/var/lib/scratchy /var/lib/scratchy
COPY --from=build /out/usr/bin/scratchy /usr/bin/scratchy
COPY --from=build /out/etc/scratchy /etc/scratchy
COPY --from=build /out/usr/share/doc/scratchy /usr/share/doc/scratchy
ENV STATE_DIRECTORY=/var/lib/scratchy
USER 65532:65532
VOLUME /var/lib/scratchy
EXPOSE 7410 7411 6222
HEALTHCHECK --start-period=60s CMD ["scratchy", "services"]
ENTRYPOINT ["scratchy"]
CMD ["serve"]

FROM gcr.io/distroless/static-debian13:nonroot AS scratchy
COPY --from=build --chown=65532:65532 /out/var/lib/scratchy /var/lib/scratchy
COPY --from=build /out/usr/bin/scratchy /usr/bin/scratchy
COPY --from=build /out/etc/scratchy /etc/scratchy
COPY --from=build /out/usr/share/doc/scratchy /usr/share/doc/scratchy
ENV STATE_DIRECTORY=/var/lib/scratchy
USER 65532:65532
VOLUME /var/lib/scratchy
EXPOSE 7410 7411 6222
HEALTHCHECK --start-period=60s CMD ["scratchy", "services"]
ENTRYPOINT ["scratchy"]
CMD ["serve"]
