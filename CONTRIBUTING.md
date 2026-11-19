# Contributing

Thanks for taking a look. Small, focused changes are the easiest to review.

## Before you start

* For anything larger than a bug fix, open an issue first so we can agree on the
  shape of the change.
* Takeflow is a native app: the build is `cargo`, the UI is static files inside
  the binary. Please do not add a frontend bundler, a Node server or an npm step
  to the app build path.
* If you use an AI agent to write the change, say so in the pull request and
  check the result yourself. Do not paste credentials, tokens or private folder
  contents into an issue or a commit.

## Set up

You need the Rust stable toolchain. On Windows, WebView2 is already present on
Windows 10 and 11.

```sh
cargo build --release -p takeflow
cargo test --workspace --all-targets
```

`npm test` runs the same suite through `scripts/test.mjs`, which prints a single
summary line and fails if no test actually ran.

## House rules

* Product logic belongs in `crates/takeflow-core`. Tauri commands in
  `apps/takeflow` are thin wrappers: parse, call the core, map the error.
* The UI does not decide anything. If a behaviour can be got wrong by a DOM
  change, it belongs in Rust with a test.
* A rename must stay all-or-nothing. New rules about conflicts, missing files or
  partial application need a test next to the existing ones in
  `crates/takeflow-core/tests/rename_safety.rs`.
* Format with `cargo fmt` and keep `cargo clippy --workspace --all-targets`
  free of new warnings.

## Commits and pull requests

Conventional-ish subjects in the imperative mood (`fix: keep session gaps
stable when a clip is removed`). One idea per commit. Explain why in the body
when the reason is not obvious from the diff.

By contributing you agree that your contribution is licensed under MIT OR
Apache-2.0, the same terms as the rest of the project.
