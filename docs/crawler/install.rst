Installation guide
==================

.. figure:: ../_static/imgs/install.svg
   :alt: Three ways to get gns, a checkout, a release binary or a dependency in your own crate, and the crawl feature flags with what each adds
   :figclass: dgm
   :target: ../_static/imgs/install.svg

   **Three ways in, features on top.** Build the ``gns`` binary from a
   checkout, download a release binary, or depend on ``crawl`` from your own
   crate and turn on the features you need. Every path builds with the same
   pinned toolchain; the binary always has ``sqlite``.

Supported Rust versions
-----------------------

gns builds on stable Rust 1.95 or newer (``rust-version`` in the workspace
``Cargo.toml``); ``rust-toolchain.toml`` selects a stable toolchain with ``rustfmt``
and ``clippy`` automatically. CI checks Linux, macOS, Windows and the minimum
supported version.

Installing the command-line crawler
-----------------------------------

From a checkout:

.. code:: sh

   cargo install --path cli
   gns --version

Tagged releases attach prebuilt binaries for Linux (x86_64, aarch64), macOS
(x86_64, aarch64) and Windows (x86_64) to the GitHub release; download, unpack
and put ``gns`` on your ``PATH``.

Installing the .deb or .rpm package
-----------------------------------

Tagged releases also attach a ``.deb`` and an ``.rpm`` for x86_64 and
aarch64: the ``gns`` binary and the service set up to run under systemd.
Each needs systemd and glibc 2.34 or newer: RHEL 9, Debian 12, Ubuntu
22.04 and later. The binary is linked against that glibc whatever the
build machine's (``PKG_GLIBC`` in the Makefile).

.. code:: sh

   sudo apt install ./gns_<version>-1_amd64.deb      # Debian, Ubuntu
   sudo dnf install ./gns-<version>-1.x86_64.rpm     # Fedora, RHEL

A package installs:

.. list-table::
   :header-rows: 1
   :widths: 40 60

   * - Path
     - What it is
   * - ``/usr/bin/gns``
     - the binary, built with the ``gcs`` and ``nats`` feeds
   * - ``/etc/gns/service.toml``
     - the service's config file, every key commented out at its default;
       a config file, so an upgrade keeps your edits
   * - ``/usr/lib/systemd/system/gns.service``
     - the unit: ``gns service run --config /etc/gns/service.toml``, as the
       ``gns`` user, restarted on failure, with ``NoNewPrivileges`` and
       ``ProtectSystem=strict`` leaving it ``/var/lib/gns`` alone to write.
       It is the unit ``gns service install`` writes, made for the package
       (``gns service unit`` prints it)
   * - ``/var/lib/gns``
     - the data directory, owned by ``gns`` and private to it, made with
       the ``gns`` system user (``sysusers.d`` and ``tmpfiles.d``)
   * - ``/usr/share/man/man1/gns*.1.gz``
     - a man page per command
   * - bash, zsh and fish completions
     - in each shell's vendor directory

The service is not enabled or started by the install. Edit the config
file (it listens on ``127.0.0.1:8080`` by default; see
:doc:`/service/index`), then:

.. code:: sh

   sudo systemctl enable --now gns
   sudo cat /var/lib/gns/admin-token     # the first admin's token, once
   journalctl -u gns -f

The first start writes the first admin's recovery token to
``/var/lib/gns/admin-token`` (never the journal); spend it on a token of
your own, as :doc:`/quickstart` shows. A config file naming paths outside
``/var/lib/gns`` to write (a local ``[series] url``, a ``data_dir``)
needs them in the unit too: ``sudo systemctl edit gns`` and add
``ReadWritePaths=`` under ``[Service]``. With ``[tls]``, add
``ExecReload=kill -HUP $MAINPID`` there as well, so ``systemctl reload
gns`` reads a renewed certificate. Removing the package stops the
service and leaves the ``gns`` user and ``/var/lib/gns``.

From a checkout, ``make deb``, ``make rpm`` or ``make packages`` build them
into ``target/packages/`` (``ARCH=aarch64`` for the other arch; see
CONTRIBUTING).

