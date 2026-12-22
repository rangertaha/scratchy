Errors
======

There is one error type, ``scratchy::Error``, returned by every fallible
call in the framework and by user components. It is ``#[non_exhaustive]``;
``Error::other(msg)``, ``Error::spider(msg)`` and ``Error::dropped(msg)`` build the
general-purpose variants, and ``is_retryable()`` is how the retry middleware
decides what to retry.

Per-page errors are absorbed and reported as signals and statistics;
infrastructure errors end the crawl. The table below says which is which,
stage by stage.

.. _x-errors:

.. figure:: ../_static/imgs/exceptions.svg
   :alt: Grid of where an Err goes at each stage: request middleware, download, response middleware, spider input, parse, spider output, pipeline, scheduler
   :figclass: dgm
   :target: ../_static/imgs/exceptions.svg

   **Per-page errors are absorbed; infrastructure errors are fatal.** The only
   retry of a page is the retry middleware in :ref:`5.2 <f-retry>`; a
   scheduler is asked again only after a conflict or an unanswered call, and
   nothing retries a pipeline open.
