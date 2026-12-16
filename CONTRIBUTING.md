# Contributing to Aster

Thanks for your interest in contributing to Aster! Aster is a fast, light desktop browser written in Rust. This guide covers how to get started.

## Ways to contribute

- **Report bugs** — open an issue with steps to reproduce, your OS, and the Aster version.
- **Suggest features** — open an issue describing the use case.
- **Improve documentation** — README, docs, screenshots, and examples are always welcome.
- **Write code** — fix bugs, implement features, or improve performance.
- **Test builds** — try the Windows/Linux build scripts and report any problems.

## Getting started

1. Fork the repository and clone your fork.
2. Install [Rust](https://rustup.rs) (stable).
3. On Windows, install Visual Studio 2022 Build Tools ("Desktop development with C++") and the WebView2 Runtime.
4. On Linux, install `build-essential pkg-config libwebkit2gtk-4.1-dev libgtk-3-dev libxdo-dev`.
5. Build and run:
   ```powershell
   # Windows
   powershell -ExecutionPolicy Bypass -File scripts\build-windows.ps1 -Run
   ```
   ```sh
   # Linux
   scripts/run-linux.sh
   ```

## Making changes

1. Create a new branch from `main`: `git checkout -b your-feature-name`.
2. Make your changes.
3. Run the test suite: `cargo test --workspace`.
4. Format your code: `cargo fmt`.
5. Check for lints: `cargo clippy --all-targets -- -D warnings`.
6. Commit with a clear message following conventional commits (e.g. `feat: ...`, `fix: ...`, `docs: ...`).
7. Push to your fork and open a pull request against `main`.

## Pull request process

- Keep PRs focused on one change.
- Update documentation when user-facing behavior changes.
- Add or update tests for new behavior.
- A maintainer will review and may request changes before merging.

## Code style

- Follow standard Rust formatting (`rustfmt`).
- Write doc comments for public items.
- Keep commits atomic and descriptive.

## License

By contributing, you agree that your contributions will be licensed under the MIT License.
