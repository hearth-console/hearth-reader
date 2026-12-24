# AGENTS.md

Working rules for agents and humans. Those of [Hearth](https://github.com/hearth-console/hearth/blob/main/AGENTS.md) apply; these are specific to this repository.

- The interface follows Hearth's [design system](https://github.com/hearth-console/hearth/blob/main/docs/design/design-system.md) through the `Hearth.Design` module, whose revision `Cargo.toml` pins.
- A controller alone is enough for everything, and so is a finger. No gesture on a page closes the book, and leaving the application is always asked twice.
- What the screens show and do is decided in `src/state.rs`, and how a book is read in `src/reading.rs`, without Qt, files or servers. The QML only draws it.
- A server or a drive is a `Shelf` (`src/shelf.rs`). Nothing else depends on the kind of a server, and a reader only meets its name where they link it.
- Books are never written to.
- The application also has to live outside Hearth: whatever comes from Hearth is optional and stays in `src/hearth.rs`.
- A new or changed string of the interface comes with its translations, as in Hearth ([ADR 0030](https://github.com/hearth-console/hearth/blob/main/docs/adr/0030-interface-translations.md)): `cargo xtask translations update`, then fill in `translations/`.

## Verification

```sh
reuse lint
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo xtask translations check   # every string in every language; `update` extracts new ones
cargo test --workspace --locked
cargo deny check
```

To read from a real Komga and a real Kavita, with Docker:

```sh
tests/servers/start.py /tmp/comics
HEARTH_READER_SERVERS="localhost:25600 localhost:5000" cargo test --test servers a_reader_reads_from_each_server -- --ignored
```
