# Push Plan: Aster browser -> GitHub

## Goal
Push the whole `C:\Users\Aaditya\Music\aster` folder to GitHub, add best-in-class documentation so the repo ranks and people adopt a fast Rust browser, and create a release.

## Steps
1. [ ] Initialize git repo (there is no `.git` yet)
2. [ ] Add/improve documentation for ranking & adoption:
   - Enhanced README.md (badges, hero, features, install, screenshots)
   - LICENSE (MIT) — currently "All rights reserved" which blocks adoption
   - CONTRIBUTING.md, CODE_OF_CONDUCT.md, SECURITY.md, CHANGELOG.md
3. [ ] Create GitHub repo via `gh repo create`
4. [ ] Commit and push everything
5. [ ] Create a GitHub release (tag v0.1.0)

## Environment
- git 2.54.0, gh 2.103.3 (authenticated as Aaditya-Shah, scopes: gist read:org repo workflow)
- Rust project: workspace with `aster`, `crates/storage`, `crates/extensions`
- Existing docs: README.md, docs/ARCHITECTURE.md, docs/PROTOCOL.md, docs/EXTENSIONS.md, docs/ANDROID.md, docs/screenshots/
