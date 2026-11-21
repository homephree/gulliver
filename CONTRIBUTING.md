# Contributing

Thanks for looking. Gulliver is a small project with a single maintainer, so please open an
issue to discuss anything larger than a fix before you spend time on it.

## Before you open a pull request

```bash
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```

CI runs the same three, plus `cargo deny check`. A pull request needs them green.

- Add a test with any behaviour change. Tests live in `tests/` and beside the code.
- User-facing behaviour is documented in `docs/` (what `gulliver doc` prints); update it with the change.
- Design notes and the roadmap are in `dev_log/`; `CLAUDE.md` describes the code layout.

## Sign-off

Sign your commits with `git commit -s`. That adds a `Signed-off-by` line certifying the
[Developer Certificate of Origin](https://developercertificate.org/): that you wrote the change
or have the right to submit it under the project's licence.

## Licence

Contributions are accepted under the Apache License 2.0 (see `LICENSE`).