Running it in a container
-------------------------

The container image runs ``gns service run`` as the ``gns`` user, for
linux/amd64 and linux/arm64. Tagged releases push it to
``ghcr.io/rangertaha/gns`` with the version and ``latest``:

.. code:: sh

   docker run -d --name gns -p 8080:8080 -v gns-data:/var/lib/gns \
     ghcr.io/rangertaha/gns:latest
   docker cp gns:/var/lib/gns/admin-token .   # the first admin's token

* **Volume.** ``/var/lib/gns`` is the data directory: the database, each
  run's events, the probe cache, the models and the admin token file.
* **Config.** ``/etc/gns/service.toml`` listens on ``0.0.0.0:8080``; mount a
  file of your own over it, or elsewhere and name it with
  ``-e GNS_SERVICE_CONFIG=<path>``.
* **Environment.** ``GNS_TLS_CERT`` and ``GNS_TLS_KEY`` serve HTTPS;
  ``GNS_SERVICE_DATA_DIR`` moves the data directory; ``gns service run
  --help`` names the variable of each flag that has one.
* **Health.** The image's ``HEALTHCHECK`` runs ``gns service health``, which
  asks ``/healthz`` where ``service run`` serves, from the same config file
  and variables (HTTPS with ``GNS_TLS_CERT``); a Kubernetes exec probe can
  run the same.

:doc:`/service/docker` has the rest: TLS, the admin token, one-off
commands, and building the image (``make docker``).

Using the framework in your own crate
-------------------------------------

Until the crate is published, depend on it by path or git:

.. code:: toml

   [dependencies]
   crawl = { git = "https://github.com/Rangertaha/gns" }
   tokio = { version = "1", features = ["rt-multi-thread", "macros"] }
   serde = { version = "1", features = ["derive"] }

Feature flags
~~~~~~~~~~~~~

The default features are none (``default = []``), and with none the library
needs no database: a crawl runs on the in-memory scheduler and duplicate
filter and writes to files or streams. Each feature adds one opt-in part.

===================== =========================================================================================================================================================================
Feature               Adds
===================== =========================================================================================================================================================================
``sqlite``            ``SqliteScheduler``: an opt-in durable queue and duplicate set in SQLite through SeaORM, on the ``db`` crate's database, so an interrupted crawl resumes where it stopped, and the directory lock (``scratchy::lock``). Nothing else in the library needs it. The ``gns`` binary always enables it.
``prometheus``        ``PrometheusMetrics``: an extension serving the crawl's statistics at ``/metrics``. Off by default because it opens a listening socket. See :ref:`prometheus`.
``xpath``             ``Response::xpath`` and ``Response::xpath_attr``, on libxml2. Building it needs libxml2's headers. See :doc:`/crawler/selectors`.
``gcs``               ``GcsStorage``: ``gs://bucket/key`` feeds, the finished export uploaded to Google Cloud Storage. See :doc:`/crawler/feed-exports`.
``nats``              ``NatsExporter``: ``nats://host/subject`` feeds, each item published as one NATS message. See :doc:`/crawler/feed-exports`.
``schemars``          ``JsonSchema`` for ``settings::Rotation``, for a program that publishes a JSON Schema of its settings; the service's API does.
``hermetic``          Tests only: every client reaches ``localhost`` and loopback addresses and nothing else, so a test that names a real host or address fails instead of reaching the network. The workspace's crates turn it on for their tests; a program must not.
===================== =========================================================================================================================================================================

Whether a build carries the ``hermetic`` feature, ``scratchy::HERMETIC``
says. A test that proves a refusal checks it first, so a build without the
feature fails the check rather than reaching the host the test names. A
program checks it at startup and warns: a binary built alongside the tests
(``cargo test``, ``make test``) carries the feature and fetches nothing but
loopback hosts, so a real site would crawl silently empty. ``gns`` says
``warning: built with the hermetic feature: only loopback hosts are
fetched`` on standard error when it is.

The ``sqlite`` feature builds SQLite from source (``libsqlite3-sys``
bundled), which takes a C compiler.
