//! The integration tests of the crawling library, as one test binary.
//!
//! Each module below was once a file of its own under `tests/`, and so a
//! binary of its own to link. One binary links once; a module path
//! narrows a run to one former file:
//!
//! ```text
//! cargo test -p crawl --test it captured_logs::
//! ```
//!
//! A test that needs a process of its own (it sets an environment
//! variable, changes the working directory, or installs something
//! process-wide that the others must not see) stays a file of its own
//! under `tests/`, and is listed here with why. There are none.
//! `crawl/tests/it/test_layout.rs` fails on any other file there.

mod logs;
mod source;
mod wait;

mod bounded_stops;
mod captured_logs;
mod clearable_fields;
mod concurrent_settles;
mod cookies;
mod crawl;
mod credential_headers;
mod credentials;
mod discover;
mod doc_comments;
mod document_reads;
mod documented_facts;
mod extraction;
mod folded_words;
mod hop_survival;
mod hung_plugins;
mod inert_templates;
mod lifetimes;
mod markup_sites;
mod metadata_skips;
mod mock_sites;
mod one_client;
mod one_duration;
mod one_follow;
mod one_identity;
mod one_interval;
mod one_json_ld;
mod one_markup_text;
mod one_walker;
mod page_bases;
mod process_state;
mod public_fetches;
mod published_reasons;
mod removed_terms;
mod robots_through_chain;
mod same_resource;
mod scan_roots;
mod secret_values;
mod shortest_depth;
mod shown_errors;
mod shown_secrets;
mod shown_urls;
mod start_order;
mod statistics;
mod stopped_work;
mod svg_names;
mod test_layout;
mod time_arithmetic;
mod wall_clock;
mod whole_files;
mod workspace_deps;
mod written_paths;
