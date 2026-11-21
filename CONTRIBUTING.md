# Contributing

Thanks for taking a look. Small, focused changes are the easiest to review.

## Before you start

* For anything larger than a bug fix, open an issue first so we can agree on the
  shape of the change.
* Takeflow is a native app: the build is `cargo` and the window is egui, drawn
  by the same binary. Please do not add a frontend bundler, a Node server, an npm
  step or a webview to the app build path.
* If you use an AI agent to write the change, say so in the pull request and
  check the result yourself. Do not paste credentials, tokens or private folder
  contents into an issue or a commit.

## Set up

You need the Rust stable toolchain; the window renders through wgpu, so nothing
else has to be installed.

```sh
cargo build --release -p takeflow
cargo test --workspace --all-targets
```

That is the whole test story: cargo is the only toolchain, and `package.json` is
gone so nothing can quietly add a Node step back.

## House rules

* Product logic belongs in `crates/takeflow-core`. The window in
  `apps/takeflow` is a thin shell: draw state, call the core, map the error.
* The window does not decide anything. If a behaviour can be got wrong by a
  widget change, it belongs in Rust with a test.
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
