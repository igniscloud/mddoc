# mddoc

`mddoc` is a Rust CLI that extracts Rust API documentation comments and renders them as Markdown.

It is designed to be a stable-toolchain approximation of `cargo doc`:

- it parses crate source code with `syn`
- it walks modules recursively
- it extracts Rust doc comments
- it renders modules, structs, enums, traits, unions, functions, type aliases, constants, statics, and local impls as Markdown pages

## Status

The current implementation intentionally stays on stable Rust. It does not use nightly `rustdoc JSON`.

This means the output is approximate rather than identical to `cargo doc`. In particular, the current implementation:

- supports local crate targets only
- supports basic `#[cfg(...)]` filtering
- supports local `pub use` link resolution when the target item is already documented
- does not perform macro expansion
- does not fully model rustdoc reachability through private modules and complex re-export chains

## Install

```bash
cargo install --path .
```

## Usage

Generate Markdown docs for the current crate library target:

```bash
cargo run -- --manifest-path Cargo.toml --lib --output-dir target/mddoc
```

Generate docs for a binary target:

```bash
cargo run -- --manifest-path Cargo.toml --bin my_bin --output-dir target/mddoc
```

Include private items:

```bash
cargo run -- --manifest-path Cargo.toml --lib --document-private-items --output-dir target/mddoc
```

## Output Layout

`mddoc` writes one Markdown tree per target:

- crate root module: `index.md`
- nested modules: `<module>/index.md`
- other items: `<module>/<Item>.md`

Example:

```text
target/mddoc/
  index.md
  cli/
    index.md
    Cli.md
  RunOptions.md
  GenerationOutcome.md
```

## Development

Run tests:

```bash
cargo test
```

Generate docs for this repository itself:

```bash
cargo run -- --manifest-path Cargo.toml --lib --output-dir target/self-docs-stable
```

## License

MIT. See [LICENSE](LICENSE).
