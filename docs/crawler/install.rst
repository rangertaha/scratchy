Installation guide
==================

Supported Rust versions
-----------------------

scratchy builds on stable Rust 1.95 or newer (``rust-version`` in the workspace
``Cargo.toml``); ``rust-toolchain.toml`` selects a stable toolchain with ``rustfmt``
and ``clippy`` automatically.

Adding it to your crate
-----------------------

Until the crate is published, depend on it by git:

.. code:: toml

   [dependencies]
   scratchy = { git = "https://github.com/rangertaha/scratchy" }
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
``prometheus``        ``PrometheusMetrics``: an extension serving the crawl's statistics at ``/metrics``. Off by default because it opens a listening socket. See :ref:`prometheus`.
``xpath``             ``Response::xpath`` and ``Response::xpath_attr``, on libxml2. Building it needs libxml2's headers. See :doc:`/crawler/selectors`.
``gcs``               ``GcsStorage``: ``gs://bucket/key`` feeds, the finished export uploaded to Google Cloud Storage. See :doc:`/crawler/feed-exports`.
``nats``              ``NatsExporter``: ``nats://host/subject`` feeds, each item published as one NATS message. See :doc:`/crawler/feed-exports`.
``schemars``          ``JsonSchema`` for ``settings::Rotation``, for a program that publishes a JSON Schema of its settings.
``hermetic``          Tests only: every client reaches ``localhost`` and loopback addresses and nothing else, so a test that names a real host or address fails instead of reaching the network. The crate turns it on for its own tests; a program must not.
===================== =========================================================================================================================================================================

Whether a build carries the ``hermetic`` feature, ``scratchy::HERMETIC``
says. A test that proves a refusal checks it first, so a build without the
feature fails the check rather than reaching the host the test names. A
program checks it at startup and warns: a binary built alongside the tests
(``cargo test``) carries the feature and fetches nothing but loopback hosts,
so a real site would crawl silently empty.
