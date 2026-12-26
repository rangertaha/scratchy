# scratchy: build and quality targets

MODULE   := github.com/rangertaha/scratchy
VERSION  ?= $(shell git describe --tags --always --dirty 2>/dev/null || echo dev)
COMMIT   ?= $(shell git rev-parse --short HEAD 2>/dev/null || echo none)
LDFLAGS  := -ldflags "-s -w -X $(MODULE)/internal/version.Version=$(VERSION) -X $(MODULE)/internal/version.Commit=$(COMMIT)"
GODIRS   := $(wildcard *.go) cmd docs internal
STATICCHECK ?= go run honnef.co/go/tools/cmd/staticcheck@latest
PREFIX   ?= /usr
DESTDIR  ?=
IMAGE    ?= scratchy
DOCKER   ?= docker
HELM     ?= go run helm.sh/helm/v3/cmd/helm@latest

.DEFAULT_GOAL := help
.PHONY: help all check build test race vet lint fmt fmt-check tidy clean serve install uninstall image image-browser chart

## help: show this list of targets
help:
	@awk '/^## / {sub(/^## /, ""); split($$0, a, ": "); printf "  %-14s %s\n", a[1], a[2]}' $(MAKEFILE_LIST)

## all: run the checks, then build
all: check build

## check: formatting, vet, lint and the tests
check: fmt-check vet lint race

## build: compile scratchy into ./bin
build:
	@mkdir -p bin
	CGO_ENABLED=0 go build -trimpath $(LDFLAGS) -o bin/scratchy ./cmd/scratchy

## test: run the tests
test:
	go test ./...

## race: run the tests with the race detector
race:
	go test -race ./...

## vet: run go vet
vet:
	go vet ./...

## lint: run staticcheck
lint:
	$(STATICCHECK) ./...

## fmt: format the Go files
fmt:
	gofmt -w $(GODIRS)

## fmt-check: fail if a file is not formatted
fmt-check:
	@out=$$(gofmt -l $(GODIRS)); test -z "$$out" || { echo "gofmt needed:"; echo "$$out"; exit 1; }

## tidy: tidy go.mod and go.sum
tidy:
	go mod tidy

## clean: remove build output
clean:
	rm -rf bin

## serve: build, then run every service in the foreground
serve: build
	./bin/scratchy serve

## image: build the container image
image:
	$(DOCKER) build --target scratchy --build-arg VERSION=$(VERSION) --build-arg COMMIT=$(COMMIT) -t $(IMAGE):$(VERSION) .

## image-browser: build the container image with Chromium
image-browser:
	$(DOCKER) build --target browser --build-arg VERSION=$(VERSION) --build-arg COMMIT=$(COMMIT) -t $(IMAGE):$(VERSION)-browser .

## chart: check the Helm chart
chart:
	$(HELM) lint --strict charts/scratchy
	$(HELM) template test charts/scratchy --kube-version 1.31 >/dev/null

## install: install the binary, settings and systemd units (run make build first)
install:
	install -Dm755 bin/scratchy $(DESTDIR)$(PREFIX)/bin/scratchy
	install -Dm644 init/scratchy.service $(DESTDIR)$(PREFIX)/lib/systemd/system/scratchy.service
	install -Dm644 init/scratchy@.service $(DESTDIR)$(PREFIX)/lib/systemd/system/scratchy@.service
	install -Dm644 init/scratchy.sysusers $(DESTDIR)$(PREFIX)/lib/sysusers.d/scratchy.conf
	install -Dm644 init/browser.conf $(DESTDIR)$(PREFIX)/share/doc/scratchy/browser.conf
	test -e $(DESTDIR)/etc/scratchy/scratchy.hcl || install -Dm640 configs/scratchy.hcl $(DESTDIR)/etc/scratchy/scratchy.hcl
	install -d -m750 $(DESTDIR)/etc/scratchy/jobs.d $(DESTDIR)/etc/scratchy/types.d $(DESTDIR)/etc/scratchy/topics.d
	install -Dm640 configs/topics.d/example.hcl $(DESTDIR)/etc/scratchy/topics.d/example.hcl.sample
	@if [ -z "$(DESTDIR)" ]; then \
	  systemd-sysusers scratchy.conf && chown -R root:scratchy /etc/scratchy && systemctl daemon-reload && \
	  echo "start it with: systemctl enable --now scratchy"; fi

## uninstall: remove the binary and units; settings and data stay
uninstall:
	rm -f $(DESTDIR)$(PREFIX)/bin/scratchy $(DESTDIR)$(PREFIX)/lib/sysusers.d/scratchy.conf $(DESTDIR)$(PREFIX)/share/doc/scratchy/browser.conf
	rm -f $(DESTDIR)$(PREFIX)/lib/systemd/system/scratchy.service $(DESTDIR)$(PREFIX)/lib/systemd/system/scratchy@.service
