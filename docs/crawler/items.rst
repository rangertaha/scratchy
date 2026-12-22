Items
=====

.. figure:: ../_static/imgs/items.svg
   :alt: An Item wraps one serde_json Value: a spider builds it from its own Serialize type or from JSON, pipelines read and change it through its methods, and exporters write its compact JSON
   :figclass: dgm
   :target: ../_static/imgs/items.svg

   **One JSON value, three ways in.** A spider builds an item from its own
   type or from JSON; pipelines work on it through the methods on the right;
   the exporters write its ``to_json``.

An ``Item`` is a JSON value (``serde_json::Value``) so that pipelines and
exporters can handle any shape. Spiders normally build one from their own
``Serialize`` type and never touch the JSON.

.. code:: rust

   #[derive(serde::Serialize)]
   struct Product { name: String, price: f64 }

   Output::item(&Product { name: "pen".into(), price: 1.5 })?   // Output::Item
   Item::new(&product)?                                            // Item directly
   Item::from_value(serde_json::json!({ "k": 1 }))

Working with items in pipelines
-------------------------------

============================================== ===============================================================
Method                                         Does
============================================== ===============================================================
``get(key)``                                   Borrow a field of an object item.
``insert(key, value)``                         Set a field, converting a non-object item into an object first.
``value()``, ``into_value()``                  Access the underlying JSON.
``deserialize::<T>()``                         Turn it back into a typed struct.
``to_json()``                                  Compact JSON, what the exporter writes.
============================================== ===============================================================

Items have no declared fields and no schema; validation is an
:doc:`item-pipeline` you write. The ``PageItem`` the library's ``LinkSpider``
emits is documented in :doc:`feed-exports`.
