Learning: targets, items and verdicts
=====================================

``scratchy::learn`` holds the three formats a crawler that learns its own rules
works from. It defines and checks them; the learning is
``scratchyd``'s, the service in this repository.

Targets
-------

A ``Target`` is what the user wants: a ``Schema`` (:doc:`extraction`) whose
props need no selectors, with hints and examples.

.. code-block:: json

   {
     "schema": {
       "name": "product",
       "props": [
         { "name": "title" },
         { "name": "price", "kind": "number" }
       ]
     },
     "hints": {
       "title": { "required": true },
       "price": {
         "required": true,
         "description": "the current price, not the crossed-out one",
         "pattern": "\\d+(\\.\\d{1,2})?"
       }
     },
     "examples": [
       {
         "url": "https://example.com/product/1",
         "record": { "title": "Desk lamp", "price": 1299.5 }
       }
     ]
   }

A ``pattern`` matches the whole value after its transforms and type:
``1299.5``, not ``$1,299.50``. Hints and examples are optional, but
``Target::check`` warns when every prop is text and nothing tells them apart.

A rule is the same schema with its selectors filled in, so ``Extractor`` runs
it unchanged.

Items
-----

A crawl outputs one ``RecordItem`` for each record, not for each page:

.. code-block:: json

   {
     "schema": "product",
     "record": { "title": "Desk lamp", "price": 1299.5 },
     "meta": {
       "url": "https://example.com/product/1",
       "fetched_at": "2026-12-25T10:00:00Z",
       "rule": "<hash of the rule>",
       "snapshot": "<hash of the page body>",
       "index": 0,
       "standing": "provisional"
     }
   }

``ItemMaker`` makes them. It refuses a record without a required field, one
with a value that does not match its pattern, and any from a rule that is not
approved, and says why. ``Output::item`` hands one to the exporters.

Items from a provisional rule are output at once. ``standing`` is what the rule
was when the item was made; to find items of a rule rejected since, look for
its ``rule``.

Verdicts
--------

A ``Verdict`` is one review of one extracted record. The reviewer writes only
the ``judgement``; the crawler fills in the rest.

.. code-block:: json

   {
     "rule": "<hash of the rule>",
     "url": "https://example.com/product/1",
     "snapshot": "<hash of the page body>",
     "record": 0,
     "sampled": "unsure",
     "reviewer": { "kind": "ai", "model": "<model>", "prompt": "1" },
     "at": "2026-12-24T12:00:00Z",
     "judgement": {
       "record": { "mark": "good" },
       "fields": {
         "title": { "mark": "good" },
         "price": { "mark": "bad", "reason": "wrong_element" }
       },
       "expected": { "price": 1299.5 }
     }
   }

A mark is ``good``, ``unsure``, or ``bad`` with a reason, and each reason
corrects one part of the crawler:

.. list-table::
   :header-rows: 1

   * - Reason
     - On
     - Corrects
   * - ``wrong_element``, ``missing``
     - a field
     - its selector
   * - ``wrong_value``
     - a field
     - its regular expression or transforms
   * - ``not_this_object``
     - the record
     - what the page was taken for
   * - ``duplicate``, ``worthless``
     - the record
     - the score of the link to it

Nothing waits
-------------

A crawl never waits for a review or for learning. A program that joins these
parts up keeps to the same rules:

- Put records in the review queue without waiting. When it is full, leave the
  record out: it is only a sample.
- Write verdicts to disk as they come, and learn from them in a task of its
  own.
- Give the crawl a new rule by swapping it in whole. Pages in progress finish
  with the old one.

Approval
--------

``Policy::standing`` reads a rule's verdicts and answers one of:

.. list-table::
   :header-rows: 1

   * - Standing
     - When, by default
     - May run on
   * - ``Learning``
     - fewer than 5 pages decided
     - pages fetched to learn from
   * - ``Provisional``
     - at most 10% of the last 50 decided pages bad
     - 1000 pages
   * - ``Confirmed``
     - the same, and a person passed at least 2 pages
     - any page
   * - ``Rejected``
     - more than 10% bad
     - none

A person's verdict replaces an AI's on the same record. A rule changed in any
way has a new id and starts again with no verdicts.
