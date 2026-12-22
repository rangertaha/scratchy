Data model
==========

The library needs no database and has no migrations. Its scheduler and
duplicate filter keep their state in memory; everything else is in memory or
a plain file. A durable queue is not part of scratchy: a program that wants
one writes a ``Scheduler`` over a store of its own (:doc:`scheduler`).

.. _data:

.. figure:: ../_static/imgs/data-model.svg
   :alt: scratchy's data: the in-memory MemoryScheduler heap, the map and offer set beside it, and the MemoryDupeFilter map
   :figclass: dgm
   :target: ../_static/imgs/data-model.svg

   **One lifetime.** The heap, the map beside it and the duplicate filter
   last as long as the process.

.. _d-memory:

In-memory structures
--------------------

``MemoryScheduler`` keeps a
``BinaryHeap`` of ``Entry { priority, sequence, fingerprint, request }``
ordered by priority then FIFO, and beside it, for each fingerprint in the heap,
how many entries it has and the smallest depth it was offered at while it
waited, which ``next()`` hands the entry out at, and the offer of each exempt
request it pushed, for which a second offer pushes nothing (``memory.rs``);
``MemoryDupeFilter`` keeps a ``HashMap<blake3::Hash, u32>`` of each
fingerprint's smallest depth and its arrival order (``dupefilter.rs``). Both
are behind a ``std::sync::Mutex``, which is fine because the only caller is the
engine loop task. The heap has no size limit. The filter has none either,
except under ``run_forever``, where the builder caps it at
``dupefilter_max_fingerprints`` and it forgets the oldest fingerprint past
that. Neither persists; a crash loses the queue and a restart refetches
everything.

